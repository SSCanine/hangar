//! Shared folders. The owner's folder is the real one. People it is shared with keep their own
//! copy in a folder they pick, get the owner's changes (by a click, or by themselves when they
//! turn that on), and, where the owner allows it, send their own changes back.
//!
//! - Each side only ever reads and writes inside the one folder it picked.
//! - A file changed on both sides is never overwritten: it waits for a person to pick.
//! - Whatever is replaced or deleted is kept first in `folders/old/<share>/`.
//! - Programs, scripts and files Claude obeys wait for a click even with automatic updates on,
//!   and a friend can't send them into the owner's folder (see [`files::needs_ok`]).

pub mod files;

use crate::host::Change;
use crate::repo::blocking;
use crate::store::{now_ms, FolderShare, Follow, Member, State};
use crate::wire::Request;
use crate::{code, Crew};
use anyhow::{anyhow, bail, Context, Result};
use files::{key, Base, Entry, Files, Item, Scan, What};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// How often a copy is compared with the owner's folder (ms).
const EVERY_AUTO: i64 = 15_000;
const EVERY_MANUAL: i64 = 60_000;
/// After a failure, e.g. the owner's app is closed.
const EVERY_FAILED: i64 = 120_000;
/// Old copies kept per folder; beyond this the oldest go to the Recycle Bin.
const KEEP_OLD: u64 = 2 << 30;
/// Differences listed for the page.
const SHOW: usize = 300;
const LOG_LINES: usize = 200;

#[derive(Default)]
pub(crate) struct Hub {
    cache: Mutex<files::Cache>,
    /// One change to a folder this machine owns at a time.
    write: Mutex<()>,
    log: Mutex<()>,
    live: Mutex<HashMap<String, Live>>,
    /// One comparison or update per copy at a time.
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Requests about my folders being answered, per friend (see [`Hub::slot`]).
    slots: Mutex<HashMap<String, Arc<tokio::sync::Semaphore>>>,
}

impl Hub {
    /// One friend gets two folder requests answered at a time: each may hold a whole file in
    /// memory until they have read the reply.
    pub(crate) async fn slot(&self, peer: &str) -> Option<tokio::sync::OwnedSemaphorePermit> {
        let s = self.slots.lock().unwrap_or_else(|e| e.into_inner()).entry(peer.to_string()).or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(2))).clone();
        s.acquire_owned().await.ok()
    }
}

/// What is known about a copy right now (not saved).
#[derive(Clone, Default)]
struct Live {
    can_send: bool,
    checked: i64,
    next: i64,
    error: String,
    note: String,
    items: Vec<Item>,
    files: usize,
    total: u64,
    /// (done, of) while files are moving.
    moving: Option<(usize, usize)>,
}

#[derive(Serialize, Clone, Debug)]
pub struct FolderMember {
    pub peer: String,
    pub name: String,
    pub can_send: bool,
}

/// A folder this machine shares.
#[derive(Serialize, Clone, Debug)]
pub struct FolderView {
    pub id: String,
    pub title: String,
    pub path: String,
    pub there: bool,
    pub members: Vec<FolderMember>,
    /// Where replaced and deleted files are kept.
    pub old: String,
}

/// My copy of a folder someone shares with me.
#[derive(Serialize, Clone, Debug)]
pub struct FollowView {
    pub peer: String,
    pub owner: String,
    pub share: String,
    pub title: String,
    pub path: String,
    pub auto: bool,
    pub auto_send: bool,
    pub can_send: bool,
    /// Last time it was compared with the owner's folder (ms, 0 = not yet).
    pub checked: i64,
    pub error: String,
    pub note: String,
    /// What differs, at most 300.
    pub items: Vec<Item>,
    pub more: usize,
    pub files: usize,
    pub total: u64,
    pub moving: Option<(usize, usize)>,
    pub old: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Folders {
    /// Where new shared folders and copies go unless another place is picked.
    pub home: String,
    pub mine: Vec<FolderView>,
    pub copies: Vec<FollowView>,
    pub log: Vec<LogLine>,
}

/// Files that moved: `kind` is "got" (from the owner), "sent" (to the owner) or "from" (a friend
/// changed a folder I share).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LogLine {
    pub at: i64,
    pub share: String,
    pub title: String,
    pub who: String,
    pub kind: String,
    pub count: usize,
    /// The first few names.
    pub files: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Do {
    /// Only compare.
    Check,
    /// What happens without a click.
    Auto,
    /// The first copy: everything but the files that need a click.
    First,
    /// Get every update, those files included when they were approved.
    Get,
    /// Send every change of mine.
    Send,
}

/// A file the person saw and said yes to, in the version they saw.
#[derive(Deserialize, Clone, Debug)]
pub struct Approved {
    pub path: String,
    pub hash: String,
}

fn follow_key(peer: &str, share: &str) -> String {
    format!("{peer}-{share}")
}

fn safe_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|c| c.is_ascii_alphanumeric())
}

