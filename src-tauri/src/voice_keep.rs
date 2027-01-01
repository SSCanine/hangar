//! Spoken messages are kept on this PC, so one that was stopped, failed or interrupted isn't lost.
//!
//! Each message is two files in one folder (Settings > Voice hotkey picks it):
//! `hangar-voice-<ms>.json` (the words, the chat it was for, what became of it) and, when the
//! speech server can hand it over, `hangar-voice-<ms>.wav`. Only files with that exact name
//! pattern are ever read, moved or cleaned up, so the folder can hold other things too.
//! They go to the Recycle Bin when you delete one, or after the number of days you chose.

use crate::recent::Candidate;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const PREFIX: &str = "hangar-voice-";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Kept {
    /// When it started (epoch ms); also the name of its files.
    pub id: String,
    /// recording | sending | sent | unsent
    pub state: String,
    /// Why it wasn't sent.
    pub reason: String,
    pub text: String,
    /// `text` is the quick live version, not the accurate one.
    pub rough: bool,
    pub seconds: f64,
    /// The chat it was for.
    pub to: Option<Candidate>,
    /// Its card was closed. It stays in Settings.
    pub seen: bool,
    /// The sound is there too. Worked out when read.
    pub sound: bool,
}

/// One change at a time, so two can't undo each other.
static LOCK: Mutex<()> = Mutex::new(());

fn locked() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The time, and never the same one twice.
pub fn new_id() -> String {
    static LAST: Mutex<i64> = Mutex::new(0);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    *last = now_ms().max(*last + 1);
    last.to_string()
}

fn valid(id: &str) -> bool {
    id.len() == 13 && id.bytes().all(|b| b.is_ascii_digit())
}

fn file(dir: &Path, id: &str, ext: &str) -> Result<PathBuf, String> {
    if valid(id) {
        Ok(dir.join(format!("{PREFIX}{id}.{ext}")))
    } else {
        Err("That isn't a kept message".into())
    }
}

fn read_one(dir: &Path, id: &str) -> Result<Kept, String> {
    let sound = file(dir, id, "wav")?.is_file();
    match crate::fsx::read_json::<Kept>(&file(dir, id, "json")?)? {
        Some(k) => Ok(Kept { id: id.into(), sound, ..k }),
        None if sound => Ok(Kept { id: id.into(), state: "unsent".into(), reason: "Hangar closed before it was sent".into(), sound, ..Default::default() }),
        None => Err("That message isn't here anymore".into()),
    }
}

fn write_one(dir: &Path, k: &Kept) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(k).map_err(|e| e.to_string())?;
    crate::fsx::write_atomic(&file(dir, &k.id, "json")?, &text).map_err(|e| e.to_string())
}

/// Writes down a new message.
pub fn put(dir: &Path, k: &Kept) -> Result<(), String> {
    let _g = locked();
    write_one(dir, k)
}

/// Changes one that is there. A deleted one stays deleted.
pub fn change<T>(dir: &Path, id: &str, f: impl FnOnce(&mut Kept) -> T) -> Result<T, String> {
    let _g = locked();
    let mut k = read_one(dir, id)?;
    let out = f(&mut k);
    write_one(dir, &k)?;
    Ok(out)
}

pub fn put_sound(dir: &Path, id: &str, wav: &[u8]) -> Result<(), String> {
    let _g = locked();
    // Deleted in the meantime: its sound doesn't come back either.
    if !file(dir, id, "json")?.is_file() {
        return Ok(());
    }
    crate::fsx::write_atomic(&file(dir, id, "wav")?, wav).map_err(|e| e.to_string())
}

pub fn sound(dir: &Path, id: &str) -> Result<Vec<u8>, String> {
    std::fs::read(file(dir, id, "wav")?).map_err(|_| "The sound isn't here anymore".into())
}

