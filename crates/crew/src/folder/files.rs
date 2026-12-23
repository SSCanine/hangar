//! Shared folders, the part with no network: which names are allowed, what a folder holds, what
//! differs between two copies, and writing one file safely.
//!
//! The other side's list is never trusted: every path from it goes through [`allowed`], and every
//! write checks that nothing on the way is a link leading out of the folder.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// Largest single file, and the most a person can set as theirs.
pub const MAX_FILE: u64 = 10 << 30;
/// Most files, and most bytes, in one shared folder.
pub const MAX_FILES: usize = 10_000;
pub const MAX_TOTAL: u64 = 100 << 30;
/// How much of a file one request carries. It goes straight to disk, so this, not the size of the
/// file, is what a transfer takes in memory.
pub const PIECE: u64 = if cfg!(all(test, debug_assertions)) { 256 << 10 } else { 8 << 20 };
/// Largest file that apps from before pieces send or take (in one go).
pub const WHOLE: u64 = 256 << 20;
/// From this size on, reading a whole file takes noticeable time.
pub const BIG: u64 = if cfg!(test) { 1 << 20 } else { 64 << 20 };
/// A big file changed this recently may still be being written: it waits.
const STILL: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 20 });
/// A partial file nobody continued for this long is dropped.
const PART_KEPT: Duration = Duration::from_secs(3 * 24 * 3600);
/// Longest path inside a shared folder.
const MAX_PATH: usize = 180;
const TMP_PREFIX: &str = ".crew-";

/// One file, as a list of a folder gives it. `path` uses forward slashes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    /// SHA-256, hex.
    pub hash: String,
}

/// Files by [`key`].
pub type Files = BTreeMap<String, Entry>;
/// What both sides had when they last matched: hash by [`key`].
pub type Base = BTreeMap<String, String>;

/// Windows treats `A.lua` and `a.lua` as one file, so paths are compared in lower case.
pub fn key(path: &str) -> String {
    path.to_lowercase()
}

/// A path that stays inside the folder on Windows: plain names only, no drive letters, streams,
/// device names, `..`, or 8.3 short names (`GIT~1` would reach `.git`).
pub fn safe_path(p: &str) -> bool {
    if p.is_empty() || p.chars().count() > MAX_PATH {
        return false;
    }
    p.split('/').all(|c| {
        let stem = c.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        let numbered = |pre: &str| {
            stem.strip_prefix(pre).is_some_and(|r| r.chars().count() == 1 && r.chars().all(|d| d.is_ascii_digit() || "¹²³".contains(d)))
        };
        let short = c.as_bytes().windows(2).any(|w| w[0] == b'~' && w[1].is_ascii_digit());
        !c.is_empty()
            && !c.ends_with(['.', ' '])
            && !c.chars().any(|ch| ch.is_control() || "<>:\"/\\|?*".contains(ch))
            && !["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
            && !numbered("COM")
            && !numbered("LPT")
            && !short
    })
}

/// Names never shared in either direction: git's own folder (its hooks run by themselves),
/// secrets, installed packages, and the leftovers of editors and Windows.
fn left_out(component: &str) -> bool {
    let c = component.to_lowercase();
    [".git", "node_modules", "__pycache__", ".ssh", ".aws", ".gnupg", "thumbs.db", "desktop.ini", ".ds_store", "$recycle.bin", "system volume information", "id_rsa", "id_ed25519"]
        .contains(&c.as_str())
        || c == ".env"
        || c.starts_with(".env.")
        || c.starts_with("~$")
        || c.starts_with(TMP_PREFIX)
}

/// A path both sides may exchange.
pub fn allowed(p: &str) -> bool {
    safe_path(p) && !p.split('/').any(left_out)
}

/// Files that run when opened, or that Claude and editors obey without being asked. They never
/// arrive by themselves: the person gets them with a click, and can't push them to someone else.
pub fn needs_ok(path: &str) -> bool {
    let p = path.to_lowercase();
    let mut parts = p.split('/').rev();
    let name = parts.next().unwrap_or("");
    let ext = name.rsplit_once('.').map(|x| x.1).unwrap_or("");
    const RUNS: &[&str] = &[
        "exe", "dll", "com", "scr", "pif", "cpl", "sys", "drv", "ocx", "msi", "msp", "msix", "msixbundle", "appx", "appxbundle", "appinstaller", "bat", "cmd", "ps1", "psm1", "psd1", "vbs", "vbe", "jse", "wsf", "wsh", "wsc", "xll", "hta", "lnk", "url",
        "scf", "inf", "reg", "jar", "msc", "application", "appref-ms", "chm", "iso", "img", "vhd", "vhdx", "code-workspace",
    ];
    RUNS.contains(&ext)
        || ["claude.md", "claude.local.md", "agents.md", "gemini.md", "copilot-instructions.md", ".mcp.json", ".cursorrules"].contains(&name)
        // Any folder with these two is a git repo to git, and its config can name programs to run.
        || ["head", "config"].contains(&name)
        || parts.any(|d| [".claude", ".codex", ".vscode", ".cursor"].contains(&d))
}

/// What a folder holds now.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub files: Files,
    /// Files that are there but can't be read or shared now (open in another program, too big, a
    /// link, an odd name). They must never look deleted to the other side.
    pub held: BTreeSet<String>,
    /// The held ones that are over the size limit.
    pub over: BTreeSet<String>,
    /// Held big files that still have to be read once (`slow`), or are still being written.
    pub busy: usize,
    pub slow: Vec<PathBuf>,
    pub total: u64,
}