/// A path in one spelling, to compare folders: links resolved where it exists, lower case.
fn plain(p: &Path) -> String {
    let full = std::fs::canonicalize(p).unwrap_or_else(|_| {
        // Not made yet: resolve the nearest folder that exists.
        match (p.parent(), p.file_name()) {
            (Some(up), Some(name)) => std::fs::canonicalize(up).unwrap_or_else(|_| up.to_path_buf()).join(name),
            _ => p.to_path_buf(),
        }
    });
    let s = full.to_string_lossy().replace('\\', "/").to_lowercase();
    s.trim_start_matches("//?/").trim_end_matches('/').to_string()
}

/// One folder is the other, or inside it.
fn overlaps(a: &str, b: &str) -> bool {
    a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
}

fn list_of(v: &Value) -> Result<(Files, BTreeSet<String>, bool)> {
    let list: Vec<Entry> = serde_json::from_value(v["files"].clone()).context("The other app sent an unreadable list")?;
    let mut held: BTreeSet<String> = v["held"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(key).collect()).unwrap_or_default();
    let mut out = Files::new();
    let mut total = 0u64;
    for e in list {
        total = total.saturating_add(e.size);
        if out.len() >= files::MAX_FILES || total > files::MAX_TOTAL {
            bail!("That folder is too big");
        }
        let hash_ok = e.hash.len() == 64 && e.hash.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c));
        if !files::allowed(&e.path) || !hash_ok || e.size > files::MAX_FILE {
            held.insert(key(&e.path));
            continue;
        }
        out.insert(key(&e.path), e);
    }
    Ok((out, held, v["can_send"].as_bool().unwrap_or(false)))
}

impl Crew {
    fn fhub(&self) -> &Hub {
        &self.inner.folders
    }

    fn folders_dir(&self) -> PathBuf {
        self.inner.dir.join("folders")
    }

    fn old_dir(&self, share: &str) -> PathBuf {
        self.folders_dir().join("old").join(share)
    }

    fn base_file(&self, peer: &str, share: &str) -> PathBuf {
        self.folders_dir().join("base").join(format!("{}.json", follow_key(peer, share)))
    }

    fn base_load(&self, peer: &str, share: &str) -> Base {
        std::fs::read_to_string(self.base_file(peer, share)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn base_save(&self, peer: &str, share: &str, base: &Base) -> Result<()> {
        let f = self.base_file(peer, share);
        std::fs::create_dir_all(f.parent().expect("has a folder"))?;
        let tmp = f.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(base)?)?;
        std::fs::rename(tmp, f).context("couldn't save what was compared")
    }

    /// Where new shared folders and copies go: the picked place, else `Crew` in the home folder.
    pub fn folder_home(&self) -> PathBuf {
        let set = self.lock().folder_home.clone();
        if !set.is_empty() {
            return PathBuf::from(set);
        }
        PathBuf::from(std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default()).join("Crew")
    }

    pub fn set_folder_home(&self, path: &str) -> Result<()> {
        let p = path.trim();
        if !Path::new(p).is_absolute() {
            bail!("Pick a folder");
        }
        self.update(|st| {
            st.folder_home = p.to_string();
            Ok(())
        })?;
        self.inner.host.changed(Change::Folders);
        Ok(())
    }

    /// A folder that may be shared or hold a copy: not a whole drive, nothing holding Crew's own
    /// data (its key), no keys or git internals, and not overlapping another shared folder.
    fn check_folder(&self, p: &Path) -> Result<()> {
        if !p.is_absolute() {
            bail!("Pick a folder");
        }
        if p.is_file() {
            bail!("That's a file. Pick a folder.");
        }
        let me = plain(p);
        let depth = me.trim_start_matches('/').split('/').count();
        if depth < 2 {
            bail!("Pick a folder, not a whole drive");
        }
        if overlaps(&me, &plain(&self.inner.dir)) {
            bail!("That folder holds this app's own data (or your whole user folder). Pick a smaller one.");
        }
        let settings = me.split('/').any(|c| [".ssh", ".aws", ".gnupg", ".git", ".vscode", ".cursor", ".codex"].contains(&c));
        // Claude's own folder steers Claude; only the worktrees it keeps there are ordinary folders.
        if settings || (me.split('/').any(|c| c == ".claude") && !me.contains("/.claude/worktrees/")) {
            bail!("That folder holds keys or settings, so it can't be used");
        }
        let st = self.lock();
        let used = st.folders.iter().map(|f| (&f.path, &f.title)).chain(st.follows.iter().map(|f| (&f.path, &f.title)));
        for (path, title) in used {
            if overlaps(&me, &plain(Path::new(path))) {
                bail!("That folder is already used by \"{title}\". Pick another one.");
            }
        }
        Ok(())
    }

    /// The folder for `title` in the usual place.
    fn default_folder(&self, title: &str) -> PathBuf {
        let name: String = title.chars().map(|c| if c.is_control() || "<>:\"/\\|?*~".contains(c) { ' ' } else { c }).take(60).collect();
        let name = name.trim().trim_end_matches(['.', ' ']).to_string();
        let name = if files::allowed(&name) { name } else { "Shared folder".into() };
        // Never one that already holds something: that would share what's in it.
        let free = |p: &PathBuf| !p.exists() || std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_none());
        let home = self.folder_home();
        std::iter::once(home.join(&name)).chain((2..1000).map(|n| home.join(format!("{name} {n}")))).find(free).unwrap_or_else(|| home.join(format!("{name} {}", code::random_hex(3))))
    }

