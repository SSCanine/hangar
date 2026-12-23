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

/// Reads the JSON file at `path` (a UTF-8 byte order mark is fine). A missing file gives None. A
/// file that is there but cannot be read or parsed also gives None, after it is renamed to
/// `<name>.broken-<ms>` (copied there when it cannot be moved), so the caller's next save starts
/// afresh without writing over what was in it.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let mut tries = 0;
    let bytes = loop {
        match std::fs::read(path) {
            Ok(bytes) => break bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            // Held by a backup or a virus scanner for a moment: that is not a damaged file.
            Err(_) if tries < 5 => tries += 1,
            Err(_) => break Vec::new(),
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    if let Ok(value) = serde_json::from_slice(text) {
        return Some(value);
    }
    if let Some(to) = broken_name(path) {
        if std::fs::rename(path, &to).is_err() && !bytes.is_empty() {
            let _ = std::fs::write(&to, &bytes);
        }
    }
    None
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
        assert_eq!(read_json::<BTreeMap<String, String>>(&f), None, "missing");
        std::fs::write(&f, b"\xEF\xBB\xBF{\"a\":\"b\"}").unwrap();
        assert_eq!(read_json::<BTreeMap<String, String>>(&f).unwrap()["a"], "b", "a BOM is fine");
        std::fs::write(&f, b"{\"a\":\"b\", \"half").unwrap();
        assert_eq!(read_json::<BTreeMap<String, String>>(&f), None);
        let kept = names(&d);
        assert_eq!(kept.len(), 1);
        assert!(kept[0].starts_with("names.json.broken-"), "{kept:?}");
        assert_eq!(std::fs::read(d.join(&kept[0])).unwrap(), b"{\"a\":\"b\", \"half");
        // The next save starts afresh beside it.
        write_atomic(&f, b"{}").unwrap();
        assert_eq!(names(&d).len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