/// Hashes already worked out, by file, good for as long as size and time stay the same. Those of
/// bigger files are saved, so a restart doesn't read gigabytes again.
#[derive(Default)]
pub struct Cache {
    known: HashMap<PathBuf, Known>,
    dirty: bool,
}
type Known = (u64, SystemTime, String);

impl Cache {
    pub fn load(file: &Path) -> Cache {
        let known = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Cache { known, dirty: false }
    }

    /// What to save, once per change.
    pub fn to_save(&mut self) -> Option<Vec<u8>> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let big: HashMap<&PathBuf, &Known> = self.known.iter().filter(|(p, k)| k.0 >= BIG / 4 && p.to_str().is_some() && p.is_file()).collect();
        serde_json::to_vec(&big).ok()
    }

    fn get(&self, p: &Path, at: &(u64, SystemTime)) -> Option<String> {
        self.known.get(p).filter(|k| (k.0, k.1) == *at).map(|k| k.2.clone())
    }

    fn set(&mut self, p: PathBuf, k: Known) {
        self.dirty |= k.0 >= BIG / 4;
        self.known.insert(p, k);
    }

    /// A file was renamed, which keeps its size and time.
    fn moved(&mut self, from: &Path, to: PathBuf) {
        if let Some(k) = self.known.remove(from) {
            self.set(to, k);
        }
    }
}

fn locked(cache: &Mutex<Cache>) -> std::sync::MutexGuard<'_, Cache> {
    cache.lock().unwrap_or_else(|e| e.into_inner())
}

fn stamp(p: &Path) -> std::io::Result<(u64, SystemTime)> {
    let m = std::fs::metadata(p)?;
    Ok((m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
}

/// The hash of a file, read only when it changed since the last time.
pub fn hash_cached(p: &Path, cache: &Mutex<Cache>) -> std::io::Result<String> {
    let at = stamp(p)?;
    if let Some(h) = locked(cache).get(p, &at) {
        return Ok(h);
    }
    let h = hash_file(p)?;
    if stamp(p)? != at {
        return Err(std::io::Error::other("it is being changed"));
    }
    locked(cache).set(p.to_path_buf(), (at.0, at.1, h.clone()));
    Ok(h)
}

/// "1.5 GB", for messages.
pub fn human(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} bytes"),
        1024..=1_048_575 => format!("{} KB", n >> 10),
        1_048_576..=1_073_741_823 => format!("{} MB", n >> 20),
        _ => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64).replace(".0 ", " "),
    }
}

pub fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn hash_file(p: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(hex::encode(h.finalize())),
            n => h.update(&buf[..n]),
        }
    }
}

