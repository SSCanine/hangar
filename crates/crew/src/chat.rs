//! Shared chats: who sees which chat, and the queue of messages guests suggest.

use crate::host::{Change, ChatRef};
use crate::store::{now_ms, Member, Share, ShareKind, Suggestion, SuggestionState, State};
use crate::wire::Request;
use crate::{code, Crew};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use serde_json::{json, Value};

/// Longest message a guest can suggest.
const MAX_SUGGESTION: usize = 20_000;
/// Messages sent per chat read; the guest asks again for the rest.
const PAGE: usize = 200;

#[derive(Serialize, Clone, Debug)]
pub struct MemberView {
    pub peer: String,
    pub name: String,
    pub auto: bool,
}

/// Something this machine shares.
#[derive(Serialize, Clone, Debug)]
pub struct ShareView {
    pub id: String,
    pub kind: ShareKind,
    pub title: String,
    pub members: Vec<MemberView>,
    pub chat: Option<ChatRef>,
    /// Repos: the shared branch and approval rule.
    pub branch: Option<String>,
    pub rule: Option<crate::Rule>,
    /// Repos: the folder on this machine (local view only).
    pub path: Option<String>,
    pub from: usize,
    pub created: i64,
    /// Suggestions waiting for approval.
    pub waiting: usize,
}

/// A suggested message, as the chat's owner sees it.
#[derive(Serialize, Clone, Debug)]
pub struct SuggestionView {
    pub id: String,
    pub share: String,
    pub share_title: String,
    pub peer: String,
    pub peer_name: String,
    pub text: String,
    pub at: i64,
    pub state: SuggestionState,
    pub note: String,
    /// Written by the guest's Claude through a partner link, not by the guest.
    pub claude: bool,
}

fn member<'a>(st: &'a State, share: &str, peer: &str) -> Result<(&'a Share, &'a Member)> {
    let s = st.shares.iter().find(|s| s.id == share).ok_or_else(|| anyhow!("That isn't shared any more"))?;
    let m = s.members.iter().find(|m| m.peer == peer).ok_or_else(|| anyhow!("That isn't shared with you any more"))?;
    Ok((s, m))
}