    /// Everything about shared folders, for the page.
    pub fn folders(&self) -> Folders {
        let home = self.folder_home().to_string_lossy().to_string();
        let live = self.fhub().live.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let st = self.lock().clone();
        // Empty until something was replaced or deleted.
        let old = |share: &str| Some(self.old_dir(share)).filter(|d| d.is_dir()).map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
        Folders {
            home,
            mine: st
                .folders
                .iter()
                .map(|f| FolderView {
                    id: f.id.clone(),
                    title: f.title.clone(),
                    path: f.path.clone(),
                    there: Path::new(&f.path).is_dir(),
                    members: f.members.iter().map(|m| FolderMember { peer: m.peer.clone(), name: Crew::name_of(&st, &m.peer, "You"), can_send: m.auto }).collect(),
                    old: old(&f.id),
                })
                .collect(),
            copies: st
                .follows
                .iter()
                .map(|f| {
                    let l = live.get(&follow_key(&f.peer, &f.share)).cloned().unwrap_or_default();
                    FollowView {
                        peer: f.peer.clone(),
                        owner: Crew::name_of(&st, &f.peer, "You"),
                        share: f.share.clone(),
                        title: f.title.clone(),
                        path: f.path.clone(),
                        auto: f.auto,
                        auto_send: f.auto_send,
                        can_send: l.can_send,
                        checked: l.checked,
                        error: l.error,
                        note: l.note,
                        more: l.items.len().saturating_sub(SHOW),
                        items: l.items.into_iter().take(SHOW).collect(),
                        files: l.files,
                        total: l.total,
                        moving: l.moving,
                        old: old(&f.share),
                    }
                })
                .collect(),
            log: self.folder_log().into_iter().rev().take(30).collect(),
        }
    }

    // ---- folders I share ----

    /// Shares the folder at `path` (made when missing) with `peers`. An empty `path` makes a new
    /// folder called `title` in the usual place.
    pub fn share_folder(&self, title: &str, path: &str, peers: &[String]) -> Result<String> {
        self.check_peers(peers)?;
        let title = title.trim();
        let p = if path.trim().is_empty() {
            if title.is_empty() {
                bail!("Give the folder a name");
            }
            self.default_folder(title)
        } else {
            PathBuf::from(path.trim())
        };
        self.check_folder(&p)?;
        std::fs::create_dir_all(&p).with_context(|| format!("couldn't make {}", p.display()))?;
        let title: String = if title.is_empty() { p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() } else { title.to_string() };
        let id = code::random_hex(8);
        let share = FolderShare {
            id: id.clone(),
            title: title.chars().take(80).collect(),
            path: p.to_string_lossy().to_string(),
            members: peers.iter().map(|p| Member { peer: p.clone(), auto: false }).collect(),
            created: now_ms(),
        };
        self.update(|st| {
            st.folders.push(share);
            Ok(())
        })?;
        self.inner.host.changed(Change::Folders);
        Ok(id)
    }

    fn edit_folder(&self, share: &str, f: impl FnOnce(&mut FolderShare) -> Result<()>) -> Result<()> {
        self.update(|st| f(st.folders.iter_mut().find(|s| s.id == share).ok_or_else(|| anyhow!("Not shared"))?))?;
        self.inner.host.changed(Change::Folders);
        Ok(())
    }

    /// Who the folder is shared with. People who stay keep what they may do.
    pub fn folder_members(&self, share: &str, peers: &[String]) -> Result<()> {
        self.check_peers(peers)?;
        self.edit_folder(share, |s| {
            let old = std::mem::take(&mut s.members);
            s.members = peers.iter().map(|p| Member { peer: p.clone(), auto: old.iter().any(|m| &m.peer == p && m.auto) }).collect();
            Ok(())
        })
    }

    /// Lets `peer` change files in a folder I share, or only read it.
    pub fn folder_can_send(&self, share: &str, peer: &str, on: bool) -> Result<()> {
        self.edit_folder(share, |s| {
            s.members.iter_mut().find(|m| m.peer == peer).ok_or_else(|| anyhow!("It isn't shared with them"))?.auto = on;
            Ok(())
        })
    }