/// Lists a folder, leaving out files over `max` bytes. Big files not read before are read now with
/// `wait`, else only named in `slow`. Fails, rather than returning less, when the folder or one inside it can't be
/// read: an unplugged drive must not look like a folder with everything deleted.
pub fn scan(root: &Path, cache: &Mutex<Cache>, max: u64, wait: bool) -> Result<Scan> {
    if !root.is_dir() {
        bail!("The folder isn't there: {}", root.display());
    }
    let mut out = Scan::default();
    let mut todo = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = todo.pop() {
        for item in std::fs::read_dir(&dir).with_context(|| format!("couldn't read {}", dir.display()))? {
            let item = item?;
            let raw = item.file_name();
            let name = raw.to_string_lossy();
            if left_out(&name) {
                continue;
            }
            let path = if rel.is_empty() { name.to_string() } else { format!("{rel}/{name}") };
            let kind = item.file_type()?;
            if raw.to_str().is_none() || !safe_path(&path) || kind.is_symlink() {
                out.held.insert(key(&path));
                continue;
            }
            if kind.is_dir() {
                todo.push((item.path(), path));
                continue;
            }
            let Ok(meta) = item.metadata() else {
                out.held.insert(key(&path));
                continue;
            };
            let mut at = (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
            let mut known = locked(cache).get(&item.path(), &at);
            if known.is_none() {
                // The listing can be behind for a file that is open: ask the file itself.
                let Ok(now) = stamp(&item.path()) else {
                    out.held.insert(key(&path));
                    continue;
                };
                at = now;
                known = locked(cache).get(&item.path(), &at);
            }
            if at.0 > max.min(MAX_FILE) {
                out.held.insert(key(&path));
                out.over.insert(key(&path));
                continue;
            }
            out.total += at.0;
            if out.files.len() >= MAX_FILES || out.total > MAX_TOTAL {
                bail!("That folder is too big to share ({MAX_FILES} files or {} GB at most)", MAX_TOTAL >> 30);
            }
            let hash = match known {
                Some(h) => Some(h),
                None if at.0 > BIG && at.1.elapsed().is_ok_and(|t| t < STILL) => {
                    out.busy += 1;
                    None
                }
                None if at.0 > BIG && !wait => {
                    out.busy += 1;
                    out.slow.push(item.path());
                    None
                }
                None => hash_cached(&item.path(), cache).ok(),
            };
            let Some(hash) = hash else {
                out.held.insert(key(&path));
                continue;
            };
            if out.files.insert(key(&path), Entry { path, size: at.0, hash }).is_some() {
                bail!("Two files in that folder differ only by upper and lower case");
            }
        }
    }
    Ok(out)
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// New or changed on their side.
    Get,
    /// Deleted on their side, unchanged here.
    Remove,
    /// New or changed here.
    Send,
    /// Deleted here, unchanged on their side.
    SendRemove,
    /// Changed on both sides: a person picks.
    Clash,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: String,
    pub what: What,
    pub size: u64,
    /// Their version of it ("" = they have none), so a click only approves what was on screen.
    pub hash: String,
    /// Waits for a click even with automatic updates on (see [`needs_ok`]).
    pub needs_ok: bool,
}

/// Compares my copy (`local`) and theirs (`remote`) against what both had last time (`base`).
/// Anything `held` on either side is left alone.
pub fn plan(base: &Base, local: &Files, remote: &Files, held: &BTreeSet<String>) -> Vec<Item> {
    let keys: BTreeSet<&String> = base.keys().chain(local.keys()).chain(remote.keys()).collect();
    let mut out = Vec::new();
    for k in keys {
        // A held folder (a link, say) holds everything under it.
        if held.contains(k) || k.match_indices('/').any(|(i, _)| held.contains(&k[..i])) {
            continue;
        }
        let (b, l, r) = (base.get(k), local.get(k), remote.get(k));
        let (lh, rh) = (l.map(|e| &e.hash), r.map(|e| &e.hash));
        if lh == rh {
            continue;
        }
        let what = match (lh, rh) {
            // Missing here: get it, unless I deleted the version they still have.
            (None, Some(_)) if b.is_none() || rh != b => What::Get,
            (None, Some(_)) => What::SendRemove,
            (Some(_), _) if lh == b => if r.is_some() { What::Get } else { What::Remove },
            (Some(_), _) if rh == b => What::Send,
            _ => What::Clash,
        };
        let shown = r.or(l).expect("one side has it");
        out.push(Item { path: shown.path.clone(), what, size: shown.size, hash: r.map(|e| e.hash.clone()).unwrap_or_default(), needs_ok: needs_ok(&shown.path) });
    }
    out
}

/// The base after a comparison: files that match on both sides are settled, files gone from both
/// are forgotten.
pub fn settle(base: &mut Base, local: &Files, remote: &Files, held: &BTreeSet<String>) {
    base.retain(|k, _| held.contains(k) || local.contains_key(k) || remote.contains_key(k));
    for (k, l) in local {
        if remote.get(k).is_some_and(|r| r.hash == l.hash) {
            base.insert(k.clone(), l.hash.clone());
        }
    }
}

/// So many deletions at once that it looks like an accident (an emptied or moved folder).
pub fn looks_wiped(removals: usize, base: usize) -> bool {
    removals >= 5 && removals * 2 > base
}

/// Refuses a path whose folders, or the file itself, are links: they could lead out of the root.
fn no_links(root: &Path, rel: &str) -> Result<()> {
    let mut p = root.to_path_buf();
    for c in rel.split('/') {
        p.push(c);
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => bail!("{rel} goes through a link, so it was left alone"),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    Ok(())
}

/// `len` bytes from `from` of a file, to send them, if it still is the version with this `hash`.
pub fn read_piece(root: &Path, rel: &str, hash: &str, from: u64, len: u64, cache: &Mutex<Cache>) -> Result<Vec<u8>> {
    if !allowed(rel) {
        bail!("That file can't be shared");
    }
    no_links(root, rel)?;
    let p = root.join(rel);
    let at = stamp(&p).with_context(|| format!("{rel} is gone"))?;
    let known = locked(cache).get(&p, &at);
    let h = match known {
        Some(h) => h,
        None if at.0 > BIG => bail!("{rel} is still being read. It comes with the next update."),
        None => hash_cached(&p, cache).with_context(|| format!("{rel} is open in another program"))?,
    };
    if h != hash {
        bail!("{rel} just changed. It comes with the next update.");
    }
    let n = len.min(at.0.checked_sub(from).ok_or_else(|| anyhow!("{rel} isn't that long"))?);
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = std::fs::File::open(&p)?;
        f.seek(SeekFrom::Start(from))?;
        let mut b = vec![0u8; n as usize];
        f.read_exact(&mut b)?;
        Ok(b)
    };
    read().with_context(|| format!("{rel} is open in another program"))
}

// ---- a file on its way in ----

/// Where a file collects while it arrives: in the folder itself (same drive), under a name that is
/// never shared. The name holds the version, so a later try continues it. `who` tells friends apart.
pub fn part_path(root: &Path, hash: &str, who: &str) -> PathBuf {
    let short = |s: &str, n: usize| s.chars().filter(|c| c.is_ascii_alphanumeric()).take(n).collect::<String>();
    root.join(format!("{TMP_PREFIX}{}-{}.part", short(hash, 40), short(who, 16)))
}

/// How the names of `who`'s end.
pub fn part_tail(who: &str) -> String {
    part_path(Path::new(""), "", who).to_string_lossy().trim_start_matches(TMP_PREFIX).to_string()
}

/// How much of it is there.
pub fn part_len(part: &Path) -> u64 {
    std::fs::metadata(part).map(|m| m.len()).unwrap_or(0)
}

/// Adds the bytes that start at `from`.
pub fn part_add(part: &Path, from: u64, bytes: &[u8]) -> Result<()> {
    let mut f = std::fs::OpenOptions::new().create(from == 0).append(true).open(part).context("couldn't write to the folder")?;
    if f.metadata()?.len() != from {
        bail!("two updates of one file at once. It will be tried again.");
    }
    if let Err(e) = f.write_all(bytes) {
        let _ = f.set_len(from);
        bail!("couldn't write to the folder: {e}");
    }
    Ok(())
}

pub fn part_drop(part: &Path) {
    let _ = std::fs::remove_file(part); // our own file
}

/// Checks a complete one against its hash. A damaged one is dropped.
fn part_check(part: &Path, hash: &str, cache: &Mutex<Cache>) -> Result<()> {
    std::fs::OpenOptions::new().write(true).open(part).and_then(|f| f.sync_all()).context("couldn't write to the folder")?;
    if hash_cached(part, cache).context("couldn't read the new file")? != hash {
        part_drop(part);
        bail!("it {DAMAGED}");
    }
    Ok(())
}
pub const DAMAGED: &str = "arrived damaged";

/// Puts a complete part in its place (see [`put`]). When that fails, say because the old version
/// is open in a program, a big one stays for the next try.
pub fn part_put(root: &Path, rel: &str, expected: Option<&str>, part: &Path, hash: &str, old: &Path, cache: &Mutex<Cache>) -> Result<()> {
    part_check(part, hash, cache).with_context(|| rel.to_string())?;
    let r = put(root, rel, expected, Some(part), old);
    match &r {
        Ok(()) => locked(cache).moved(part, root.join(rel)),
        Err(_) if part_len(part) <= PIECE => part_drop(part),
        Err(_) => {}
    }
    r
}

/// Drops partial files nobody continued for days, those `done` says are of no use any more, and
/// all but the newest `keep` of `who`'s.
pub fn part_tidy(root: &Path, who: &str, keep: usize, done: impl Fn(&str) -> bool) {
    let Ok(dir) = std::fs::read_dir(root) else { return };
    let tail = part_tail(who);
    let mut theirs = Vec::new();
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let (true, true, Ok(m)) = (name.starts_with(TMP_PREFIX), name.ends_with(".part"), e.metadata()) else { continue };
        let at = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if at.elapsed().is_ok_and(|t| t > PART_KEPT) || done(&name) {
            part_drop(&e.path());
        } else if name.ends_with(&tail) {
            theirs.push((at, e.path()));
        }
    }
    theirs.sort();
    for (_, p) in theirs.iter().rev().skip(keep) {
        part_drop(p);
    }
}

