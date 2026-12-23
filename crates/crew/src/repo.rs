//! Shared repos. The owner's folder holds the shared branch. Others clone it, work on their own
//! branches, and propose them. A proposal merges into the owner's folder once enough people approve.

use crate::git;
use crate::host::Change;
use crate::store::{now_ms, Member, Proposal, ProposalState, RepoClone, RepoShare, Rule, Share, ShareKind, State, ME};
use crate::wire::Request;
use crate::{code, Crew};
use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug)]
pub struct ProposalView {
    pub id: String,
    pub share: String,
    pub share_title: String,
    pub from: String,
    pub from_name: String,
    pub title: String,
    pub branch: String,
    pub head: String,
    pub state: ProposalState,
    pub note: String,
    pub approvals: Vec<String>,
    pub rejections: Vec<String>,
    /// People whose vote is still needed.
    pub waiting_on: Vec<String>,
    /// The asking person's own vote: "approve", "reject" or "".
    pub my_vote: String,
    pub can_vote: bool,
    pub at: i64,
    /// `git log --oneline` of the proposal's commits.
    pub commits: Vec<String>,
    /// `git diff --stat` summary line.
    pub stat: String,
}

/// Everyone in a repo: its members and the owner.
fn people(share: &Share) -> Vec<String> {
    let mut v: Vec<String> = share.members.iter().map(|m| m.peer.clone()).collect();
    v.push(ME.to_string());
    v
}

/// The votes a proposal still needs, given the share's rule.
fn needed(share: &Share, p: &Proposal) -> Vec<String> {
    let others: Vec<String> = people(share).into_iter().filter(|x| *x != p.from).collect();
    let rule = share.repo.as_ref().map(|r| r.rule.clone()).unwrap_or(Rule::All);
    match rule {
        Rule::All => others.into_iter().filter(|x| !p.approvals.contains(x)).collect(),
        Rule::Any => {
            if others.is_empty() || others.iter().any(|x| p.approvals.contains(x)) {
                vec![]
            } else {
                others
            }
        }
    }
}

/// Moves an open proposal to approved, rejected or closed by its votes.
fn evaluate(share: &Share, p: &mut Proposal) {
    if p.state != ProposalState::Open {
        return;
    }
    if p.rejections.contains(&p.from) {
        p.state = ProposalState::Closed;
        p.note = "Withdrawn".into();
    } else if !p.rejections.is_empty() {
        p.state = ProposalState::Rejected;
        p.note = String::new();
    } else if needed(share, p).is_empty() {
        p.state = ProposalState::Approved;
        p.note = String::new();
    }
}

enum Merged {
    Done,
    Conflict(String),
    Wait(String),
}

/// Merges a proposal into the shared branch in the owner's folder. When the branch is checked out
/// the folder must have no uncommitted changes; otherwise the merge is made without touching the
/// working files (git merge-tree).
fn merge(repo: &RepoShare, p: &Proposal, who: &str) -> Result<Merged> {
    let dir = Path::new(&repo.path);
    let pref = git::proposal_ref(&p.id);
    let target = format!("refs/heads/{}", repo.branch);
    let msg = format!("Crew: {} (from {who})", p.title);
    let on_branch = git::current_branch(dir).ok().as_deref() == Some(repo.branch.as_str());
    let tip = git::rev(dir, &target)?;
    if git::ok(dir, &["merge-base", "--is-ancestor", &p.head, &tip]) {
        return Ok(Merged::Done); // already in
    }
    if on_branch {
        if git::dirty(dir)? {
            return Ok(Merged::Wait(format!(
                "Approved. Commit or put aside the changes in your {} folder, then press Merge.",
                repo.branch
            )));
        }
        if git::run(dir, &["merge", "--no-ff", "--no-edit", "-m", &msg, &pref]).is_err() {
            let _ = git::run(dir, &["merge", "--abort"]);
            return Ok(Merged::Conflict("It clashes with newer changes. They should get the latest and propose again.".into()));
        }
        return Ok(Merged::Done);
    }
    // Branch not checked out: build the merge commit directly.
    let tree = match git::run(dir, &["merge-tree", "--write-tree", "--no-messages", &tip, &p.head]) {
        Ok(t) if git::is_sha(t.lines().next().unwrap_or("")) => t.lines().next().unwrap().to_string(),
        _ => return Ok(Merged::Conflict("It clashes with newer changes. They should get the latest and propose again.".into())),
    };
    let commit = git::run(dir, &["commit-tree", &tree, "-p", &tip, "-p", &p.head, "-m", &msg])?;
    git::run(dir, &["update-ref", "-m", "crew merge", &target, &commit, &tip])?;
    Ok(Merged::Done)
}