    /// Stops sharing. The folder and everyone's copies stay as they are.
    pub fn unshare_folder(&self, share: &str) -> Result<()> {
        self.update(|st| {
            st.folders.retain(|s| s.id != share);
            Ok(())
        })?;
        self.inner.host.changed(Change::Folders);
        Ok(())
    }

    // ---- answering a friend ----

    fn folder_for(st: &State, share: &str, peer: &str, to_send: bool) -> Result<FolderShare> {
        let s = st.folders.iter().find(|s| s.id == share).ok_or_else(|| anyhow!("That folder isn't shared any more"))?;
        let m = s.members.iter().find(|m| m.peer == peer).ok_or_else(|| anyhow!("That folder isn't shared with you any more"))?;
        if to_send && !m.auto {
            bail!("{} hasn't let you change files in this folder", st.name);
        }
        Ok(s.clone())
    }

    /// May `peer` send this file? Checked before any of the file is read.
    pub(crate) fn admit_folder_put(&self, peer: &str, share: &str, path: &str, size: u64) -> Result<()> {
        Crew::folder_for(&self.lock(), share, peer, true)?;
        if size > files::MAX_FILE {
            bail!("That file is too big");
        }
        if !files::allowed(path) || files::needs_ok(path) {
            bail!("{path} can't be sent: programs, scripts and Claude's own files only go from the folder's owner to others");
        }
        Ok(())
    }

    pub(crate) fn folders_for(st: &State, peer: &str) -> Vec<Value> {
        st.folders
            .iter()
            .filter_map(|s| {
                let m = s.members.iter().find(|m| m.peer == peer)?;
                Some(json!({"id": s.id, "title": s.title, "can_send": m.auto}))
            })
            .collect()
    }

    pub(crate) async fn serve_folder_list(&self, peer: &str, share: &str) -> Result<Value> {
        let s = Crew::folder_for(&self.lock(), share, peer, false)?;
        let can_send = s.members.iter().any(|m| m.peer == peer && m.auto);
        let c = self.clone();
        let scan = blocking(move || {
            // The path stays private: a friend only hears that the folder isn't there.
            files::scan(Path::new(&s.path), &c.fhub().cache).map_err(|e| {
                eprintln!("crew folder: {e:#}");
                anyhow!("The folder can't be read on their PC right now")
            })
        })
        .await?;
        let list: Vec<&Entry> = scan.files.values().collect();
        Ok(json!({"ok": true, "files": list, "held": scan.held, "can_send": can_send}))
    }

    pub(crate) async fn serve_folder_get(&self, peer: &str, share: &str, path: &str, hash: &str) -> Result<(Value, Vec<u8>)> {
        let s = Crew::folder_for(&self.lock(), share, peer, false)?;
        let (p, h) = (path.to_string(), hash.to_string());
        let bytes = blocking(move || {
            let b = files::read(Path::new(&s.path), &p)?;
            if files::hash(&b) != h {
                bail!("{p} just changed. It will come with the next update.");
            }
            Ok(b)
        })
        .await?;
        Ok((json!({"ok": true}), bytes))
    }

    /// A friend's change to a folder I share: a new version, or (without `hash`) a deletion.
    pub(crate) async fn serve_folder_put(&self, peer: &str, share: &str, path: &str, base: Option<String>, hash: Option<String>, blob: Vec<u8>) -> Result<Value> {
        self.admit_folder_put(peer, share, path, blob.len() as u64)?;
        if hash.as_ref().is_some_and(|h| *h != files::hash(&blob)) {
            bail!("{path} arrived damaged");
        }
        let s = Crew::folder_for(&self.lock(), share, peer, true)?;
        let (c, p, sid) = (self.clone(), path.to_string(), share.to_string());
        let root = s.path.clone();
        blocking(move || {
            let _one = c.fhub().write.lock().unwrap_or_else(|e| e.into_inner());
            let root = Path::new(&root);
            if hash.is_some() {
                let now = files::scan(root, &c.fhub().cache).map_err(|_| anyhow!("The folder can't be read on their PC right now"))?;
                if now.files.len() >= files::MAX_FILES || now.total + blob.len() as u64 > files::MAX_TOTAL {
                    bail!("The folder is full");
                }
            }
            files::put(root, &p, base.as_deref(), hash.is_some().then_some(&blob[..]), &c.old_dir(&sid))?;
            c.prune_old(&sid);
            Ok(())
        })
        .await?;
        let who = Crew::name_of(&self.lock(), peer, "");
        self.folder_log_add(share, &s.title, &who, "from", &[path.to_string()]);
        self.inner.host.changed(Change::Folders);
        Ok(json!({"ok": true}))
    }

