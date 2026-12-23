//! Shared folders, the part with no network: which names are allowed, what a folder holds, what
//! differs between two copies, and writing one file safely.
//!
//! The other side's list is never trusted: every path from it goes through [`allowed`], and every
//! write checks that nothing on the way is a link leading out of the folder.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Largest single file.
pub const MAX_FILE: u64 = 256 << 20;
/// Most files, and most bytes, in one shared folder.
pub const MAX_FILES: usize = 10_000;
pub const MAX_TOTAL: u64 = 10 << 30;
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
    pub total: u64,
}

/// Hashes already worked out, by file, for as long as size and time stay the same.
pub type Cache = HashMap<PathBuf, (u64, SystemTime, String)>;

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

/// Lists a folder. Fails, rather than returning less, when the folder or one inside it can't be
/// read: an unplugged drive must not look like a folder with everything deleted.
pub fn scan(root: &Path, cache: &std::sync::Mutex<Cache>) -> Result<Scan> {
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
            if meta.len() > MAX_FILE {
                out.held.insert(key(&path));
                continue;
            }
            out.total += meta.len();
            if out.files.len() >= MAX_FILES || out.total > MAX_TOTAL {
                bail!("That folder is too big to share ({MAX_FILES} files or {} GB at most)", MAX_TOTAL >> 30);
            }
            let at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let known = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&item.path()).filter(|c| c.0 == meta.len() && c.1 == at).map(|c| c.2.clone());
            let hash = match known {
                Some(h) => h,
                None => match hash_file(&item.path()) {
                    Ok(h) => {
                        cache.lock().unwrap_or_else(|e| e.into_inner()).insert(item.path(), (meta.len(), at, h.clone()));
                        h
                    }
                    Err(_) => {
                        out.held.insert(key(&path));
                        continue;
                    }
                },
            };
            if out.files.insert(key(&path), Entry { path, size: meta.len(), hash }).is_some() {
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

pub fn hash_at(root: &Path, rel: &str) -> Result<Option<String>> {
    let p = root.join(rel);
    match std::fs::symlink_metadata(&p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("couldn't read {rel}")),
        Ok(m) if m.is_dir() => bail!("There's a folder where the file {rel} should go"),
        Ok(_) => Ok(Some(hash_file(&p).with_context(|| format!("{rel} is open in another program"))?)),
    }
}

/// Reads a file to send it.
pub fn read(root: &Path, rel: &str) -> Result<Vec<u8>> {
    if !allowed(rel) {
        bail!("That file can't be shared");
    }
    no_links(root, rel)?;
    let p = root.join(rel);
    if std::fs::metadata(&p).with_context(|| format!("{rel} is gone"))?.len() > MAX_FILE {
        bail!("{rel} is too big");
    }
    std::fs::read(&p).with_context(|| format!("{rel} is open in another program"))
}

/// Puts `new` (or nothing, to delete) at `rel`, only if the file there still is the `expected`
/// one. The copy it replaces goes to `old` first, so nothing is ever lost.
pub fn put(root: &Path, rel: &str, expected: Option<&str>, new: Option<&[u8]>, old: &Path) -> Result<()> {
    if !allowed(rel) {
        bail!("That file name can't be used");
    }
    if !root.is_dir() {
        bail!("The folder isn't there"); // no path: a friend may be the one who hears this
    }
    no_links(root, rel)?;
    if hash_at(root, rel)?.as_deref() != expected {
        bail!("{rel} changed in the meantime. It will be compared again.");
    }
    let target = root.join(rel);
    let side = |ext: &str| root.join(format!("{TMP_PREFIX}{}.{ext}", crate::code::random_hex(6)));

    // 1. The new version, complete, next to the old one. Slow for a big file, so it comes first.
    let tmp = side("tmp");
    let drop_tmp = || {
        let _ = std::fs::remove_file(&tmp); // our own file
    };
    if let Some(bytes) = new {
        let parent = target.parent().ok_or_else(|| anyhow!("bad path"))?;
        std::fs::create_dir_all(parent).with_context(|| format!("couldn't make the folder for {rel}"))?;
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()
        };
        write().map_err(|e| {
            drop_tmp();
            anyhow!("couldn't write {rel}: {e}")
        })?;
    }

    // 2. The kept copy, checked, then the old version moved aside and checked again: if someone
    // saved it meanwhile, it goes back and nothing changes.
    let mut aside = None;
    if let Some(want) = expected {
        let step = || -> Result<PathBuf> {
            std::fs::create_dir_all(old)?;
            // One flat folder of short names: "<time>-<random>-<folder>__<file>".
            let flat = rel.replace('/', "__");
            let tail: String = flat.chars().skip(flat.chars().count().saturating_sub(80)).collect();
            let keep = old.join(format!("{}-{}-{tail}", crate::store::now_ms(), crate::code::random_hex(3)));
            std::fs::copy(&target, &keep).with_context(|| format!("couldn't keep the old copy of {rel}, so it wasn't changed"))?;
            let was = side("was");
            let moved = hash_file(&keep)? == want && {
                std::fs::rename(&target, &was).with_context(|| format!("couldn't change {rel}: it's open in another program"))?;
                let same = hash_file(&was).is_ok_and(|h| h == want);
                if !same {
                    if target.exists() {
                        // Saved yet again under the same name: that one stays, this one is kept.
                        let _ = std::fs::copy(&was, &keep).and_then(|_| std::fs::remove_file(&was));
                        bail!("{rel} changed in the meantime. It will be compared again.");
                    }
                    std::fs::rename(&was, &target)?;
                }
                same
            };
            if !moved {
                let _ = std::fs::remove_file(&keep); // a copy of a file that is still in place
                bail!("{rel} changed in the meantime. It will be compared again.");
            }
            Ok(was)
        };
        aside = Some(step().inspect_err(|_| drop_tmp())?);
    }

    // 3. The new version takes the free place.
    if new.is_some() {
        let r = if target.exists() { Err(std::io::ErrorKind::AlreadyExists.into()) } else { std::fs::rename(&tmp, &target) };
        if let Err(e) = r {
            drop_tmp();
            if let Some(was) = aside.filter(|_| !target.exists()) {
                std::fs::rename(was, &target)?;
            }
            bail!("couldn't write {rel} (it changed, or is open in another program): {e}");
        }
    }
    if let Some(was) = aside {
        let _ = std::fs::remove_file(was); // the same bytes are in the kept copy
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
    use std::sync::Mutex;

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
        assert!(scan(&d.path().join("gone"), &Mutex::default()).is_err());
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
        let s = scan(&root, &cache).unwrap();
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
        let s = scan(&root, &Mutex::default()).unwrap();
        assert!(s.files.is_empty() && s.held.contains("j"));
        assert!(read(&root, "j/secret.txt").is_err());
        assert!(put(&root, "j/new.txt", None, Some(b"x"), &d.path().join("old")).is_err());
        assert!(!out.join("new.txt").exists());
    }

    #[test]
    fn a_wiped_folder_is_noticed() {
        assert!(looks_wiped(8, 10));
        assert!(!looks_wiped(2, 3));
        assert!(!looks_wiped(6, 100));
    }
}