fn summary(dir: &Path, base: &str, head: &str) -> (Vec<String>, String) {
    let range = format!("{base}..{head}");
    let commits = git::run(dir, &["log", "--oneline", "--no-decorate", "-n", "30", &range])
        .map(|s| s.lines().map(String::from).collect())
        .unwrap_or_default();
    let stat = git::run(dir, &["diff", "--shortstat", base, head]).unwrap_or_default();
    (commits, stat)
}

fn repo_share<'a>(st: &'a State, share: &str) -> Result<(&'a Share, &'a RepoShare)> {
    let s = st.shares.iter().find(|s| s.id == share && s.kind == ShareKind::Repo).ok_or_else(|| anyhow!("That repo isn't shared any more"))?;
    Ok((s, s.repo.as_ref().ok_or_else(|| anyhow!("Not a repo"))?))
}

fn in_repo(st: &State, share: &str, peer: &str) -> Result<()> {
    let (s, _) = repo_share(st, share)?;
    if !s.members.iter().any(|m| m.peer == peer) {
        bail!("That repo isn't shared with you any more");
    }
    Ok(())
}

pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await?
}

impl Crew {
    /// Shares the git repo at `path` with `peers`. The shared branch is the one checked out now.
    pub async fn share_repo(&self, path: &str, peers: &[String], rule: Rule) -> Result<String> {
        self.check_peers(peers)?;
        let p = PathBuf::from(path);
        let (top, branch) = blocking(move || {
            if !git::is_repo(&p) {
                bail!("That folder isn't a git repo");
            }
            let top = git::run(&p, &["rev-parse", "--show-toplevel"])?;
            let branch = git::current_branch(&p)?;
            git::rev(&p, "HEAD").context("The repo has no commits yet. Make a first commit, then share it.")?;
            Ok((top, branch))
        })
        .await?;
        let top = PathBuf::from(top).to_string_lossy().to_string();
        if let Some(existing) = self.lock().shares.iter().find(|s| s.repo.as_ref().is_some_and(|r| same_path(&r.path, &top))).map(|s| s.id.clone()) {
            self.set_members(&existing, peers)?;
            self.update(|st| {
                if let Some(r) = st.shares.iter_mut().find(|s| s.id == existing).and_then(|s| s.repo.as_mut()) {
                    r.rule = rule;
                }
                Ok(())
            })?;
            return Ok(existing);
        }
        let title = Path::new(&top).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "repo".into());
        let id = code::random_hex(8);
        let share = Share {
            id: id.clone(),
            kind: ShareKind::Repo,
            title,
            chat: None,
            repo: Some(RepoShare { path: top, branch, rule }),
            from: 0,
            since: 0,
            members: peers.iter().map(|p| Member { peer: p.clone(), auto: false }).collect(),
            created: now_ms(),
        };
        self.update(|st| {
            st.shares.push(share);
            Ok(())
        })?;
        self.inner.host.changed(Change::Shares);
        Ok(id)
    }

    /// Changes a shared repo's approval rule.
    pub fn set_rule(&self, share: &str, rule: Rule) -> Result<()> {
        self.update(|st| {
            let s = st.shares.iter_mut().find(|s| s.id == share).ok_or_else(|| anyhow!("Not shared"))?;
            s.repo.as_mut().ok_or_else(|| anyhow!("Not a repo"))?.rule = rule;
            Ok(())
        })?;
        self.inner.host.changed(Change::Shares);
        Ok(())
    }

    fn proposal_views(&self, share: Option<&str>, viewer: &str) -> Vec<(ProposalView, PathBuf, String)> {
        let st = self.lock();
        let label = if viewer == ME { "You".to_string() } else { st.name.clone() };
        let mut out = Vec::new();
        for p in st.proposals.iter().filter(|p| share.is_none_or(|s| p.share == s)) {
            let Some(s) = st.shares.iter().find(|s| s.id == p.share) else { continue };
            let Some(r) = &s.repo else { continue };
            let name = |id: &str| Crew::name_of(&st, id, &label);
            let my_vote = if p.approvals.iter().any(|x| x == viewer) {
                "approve"
            } else if p.rejections.iter().any(|x| x == viewer) {
                "reject"
            } else {
                ""
            };
            let view = ProposalView {
                id: p.id.clone(),
                share: p.share.clone(),
                share_title: s.title.clone(),
                from: if p.from == viewer { "you".into() } else { p.from.clone() },
                from_name: name(&p.from),
                title: p.title.clone(),
                branch: p.branch.clone(),
                head: p.head.clone(),
                state: p.state.clone(),
                note: p.note.clone(),
                approvals: p.approvals.iter().map(|x| name(x)).collect(),
                rejections: p.rejections.iter().map(|x| name(x)).collect(),
                waiting_on: needed(s, p).iter().map(|x| name(x)).collect(),
                my_vote: my_vote.into(),
                can_vote: p.state == ProposalState::Open && my_vote.is_empty() && people(s).iter().any(|x| x == viewer),
                at: p.at,
                commits: vec![],
                stat: String::new(),
            };
            out.push((view, PathBuf::from(&r.path), p.base.clone()));
        }
        out.sort_by_key(|x| std::cmp::Reverse(x.0.at));
        out.truncate(60);
        out
    }

    async fn proposals_with_summary(&self, share: Option<&str>, viewer: &str) -> Vec<ProposalView> {
        let list = self.proposal_views(share, viewer);
        blocking(move || {
            Ok(list
                .into_iter()
                .map(|(mut v, dir, base)| {
                    let (c, s) = summary(&dir, &base, &v.head);
                    v.commits = c;
                    v.stat = s;
                    v
                })
                .collect())
        })
        .await
        .unwrap_or_default()
    }

    /// Proposals to repos this machine owns.
    pub async fn proposals(&self, share: Option<&str>) -> Vec<ProposalView> {
        self.proposals_with_summary(share, ME).await
    }

    /// The owner proposes one of their own branches to the shared branch.
    pub async fn propose_local(&self, share: &str, branch: &str, title: &str) -> Result<String> {
        if !git::safe_name(branch) {
            bail!("That branch name can't be used");
        }
        let repo = repo_share(&self.lock(), share)?.1.clone();
        if branch == repo.branch {
            bail!("Pick the branch with your changes, not {} itself", repo.branch);
        }
        let id = code::random_hex(8);
        let (b, pid, shared) = (branch.to_string(), id.clone(), repo.branch.clone());
        let dir = PathBuf::from(&repo.path);
        let (base, head) = blocking(move || {
            let head = git::rev(&dir, &format!("refs/heads/{b}"))?;
            let base = git::run(&dir, &["merge-base", &head, &format!("refs/heads/{shared}")])?;
            if base == head {
                bail!("{b} has nothing that isn't in {shared} already");
            }
            git::run(&dir, &["update-ref", &git::proposal_ref(&pid), &head])?;
            Ok((base, head))
        })
        .await?;
        self.add_proposal(share, ME, title, branch, &base, &head, &id).await?;
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    async fn add_proposal(&self, share: &str, from: &str, title: &str, branch: &str, base: &str, head: &str, id: &str) -> Result<()> {
        let title: String = title.trim().chars().take(120).collect();
        let p = Proposal {
            id: id.to_string(),
            share: share.to_string(),
            from: from.to_string(),
            title: if title.is_empty() { branch.to_string() } else { title },
            branch: branch.to_string(),
            base: base.to_string(),
            head: head.to_string(),
            approvals: vec![from.to_string()],
            rejections: vec![],
            state: ProposalState::Open,
            note: String::new(),
            at: now_ms(),
        };
        self.update(|st| {
            let (s, _) = repo_share(st, share)?;
            let s = s.clone();
            let mut p = p;
            evaluate(&s, &mut p);
            st.proposals.push(p);
            Ok(())
        })?;
        self.inner.host.changed(Change::Proposals);
        self.try_merge(id).await;
        Ok(())
    }

    /// The owner votes on a proposal.
    pub async fn vote_local(&self, proposal: &str, approve: bool) -> Result<()> {
        self.vote(ME, proposal, approve).await
    }

    async fn vote(&self, who: &str, proposal: &str, approve: bool) -> Result<()> {
        self.update(|st| {
            let pi = st.proposals.iter().position(|p| p.id == proposal).ok_or_else(|| anyhow!("That proposal is gone"))?;
            let s = st.shares.iter().find(|s| s.id == st.proposals[pi].share).cloned().ok_or_else(|| anyhow!("That repo isn't shared any more"))?;
            if !people(&s).iter().any(|x| x == who) {
                bail!("You aren't in that repo");
            }
            let p = &mut st.proposals[pi];
            if p.state != ProposalState::Open {
                bail!("Voting on that proposal is over");
            }
            p.approvals.retain(|x| x != who);
            p.rejections.retain(|x| x != who);
            if approve {
                p.approvals.push(who.to_string());
            } else {
                p.rejections.push(who.to_string());
            }
            evaluate(&s, p);
            Ok(())
        })?;
        self.inner.host.changed(Change::Proposals);
        self.try_merge(proposal).await;
        Ok(())
    }

    /// Merges an approved proposal now (after the owner made their folder ready).
    pub async fn merge_now(&self, proposal: &str) -> Result<()> {
        let st = self.lock().proposals.iter().find(|p| p.id == proposal).map(|p| p.state.clone());
        match st {
            Some(ProposalState::Approved) | Some(ProposalState::Conflict) => {
                self.update(|st| {
                    if let Some(p) = st.proposals.iter_mut().find(|p| p.id == proposal) {
                        p.state = ProposalState::Approved;
                    }
                    Ok(())
                })?;
                self.try_merge(proposal).await;
                Ok(())
            }
            Some(_) => bail!("Only approved proposals merge"),
            None => bail!("That proposal is gone"),
        }
    }

    async fn try_merge(&self, proposal: &str) {
        let found = {
            let st = self.lock();
            st.proposals.iter().find(|p| p.id == proposal && p.state == ProposalState::Approved).and_then(|p| {
                let s = st.shares.iter().find(|s| s.id == p.share)?;
                Some((s.repo.clone()?, p.clone(), Crew::name_of(&st, &p.from, &st.name)))
            })
        };
        let Some((repo, p, who)) = found else { return };
        let res = blocking(move || merge(&repo, &p, &who)).await;
        let _ = self.update(|st| {
            if let Some(p) = st.proposals.iter_mut().find(|p| p.id == proposal) {
                match res {
                    Ok(Merged::Done) => {
                        p.state = ProposalState::Merged;
                        p.note = String::new();
                    }
                    Ok(Merged::Conflict(n)) => {
                        p.state = ProposalState::Conflict;
                        p.note = n;
                    }
                    Ok(Merged::Wait(n)) => p.note = n,
                    Err(e) => p.note = format!("Couldn't merge: {e}"),
                }
            }
            Ok(())
        });
        self.inner.host.changed(Change::Proposals);
    }

    // ---- answering a member ----

    pub(crate) async fn serve_repo_fetch(&self, peer: &str, share: &str, have: Option<String>) -> Result<(Value, Vec<u8>)> {
        let repo = {
            let st = self.lock();
            in_repo(&st, share, peer)?;
            repo_share(&st, share)?.1.clone()
        };
        let have = have.filter(|h| git::is_sha(h));
        let branch = repo.branch.clone();
        let b = blocking(move || git::bundle(Path::new(&repo.path), &format!("refs/heads/{}", repo.branch), have.as_deref())).await?;
        match b {
            Some(data) => Ok((json!({"ok": true, "branch": branch, "up_to_date": false}), data)),
            None => Ok((json!({"ok": true, "branch": branch, "up_to_date": true}), Vec::new())),
        }
    }

    pub(crate) async fn serve_repo_propose(&self, peer: &str, share: &str, title: &str, branch: &str, base: &str, blob: Vec<u8>) -> Result<Value> {
        if !git::safe_name(branch) || !git::is_sha(base) {
            bail!("That branch can't be proposed");
        }
        let repo = {
            let st = self.lock();
            in_repo(&st, share, peer)?;
            if st.proposals.iter().filter(|p| p.from == peer && p.state == ProposalState::Open).count() >= 20 {
                bail!("You have 20 open proposals already");
            }
            repo_share(&st, share)?.1.clone()
        };
        let id = code::random_hex(8);
        let (pid, b, bs) = (id.clone(), branch.to_string(), base.to_string());
        let head = blocking(move || {
            let dir = Path::new(&repo.path);
            if !git::has_commit(dir, &bs) {
                bail!("Your copy is based on work the owner doesn't have. Get the latest, then propose again.");
            }
            git::fetch_bundle(dir, &blob, &format!("refs/heads/{b}"), &git::proposal_ref(&pid))
        })
        .await?;
        self.add_proposal(share, peer, title, branch, base, &head, &id).await?;
        let state = self.lock().proposals.iter().find(|p| p.id == id).map(|p| p.state.clone());
        Ok(json!({"ok": true, "id": id, "state": state}))
    }

    pub(crate) async fn serve_repo_proposals(&self, peer: &str, share: &str) -> Result<Value> {
        in_repo(&self.lock(), share, peer)?;
        let list = self.proposals_with_summary(Some(share), peer).await;
        Ok(json!({"ok": true, "proposals": list}))
    }

    pub(crate) async fn serve_proposal_fetch(&self, peer: &str, share: &str, proposal: &str, have: Option<String>) -> Result<(Value, Vec<u8>)> {
        let repo = {
            let st = self.lock();
            in_repo(&st, share, peer)?;
            if !st.proposals.iter().any(|p| p.id == proposal && p.share == share) {
                bail!("That proposal is gone");
            }
            repo_share(&st, share)?.1.clone()
        };
        let have = have.filter(|h| git::is_sha(h));
        let r = git::proposal_ref(proposal);
        let b = blocking(move || git::bundle(Path::new(&repo.path), &r, have.as_deref())).await?;
        Ok((json!({"ok": true, "up_to_date": b.is_none()}), b.unwrap_or_default()))
    }

    pub(crate) async fn serve_repo_vote(&self, peer: &str, share: &str, proposal: &str, approve: bool) -> Result<Value> {
        in_repo(&self.lock(), share, peer)?;
        if !self.lock().proposals.iter().any(|p| p.id == proposal && p.share == share) {
            bail!("That proposal is gone");
        }
        self.vote(peer, proposal, approve).await?;
        let state = self.lock().proposals.iter().find(|p| p.id == proposal).map(|p| p.state.clone());
        Ok(json!({"ok": true, "state": state}))
    }

    // ---- as a member ----

    /// Repos others share that are cloned here.
    pub fn clones(&self) -> Vec<RepoClone> {
        self.lock().clones.clone()
    }

    fn clone_of(&self, peer: &str, share: &str) -> Result<RepoClone> {
        self.lock().clones.iter().find(|c| c.peer == peer && c.share == share).cloned().ok_or_else(|| anyhow!("You haven't cloned that repo"))
    }

    /// Clones a repo `peer` shares into `dest` (a new or empty folder).
    pub async fn repo_clone(&self, peer: &str, share: &str, dest: &str) -> Result<RepoClone> {
        if self.lock().clones.iter().any(|c| c.peer == peer && c.share == share) {
            bail!("You already have a copy of that repo");
        }
        let shares = self.remote_shares(peer).await?;
        let s = shares["shares"].as_array().and_then(|a| a.iter().find(|s| s["id"] == share)).cloned().ok_or_else(|| anyhow!("That repo isn't shared with you"))?;
        let title = s["title"].as_str().unwrap_or("repo").to_string();
        let (v, data) = self.call(peer, &Request::RepoFetch { share: share.into(), have: None }, &[]).await?;
        let branch = v["branch"].as_str().filter(|b| git::safe_name(b)).ok_or_else(|| anyhow!("The owner sent a bad branch name"))?.to_string();
        let d = PathBuf::from(dest);
        let b = branch.clone();
        blocking(move || git::clone_bundle(&data, &d, &b)).await?;
        let c = RepoClone { peer: peer.into(), share: share.into(), title, path: dest.into(), branch };
        let out = c.clone();
        self.update(|st| {
            st.clones.push(c);
            Ok(())
        })?;
        Ok(out)
    }

    /// Gets the latest shared branch into `crew/<branch>`, and fast-forwards the local branch when
    /// it has no work of its own and the folder is clean.
    pub async fn repo_sync(&self, peer: &str, share: &str) -> Result<Value> {
        let c = self.clone_of(peer, share)?;
        let dir = PathBuf::from(&c.path);
        let tracking = git::tracking(&c.branch);
        let d = dir.clone();
        let t = tracking.clone();
        let have = blocking(move || Ok(git::rev(&d, &t).ok())).await?;
        let (v, data) = self.call(peer, &Request::RepoFetch { share: share.into(), have: have.clone() }, &[]).await?;
        if v["up_to_date"].as_bool() == Some(true) {
            return Ok(json!({"changed": false, "note": "Already up to date"}));
        }
        let b = c.branch.clone();
        blocking(move || {
            git::fetch_bundle(&dir, &data, &format!("refs/heads/{b}"), &tracking)?;
            let local = format!("refs/heads/{b}");
            let note = if git::rev(&dir, &local).is_ok() && git::ok(&dir, &["merge-base", "--is-ancestor", &local, &tracking]) {
                if git::current_branch(&dir).ok().as_deref() == Some(b.as_str()) {
                    if git::dirty(&dir)? {
                        format!("Got the latest into crew/{b}. Your {b} has uncommitted changes, so it wasn't moved.")
                    } else {
                        git::run(&dir, &["merge", "--ff-only", "--quiet", &tracking])?;
                        format!("{b} is now up to date")
                    }
                } else {
                    let tip = git::rev(&dir, &tracking)?;
                    git::run(&dir, &["update-ref", &local, &tip])?;
                    format!("{b} is now up to date")
                }
            } else {
                format!("Got the latest into crew/{b}. Your {b} has its own commits: merge crew/{b} into it when you're ready.")
            };
            Ok(json!({"changed": true, "note": note}))
        })
        .await
    }

    /// Proposes local `branch` of a cloned repo to its owner.
    pub async fn repo_propose(&self, peer: &str, share: &str, branch: &str, title: &str) -> Result<Value> {
        if !git::safe_name(branch) {
            bail!("That branch name can't be used");
        }
        let c = self.clone_of(peer, share)?;
        let dir = PathBuf::from(&c.path);
        let b = branch.to_string();
        let shared = c.branch.clone();
        let (base, data) = blocking(move || {
            let base = git::rev(&dir, &git::tracking(&shared)).context("Get the latest first")?;
            let head = git::rev(&dir, &format!("refs/heads/{b}"))?;
            if git::ok(&dir, &["merge-base", "--is-ancestor", &head, &base]) {
                bail!("{b} has no commits that aren't shared already. Commit your work first.");
            }
            let data = git::bundle(&dir, &format!("refs/heads/{b}"), Some(&base))?.ok_or_else(|| anyhow!("Nothing to propose"))?;
            Ok((base, data))
        })
        .await?;
        Ok(self
            .call(peer, &Request::RepoPropose { share: share.into(), title: title.into(), branch: branch.into(), base }, &data)
            .await?
            .0)
    }

    /// The proposals in a repo `peer` shares with me.
    pub async fn remote_proposals(&self, peer: &str, share: &str) -> Result<Value> {
        Ok(self.call(peer, &Request::RepoProposals { share: share.into() }, &[]).await?.0)
    }

    /// Fetches a proposal into my clone as `crew/proposals/<id>`, to look at before voting.
    /// Returns that ref's name.
    pub async fn remote_proposal_fetch(&self, peer: &str, share: &str, proposal: &str) -> Result<String> {
        if !proposal.chars().all(|c| c.is_ascii_hexdigit()) || proposal.is_empty() || proposal.len() > 32 {
            bail!("bad proposal id");
        }
        let c = self.clone_of(peer, share)?;
        let dir = PathBuf::from(&c.path);
        let t = git::tracking(&c.branch);
        let d = dir.clone();
        let have = blocking(move || Ok(git::rev(&d, &t).ok())).await?;
        let (v, data) = self.call(peer, &Request::RepoProposalFetch { share: share.into(), proposal: proposal.into(), have }, &[]).await?;
        let local = format!("refs/remotes/crew/proposals/{proposal}");
        if v["up_to_date"].as_bool() == Some(true) {
            return Ok(local);
        }
        let src = git::proposal_ref(proposal);
        let l = local.clone();
        blocking(move || git::fetch_bundle(&dir, &data, &src, &l)).await?;
        Ok(local)
    }

    /// Approve or reject a proposal in a repo `peer` shares with me.
    pub async fn remote_vote(&self, peer: &str, share: &str, proposal: &str, approve: bool) -> Result<Value> {
        Ok(self.call(peer, &Request::RepoVote { share: share.into(), proposal: proposal.into(), approve }, &[]).await?.0)
    }

    /// Branches off: stops following the owner's repo. The folder and all its work stay as they are.
    pub fn branch_off(&self, peer: &str, share: &str) -> Result<()> {
        self.update(|st| {
            st.clones.retain(|c| !(c.peer == peer && c.share == share));
            Ok(())
        })
    }
}