    // ---- my copies of others' folders ----

    fn follow(&self, peer: &str, share: &str) -> Result<Follow> {
        self.lock().follows.iter().find(|f| f.peer == peer && f.share == share).cloned().ok_or_else(|| anyhow!("You don't have a copy of that folder"))
    }

    /// Starts a copy of a folder `peer` shares, in `dest` (empty = the usual place). Files already
    /// in `dest` that differ are kept and shown as changed on both sides.
    pub async fn folder_follow(&self, peer: &str, share: &str, dest: &str, auto: bool) -> Result<String> {
        if !safe_id(share) || !safe_id(peer) {
            bail!("bad folder id");
        }
        if self.follow(peer, share).is_ok() {
            bail!("You already have a copy of that folder");
        }
        let v = self.remote_shares(peer).await?;
        let title: String = v["folders"]
            .as_array()
            .and_then(|a| a.iter().find(|f| f["id"] == share))
            .ok_or_else(|| anyhow!("That folder isn't shared with you"))?["title"]
            .as_str()
            .unwrap_or("Shared folder")
            .chars()
            .take(80)
            .collect();
        let p = if dest.trim().is_empty() { self.default_folder(&title) } else { PathBuf::from(dest.trim()) };
        self.check_folder(&p)?;
        std::fs::create_dir_all(&p).with_context(|| format!("couldn't make {}", p.display()))?;
        let path = p.to_string_lossy().to_string();
        // An update of an earlier copy may still be running: it stops at its next file.
        let turn = self.turn(peer, share);
        let _turn = turn.lock().await;
        // An earlier copy's memory must not make files here look deleted or changed.
        self.base_save(peer, share, &Base::new())?;
        let f = Follow { peer: peer.into(), share: share.into(), title, path: path.clone(), auto, auto_send: false, created: now_ms() };
        self.update(|st| {
            st.follows.push(f);
            Ok(())
        })?;
        self.inner.host.changed(Change::Folders);
        let (c, p, s) = (self.clone(), peer.to_string(), share.to_string());
        tokio::spawn(async move {
            let _ = c.folder_sync(&p, &s, Do::First, &[]).await;
        });
        Ok(path)
    }

    /// Automatic updates for one of my copies, on or off.
    pub fn folder_auto(&self, peer: &str, share: &str, on: bool) -> Result<()> {
        self.update(|st| {
            st.follows.iter_mut().find(|f| f.peer == peer && f.share == share).ok_or_else(|| anyhow!("You don't have a copy of that folder"))?.auto = on;
            Ok(())
        })?;
        self.live(peer, share, |l| l.next = 0);
        self.inner.host.changed(Change::Folders);
        Ok(())
    }

    /// Sends my changes by themselves too, on or off. Off until switched on: what is already in
    /// the folder must not go to the owner unasked.
    pub fn folder_auto_send(&self, peer: &str, share: &str, on: bool) -> Result<()> {
        if on && !self.live(peer, share, |l| l.can_send) {
            bail!("They haven't let you change files in this folder");
        }
        self.set_auto_send(peer, share, on)?;
        self.live(peer, share, |l| l.next = 0);
        self.inner.host.changed(Change::Folders);
        Ok(())
    }

    fn set_auto_send(&self, peer: &str, share: &str, on: bool) -> Result<()> {
        self.update(|st| {
            st.follows.iter_mut().find(|f| f.peer == peer && f.share == share).ok_or_else(|| anyhow!("You don't have a copy of that folder"))?.auto_send = on;
            Ok(())
        })
    }

    /// Stops updating a copy. Its files stay.
    pub fn folder_unfollow(&self, peer: &str, share: &str) -> Result<()> {
        self.update(|st| {
            st.follows.retain(|f| !(f.peer == peer && f.share == share));
            Ok(())
        })?;
        self.fhub().live.lock().unwrap_or_else(|e| e.into_inner()).remove(&follow_key(peer, share));
        self.inner.host.changed(Change::Folders);
        Ok(())
    }

    fn live<T>(&self, peer: &str, share: &str, f: impl FnOnce(&mut Live) -> T) -> T {
        f(self.fhub().live.lock().unwrap_or_else(|e| e.into_inner()).entry(follow_key(peer, share)).or_default())
    }

    fn turn(&self, peer: &str, share: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.fhub().turns.lock().unwrap_or_else(|e| e.into_inner()).entry(follow_key(peer, share)).or_default().clone()
    }

    /// Compares every copy whose time has come, updating those set to do it by themselves.
    pub(crate) fn folder_tick(&self) {
        let now = now_ms();
        let due: Vec<Follow> = self.lock().follows.clone().into_iter().filter(|f| self.live(&f.peer, &f.share, |l| l.next <= now && l.moving.is_none())).collect();
        for f in due {
            if self.turn(&f.peer, &f.share).try_lock().is_err() {
                continue; // still busy with the last one
            }
            // Not again until this one has run.
            self.live(&f.peer, &f.share, |l| l.next = now + EVERY_FAILED);
            let c = self.clone();
            tokio::spawn(async move {
                let _ = c.folder_sync(&f.peer, &f.share, if f.auto { Do::Auto } else { Do::Check }, &[]).await;
            });
        }
    }

