//! Saving and reading Hangar's small JSON files safely.
//!
//! `write_atomic` leaves either the old file or the new one after a crash or a power cut, never
//! half of one: the bytes go to a temp file next to it (a name no other writer uses), are flushed
//! to the disk and only then renamed over the old file. `read_json` never lets a damaged file be
//! saved over: one that is there but does not parse is set aside as `<name>.broken-<ms>` first.

use serde::de::DeserializeOwned;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Makes each temp name unique within this process; the process id keeps two Hangars apart.
static SEQ: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `path` all or nothing (see the module notes). The rename is tried a few times,
/// because a virus scanner or an indexer can hold the old file for a moment. A temp file left by a
/// failure is removed.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no file name"))?
        .to_string_lossy();
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{name}.{}-{}.tmp", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let written = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        let mut tries = 0;
        loop {
            match std::fs::rename(&tmp, path) {
                Ok(()) => return Ok(()),
                Err(e) if tries >= 10 => return Err(e),
                Err(_) => tries += 1,
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Reads the JSON file at `path` (a UTF-8 byte order mark is fine). A missing file gives None. One
/// that does not parse also gives None, after it is renamed to `<name>.broken-<ms>` (copied there
/// when it cannot be moved), so the caller's next save starts afresh without writing over it.
///
/// An error means the file is there and could not be read (another program holds it) or set aside.
/// It may be perfectly good, so whoever wants to change it must not save.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut tries = 0;
    let bytes = loop {
        match std::fs::read(path) {
            Ok(bytes) => break bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            // Held by a backup or a virus scanner for a moment: that is not a damaged file.
            Err(_) if tries < 5 => tries += 1,
            Err(e) => return Err(format!("Couldn't read {name}, so nothing was changed. Another program may be using it: {e}")),
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    if let Ok(value) = serde_json::from_slice(text) {
        return Ok(Some(value));
    }
    let to = broken_name(path).ok_or_else(|| format!("{name} is damaged and couldn't be set aside"))?;
    std::fs::rename(path, &to).or_else(|_| std::fs::write(&to, &bytes)).map_err(|e| format!("{name} is damaged and couldn't be set aside: {e}"))?;
    Ok(None)
}

/// `<name>.broken-<ms>`, with `-1`, `-2` and so on when that is taken.
fn broken_name(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let base = format!("{name}.broken-{ms}");
    (0..1000)
        .map(|n| path.with_file_name(if n == 0 { base.clone() } else { format!("{base}-{n}") }))
        .find(|p| std::fs::symlink_metadata(p).is_err())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hangar-fsx-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn writes_replace_the_file_and_leave_no_temp_files() {
        let d = scratch("write");
        let f = d.join("a.json");
        write_atomic(&f, b"{\"x\":1}").unwrap();
        write_atomic(&f, b"{\"x\":2}").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"{\"x\":2}");
        assert_eq!(names(&d), ["a.json"]);
        // A failed rename (the target is a folder) cleans up its temp file.
        std::fs::create_dir(d.join("dir.json")).unwrap();
        assert!(write_atomic(&d.join("dir.json"), b"{}").is_err());
        assert_eq!(names(&d), ["a.json", "dir.json"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn parallel_writers_never_leave_half_a_file() {
        let d = scratch("parallel");
        let f = d.join("p.json");
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let f = f.clone();
                std::thread::spawn(move || {
                    for _ in 0..20 {
                        let body = serde_json::to_vec(&vec![i; 2000]).unwrap();
                        let _ = write_atomic(&f, &body);
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let v: Vec<u32> = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
        assert_eq!(v.len(), 2000);
        assert!(v.iter().all(|&x| x == v[0]), "one writer's whole file");
        assert_eq!(names(&d), ["p.json"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_damaged_file_is_set_aside_not_lost() {
        let d = scratch("read");
        let f = d.join("names.json");
        assert_eq!(read_json::<BTreeMap<String, String>>(&f), Ok(None), "missing");
        std::fs::write(&f, b"\xEF\xBB\xBF{\"a\":\"b\"}").unwrap();
        assert_eq!(read_json::<BTreeMap<String, String>>(&f).unwrap().unwrap()["a"], "b", "a BOM is fine");
        std::fs::write(&f, b"{\"a\":\"b\", \"half").unwrap();
        assert_eq!(read_json::<BTreeMap<String, String>>(&f), Ok(None));
        let kept = names(&d);
        assert_eq!(kept.len(), 1);
        assert!(kept[0].starts_with("names.json.broken-"), "{kept:?}");
        assert_eq!(std::fs::read(d.join(&kept[0])).unwrap(), b"{\"a\":\"b\", \"half");
        // The next save starts afresh beside it.
        write_atomic(&f, b"{}").unwrap();
        assert_eq!(names(&d).len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Another program holds the file so it can be moved but not read, for longer than the retries.
    #[cfg(windows)]
    #[test]
    fn a_file_in_use_is_neither_damaged_nor_saved_over() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = scratch("held");
        let good = b"{\"sess-1\":\"My name\"}";
        std::fs::write(d.join("chat-names.json"), good).unwrap();
        std::fs::write(d.join("chat-colors.json"), b"{\"sess-1\":\"red\"}").unwrap();
        const FILE_SHARE_DELETE: u32 = 4;
        let hold = |n: &str| std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_DELETE).open(d.join(n)).unwrap();
        let held = (hold("chat-names.json"), hold("chat-colors.json"));
        assert!(crate::chat_names::set(&d, "job2", "sess-2", "Other").is_err());
        assert!(crate::chat_colors::set(&d, "job2", "sess-2", Some("purple")).is_err());
        assert!(crate::chat_colors::import(&d, Default::default()).is_err(), "not a first start");
        drop(held);
        assert_eq!(names(&d), ["chat-colors.json", "chat-names.json"]);
        assert_eq!(std::fs::read(d.join("chat-names.json")).unwrap(), good);
        assert_eq!(crate::chat_names::set(&d, "job2", "sess-2", "Other").unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