/// (free, all) bytes on the drive holding `p`, or the nearest folder above it that exists.
#[cfg(windows)]
pub fn space(p: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    let dir = p.ancestors().find(|d| d.is_dir())?;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut all) = (0u64, 0u64);
    // SAFETY: a zero-terminated path and two valid out pointers.
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut all, std::ptr::null_mut()) };
    (ok != 0).then_some((free, all))
}
#[cfg(not(windows))]
pub fn space(_: &Path) -> Option<(u64, u64)> {
    None
}

/// Refuses to start writing `need` bytes that would fill the drive: some room must stay.
pub fn room(p: &Path, need: u64) -> Result<()> {
    match space(p) {
        Some((free, _)) if free < need + need.min(2 << 30) => bail!("there isn't enough free disk space for it ({} needed, {} free)", human(need), human(free)),
        _ => Ok(()),
    }
}

/// Opens a file that is about to be replaced so that nobody can write to it, or keep it from being
/// moved, until the handle is closed. Fails while another program has it open that way.
fn hold(p: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Foundation::GENERIC_READ;
        use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_SHARE_DELETE, FILE_SHARE_READ};
        o.access_mode(GENERIC_READ | DELETE).share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
    }
    o.read(true).open(p)
}

/// Renames without ever replacing a file that is there (`std::fs::rename` would).
#[cfg(windows)]
fn move_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| -> std::io::Result<Vec<u16>> {
        // The long form, which has no 260 character limit.
        let full = std::path::absolute(p)?;
        let t = full.to_string_lossy();
        let long = if t.starts_with(r"\\?\") {
            full.clone()
        } else if let Some(share) = t.strip_prefix(r"\\") {
            PathBuf::from(format!(r"\\?\UNC\{share}"))
        } else {
            PathBuf::from(format!(r"\\?\{t}"))
        };
        Ok(long.as_os_str().encode_wide().chain([0]).collect())
    };
    let (from, to) = (wide(from)?, wide(to)?);
    // SAFETY: two zero-terminated paths.
    match unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } {
        0 => Err(std::io::Error::last_os_error()),
        _ => Ok(()),
    }
}
#[cfg(not(windows))]
fn move_new(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)
}