fn ids(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let id = name.strip_prefix(PREFIX)?.strip_suffix(".json").or_else(|| name.strip_prefix(PREFIX)?.strip_suffix(".wav"))?;
            valid(id).then(|| id.to_string())
        })
        .collect();
    out.sort_by(|a, b| b.cmp(a));
    out.dedup();
    out
}

/// Everything kept, newest first.
pub fn all(dir: &Path) -> Vec<Kept> {
    let _g = locked();
    ids(dir).iter().filter_map(|id| read_one(dir, id).ok()).collect()
}

/// It wasn't sent. The live words are better than none. One that was sent, or is on its way, stays
/// what it is.
pub fn unsent(k: &mut Kept, reason: &str, rough: &str) {
    if k.state != "recording" {
        return;
    }
    (k.state, k.reason) = ("unsent".into(), reason.into());
    if (k.text.is_empty() || k.rough) && !rough.trim().is_empty() {
        (k.text, k.rough) = (rough.trim().into(), true);
    }
}

/// The live words while you talk.
pub fn so_far(k: &mut Kept, text: &str, seconds: f64) {
    if k.state == "recording" && (k.text.is_empty() || k.rough) {
        (k.text, k.rough, k.seconds) = (text.trim().into(), true, seconds);
    }
}

/// Not sent, and not waiting for anything either.
pub fn put_aside(k: &mut Kept, why: &str) {
    unsent(k, why, "");
    k.seen = true;
}

/// The accurate words replace the live ones, whatever became of the message.
pub fn words(k: &mut Kept, text: &str, seconds: f64) {
    if !text.trim().is_empty() {
        (k.text, k.rough) = (text.trim().into(), false);
    }
    if seconds > 0.0 {
        k.seconds = seconds;
    }
}

/// Takes it for sending, so a second press can't send it twice.
pub fn claim(k: &mut Kept, to: &Candidate) -> Result<String, String> {
    match k.state.as_str() {
        "recording" => Err("It is still being recorded".into()),
        "sending" => Err("It is on its way already".into()),
        _ if k.text.trim().is_empty() => Err("No words were found in it".into()),
        _ => {
            (k.state, k.to) = ("sending".into(), Some(to.clone()));
            Ok(k.text.clone())
        }
    }
}

pub fn ended(k: &mut Kept, result: &Result<String, String>) {
    (k.state, k.reason) = match result {
        Ok(_) => ("sent".into(), String::new()),
        Err(e) => ("unsent".into(), e.clone()),
    };
}

/// As Hangar starts: whatever was under way when it closed (before `began`, an id).
pub fn recover(dir: &Path, began: &str) {
    for k in all(dir).into_iter().filter(|k| k.id.as_str() < began) {
        let _ = change(dir, &k.id, |k| match k.state.as_str() {
            "recording" => unsent(k, "Hangar closed before it was sent", ""),
            "sending" => (k.state, k.reason) = ("unsent".into(), "Hangar closed while sending it. Check the chat first: it may have arrived".into()),
            _ => {}
        });
    }
}

fn files_of(dir: &Path, id: &str) -> Vec<PathBuf> {
    ["json", "wav"].iter().filter_map(|x| file(dir, id, x).ok()).filter(|p| p.is_file()).collect()
}

/// To the Recycle Bin, never past it: Windows deletes for good where a drive has none (a network
/// folder), so that is refused.
fn to_bin(p: &Path) -> Result<(), String> {
    let size = std::fs::metadata(p).map_err(|e| e.to_string())?.len();
    let held = |e: String| format!("Couldn't move it to the Recycle Bin, so it stays where it is: {e}");
    let room = crate::bin::room(p).map_err(held)?;
    crate::bin::fits(crate::bin::Measured { bytes: size, longest: crate::bin::path_len(p) }, room).map_err(held)?;
    trash::delete(p).map_err(|e| held(e.to_string()))
}

