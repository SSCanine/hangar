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
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

/// How often a copy is compared with the owner's folder (ms).
const EVERY_AUTO: i64 = 15_000;
const EVERY_MANUAL: i64 = 60_000;
const EVERY_TIDY: i64 = 600_000;
/// After a failure, e.g. the owner's app is closed.
const EVERY_FAILED: i64 = 120_000;
/// Old copies kept per folder; beyond this the oldest go to the Recycle Bin.
const KEEP_OLD: u64 = 20 << 30;
/// Differences listed for the page.
const SHOW: usize = 300;
const LOG_LINES: usize = 200;

const HASHES: &str = "hashes.json";

#[derive(Default)]
pub(crate) struct Hub {
    cache: Mutex<files::Cache>,
    /// Big files in folders I share are being read for the first time.
    reading: AtomicBool,
    /// When partial files were last tidied.
    tidied: AtomicI64,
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
    pub(crate) fn load(dir: &Path) -> Hub {
        Hub { cache: Mutex::new(files::Cache::load(&dir.join("folders").join(HASHES))), ..Default::default() }
    }

    /// One friend gets two folder requests answered at a time: each may hold a piece of a file
    /// (for older apps, all of it) in memory until they have read the reply.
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
    /// (done, of) while files are moving, and the same in bytes.
    moving: Option<(usize, usize)>,
    bytes: (u64, u64),
    /// Bytes that really came or went, without those there from an earlier try.
    fresh: u64,
    /// When the page last heard about the bytes.
    told: i64,
    /// The person pressed Pause.
    stop: bool,
    /// An update is under way, maybe still comparing: nothing is `moving` then, but Pause must
    /// reach it all the same.
    running: bool,
    /// How often Pause was pressed: an update still waiting for its turn then doesn't start either.
    pauses: u32,
    /// Files over the size limit, here or there.
    over: usize,
    /// Big files their app is still reading or that are still being written there.
    busy: usize,
    /// Versions that arrived damaged: not tried again without a click.
    bad: BTreeSet<String>,
}

const PAUSED: &str = "Paused. It picks up where it stopped.";

/// The other side's folder.
struct Theirs {
    files: Files,
    held: BTreeSet<String>,
    over: BTreeSet<String>,
    busy: usize,
    can_send: bool,
    /// Their app moves files in pieces.
    pieces: bool,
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
    /// The same in bytes.
    pub bytes: (u64, u64),
    /// Files over the size limit (mine or theirs), which are left out.
    pub over: usize,
    /// Big files that aren't ready on their side yet.
    pub busy: usize,
    pub old: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Folders {
    /// Where new shared folders and copies go unless another place is picked.
    pub home: String,
    /// Largest file sent or taken here, in bytes.
    pub max_file: u64,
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

/// The version an update would bring here or send there.
fn moving_hash(i: &Item, mine: &Files) -> String {
    match i.what {
        What::Send => mine.get(&key(&i.path)).map(|e| e.hash.clone()).unwrap_or_default(),
        _ => i.hash.clone(),
    }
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

fn list_of(v: &Value, max: u64) -> Result<Theirs> {
    let list: Vec<Entry> = serde_json::from_value(v["files"].clone()).context("The other app sent an unreadable list")?;
    let keys = |x: &Value| -> BTreeSet<String> { x.as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(key).collect()).unwrap_or_default() };
    let (mut held, mut over) = (keys(&v["held"]), keys(&v["over"]));
    let mut out = Files::new();
    let mut total = 0u64;
    for e in list {
        total = total.saturating_add(e.size);
        if out.len() >= files::MAX_FILES || total > files::MAX_TOTAL {
            bail!("That folder is too big");
        }
        let hash_ok = e.hash.len() == 64 && e.hash.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c));
        if e.size > max {
            over.insert(key(&e.path));
        }
        if !files::allowed(&e.path) || !hash_ok || e.size > max {
            held.insert(key(&e.path));
            continue;
        }
        out.insert(key(&e.path), e);
    }
    let on = |k: &str| v[k].as_bool().unwrap_or(false);
    Ok(Theirs { files: out, held, over, busy: v["busy"].as_u64().unwrap_or(0) as usize, can_send: on("can_send"), pieces: on("pieces") })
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

    fn max_file(st: &State) -> u64 {
        if st.folder_max == 0 { files::MAX_FILE } else { st.folder_max.min(files::MAX_FILE) }
    }