/// Copies an open file, making sure it is on the disk. Returns the hash of what was copied.
fn copy_held(from: &mut std::fs::File, to: &Path) -> std::io::Result<String> {
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    from.seek(SeekFrom::Start(0))?;
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        out.write_all(&buf[..n])?;
    }
    if let Ok(t) = from.metadata().and_then(|m| m.modified()) {
        let _ = out.set_modified(t);
    }
    out.sync_all()?;
    Ok(hex::encode(h.finalize()))
}

/// Is the file at `rel` (or its absence) the version the other side means? Quick: a big file is
/// not read for this.
pub fn is_version(root: &Path, rel: &str, base: Option<&str>, cache: &Mutex<Cache>) -> Result<()> {
    no_links(root, rel)?;
    let p = root.join(rel);
    let now = match stamp(&p) {
        Err(_) => None,
        Ok(at) => {
            let known = locked(cache).get(&p, &at);
            match known {
                Some(h) => Some(h),
                None if at.0 > BIG => bail!("{rel} is still being read. It will be tried again."),
                None => Some(hash_cached(&p, cache).with_context(|| format!("{rel} is open in another program"))?),
            }
        }
    };
    if now.as_deref() != base {
        bail!("{rel} changed in the meantime. It will be compared again.");
    }
    Ok(())
}