/// Both files of one message go to the Recycle Bin.
pub fn delete(dir: &Path, id: &str) -> Result<(), String> {
    let _g = locked();
    if matches!(read_one(dir, id)?.state.as_str(), "recording" | "sending") {
        return Err("It is still in use".into());
    }
    for p in files_of(dir, id) {
        to_bin(&p)?;
    }
    Ok(())
}

/// One with neither words nor sound has nothing to come back to. Answers whether it is still there.
pub fn drop_empty(dir: &Path, id: &str) -> Result<bool, String> {
    let k = {
        let _g = locked();
        read_one(dir, id)?
    };
    let empty = k.text.is_empty() && !k.sound;
    if empty {
        delete(dir, id)?;
    }
    Ok(!empty)
}

/// The ids that are older than `days` (never, when that is negative).
fn expired(dir: &Path, days: i64, now: i64) -> Vec<String> {
    if days < 0 {
        return Vec::new();
    }
    ids(dir).into_iter().filter(|id| id.parse::<i64>().is_ok_and(|at| at < now - days * DAY_MS)).collect()
}

pub fn clean_up(dir: &Path, days: i64) {
    for id in expired(dir, days, now_ms()) {
        if let Err(e) = delete(dir, &id) {
            eprintln!("voice: an old message stays for now: {e}");
        }
    }
}

/// A folder the user typed or picked: absolute, there (or made), writable, and on a drive with a
/// Recycle Bin (a network folder has none, and deleting there would be for good).
pub fn check_dir(text: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(text.trim());
    if !p.is_absolute() {
        return Err("Pick a full folder path, like D:\\Voice messages".into());
    }
    std::fs::create_dir_all(&p).map_err(|e| format!("Hangar can't use that folder: {e}"))?;
    let probe = p.join(format!(".{PREFIX}test-{}", std::process::id()));
    std::fs::write(&probe, b"ok").map_err(|e| format!("Hangar can't write to that folder: {e}"))?;
    let bin = crate::bin::room(&probe);
    let _ = std::fs::remove_file(&probe);
    bin.map_err(|_| "That folder has no Recycle Bin, so deleted messages would be gone for good. Pick one on a drive of this PC.")?;
    Ok(p)
}