    /// The largest file shared folders send or take on this machine.
    pub fn set_folder_max(&self, bytes: u64) -> Result<()> {
        self.update(|st| {
            st.folder_max = bytes.clamp(1 << 20, files::MAX_FILE);
            Ok(())
        })?;
        let mut live = self.fhub().live.lock().unwrap_or_else(|e| e.into_inner());
        live.values_mut().for_each(|l| l.next = 0);
        drop(live);
        self.inner.host.changed(Change::Folders);
        Ok(())
    }

    /// Saves the hashes of big files when there are new ones. Losing them only costs time.
    fn save_hashes(&self) {
        let Some(b) = self.fhub().cache.lock().unwrap_or_else(|e| e.into_inner()).to_save() else { return };
        let f = self.folders_dir().join(HASHES);
        let tmp = self.folders_dir().join(format!("{HASHES}.{}.tmp", code::random_hex(4)));
        let _ = std::fs::create_dir_all(self.folders_dir());
        if std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, f)).is_err() {
            let _ = std::fs::remove_file(tmp);
        }
    }

    /// Drops partial files left by friends who may no longer send, and those nobody continued.
    fn tidy_folders(&self) {
        let st = self.lock().clone();
        tokio::task::spawn_blocking(move || {
            for s in &st.folders {
                let may: Vec<String> = s.members.iter().filter(|m| m.auto).map(|m| files::part_tail(&m.peer)).collect();
                files::part_tidy(Path::new(&s.path), "", 0, |name| !may.iter().any(|t| name.ends_with(t.as_str())));
            }
            for f in &st.follows {
                files::part_tidy(Path::new(&f.path), "", 3, |_| false);
            }
        });
    }

    /// Reads big files in the background, so that a friend's app doesn't wait for it.
    fn read_ahead(&self, slow: Vec<PathBuf>) {
        if slow.is_empty() || self.fhub().reading.swap(true, Ordering::SeqCst) {
            return;
        }
        let c = self.clone();
        tokio::task::spawn_blocking(move || {
            for p in slow {
                let _ = files::hash_cached(&p, &c.fhub().cache);
            }
            c.fhub().reading.store(false, Ordering::SeqCst);
            c.save_hashes();
        });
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
            max_file: Crew::max_file(&st),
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
                        bytes: l.bytes,
                        over: l.over,
                        busy: l.busy,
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
        let path = self.lock().folders.iter().find(|s| s.id == share).map(|s| s.path.clone());
        self.update(|st| {
            st.folders.retain(|s| s.id != share);
            Ok(())
        })?;
        if let Some(p) = path {
            files::part_tidy(Path::new(&p), "", 0, |_| true);
        }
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

    /// May `peer` send this file (`size`), or this piece of it? Checked before any of it is read.
    pub(crate) fn admit_folder_put(&self, peer: &str, share: &str, path: &str, attached: u64, size: Option<u64>) -> Result<()> {
        let st = self.lock();
        Crew::folder_for(&st, share, peer, true)?;
        let max = Crew::max_file(&st);
        if size.unwrap_or(attached) > max {
            bail!("{path} is over the largest file they take ({})", files::human(max));
        }
        if attached > if size.is_some() { files::PIECE } else { files::WHOLE } {
            bail!("That's too much at once");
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
        let (s, max) = {
            let st = self.lock();
            (Crew::folder_for(&st, share, peer, false)?, Crew::max_file(&st))
        };
        let can_send = s.members.iter().any(|m| m.peer == peer && m.auto);
        let c = self.clone();
        let scan = blocking(move || {
            // The path stays private: a friend only hears that the folder isn't there.
            files::scan(Path::new(&s.path), &c.fhub().cache, max, false).map_err(|e| {
                eprintln!("crew folder: {e:#}");
                anyhow!("The folder can't be read on their PC right now")
            })
        })
        .await?;
        let list: Vec<&Entry> = scan.files.values().collect();
        let v = json!({"ok": true, "files": list, "held": scan.held, "over": scan.over, "busy": scan.busy, "can_send": can_send, "pieces": true});
        self.read_ahead(scan.slow);
        Ok(v)
    }

    pub(crate) async fn serve_folder_get(&self, peer: &str, share: &str, path: &str, hash: &str, from: u64, len: Option<u64>) -> Result<(Value, Vec<u8>)> {
        let s = Crew::folder_for(&self.lock(), share, peer, false)?;
        let (c, p, h) = (self.clone(), path.to_string(), hash.to_string());
        let bytes = blocking(move || {
            let root = Path::new(&s.path);
            if len.is_none() && files::allowed(&p) && files::part_len(&root.join(&p)) > files::WHOLE {
                bail!("{p} is too big for your version of the app. Update it to get this file.");
            }
            files::read_piece(root, &p, &h, from, len.map_or(files::WHOLE, |l| l.min(files::PIECE)), &c.fhub().cache)
        })
        .await?;
        Ok((json!({"ok": true}), bytes))
    }

    /// A friend's change to a folder I share: a new version, piece by piece, or (without `hash`)
    /// a deletion. Says how much of the file is here, until it is complete and in place.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn serve_folder_put(&self, peer: &str, share: &str, path: &str, base: Option<String>, hash: Option<String>, from: u64, size: Option<u64>, blob: Vec<u8>) -> Result<Value> {
        self.admit_folder_put(peer, share, path, blob.len() as u64, size)?;
        let (s, max) = {
            let st = self.lock();
            (Crew::folder_for(&st, share, peer, true)?, Crew::max_file(&st))
        };
        let (c, p, sid, who) = (self.clone(), path.to_string(), share.to_string(), peer.to_string());
        let root = s.path.clone();
        let have = blocking(move || {
            let _one = c.fhub().write.lock().unwrap_or_else(|e| e.into_inner());
            // They may have waited a while: still allowed?
            Crew::folder_for(&c.lock(), &sid, &who, true)?;
            let (root, old, cache) = (Path::new(&root), c.old_dir(&sid), &c.fhub().cache);
            let Some(hash) = hash else {
                files::is_version(root, &p, base.as_deref(), cache)?;
                c.old_room(&sid)?;
                files::put(root, &p, base.as_deref(), None, &old)?;
                c.prune_old(&sid);
                return Ok(None);
            };
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                bail!("bad file version");
            }
            if !root.is_dir() {
                bail!("The folder can't be read on their PC right now");
            }
            let part = files::part_path(root, &hash, &who);
            let full = size.unwrap_or(blob.len() as u64);
            let mut have = files::part_len(&part);
            if have > full || size.is_none() {
                files::part_drop(&part);
                have = 0;
            }
            if from != have {
                return Ok(Some(have)); // they go on from there
            }
            // Is there a place for it in the folder?
            let fits = || -> Result<()> {
                let now = files::scan(root, cache, max, false).map_err(|_| anyhow!("The folder can't be read on their PC right now"))?;
                let replaced = if base.is_some() { files::part_len(&root.join(&p)) } else { 0 };
                if (base.is_none() && now.files.len() + now.held.len() >= files::MAX_FILES) || now.total.saturating_sub(replaced) + full > files::MAX_TOTAL {
                    files::part_drop(&part);
                    bail!("The folder is full");
                }
                Ok(())
            };
            if have == 0 {
                // Before a possibly long upload: is there a place for it, and is it still wanted?
                files::part_tidy(root, &who, 3, |_| false);
                fits()?;
                files::is_version(root, &p, base.as_deref(), cache)?;
            }
            files::room(root, full - have)?;
            if have + blob.len() as u64 > full {
                bail!("That's more than the file");
            }
            files::part_add(&part, have, &blob)?;
            have += blob.len() as u64;
            if have < full {
                return Ok(Some(have));
            }
            // Others may have added files since it started.
            fits()?;
            files::is_version(root, &p, base.as_deref(), cache)?;
            c.old_room(&sid)?;
            files::part_put(root, &p, base.as_deref(), &part, &hash, &old, cache)?;
            c.prune_old(&sid);
            Ok(None)
        })
        .await?;
        if let Some(have) = have {
            return Ok(json!({"ok": true, "have": have}));
        }
        self.save_hashes();
        let who = Crew::name_of(&self.lock(), peer, "");
        self.folder_log_add(share, &s.title, &who, "from", &[path.to_string()]);
        self.inner.host.changed(Change::Folders);
        Ok(json!({"ok": true, "done": true}))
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
        // Asked twice at the same moment (a double click): the first one has it by now.
        if self.follow(peer, share).is_ok() {
            bail!("You already have a copy of that folder");
        }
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

    /// Stops the files moving now, and automatic updates with them. What is here of a big file
    /// stays, and the next update goes on from there.
    pub fn folder_pause(&self, peer: &str, share: &str) -> Result<()> {
        self.live(peer, share, |l| {
            l.stop = l.running || l.moving.is_some();
            l.pauses += 1;
        });
        self.folder_auto(peer, share, false)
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
        let path = self.follow(peer, share).map(|f| f.path);
        self.update(|st| {
            st.follows.retain(|f| !(f.peer == peer && f.share == share));
            Ok(())
        })?;
        if let Ok(p) = path {
            files::part_tidy(Path::new(&p), "", 0, |_| true);
        }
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
        if now - self.fhub().tidied.load(Ordering::SeqCst) > EVERY_TIDY {
            self.fhub().tidied.store(now, Ordering::SeqCst);
            self.tidy_folders();
        }
        let due: Vec<Follow> = self.lock().follows.clone().into_iter().filter(|f| self.live(&f.peer, &f.share, |l| l.next <= now && l.moving.is_none())).collect();
        for f in due {
            if self.turn(&f.peer, &f.share).try_lock().is_err() {
                continue; // still busy with the last one
            }
            // Not again until this one has run.
            self.live(&f.peer, &f.share, |l| l.next = now + EVERY_FAILED);
            let c = self.clone();
            tokio::spawn(async move {
                let _ = c.sync_in_turn(&f.peer, &f.share, if f.auto { Do::Auto } else { Do::Check }, &[], true).await;
            });
        }
    }

    /// Compares my copy with the owner's folder and moves files as `what` says. Returns how many moved.
    pub async fn folder_sync(&self, peer: &str, share: &str, what: Do, approved: &[Approved]) -> Result<usize> {
        self.sync_in_turn(peer, share, what, approved, false).await
    }

    /// `by_itself`: started by the clock, so it only updates while automatic updates are still on.
    async fn sync_in_turn(&self, peer: &str, share: &str, what: Do, approved: &[Approved], by_itself: bool) -> Result<usize> {
        let pauses = self.live(peer, share, |l| l.pauses);
        let turn = self.turn(peer, share);
        let _turn = turn.lock().await;
        let f = self.follow(peer, share)?;
        // Paused, or switched off, while this one waited for its turn.
        let what = if (by_itself && !f.auto) || self.live(peer, share, |l| l.pauses) != pauses { Do::Check } else { what };
        self.live(peer, share, |l| (l.stop, l.running) = (false, what != Do::Check));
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
            l.running = false;
            let part_way = l.fresh > 0 && !l.stop;
            l.next = now_ms() + if flipped { 0 } else if r.is_err() && !part_way { EVERY_FAILED } else if f.auto { EVERY_AUTO } else { EVERY_MANUAL };
            l.error = r.as_ref().err().filter(|_| !l.stop).map(|e| format!("{e:#}")).unwrap_or_default();
            l.bytes = (0, 0);
            l.fresh = 0;
        });
        self.inner.host.changed(Change::Folders);
        r
    }

    /// This very copy is still being followed.
    fn still(&self, f: &Follow) -> bool {
        self.follow(&f.peer, &f.share).is_ok_and(|x| x.created == f.created && x.path == f.path)
    }

    /// Between two pieces: is this copy still wanted, and not paused?
    fn go_on(&self, f: &Follow) -> Result<()> {
        if !self.still(f) {
            bail!("You stopped following this folder");
        }
        if self.live(&f.peer, &f.share, |l| l.stop) {
            bail!(PAUSED);
        }
        Ok(())
    }

    /// Counts bytes that moved. The page hears about it once a second.
    fn moved(&self, f: &Follow, n: u64, fresh: bool) {
        let now = now_ms();
        let tell = self.live(&f.peer, &f.share, |l| {
            l.bytes.0 = (l.bytes.0 + n).min(l.bytes.1);
            l.fresh += if fresh { n } else { 0 };
            let tell = l.moving.is_some() && now - l.told >= 1000;
            if tell {
                l.told = now;
            }
            tell
        });
        if tell {
            self.inner.host.changed(Change::Folders);
        }
    }

    /// [`Crew::call`] for folders: a reply attachment of at most `max` bytes, in a time that
    /// allows for a slow line, and for their app reading and writing a file of `work` bytes, but
    /// not for one that never answers.
    async fn fcall(&self, peer: &str, req: &Request, blob: &[u8], max: u64, work: u64) -> Result<(Value, Vec<u8>)> {
        let secs = 300 + (max + blob.len() as u64) / 50_000 + work / 10_000_000;
        tokio::time::timeout(std::time::Duration::from_secs(secs), self.call_max(peer, req, blob, max)).await.map_err(|_| anyhow!("Their app stopped answering"))?
    }

    async fn remote_list(&self, f: &Follow) -> Result<Theirs> {
        let max = Crew::max_file(&self.lock());
        list_of(&self.fcall(&f.peer, &Request::FolderList { share: f.share.clone() }, &[], 0, 0).await?.0, max)
    }

    async fn local_list(&self, f: &Follow) -> Result<Scan> {
        let (c, p, max) = (self.clone(), f.path.clone(), Crew::max_file(&self.lock()));
        blocking(move || {
            let r = files::scan(Path::new(&p), &c.fhub().cache, max, true);
            c.save_hashes();
            r
        })
        .await
    }

    async fn sync_now(&self, f: &Follow, what: Do, approved: &[Approved]) -> Result<usize> {
        let Theirs { files: mut remote, mut held, mut over, busy, can_send, pieces } = self.remote_list(f).await?;
        if f.auto_send && !can_send {
            // Allowed again later: that is a new decision.
            self.set_auto_send(&f.peer, &f.share, false)?;
        }
        let mut local = self.local_list(f).await?;
        held.append(&mut local.held);
        over.append(&mut local.over);
        // Parts of versions the owner no longer has. A list with gaps doesn't tell.
        if held.is_empty() {
            let wanted: BTreeSet<PathBuf> = remote.values().map(|e| files::part_path(Path::new(""), &e.hash, "")).collect();
            files::part_tidy(Path::new(&f.path), "", usize::MAX, |name| !wanted.contains(Path::new(name)));
        } else {
            files::part_tidy(Path::new(&f.path), "", 3, |_| false);
        }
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
        if !pieces {
            let all = todo.len();
            todo.retain(|i| i.what != What::Send || i.size <= files::WHOLE);
            if todo.len() < all {
                note = "Files over 256 MB can go once they update their app.".into();
            }
        }
        if what == Do::Auto {
            let bad = self.live(&f.peer, &f.share, |l| l.bad.clone());
            todo.retain(|i| !bad.contains(&moving_hash(i, &local.files)));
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
        // Deletions first: a file may be making way for a folder of the same name. Then the small
        // ones, which shouldn't wait for a big one.
        todo.sort_by_key(|i| (!matches!(i.what, What::Remove | What::SendRemove), i.size));
        self.live(&f.peer, &f.share, |l| {
            l.can_send = can_send;
            l.checked = now_ms();
            l.files = remote.len();
            l.total = remote.values().map(|e| e.size).sum();
            l.items = items.clone();
            l.note = note.clone();
            l.moving = (!todo.is_empty()).then_some((0, todo.len()));
            l.bytes = (0, todo.iter().filter(|i| matches!(i.what, What::Get | What::Send)).map(|i| i.size).sum());
            l.over = over.len();
            l.busy = busy;
        });
        if !todo.is_empty() {
            self.inner.host.changed(Change::Folders);
        }

        let (mut got, mut sent, mut failed, mut in_a_row) = (Vec::new(), Vec::new(), Vec::new(), 0);
        for (n, i) in todo.iter().enumerate() {
            // Paused, unfollowed or unpaired halfway, perhaps followed again elsewhere: stop.
            if self.go_on(f).is_err() {
                break;
            }
            let k = key(&i.path);
            let r = match i.what {
                What::Get | What::Remove => self.take(f, remote.get(&k), local.files.get(&k), &i.path, pieces).await,
                _ => self.give(f, local.files.get(&k), remote.get(&k), &i.path, pieces).await,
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
                    let e = format!("{e:#}");
                    if e.contains(files::DAMAGED) {
                        self.live(&f.peer, &f.share, |l| l.bad.insert(moving_hash(i, &local.files)));
                    }
                    failed.push(e);
                    if self.go_on(f).is_err() {
                        break;
                    }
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
        self.save_hashes();
        if self.live(&f.peer, &f.share, |l| l.stop) {
            bail!(PAUSED);
        }
        if let Some(first) = failed.first() {
            let more = if failed.len() > 1 { format!(" ({} files had a problem)", failed.len()) } else { String::new() };
            bail!("{first}{more}");
        }
        Ok(got.len() + sent.len())
    }

    /// Makes one of my files the same as theirs (or removes it, when they have none).
    async fn take(&self, f: &Follow, theirs: Option<&Entry>, mine: Option<&Entry>, path: &str, pieces: bool) -> Result<()> {
        let part = match theirs {
            None => None,
            Some(e) => Some((self.fetch(f, e, pieces).await.with_context(|| path.to_string())?, e.hash.clone())),
        };
        let (c, root, rel, was, old, share) = (self.clone(), f.path.clone(), path.to_string(), mine.map(|e| e.hash.clone()), self.old_dir(&f.share), f.share.clone());
        blocking(move || {
            if was.is_some() {
                c.old_room(&share)?;
            }
            match part {
                None => files::put(Path::new(&root), &rel, was.as_deref(), None, &old),
                Some((part, hash)) => files::part_put(Path::new(&root), &rel, was.as_deref(), &part, &hash, &old, &c.fhub().cache),
            }
        })
        .await
    }

    /// Brings their file next to my copy, going on where an earlier try stopped.
    async fn fetch(&self, f: &Follow, e: &Entry, pieces: bool) -> Result<PathBuf> {
        let root = PathBuf::from(&f.path);
        if !root.is_dir() {
            bail!("The folder isn't there: {}", f.path);
        }
        if !pieces && e.size > files::WHOLE {
            bail!("their app needs an update to send files over 256 MB");
        }
        let part = files::part_path(&root, &e.hash, "");
        let mut have = files::part_len(&part);
        if have > e.size || (!pieces && have < e.size) {
            files::part_drop(&part);
            have = 0;
        }
        files::room(&root, e.size - have)?;
        if e.size == 0 {
            files::part_add(&part, 0, &[])?;
        }
        self.moved(f, have, false);
        while have < e.size {
            self.go_on(f)?;
            let want = if pieces { files::PIECE.min(e.size - have) } else { e.size };
            let req = Request::FolderGet { share: f.share.clone(), path: e.path.clone(), hash: e.hash.clone(), from: have, len: pieces.then_some(want) };
            let (_, b) = self.fcall(&f.peer, &req, &[], want, 0).await?;
            if b.len() as u64 != want {
                bail!("it {}", files::DAMAGED);
            }
            let p = part.clone();
            blocking(move || files::part_add(&p, have, &b)).await?;
            have += want;
            self.moved(f, want, true);
        }
        Ok(part)
    }

    /// Makes one of their files the same as mine (or asks to remove it, when I have none).
    async fn give(&self, f: &Follow, mine: Option<&Entry>, theirs: Option<&Entry>, path: &str, pieces: bool) -> Result<()> {
        let req = |from: u64, size: Option<u64>| Request::FolderPut { share: f.share.clone(), path: path.into(), base: theirs.map(|e| e.hash.clone()), hash: mine.map(|e| e.hash.clone()), from, size };
        let work = |n: u64| 4 * (n + theirs.map_or(0, |e| e.size));
        let Some(e) = mine else {
            return self.fcall(&f.peer, &req(0, None), &[], 0, work(0)).await.map(|_| ());
        };
        let read = |from: u64, len: u64| {
            let (c, root, rel, h) = (self.clone(), f.path.clone(), e.path.clone(), e.hash.clone());
            blocking(move || files::read_piece(Path::new(&root), &rel, &h, from, len, &c.fhub().cache))
        };
        if !pieces {
            self.fcall(&f.peer, &req(0, None), &read(0, files::WHOLE).await?, 0, work(e.size)).await?;
            self.moved(f, e.size, true);
            return Ok(());
        }
        let mut have = 0;
        // Of a bigger file they may have a part from an earlier try: ask first.
        let mut ask = e.size > files::PIECE;
        // Every answer moves on by a piece; a few more allow for a retry.
        for _ in 0..e.size / files::PIECE + 10 {
            self.go_on(f)?;
            let b = if ask { Vec::new() } else { read(have, files::PIECE).await? };
            let last = have + b.len() as u64 == e.size;
            let (v, _) = self.fcall(&f.peer, &req(have, Some(e.size)), &b, 0, if last { work(e.size) } else { 0 }).await?;
            if v["done"].as_bool().unwrap_or(false) {
                self.moved(f, e.size - have, !b.is_empty());
                return Ok(());
            }
            let now = v["have"].as_u64().filter(|n| *n <= e.size).ok_or_else(|| anyhow!("Their app sent an unreadable answer"))?;
            self.moved(f, now.saturating_sub(have), !ask);
            have = now;
            ask = false;
        }
        bail!("{path} didn't arrive. It will be tried again.")
    }

    /// Settles one file by hand: `theirs` replaces mine with theirs (mine is kept in the old
    /// copies); otherwise mine stays, and counts as my change from now on. Either way only if theirs
    /// still is the version that was on screen: a newer one nobody here has seen must not be written
    /// over by the next Send.
    pub async fn folder_pick(&self, peer: &str, share: &str, path: &str, theirs: bool, shown_hash: &str) -> Result<()> {
        {
            let turn = self.turn(peer, share);
            let _turn = turn.lock().await;
            let f = self.follow(peer, share)?;
            let theirs_now = self.remote_list(&f).await?;
            let (remote, held) = (theirs_now.files, theirs_now.held);
            let local = self.local_list(&f).await?;
            let k = key(path);
            if held.contains(&k) || local.held.contains(&k) {
                bail!("{path} can't be read right now");
            }
            let mut base = self.base_load(peer, share);
            let (r, l) = (remote.get(&k), local.files.get(&k));
            let shown = r.or(l).ok_or_else(|| anyhow!("{path} is gone on both sides"))?.path.clone();
            if r.map_or("", |e| &e.hash) != shown_hash {
                self.live(peer, share, |l| l.next = 0);
                bail!("They changed {path} again. Look at it once more, then pick.");
            }
            if theirs && r.map(|e| &e.hash) != l.map(|e| &e.hash) {
                self.live(peer, share, |l| (l.stop, l.moving, l.bytes) = (false, Some((0, 1)), (0, r.map_or(0, |e| e.size))));
                let done = self.take(&f, r, l, &shown, theirs_now.pieces).await;
                self.live(peer, share, |l| (l.moving, l.bytes) = (None, (0, 0)));
                done?;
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
        let max = Crew::max_file(&self.lock());
        let n = blocking(move || {
            for f in &from {
                let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let size = std::fs::metadata(f)?.len();
                if !f.is_file() || size > max {
                    bail!("{name} can't be added: files up to {} only", files::human(max));
                }
                if !files::allowed(&name) {
                    bail!("{name} is a kind of file Crew never shares");
                }
                if Path::new(&root).join(&name).exists() {
                    bail!("There's already a {name} in that folder");
                }
                files::room(Path::new(&root), size).with_context(|| name.clone())?;
                let tmp = files::part_path(Path::new(&root), &code::random_hex(16), "").with_extension("add");
                let copied = std::fs::copy(f, &tmp).map_err(anyhow::Error::from).and_then(|_| files::put(Path::new(&root), &name, None, Some(&tmp), &old));
                if let Err(e) = copied {
                    files::part_drop(&tmp);
                    return Err(e.context(format!("{name} couldn't be added")));
                }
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
    /// The newest always stays, and so does one so big that the bin may not take it (Windows
    /// would delete it for good).
    /// Returns how much is left.
    fn prune_old(&self, share: &str) -> u64 {
        let Ok(dir) = std::fs::read_dir(self.old_dir(share)) else { return 0 };
        let mut all: Vec<(PathBuf, u64)> = dir.flatten().filter_map(|e| Some((e.path(), e.metadata().ok()?.len()))).collect();
        let mut total: u64 = all.iter().map(|x| x.1).sum();
        all.sort(); // names start with the time
        all.pop();
        let fits = |p: &Path, n: u64| n < 64 << 20 || files::space(p).is_some_and(|(_, drive)| n <= drive / 25);
        for (p, n) in all {
            if total <= KEEP_OLD {
                break;
            }
            if !fits(&p, n) || !self.inner.host.recycle(&p) {
                continue;
            }
            total -= n;
        }
        total
    }

    /// Refuses to replace more files when the old copies are over their limit and couldn't go to
    /// the Recycle Bin: they would fill the drive.
    fn old_room(&self, share: &str) -> Result<()> {
        let kept = self.prune_old(share);
        if kept > KEEP_OLD {
            bail!("The folder's Old copies take up {} and are too big for the Recycle Bin. Nothing more is replaced until some are deleted there.", files::human(kept));
        }
        Ok(())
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