    /// Compares my copy with the owner's folder and moves files as `what` says. Returns how many moved.
    pub async fn folder_sync(&self, peer: &str, share: &str, what: Do, approved: &[Approved]) -> Result<usize> {
        let turn = self.turn(peer, share);
        let _turn = turn.lock().await;
        let f = self.follow(peer, share)?;
        let r = self.sync_now(&f, what, approved).await;
        // Stopped following meanwhile: leave nothing behind for the page.
        let Ok(now) = self.follow(peer, share) else {
            self.fhub().live.lock().unwrap_or_else(|e| e.into_inner()).remove(&follow_key(peer, share));
            return r;
        };
        // A switch flipped while this ran counts from now, not from the next round.
        let flipped = now.created != f.created || now.auto != f.auto || now.auto_send != f.auto_send;
        self.live(peer, share, |l| {
            l.moving = None;
            l.next = now_ms() + if flipped { 0 } else if r.is_err() { EVERY_FAILED } else if f.auto { EVERY_AUTO } else { EVERY_MANUAL };
            l.error = r.as_ref().err().map(|e| format!("{e:#}")).unwrap_or_default();
        });
        self.inner.host.changed(Change::Folders);
        r
    }

    /// This very copy is still being followed.
    fn still(&self, f: &Follow) -> bool {
        self.follow(&f.peer, &f.share).is_ok_and(|x| x.created == f.created && x.path == f.path)
    }

    /// [`Crew::call`] for folders: a reply attachment of at most `max` bytes, in a time that
    /// allows for a slow line but not for a friend's app that never answers.
    async fn fcall(&self, peer: &str, req: &Request, blob: &[u8], max: u64) -> Result<(Value, Vec<u8>)> {
        let secs = 300 + (max + blob.len() as u64) / 50_000;
        tokio::time::timeout(std::time::Duration::from_secs(secs), self.call_max(peer, req, blob, max)).await.map_err(|_| anyhow!("Their app stopped answering"))?
    }

    async fn remote_list(&self, f: &Follow) -> Result<(Files, BTreeSet<String>, bool)> {
        list_of(&self.fcall(&f.peer, &Request::FolderList { share: f.share.clone() }, &[], 0).await?.0)
    }

    async fn local_list(&self, f: &Follow) -> Result<Scan> {
        let (c, p) = (self.clone(), f.path.clone());
        blocking(move || files::scan(Path::new(&p), &c.fhub().cache)).await
    }