/// Takes the kept messages along to another folder. One that can't be moved stays where it was.
pub fn move_all(from: &Path, to: &Path) -> Result<(), String> {
    if from == to {
        return Ok(());
    }
    let _g = locked();
    let mut stuck = 0;
    for id in ids(from) {
        for p in files_of(from, &id) {
            let Some(name) = p.file_name() else { continue };
            let new = to.join(name);
            // Never over a file that is there already. Another drive can't be renamed to: copy, and
            // only a complete copy lets go of the old file.
            let moved = !new.exists()
                && (std::fs::rename(&p, &new).is_ok()
                    || (std::fs::copy(&p, &new).is_ok_and(|n| std::fs::metadata(&p).is_ok_and(|m| m.len() == n)) && to_bin(&p).is_ok()));
            stuck += usize::from(!moved);
        }
    }
    if stuck == 0 {
        Ok(())
    } else {
        Err(format!("{stuck} files couldn't be moved and are still in {}", from.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hangar-keep-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn rec(id: &str) -> Kept {
        Kept { id: id.into(), state: "recording".into(), text: "add a cou".into(), rough: true, ..Default::default() }
    }

    const A: &str = "1700000000001";
    const B: &str = "1700000000002";

    #[test]
    fn a_stopped_message_keeps_its_words_and_gets_the_accurate_ones_later() {
        let d = tmp("stop");
        put(&d, &rec(A)).unwrap();
        change(&d, A, |k| unsent(k, "You stopped it", "add a coupon")).unwrap();
        change(&d, A, |k| words(k, " add a coupon box ", 4.0)).unwrap();
        put_sound(&d, A, b"RIFF").unwrap();
        let k = &all(&d)[0];
        assert_eq!((k.state.as_str(), k.reason.as_str(), k.text.as_str(), k.rough, k.sound), ("unsent", "You stopped it", "add a coupon box", false, true));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sending_is_taken_once_and_a_failure_says_why() {
        let to = Candidate { id: "x".into(), ..Default::default() };
        let mut k = Kept { state: "unsent".into(), text: "hi".into(), ..Default::default() };
        assert_eq!(claim(&mut k, &to).unwrap(), "hi");
        assert!(claim(&mut k, &to).is_err());
        ended(&mut k, &Err("no such chat".into()));
        assert_eq!((k.state.as_str(), k.reason.as_str()), ("unsent", "no such chat"));
        claim(&mut k, &to).unwrap();
        ended(&mut k, &Ok("sent".into()));
        unsent(&mut k, "late", "other words");
        assert_eq!((k.state.as_str(), k.reason.as_str()), ("sent", ""));
        assert!(claim(&mut Kept { state: "unsent".into(), ..Default::default() }, &to).is_err(), "no words");
    }

    #[test]
    fn a_restart_turns_open_ones_into_unsent() {
        let d = tmp("recover");
        put(&d, &rec(A)).unwrap();
        put(&d, &Kept { state: "sending".into(), ..rec(B) }).unwrap();
        recover(&d, A);
        assert!(all(&d).iter().all(|k| k.state != "unsent"), "messages of this run are left alone");
        recover(&d, "1700000000009");
        let k = all(&d);
        assert_eq!(k.iter().map(|k| (k.id.as_str(), k.state.as_str())).collect::<Vec<_>>(), [(B, "unsent"), (A, "unsent")]);
        assert!(k[0].reason.contains("may have arrived"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_its_own_files_count() {
        let d = tmp("own");
        for n in ["notes.json", "hangar-voice-12.json", "hangar-voice-170000000000a.json", "1700000000001.json"] {
            std::fs::write(d.join(n), "{}").unwrap();
        }
        assert!(ids(&d).is_empty());
        assert!(file(&d, "../x", "json").is_err());
        assert!(delete(&d, "..\\notes").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn old_ones_expire_unless_they_are_kept_for_good() {
        let d = tmp("old");
        put(&d, &rec(A)).unwrap();
        let at: i64 = A.parse().unwrap();
        assert!(expired(&d, 7, at + 6 * DAY_MS).is_empty());
        assert_eq!(expired(&d, 7, at + 8 * DAY_MS), [A]);
        assert!(expired(&d, -1, at + 900 * DAY_MS).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn another_folder_takes_the_messages_along_and_nothing_else() {
        let (a, b) = (tmp("from"), tmp("to"));
        put(&a, &rec(A)).unwrap();
        put_sound(&a, A, b"RIFF").unwrap();
        std::fs::write(a.join("mine.txt"), "x").unwrap();
        move_all(&a, &b).unwrap();
        assert_eq!(all(&b).len(), 1);
        assert!(all(&b)[0].sound && all(&a).is_empty() && a.join("mine.txt").exists());
        // A file of the same name there is never written over.
        put(&a, &rec(A)).unwrap();
        assert!(move_all(&a, &b).is_err());
        assert_eq!(all(&a).len(), 1);
        assert!(check_dir("relative").is_err());
        assert_eq!(check_dir(&b.join("new").display().to_string()).unwrap(), b.join("new"));
        let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
    }

    #[test]
    fn only_an_empty_one_is_dropped() {
        let d = tmp("empty");
        put(&d, &Kept { text: String::new(), state: "unsent".into(), ..rec(A) }).unwrap();
        put(&d, &Kept { text: String::new(), state: "unsent".into(), ..rec(B) }).unwrap();
        put_sound(&d, B, b"RIFF").unwrap();
        assert!(drop_empty(&d, B).unwrap(), "its sound is worth keeping");
        assert!(!drop_empty(&d, A).unwrap());
        assert_eq!(all(&d).iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), [B]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ids_are_never_the_same() {
        let (a, b) = (new_id(), new_id());
        assert!(a < b && valid(&a) && valid(&b));
    }
}