fn same_path(a: &str, b: &str) -> bool {
    let n = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_lowercase();
    n(a) == n(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(members: &[&str], rule: Rule) -> Share {
        Share {
            id: "s".into(),
            kind: ShareKind::Repo,
            title: "r".into(),
            chat: None,
            repo: Some(RepoShare { path: ".".into(), branch: "main".into(), rule }),
            from: 0,
            since: 0,
            members: members.iter().map(|m| Member { peer: m.to_string(), auto: false }).collect(),
            created: 0,
        }
    }

    fn proposal(from: &str) -> Proposal {
        Proposal {
            id: "p".into(),
            share: "s".into(),
            from: from.into(),
            title: "t".into(),
            branch: "b".into(),
            base: "x".into(),
            head: "y".into(),
            approvals: vec![from.into()],
            rejections: vec![],
            state: ProposalState::Open,
            note: String::new(),
            at: 0,
        }
    }

    #[test]
    fn with_two_people_the_other_one_decides() {
        let s = share(&["bob"], Rule::All);
        let mut p = proposal("bob");
        evaluate(&s, &mut p);
        assert_eq!(p.state, ProposalState::Open);
        assert_eq!(needed(&s, &p), vec![ME.to_string()]);
        p.approvals.push(ME.into());
        evaluate(&s, &mut p);
        assert_eq!(p.state, ProposalState::Approved);
    }

    #[test]
    fn everyone_rule_waits_for_all_any_rule_for_one() {
        let s = share(&["bob", "cat"], Rule::All);
        let mut p = proposal("bob");
        p.approvals.push(ME.into());
        evaluate(&s, &mut p);
        assert_eq!(p.state, ProposalState::Open);
        assert_eq!(needed(&s, &p), vec!["cat".to_string()]);

        let s = share(&["bob", "cat"], Rule::Any);
        let mut p = proposal("bob");
        p.approvals.push("cat".into());
        evaluate(&s, &mut p);
        assert_eq!(p.state, ProposalState::Approved);
    }

    #[test]
    fn a_rejection_stops_it_and_the_proposer_can_withdraw() {
        let s = share(&["bob"], Rule::All);
        let mut p = proposal("bob");
        p.rejections.push(ME.into());
        evaluate(&s, &mut p);
        assert_eq!(p.state, ProposalState::Rejected);
        let mut p = proposal("bob");
        p.rejections.push("bob".into());
        evaluate(&s, &mut p);
        assert_eq!(p.state, ProposalState::Closed);
    }

    #[test]
    fn merges_without_touching_files_when_the_branch_is_not_checked_out() {
        let r = git::tests::repo();
        let d = r.path();
        git::run(d, &["checkout", "--quiet", "-b", "work"]).unwrap();
        git::tests::commit(d, "b.txt", "b", "work");
        let head = git::rev(d, "work").unwrap();
        git::run(d, &["update-ref", &git::proposal_ref("p"), &head]).unwrap();
        let repo = RepoShare { path: d.to_string_lossy().into(), branch: "main".into(), rule: Rule::All };
        let mut p = proposal("bob");
        p.head = head.clone();
        assert!(matches!(merge(&repo, &p, "Bob").unwrap(), Merged::Done));
        assert!(git::ok(d, &["merge-base", "--is-ancestor", &head, "main"]));
        // Still on `work`, untouched.
        assert_eq!(git::current_branch(d).unwrap(), "work");
    }

    #[test]
    fn a_clash_is_reported_not_forced() {
        let r = git::tests::repo();
        let d = r.path();
        git::run(d, &["checkout", "--quiet", "-b", "work"]).unwrap();
        git::tests::commit(d, "a.txt", "theirs", "theirs");
        let head = git::rev(d, "work").unwrap();
        git::run(d, &["checkout", "--quiet", "main"]).unwrap();
        git::tests::commit(d, "a.txt", "mine", "mine");
        let repo = RepoShare { path: d.to_string_lossy().into(), branch: "main".into(), rule: Rule::All };
        git::run(d, &["update-ref", &git::proposal_ref("p"), &head]).unwrap();
        let mut p = proposal("bob");
        p.head = head;
        assert!(matches!(merge(&repo, &p, "Bob").unwrap(), Merged::Conflict(_)));
        // The folder was put back as it was.
        assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "mine");
        assert!(!git::dirty(d).unwrap());
    }
}