    async fn sync_now(&self, f: &Follow, what: Do, approved: &[Approved]) -> Result<usize> {
        let (mut remote, mut held, can_send) = self.remote_list(f).await?;
        if f.auto_send && !can_send {
            // Allowed again later: that is a new decision.
            self.set_auto_send(&f.peer, &f.share, false)?;
        }
        let mut local = self.local_list(f).await?;
        held.append(&mut local.held);
        let mut base = self.base_load(&f.peer, &f.share);
        files::settle(&mut base, &local.files, &remote, &held);
        self.base_save(&f.peer, &f.share, &base)?;
        let mut items = files::plan(&base, &local.files, &remote, &held);
        // What needs a decision is never below the end of the list.
        items.sort_by_key(|i| !(i.what == What::Clash || i.needs_ok));

        let mut todo: Vec<Item> = items
            .iter()
            .filter(|i| match (what, i.what) {
                (Do::Check, _) | (_, What::Clash) => false,
                (Do::Get, What::Get | What::Remove) => !i.needs_ok || approved.iter().any(|a| a.path == i.path && a.hash == i.hash),
                (Do::First | Do::Auto, What::Get | What::Remove) => !i.needs_ok,
                (Do::Send, What::Send | What::SendRemove) => can_send && !i.needs_ok,
                (Do::Auto, What::Send | What::SendRemove) => can_send && f.auto_send && !i.needs_ok,
                _ => false,
            })
            .cloned()
            .collect();
        let mut note = String::new();
        if what == Do::Auto {
            let count = |todo: &[Item], w: What| todo.iter().filter(|i| i.what == w).count();
            if files::looks_wiped(count(&todo, What::Remove), base.len()) {
                todo.retain(|i| i.what != What::Remove);
                note = "Most of the files were deleted on their side. Nothing is removed here until you press Get updates.".into();
            }
            if files::looks_wiped(count(&todo, What::SendRemove), base.len()) {
                todo.retain(|i| i.what != What::SendRemove);
                note = "Most of the files were deleted here. That isn't sent until you press Send changes.".into();
            }
        }
        // Deletions first: a file may be making way for a folder of the same name.
        todo.sort_by_key(|i| !matches!(i.what, What::Remove | What::SendRemove));
        self.live(&f.peer, &f.share, |l| {
            l.can_send = can_send;
            l.checked = now_ms();
            l.files = remote.len();
            l.total = remote.values().map(|e| e.size).sum();
            l.items = items.clone();
            l.note = note.clone();
            l.moving = (!todo.is_empty()).then_some((0, todo.len()));
        });
        if !todo.is_empty() {
            self.inner.host.changed(Change::Folders);
        }

        let (mut got, mut sent, mut failed, mut in_a_row) = (Vec::new(), Vec::new(), Vec::new(), 0);
        for (n, i) in todo.iter().enumerate() {
            // Unfollowed or unpaired halfway, perhaps followed again elsewhere: stop.
            if !self.still(f) {
                break;
            }
            let k = key(&i.path);
            let r = match i.what {
                What::Get | What::Remove => self.take(f, remote.get(&k), local.files.get(&k), &i.path).await,
                _ => self.give(f, local.files.get(&k), remote.get(&k), &i.path).await,
            };
            match r {
                Ok(()) => {
                    in_a_row = 0;
                    match i.what {
                        What::Get | What::Remove => {
                            match remote.get(&k) {
                                Some(e) => local.files.insert(k, e.clone()),
                                None => local.files.remove(&k),
                            };
                            got.push(i.path.clone());
                        }
                        _ => {
                            match local.files.get(&k) {
                                Some(e) => remote.insert(k, e.clone()),
                                None => remote.remove(&k),
                            };
                            sent.push(i.path.clone());
                        }
                    }
                }
                Err(e) => {
                    failed.push(format!("{e:#}"));
                    in_a_row += 1;
                    // One busy file doesn't hold up the rest; a lost connection or a full disk does.
                    if in_a_row >= 20 || !self.connected(&f.peer).await {
                        break;
                    }
                }
            }
            self.live(&f.peer, &f.share, |l| l.moving = Some((n + 1, todo.len())));
        }
        if self.still(f) && (!got.is_empty() || !sent.is_empty()) {
            files::settle(&mut base, &local.files, &remote, &held);
            self.base_save(&f.peer, &f.share, &base)?;
            let left = files::plan(&base, &local.files, &remote, &held);
            self.live(&f.peer, &f.share, |l| l.items = left);
            let owner = Crew::name_of(&self.lock(), &f.peer, "");
            self.folder_log_add(&f.share, &f.title, &owner, "got", &got);
            self.folder_log_add(&f.share, &f.title, &owner, "sent", &sent);
            let (c, s) = (self.clone(), f.share.clone());
            let _ = blocking(move || {
                c.prune_old(&s);
                Ok(())
            })
            .await;
        }
        if let Some(first) = failed.first() {
            let more = if failed.len() > 1 { format!(" ({} files had a problem)", failed.len()) } else { String::new() };
            bail!("{first}{more}");
        }
        Ok(got.len() + sent.len())
    }

    /// Makes one of my files the same as theirs (or removes it, when they have none).
    async fn take(&self, f: &Follow, theirs: Option<&Entry>, mine: Option<&Entry>, path: &str) -> Result<()> {
        let bytes = match theirs {
            None => None,
            Some(e) => {
                let (_, b) = self.fcall(&f.peer, &Request::FolderGet { share: f.share.clone(), path: e.path.clone(), hash: e.hash.clone() }, &[], e.size).await?;
                if b.len() as u64 != e.size || files::hash(&b) != e.hash {
                    bail!("{path} arrived damaged");
                }
                Some(b)
            }
        };
        let (root, rel, was, old) = (f.path.clone(), path.to_string(), mine.map(|e| e.hash.clone()), self.old_dir(&f.share));
        blocking(move || files::put(Path::new(&root), &rel, was.as_deref(), bytes.as_deref(), &old)).await
    }

    /// Makes one of their files the same as mine (or asks to remove it, when I have none).
    async fn give(&self, f: &Follow, mine: Option<&Entry>, theirs: Option<&Entry>, path: &str) -> Result<()> {
        let (bytes, hash) = match mine {
            None => (Vec::new(), None),
            Some(e) => {
                let (root, rel, h) = (f.path.clone(), e.path.clone(), e.hash.clone());
                let b = blocking(move || {
                    let b = files::read(Path::new(&root), &rel)?;
                    if files::hash(&b) != h {
                        bail!("{rel} is still being changed. It goes with the next update.");
                    }
                    Ok(b)
                })
                .await?;
                (b, Some(e.hash.clone()))
            }
        };
        let req = Request::FolderPut { share: f.share.clone(), path: path.into(), base: theirs.map(|e| e.hash.clone()), hash };
        self.fcall(&f.peer, &req, &bytes, 0).await.map(|_| ())
    }