/// Puts `new` (a complete file inside the folder, moved into place) or nothing (to delete) at
/// `rel`, only if the file there still is the `expected` one. The copy it replaces goes to `old`
/// first, so nothing is ever lost. When this fails, `new` stays where it was.
pub fn put(root: &Path, rel: &str, expected: Option<&str>, new: Option<&Path>, old: &Path) -> Result<()> {
    if !allowed(rel) {
        bail!("That file name can't be used");
    }
    if !root.is_dir() {
        bail!("The folder isn't there"); // no path: a friend may be the one who hears this
    }
    no_links(root, rel)?;
    let target = root.join(rel);
    let changed = || anyhow!("{rel} changed in the meantime. It will be compared again.");
    let before = match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("couldn't read {rel}")),
        Ok(m) if m.is_dir() => bail!("There's a folder where the file {rel} should go"),
        Ok(_) => Some(stamp(&target)?),
    };
    if before.is_some() != expected.is_some() {
        return Err(changed());
    }
    let side = |ext: &str| root.join(format!("{TMP_PREFIX}{}.{ext}", crate::code::random_hex(6)));

    // 1. The new version is complete already, next to the old one.
    if new.is_some() {
        let parent = target.parent().ok_or_else(|| anyhow!("bad path"))?;
        std::fs::create_dir_all(parent).with_context(|| format!("couldn't make the folder for {rel}"))?;
    }

    // 2. The old version is held so nobody can write to it, copied to the old copies while its
    // content is checked, and moved aside. Then the new version takes the free place.
    let mut aside = None;
    if let Some(want) = expected {
        let busy = |e: std::io::Error| anyhow!("couldn't change {rel}: it's open in another program ({e})");
        let mut held = hold(&target).map_err(busy)?;
        std::fs::create_dir_all(old)?;
        room(old, before.map_or(0, |b| b.0)).with_context(|| format!("couldn't keep the old copy of {rel}, so it wasn't changed"))?;
        // One flat folder of short names: "<time>-<random>-<folder>__<file>".
        let flat = rel.replace('/', "__");
        let tail: String = flat.chars().skip(flat.chars().count().saturating_sub(80)).collect();
        let keep = old.join(format!("{}-{}-{tail}", crate::store::now_ms(), crate::code::random_hex(3)));
        let was = side("was");
        let mut step = || -> Result<()> {
            let copied = copy_held(&mut held, &keep).with_context(|| format!("couldn't keep the old copy of {rel}, so it wasn't changed"))?;
            if copied != want || stamp(&target).ok() != before {
                return Err(changed());
            }
            move_new(&target, &was).map_err(busy)
        };
        if let Err(e) = step() {
            let _ = std::fs::remove_file(&keep); // a copy of a file that is still in place
            return Err(e);
        }
        aside = Some((was, held));
    }
    if let Some(new) = new {
        if let Err(e) = move_new(new, &target) {
            if let Some((was, held)) = aside {
                drop(held);
                if move_new(&was, &target).is_err() && target.exists() {
                    let _ = std::fs::remove_file(&was); // the same bytes are in the kept copy
                }
            }
            bail!("couldn't write {rel} (it changed, or is open in another program): {e}");
        }
    }
    if let Some((was, held)) = aside {
        let _ = std::fs::remove_file(was); // the same bytes are in the kept copy
        drop(held);
    }
    if new.is_none() {
        // Folders left empty go too.
        let mut dir = target.parent();
        while let Some(d) = dir.filter(|d| *d != root) {
            if std::fs::remove_dir(d).is_err() {
                break;
            }
            dir = d.parent();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(v: &[(&str, &str)]) -> Files {
        v.iter().map(|(p, h)| (key(p), Entry { path: p.to_string(), size: 1, hash: h.to_string() })).collect()
    }
    fn base(v: &[(&str, &str)]) -> Base {
        v.iter().map(|(p, h)| (key(p), h.to_string())).collect()
    }
    fn one(b: &[(&str, &str)], l: &[(&str, &str)], r: &[(&str, &str)]) -> Option<What> {
        let v = plan(&base(b), &files(l), &files(r), &BTreeSet::new());
        assert!(v.len() <= 1);
        v.first().map(|i| i.what)
    }

    fn all(root: &Path, cache: &Mutex<Cache>) -> Result<Scan> {
        scan(root, cache, MAX_FILE, true)
    }
    /// [`put`] with the new version given as bytes.
    fn put(root: &Path, rel: &str, expected: Option<&str>, new: Option<&[u8]>, old: &Path) -> Result<()> {
        let part = part_path(root, &hash(new.unwrap_or_default()), "");
        let Some(b) = new else { return super::put(root, rel, expected, None, old) };
        part_add(&part, 0, b).unwrap();
        part_put(root, rel, expected, &part, &hash(b), old, &Mutex::default())
    }

    #[test]
    fn names_cannot_leave_the_folder_or_reach_special_files() {
        for ok in ["a.lua", "Libs/Ace3/Ace3.lua", "read me.txt", "com.txt", ".luacheckrc", "é/ü.txt"] {
            assert!(allowed(ok), "{ok}");
        }
        for bad in [
            "", "/a", "a/", "a//b", "..", "../a", "a/../../b", "./a", "C:/x", "C:x", "a\\b", "..\\a", "a.txt:hidden", "a. ", "a.", "b ", "NUL", "nul.txt", "a/COM1.log", "LPT9", "com¹", "a\u{0}b",
            "what?.txt", ".git/hooks/post-checkout", ".GIT/config", "GIT~1/hooks/x", ".env", "sub/.env.local", "node_modules/x.js", ".crew-1.tmp",
        ] {
            assert!(!allowed(bad), "{bad}");
        }
        assert!(!allowed(&"x".repeat(181)));
    }

    #[test]
    fn things_that_run_or_steer_claude_need_a_click() {
        for p in ["Setup.EXE", "x/y.ps1", "CLAUDE.md", "sub/Claude.MD", ".claude/settings.json", "a/.vscode/tasks.json", ".mcp.json", "go.lnk", "HEAD", "sub/config"] {
            assert!(needs_ok(p), "{p}");
        }
        for p in ["Core.lua", "Bag.toc", "Bag.xml", "art/icon.tga", "main.py", "notes.md", "config.lua"] {
            assert!(!needs_ok(p), "{p}");
        }
    }

    #[test]
    fn compares_three_ways() {
        let (v1, v2, v3) = ("1", "2", "3");
        assert_eq!(one(&[], &[], &[("a", v1)]), Some(What::Get));
        assert_eq!(one(&[], &[("a", v1)], &[]), Some(What::Send));
        assert_eq!(one(&[("a", v1)], &[("a", v1)], &[("a", v2)]), Some(What::Get));
        assert_eq!(one(&[("a", v1)], &[("a", v2)], &[("a", v1)]), Some(What::Send));
        assert_eq!(one(&[("a", v1)], &[("a", v1)], &[]), Some(What::Remove));
        assert_eq!(one(&[("a", v1)], &[], &[("a", v1)]), Some(What::SendRemove));
        // Both changed, both new and different, or changed here and deleted there: a person picks.
        assert_eq!(one(&[("a", v1)], &[("a", v2)], &[("a", v3)]), Some(What::Clash));
        assert_eq!(one(&[], &[("a", v2)], &[("a", v3)]), Some(What::Clash));
        assert_eq!(one(&[("a", v1)], &[("a", v2)], &[]), Some(What::Clash));
        // Deleted here but changed there: their new version comes.
        assert_eq!(one(&[("a", v1)], &[], &[("a", v2)]), Some(What::Get));
        // The same, or gone on both sides: nothing to do.
        assert_eq!(one(&[("a", v1)], &[("a", v2)], &[("a", v2)]), None);
        assert_eq!(one(&[("a", v1)], &[], &[]), None);
        // Only the case of the name differs.
        assert_eq!(one(&[("Foo.lua", v1)], &[("Foo.lua", v1)], &[("foo.lua", v1)]), None);
    }

    #[test]
    fn held_files_never_look_deleted() {
        let b = base(&[("a", "1"), ("d/x", "1")]);
        let held = BTreeSet::from(["a".to_string(), "d".to_string()]);
        assert!(plan(&b, &files(&[("a", "1"), ("d/x", "1")]), &Files::new(), &held).is_empty());
    }

    #[test]
    fn a_missing_folder_is_an_error_not_an_empty_one() {
        let d = tempfile::tempdir().unwrap();
        assert!(all(&d.path().join("gone"), &Mutex::default()).is_err());
    }

    #[test]
    fn scans_and_writes_keeping_old_copies() {
        let d = tempfile::tempdir().unwrap();
        let (root, old) = (d.path().join("r"), d.path().join("old"));
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/config"), "x").unwrap();
        std::fs::write(root.join(".env"), "KEY=1").unwrap();
        put(&root, "Libs/a.lua", None, Some(b"one"), &old).unwrap();
        let cache = Mutex::default();
        let s = all(&root, &cache).unwrap();
        assert_eq!(s.files.keys().collect::<Vec<_>>(), ["libs/a.lua"]);
        let h1 = s.files["libs/a.lua"].hash.clone();
        assert_eq!(h1, hash(b"one"));

        // Not over something it didn't expect.
        assert!(put(&root, "Libs/a.lua", None, Some(b"two"), &old).is_err());
        assert!(!old.exists());
        put(&root, "Libs/a.lua", Some(&h1), Some(b"two!"), &old).unwrap();
        assert_eq!(std::fs::read(root.join("Libs/a.lua")).unwrap(), b"two!");
        let kept: Vec<_> = std::fs::read_dir(&old).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(std::fs::read(&kept[0]).unwrap(), b"one");
        assert!(kept[0].to_string_lossy().ends_with("Libs__a.lua"));

        // Deleting keeps a copy, and the emptied folder goes. The root stays.
        put(&root, "Libs/a.lua", Some(&hash(b"two!")), None, &old).unwrap();
        assert!(!root.join("Libs").exists() && root.exists());
        assert_eq!(std::fs::read_dir(&old).unwrap().count(), 2);
        assert!(std::fs::read_dir(&root).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(TMP_PREFIX)));
    }

    #[cfg(windows)]
    #[test]
    fn links_out_of_the_folder_are_never_followed() {
        let d = tempfile::tempdir().unwrap();
        let (root, out) = (d.path().join("r"), d.path().join("outside"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("secret.txt"), "s").unwrap();
        // A junction needs no admin rights.
        let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(root.join("j")).arg(&out).output().unwrap();
        assert!(ok.status.success());
        let s = all(&root, &Mutex::default()).unwrap();
        assert!(s.files.is_empty() && s.held.contains("j"));
        assert!(read_piece(&root, "j/secret.txt", &hash(b"s"), 0, 9, &Mutex::default()).is_err());
        assert!(put(&root, "j/new.txt", None, Some(b"x"), &d.path().join("old")).is_err());
        assert!(!out.join("new.txt").exists());
    }

    #[test]
    fn a_wiped_folder_is_noticed() {
        assert!(looks_wiped(8, 10));
        assert!(!looks_wiped(2, 3));
        assert!(!looks_wiped(6, 100));
    }

    #[test]
    fn big_files_are_replaced_only_when_untouched_and_read_once() {
        let d = tempfile::tempdir().unwrap();
        let (root, old, file) = (d.path().join("r"), d.path().join("old"), d.path().join("hashes.json"));
        std::fs::create_dir_all(&root).unwrap();
        let (one, two) = (vec![1u8; BIG as usize + 9], vec![2u8; BIG as usize + 9]);
        std::fs::write(root.join("a.mp4"), &one).unwrap();
        // Not read while someone waits for the list, and read once.
        let cache = Mutex::default();
        let s = scan(&root, &cache, MAX_FILE, false).unwrap();
        assert!(s.files.is_empty() && s.held.contains("a.mp4") && s.slow.len() == 1 && s.over.is_empty());
        assert!(read_piece(&root, "a.mp4", &hash(&one), 0, 5, &cache).is_err());
        hash_cached(&s.slow[0], &cache).unwrap();
        assert_eq!(scan(&root, &cache, MAX_FILE, false).unwrap().files["a.mp4"].hash, hash(&one));
        assert_eq!(read_piece(&root, "a.mp4", &hash(&one), BIG, 99, &cache).unwrap(), [1; 9]);
        // Also after a restart.
        std::fs::write(&file, cache.lock().unwrap().to_save().unwrap()).unwrap();
        assert!(cache.lock().unwrap().to_save().is_none());
        assert_eq!(scan(&root, &Mutex::new(Cache::load(&file)), MAX_FILE, false).unwrap().files.len(), 1);
        // Over the limit.
        let s = scan(&root, &cache, BIG, true).unwrap();
        assert!(s.files.is_empty() && s.over.contains("a.mp4") && s.held.contains("a.mp4"));

        assert!(put(&root, "a.mp4", Some(&hash(&two)), Some(&two), &old).is_err(), "not the version there");
        assert!(is_version(&root, "a.mp4", Some(&hash(&two)), &cache).is_err() && is_version(&root, "a.mp4", None, &cache).is_err());
        assert!(is_version(&root, "a.mp4", Some(&hash(&one)), &cache).is_ok() && is_version(&root, "no.mp4", None, &cache).is_ok());
        assert_eq!((std::fs::read(root.join("a.mp4")).unwrap()[0], std::fs::read_dir(&old).unwrap().count()), (1, 0));
        let part = part_path(&root, &hash(&two), "");
        assert_eq!(part_len(&part), two.len() as u64, "kept for the next try");
        part_put(&root, "a.mp4", Some(&hash(&one)), &part, &hash(&two), &old, &cache).unwrap();
        assert_eq!(std::fs::read(root.join("a.mp4")).unwrap()[0], 2);
        assert_eq!(scan(&root, &cache, MAX_FILE, false).unwrap().files.len(), 1, "known without reading it again");
        assert_eq!(std::fs::read_dir(&old).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_someone_can_write_to_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let (root, old) = (d.path().join("r"), d.path().join("old"));
        std::fs::create_dir_all(&root).unwrap();
        let p = root.join("a.txt");
        std::fs::write(&p, "one").unwrap();
        let writer = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        assert!(put(&root, "a.txt", Some(&hash(b"one")), Some(b"two"), &old).unwrap_err().to_string().contains("open in another"));
        assert!(!old.exists(), "noticed before copying anything");
        drop(writer);
        let held = hold(&p).unwrap();
        assert!(std::fs::OpenOptions::new().write(true).open(&p).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"one", "reading is fine");
        drop(held);
        // Moving never replaces, long paths included.
        std::fs::write(root.join("b.txt"), "b").unwrap();
        assert!(move_new(&root.join("b.txt"), &p).is_err());
        let deep = root.join("x".repeat(120)).join("y".repeat(120));
        std::fs::create_dir_all(&deep).unwrap();
        move_new(&root.join("b.txt"), &deep.join("b.txt")).unwrap();
        assert_eq!(std::fs::read(deep.join("b.txt")).unwrap(), b"b");
    }

    #[test]
    fn parts_continue_are_checked_and_tidied() {
        let d = tempfile::tempdir().unwrap();
        let p = part_path(d.path(), &hash(b"abcd"), "../peer1");
        assert!(p.parent() == Some(d.path()) && left_out(&p.file_name().unwrap().to_string_lossy()));
        part_add(&p, 0, b"ab").unwrap();
        assert!(part_add(&p, 0, b"ab").is_err() && part_add(&p, 3, b"d").is_err());
        part_add(&p, 2, b"cX").unwrap();
        let e = part_put(d.path(), "x.txt", None, &p, &hash(b"abcd"), &d.path().join("old"), &Mutex::default()).unwrap_err();
        assert!(format!("{e:#}").contains(DAMAGED) && !p.exists() && !d.path().join("x.txt").exists());
        for i in 0..4 {
            part_add(&part_path(d.path(), &hash(&[i]), "p1"), 0, b"x").unwrap();
        }
        part_add(&part_path(d.path(), &hash(b"o"), "p2"), 0, b"x").unwrap();
        part_tidy(d.path(), "p1", 2, |_| false);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 3);
        part_tidy(d.path(), "p1", 9, |_| true);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn a_full_drive_is_noticed_first() {
        let d = tempfile::tempdir().unwrap();
        let (free, all) = space(&d.path().join("not/made/yet")).unwrap();
        assert!(free > 0 && free <= all);
        assert!(room(d.path(), 1).is_ok() && room(d.path(), free).is_err());
        assert_eq!((human(256 << 20), human(10 << 30), human(3 << 29)), ("256 MB".into(), "10 GB".into(), "1.5 GB".into()));
    }
}