impl Crew {
    /// Everything this machine shares, newest first.
    pub fn shares(&self) -> Vec<ShareView> {
        let st = self.lock();
        let mut v: Vec<ShareView> = st
            .shares
            .iter()
            .map(|s| ShareView {
                id: s.id.clone(),
                kind: s.kind.clone(),
                title: s.title.clone(),
                members: s
                    .members
                    .iter()
                    .map(|m| MemberView { peer: m.peer.clone(), name: Crew::name_of(&st, &m.peer, "You"), auto: m.auto })
                    .collect(),
                chat: s.chat.clone(),
                branch: s.repo.as_ref().map(|r| r.branch.clone()),
                rule: s.repo.as_ref().map(|r| r.rule.clone()),
                path: s.repo.as_ref().map(|r| r.path.clone()),
                from: s.from,
                created: s.created,
                waiting: st.suggestions.iter().filter(|g| g.share == s.id && g.state == SuggestionState::Waiting).count(),
            })
            .collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.created));
        v
    }

    /// Shares a chat with `peers` (or changes who it's shared with, when it already is).
    /// `history`: they see the messages from before now too.
    pub async fn share_chat(&self, chat: ChatRef, title: &str, peers: &[String], history: bool) -> Result<String> {
        self.check_peers(peers)?;
        let existing = self.lock().shares.iter().find(|s| s.chat.as_ref().is_some_and(|c| c.id == chat.id)).map(|s| s.id.clone());
        if let Some(id) = existing {
            self.set_members(&id, peers)?;
            return Ok(id);
        }
        let from = if history {
            0
        } else {
            let host = self.inner.host.clone();
            let c = chat.clone();
            tokio::task::spawn_blocking(move || host.chat_read(&c)).await??.len()
        };
        let id = code::random_hex(8);
        let title = if title.trim().is_empty() { chat.name.clone() } else { title.trim().chars().take(80).collect() };
        let share = Share {
            id: id.clone(),
            kind: ShareKind::Chat,
            title,
            chat: Some(chat),
            repo: None,
            from,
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

    pub(crate) fn check_peers(&self, peers: &[String]) -> Result<()> {
        let st = self.lock();
        for p in peers {
            let peer = st.peers.iter().find(|x| &x.id == p).ok_or_else(|| anyhow!("Not paired with one of those people"))?;
            if !peer.confirmed {
                bail!("Check the security code with {} first", peer.name);
            }
        }
        Ok(())
    }

    /// Sets who a share is shared with. People who stay keep their auto-accept setting.
    pub fn set_members(&self, share: &str, peers: &[String]) -> Result<()> {
        self.check_peers(peers)?;
        self.update(|st| {
            let s = st.shares.iter_mut().find(|s| s.id == share).ok_or_else(|| anyhow!("Not shared"))?;
            let old = std::mem::take(&mut s.members);
            s.members = peers
                .iter()
                .map(|p| Member { peer: p.clone(), auto: old.iter().find(|m| &m.peer == p).is_some_and(|m| m.auto) })
                .collect();
            // Messages from people taken off the chat no longer go anywhere.
            let keep: Vec<String> = peers.to_vec();
            let sid = share.to_string();
            st.suggestions.retain(|g| !(g.share == sid && g.state == SuggestionState::Waiting && !keep.contains(&g.peer)));
            Ok(())
        })?;
        let keep = peers.to_vec();
        self.end_links(|l| l.share == share && !keep.contains(&l.guest), "Ended: the chat isn't shared with them any more");
        self.inner.host.changed(Change::Shares);
        Ok(())
    }

    /// Lets `peer`'s messages in this chat go straight to Claude (or back to waiting for approval).
    pub fn set_auto(&self, share: &str, peer: &str, auto: bool) -> Result<()> {
        self.update(|st| {
            let s = st.shares.iter_mut().find(|s| s.id == share).ok_or_else(|| anyhow!("Not shared"))?;
            if s.kind != ShareKind::Chat {
                bail!("Auto-accept is for chats");
            }
            let m = s.members.iter_mut().find(|m| m.peer == peer).ok_or_else(|| anyhow!("They aren't in this chat"))?;
            m.auto = auto;
            Ok(())
        })?;
        self.inner.host.changed(Change::Shares);
        Ok(())
    }

    /// Stops sharing. Waiting suggestions for it are dropped.
    pub fn unshare(&self, share: &str) -> Result<()> {
        self.update(|st| {
            st.shares.retain(|s| s.id != share);
            st.suggestions.retain(|g| !(g.share == share && g.state == SuggestionState::Waiting));
            Ok(())
        })?;
        self.end_links(|l| l.share == share, "Ended: the chat isn't shared any more");
        self.inner.host.changed(Change::Shares);
        Ok(())
    }

    /// Suggestions to chats this machine shares: waiting ones first, then the latest others.
    pub fn suggestions(&self) -> Vec<SuggestionView> {
        let st = self.lock();
        let mut v: Vec<SuggestionView> = st
            .suggestions
            .iter()
            .map(|g| SuggestionView {
                id: g.id.clone(),
                share: g.share.clone(),
                share_title: st.shares.iter().find(|s| s.id == g.share).map(|s| s.title.clone()).unwrap_or_default(),
                peer: g.peer.clone(),
                peer_name: if g.link.is_empty() { Crew::name_of(&st, &g.peer, "You") } else { format!("{}'s Claude", Crew::name_of(&st, &g.peer, "Someone")) },
                text: g.text.clone(),
                at: g.at,
                state: g.state.clone(),
                note: g.note.clone(),
                claude: !g.link.is_empty(),
            })
            .collect();
        v.sort_by(|a, b| (b.state == SuggestionState::Waiting).cmp(&(a.state == SuggestionState::Waiting)).then(b.at.cmp(&a.at)));
        v.truncate(100);
        v
    }

    /// Approve (optionally with your edits) or reject a waiting suggestion.
    pub async fn decide(&self, id: &str, approve: bool, text: Option<&str>) -> Result<()> {
        let edited = text.map(str::trim).filter(|t| !t.is_empty()).map(String::from);
        self.update(|st| {
            let g = st.suggestions.iter_mut().find(|g| g.id == id).ok_or_else(|| anyhow!("That message is gone"))?;
            if g.state != SuggestionState::Waiting {
                bail!("That message was already handled");
            }
            if !approve {
                g.state = SuggestionState::Rejected;
                g.note = "Not sent".into();
            } else if let Some(t) = &edited {
                g.text = t.chars().take(MAX_SUGGESTION).collect();
            }
            Ok(())
        })?;
        if approve {
            self.deliver(id).await
        } else {
            self.inner.host.changed(Change::Suggestions);
            Ok(())
        }
    }

    /// Sends a suggestion to its chat, labelled with who wrote it.
    async fn deliver(&self, id: &str) -> Result<()> {
        let (chat, text, share, intro_for) = {
            let st = self.lock();
            let g = st.suggestions.iter().find(|g| g.id == id).ok_or_else(|| anyhow!("That message is gone"))?;
            let s = st.shares.iter().find(|s| s.id == g.share).ok_or_else(|| anyhow!("That chat isn't shared any more"))?;
            let chat = s.chat.clone().ok_or_else(|| anyhow!("Not a chat"))?;
            let who = Crew::name_of(&st, &g.peer, "You");
            if g.link.is_empty() {
                (chat, format!("[{who}, via Crew] {}", g.text), s.id.clone(), None)
            } else {
                // From the guest's Claude: framed so it never reads as a person, and the first one
                // on a link carries the full explanation for the owner's Claude.
                let mut text = crate::partner::framed(&who, &g.text, &self.inner.host.partner_command(), &g.link);
                let first = st.links.iter().find(|l| l.id == g.link).is_some_and(|l| !l.intro_sent);
                if first {
                    text.push_str("\n\n");
                    text.push_str(&self.partner_rules_owner(&st, &g.link, &who, &s.title));
                }
                (chat, text, s.id.clone(), first.then(|| g.link.clone()))
            }
        };
        let host = self.inner.host.clone();
        let res = tokio::task::spawn_blocking(move || host.chat_send(&chat, &text)).await?;
        let out = self.update(|st| {
            let g = st.suggestions.iter_mut().find(|g| g.id == id).ok_or_else(|| anyhow!("That message is gone"))?;
            match &res {
                Ok(new_ref) => {
                    g.state = SuggestionState::Sent;
                    g.note.clear();
                    if let Some(link) = &intro_for {
                        if let Some(l) = st.links.iter_mut().find(|l| &l.id == link) {
                            l.intro_sent = true;
                        }
                    }
                    if let Some(s) = st.shares.iter_mut().find(|s| s.id == share) {
                        s.chat = Some(new_ref.clone());
                    }
                }
                Err(e) => {
                    g.state = SuggestionState::Failed;
                    g.note = e.to_string().chars().take(300).collect();
                }
            }
            Ok(())
        });
        self.inner.host.changed(Change::Suggestions);
        out?;
        res.map(|_| ())
    }

    // ---- answering a guest ----

    pub(crate) fn shares_for(&self, peer: &str) -> Value {
        let st = self.lock();
        let list: Vec<Value> = st
            .shares
            .iter()
            .filter_map(|s| {
                let m = s.members.iter().find(|m| m.peer == peer)?;
                Some(json!({
                    "id": s.id,
                    "kind": s.kind,
                    "title": s.title,
                    "auto": m.auto,
                    "branch": s.repo.as_ref().map(|r| r.branch.clone()),
                    "rule": s.repo.as_ref().map(|r| r.rule.clone()),
                    "members": s.members.iter().map(|m| Crew::name_of(&st, &m.peer, "")).collect::<Vec<_>>(),
                }))
            })
            .collect();
        json!({"ok": true, "owner": st.name, "shares": list, "folders": Crew::folders_for(&st, peer), "partner": st.partner_allowed})
    }

    pub(crate) async fn serve_chat_read(&self, peer: &str, share: &str, after: usize) -> Result<Value> {
        let (chat, from, title, auto) = {
            let st = self.lock();
            let (s, m) = member(&st, share, peer)?;
            (s.chat.clone().ok_or_else(|| anyhow!("Not a chat"))?, s.from, s.title.clone(), m.auto)
        };
        let host = self.inner.host.clone();
        let c = chat.clone();
        let (lines, prompts_off) = tokio::task::spawn_blocking(move || (host.chat_read(&c), host.chat_prompts_off(&c))).await?;
        let lines = lines?;
        let visible = &lines[from.min(lines.len())..];
        let start = after.min(visible.len());
        let page = &visible[start..(start + PAGE).min(visible.len())];
        let mine: Vec<Value> = {
            let st = self.lock();
            let mut v: Vec<&Suggestion> = st.suggestions.iter().filter(|g| g.share == share && g.peer == peer).collect();
            v.sort_by_key(|g| g.at);
            v.iter()
                .rev()
                .take(30)
                .rev()
                .map(|g| json!({"id": g.id, "text": g.text, "at": g.at, "state": g.state, "note": g.note}))
                .collect()
        };
        Ok(json!({
            "ok": true,
            "title": title,
            "total": visible.len(),
            "start": start,
            "lines": page,
            "mine": mine,
            "auto": auto && !prompts_off,
        }))
    }

    pub(crate) async fn serve_suggest(&self, peer: &str, share: &str, text: &str) -> Result<Value> {
        self.suggest_from(peer, share, text, "").await
    }

    /// A message for a shared chat from a guest (`link` empty) or from the guest's Claude through
    /// a partner link. Both take the same way in: approval, auto-accept and the permission-prompt
    /// rule are the same for either.
    pub(crate) async fn suggest_from(&self, peer: &str, share: &str, text: &str, link: &str) -> Result<Value> {
        let text = text.trim();
        if text.is_empty() {
            bail!("Nothing to send");
        }
        if text.chars().count() > MAX_SUGGESTION {
            bail!("That message is too long");
        }
        let (chat, auto) = {
            let st = self.lock();
            let (s, m) = member(&st, share, peer)?;
            if st.suggestions.iter().filter(|g| g.peer == peer && g.state == SuggestionState::Waiting).count() >= 50 {
                bail!("You have 50 messages waiting already. Wait for them to be handled.");
            }
            (s.chat.clone().ok_or_else(|| anyhow!("Not a chat"))?, m.auto)
        };
        let prompts_off = if auto {
            let host = self.inner.host.clone();
            tokio::task::spawn_blocking(move || host.chat_prompts_off(&chat)).await?
        } else {
            false
        };
        let id = code::random_hex(8);
        let note = if auto && prompts_off {
            "Waiting for approval: this chat runs without Claude's permission prompts, so auto-accept is paused".to_string()
        } else if auto {
            String::new()
        } else {
            "Waiting for approval".to_string()
        };
        let g = Suggestion {
            id: id.clone(),
            share: share.to_string(),
            peer: peer.to_string(),
            text: text.to_string(),
            at: now_ms(),
            state: SuggestionState::Waiting,
            note,
            link: link.to_string(),
        };
        self.update(|st| {
            st.suggestions.push(g);
            // Keep the file small: old handled messages go.
            let handled = st.suggestions.iter().filter(|g| g.state != SuggestionState::Waiting).count();
            if handled > 500 {
                let mut n = handled - 500;
                st.suggestions.retain(|g| {
                    if n > 0 && g.state != SuggestionState::Waiting {
                        n -= 1;
                        false
                    } else {
                        true
                    }
                });
            }
            Ok(())
        })?;
        if auto && !prompts_off {
            let r = self.deliver(&id).await;
            let state = if r.is_ok() { "sent" } else { "failed" };
            return Ok(json!({"ok": true, "id": id, "state": state, "note": r.err().map(|e| e.to_string()).unwrap_or_default()}));
        }
        self.inner.host.changed(Change::Suggestions);
        Ok(json!({"ok": true, "id": id, "state": "waiting"}))
    }

    // ---- as a guest ----

    /// What `peer` shares with me.
    pub async fn remote_shares(&self, peer: &str) -> Result<Value> {
        Ok(self.call(peer, &Request::Shares, &[]).await?.0)
    }

    /// A chat `peer` shares with me, from message `after`.
    pub async fn remote_chat(&self, peer: &str, share: &str, after: usize) -> Result<Value> {
        Ok(self.call(peer, &Request::ChatRead { share: share.into(), after }, &[]).await?.0)
    }

    /// Suggest a message in a chat `peer` shares with me.
    pub async fn remote_suggest(&self, peer: &str, share: &str, text: &str) -> Result<Value> {
        Ok(self.call(peer, &Request::Suggest { share: share.into(), text: text.into() }, &[]).await?.0)
    }
}