    /// Settles one file by hand: `theirs` replaces mine with theirs (mine is kept in the old
    /// copies); otherwise mine stays, and counts as my change from now on.
    pub async fn folder_pick(&self, peer: &str, share: &str, path: &str, theirs: bool) -> Result<()> {
        {
            let turn = self.turn(peer, share);
            let _turn = turn.lock().await;
            let f = self.follow(peer, share)?;
            let (remote, held, _) = self.remote_list(&f).await?;
            let local = self.local_list(&f).await?;
            let k = key(path);
            if held.contains(&k) || local.held.contains(&k) {
                bail!("{path} can't be read right now");
            }
            let mut base = self.base_load(peer, share);
            let (r, l) = (remote.get(&k), local.files.get(&k));
            let shown = r.or(l).ok_or_else(|| anyhow!("{path} is gone on both sides"))?.path.clone();
            if theirs && r.map(|e| &e.hash) != l.map(|e| &e.hash) {
                self.take(&f, r, l, &shown).await?;
                let owner = Crew::name_of(&self.lock(), peer, "");
                self.folder_log_add(share, &f.title, &owner, "got", &[shown]);
            }
            match r {
                Some(e) => base.insert(k, e.hash.clone()),
                None => base.remove(&k),
            };
            self.base_save(peer, share, &base)?;
        }
        self.folder_sync(peer, share, Do::Check, &[]).await.map(|_| ())
    }

    /// Copies files from elsewhere on this PC into a shared folder (`peer` = none: one I share) or
    /// into my copy of a friend's. A name already there is refused, never replaced.
    pub async fn folder_add(&self, peer: Option<&str>, share: &str, from: Vec<PathBuf>) -> Result<usize> {
        let root = match peer {
            Some(p) => self.follow(p, share)?.path,
            None => self.lock().folders.iter().find(|s| s.id == share).ok_or_else(|| anyhow!("Not shared"))?.path.clone(),
        };
        let old = self.old_dir(share);
        let n = blocking(move || {
            for f in &from {
                let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if !f.is_file() || std::fs::metadata(f)?.len() > files::MAX_FILE {
                    bail!("{name} can't be added: files up to {} MB only", files::MAX_FILE >> 20);
                }
                if !files::allowed(&name) {
                    bail!("{name} is a kind of file Crew never shares");
                }
                if Path::new(&root).join(&name).exists() {
                    bail!("There's already a {name} in that folder");
                }
                files::put(Path::new(&root), &name, None, Some(&std::fs::read(f)?), &old)?;
            }
            Ok(from.len())
        })
        .await?;
        if let Some(p) = peer {
            self.live(p, share, |l| l.next = 0);
        }
        self.inner.host.changed(Change::Folders);
        Ok(n)
    }

    // ---- old copies and the log ----

    /// Keeps the old copies of one folder under [`KEEP_OLD`]: the oldest go to the Recycle Bin.
    fn prune_old(&self, share: &str) {
        let Ok(dir) = std::fs::read_dir(self.old_dir(share)) else { return };
        let mut all: Vec<(PathBuf, u64)> = dir.flatten().filter_map(|e| Some((e.path(), e.metadata().ok()?.len()))).collect();
        let mut total: u64 = all.iter().map(|x| x.1).sum();
        all.sort(); // names start with the time
        for (p, n) in all {
            if total <= KEEP_OLD || !self.inner.host.recycle(&p) {
                break;
            }
            total -= n;
        }
    }

    fn folder_log(&self) -> Vec<LogLine> {
        std::fs::read_to_string(self.folders_dir().join("log.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn folder_log_add(&self, share: &str, title: &str, who: &str, kind: &str, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let _one = self.fhub().log.lock().unwrap_or_else(|e| e.into_inner());
        let mut log = self.folder_log();
        let now = now_ms();
        // Files of one update arrive one by one: they share a line.
        match log.last_mut().filter(|l| l.share == share && l.kind == kind && l.who == who && now - l.at < 60_000) {
            Some(l) => {
                l.at = now;
                for n in names {
                    if !l.files.contains(n) {
                        l.count += 1;
                        if l.files.len() < 5 {
                            l.files.push(n.clone());
                        }
                    }
                }
            }
            None => log.push(LogLine { at: now, share: share.into(), title: title.into(), who: who.into(), kind: kind.into(), count: names.len(), files: names.iter().take(5).cloned().collect() }),
        }
        let skip = log.len().saturating_sub(LOG_LINES);
        let _ = std::fs::create_dir_all(self.folders_dir());
        let _ = std::fs::write(self.folders_dir().join("log.json"), serde_json::to_vec(&log[skip..]).unwrap_or_default());
    }
}
