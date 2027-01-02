//! Spoken messages are kept on this PC, so one that was stopped, failed or interrupted isn't lost.
//!
//! Each message is two files in one folder (Settings > Voice hotkey picks it):
//! `hangar-voice-<ms>.json` (the words, the chat it was for, what became of it) and, when the
//! speech server can hand it over, `hangar-voice-<ms>.wav`. Only files with that exact name
//! pattern are ever read, moved or cleaned up, so the folder can hold other things too.
//! They go to the Recycle Bin when you delete one. The sound is nearly all of the space, so once a
//! message was sent it goes after an hour; the rest goes after the number of days you chose. Both to
//! the Recycle Bin, or for good when you turned that on.

use crate::recent::Candidate;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const PREFIX: &str = "hangar-voice-";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// The sound of a message that was sent stays this long, in case the words came out wrong.
const SENT_SOUND_MS: i64 = 60 * 60 * 1000;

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
    /// You said that chat's name: it isn't offered to another one.
    pub named: bool,
    /// Its card was closed. It stays in Settings.
    pub seen: bool,
    /// When it was sent (epoch ms); 0 = it wasn't, or nobody noted it.
    pub sent_at: i64,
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
    if result.is_ok() {
        k.sent_at = now_ms();
    }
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
pub(crate) fn to_bin(p: &Path, room: &mut Result<Option<u64>, String>) -> Result<(), String> {
    let size = std::fs::metadata(p).map_err(|e| e.to_string())?.len();
    let held = |e: String| format!("Couldn't move it to the Recycle Bin, so it stays where it is: {e}");
    let free = room.clone().map_err(held)?;
    crate::bin::fits(crate::bin::Measured { bytes: size, longest: crate::bin::path_len(p) }, free).map_err(held)?;
    trash::delete(p).map_err(|e| held(e.to_string()))?;
    if let Ok(Some(r)) = room {
        *r = r.saturating_sub(size);
    }
    Ok(())
}

/// Both files of one message go to the Recycle Bin.
pub fn delete(dir: &Path, id: &str) -> Result<(), String> {
    let _g = locked();
    if matches!(read_one(dir, id)?.state.as_str(), "recording" | "sending") {
        return Err("It is still in use".into());
    }
    let mut room = crate::bin::room(dir);
    for p in files_of(dir, id) {
        to_bin(&p, &mut room)?;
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

/// What may go of a message: nothing, its sound, or all of it.
#[derive(Debug, PartialEq, Clone, Copy)]
enum Go {
    Stays,
    Sound,
    All,
}

/// Everything older than `days` goes (never, when that is negative), and the sound of a message an hour
/// after it was sent. Nothing that is still being recorded or sent, and no sound whose accurate words
/// aren't there.
fn may_go(k: &Kept, days: i64, now: i64) -> Go {
    let Ok(at) = k.id.parse::<i64>() else { return Go::Stays };
    if matches!(k.state.as_str(), "recording" | "sending") {
        return Go::Stays;
    }
    // Sent late: it counts from then.
    let last = at.max(k.sent_at);
    if days >= 0 && last < now - days * DAY_MS {
        Go::All
    } else if k.state == "sent" && k.sound && !k.rough && !k.text.trim().is_empty() && last < now - SENT_SOUND_MS {
        Go::Sound
    } else {
        Go::Stays
    }
}

const OUTGOING: &str = "hangar-voice-old-";

/// Takes what may go out of the list, by another name, and answers those files. Looked at again and
/// renamed in one step under the lock, so a message you send again this very moment is either still
/// whole or already gone from the list. Deleting can take its time after that.
fn set_out(dir: &Path, days: i64, now: i64) -> Vec<PathBuf> {
    for id in ids(dir) {
        let _g = locked();
        let Ok(k) = read_one(dir, &id) else { continue };
        let exts: &[&str] = match may_go(&k, days, now) {
            Go::Stays => continue,
            Go::Sound => &["wav"],
            Go::All => &["wav", "json"],
        };
        for x in exts {
            if let Ok(p) = file(dir, &id, x) {
                let _ = std::fs::rename(&p, dir.join(format!("{OUTGOING}{id}.{x}")));
            }
        }
    }
    // Also those an earlier pass couldn't delete.
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let ours = |n: &str| n.strip_prefix(OUTGOING).and_then(|r| r.strip_suffix(".wav").or(r.strip_suffix(".json"))).is_some_and(valid);
            p.file_name().and_then(|n| n.to_str()).is_some_and(ours) && p.is_file()
        })
        .collect()
}

/// `skip_bin`: the user turned on that old messages free their space at once.
pub fn clean_up(dir: &Path, days: i64, skip_bin: bool) {
    let out = set_out(dir, days, now_ms());
    // The bin's room is read once: that can take a while when a lot is in it.
    let mut room = if skip_bin || out.is_empty() { Ok(None) } else { crate::bin::room(dir) };
    for p in out {
        let gone = if skip_bin { std::fs::remove_file(&p).map_err(|e| e.to_string()) } else { to_bin(&p, &mut room) };
        if let Err(e) = gone {
            eprintln!("voice: an old message stays for now: {e}");
        }
    }
}

/// How much room they take.
pub fn bytes(dir: &Path) -> u64 {
    ids(dir).iter().flat_map(|id| files_of(dir, id)).filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum()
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

/// Are both files the same, byte for byte?
fn same(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let (Ok(a), Ok(b)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let (mut a, mut b) = (std::io::BufReader::new(a), std::io::BufReader::new(b));
    let (mut x, mut y) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let Ok(n) = a.read(&mut x) else { return false };
        if n == 0 {
            return matches!(b.read(&mut y), Ok(0));
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return false;
        }
    }
}

/// Moves one file, never over another. To another drive that is a copy under a name of its own, which
/// gets the real name once it is complete and on the disk; only then the old file goes. Cut short at
/// any point, the next try finishes it.
fn move_file(from: &Path, to: &Path) -> bool {
    if to.exists() {
        // Everything but the last step was done before.
        return same(from, to) && std::fs::remove_file(from).is_ok();
    }
    if std::fs::rename(from, to).is_ok() {
        return true;
    }
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let flushed = || std::fs::OpenOptions::new().write(true).open(&part).and_then(|f| f.sync_all()).is_ok();
    if !(std::fs::copy(from, &part).is_ok() && flushed() && same(from, &part) && std::fs::rename(&part, to).is_ok()) {
        let _ = std::fs::remove_file(&part);
        return false;
    }
    if std::fs::remove_file(from).is_ok() {
        return true;
    }
    // Something still has the old file, and may be writing to it: the new one isn't the last word.
    let _ = std::fs::remove_file(to);
    false
}

/// Can what is in this folder be seen? A folder that was deleted on a drive that is there has nothing
/// in it; on a drive that isn't there, nobody knows.
fn reachable(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok() || (!dir.exists() && dir.ancestors().last().is_some_and(Path::exists))
}

/// The same folder, however it is written.
fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// Takes the kept messages along to another folder. One that can't be moved stays where it was.
pub fn move_all(from: &Path, to: &Path) -> Result<(), String> {
    if same_folder(from, to) {
        return Ok(());
    }
    if !reachable(from) {
        return Err(format!("The messages in {} can't be reached right now. They come over when that drive is there again.", from.display()));
    }
    let _g = locked();
    let mut stuck = 0;
    for id in ids(from) {
        for p in files_of(from, &id) {
            let Some(name) = p.file_name() else { continue };
            let new = to.join(name);
            stuck += usize::from(!move_file(&p, &new));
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
    fn what_may_go_and_when() {
        let now = 1_700_000_000_000i64;
        let hour = 60 * 60 * 1000;
        let k = |ago: i64, state: &str| Kept { id: (now - ago).to_string(), state: state.into(), text: "x".into(), sound: true, ..Default::default() };
        assert_eq!(may_go(&k(4 * DAY_MS, "unsent"), 3, now), Go::All);
        assert_eq!(may_go(&k(4 * DAY_MS, "unsent"), -1, now), Go::Stays);
        assert_eq!(may_go(&k(2 * hour, "unsent"), 3, now), Go::Stays, "what didn't arrive keeps its sound");
        assert_eq!(may_go(&k(2 * hour, "sent"), 3, now), Go::Sound);
        assert_eq!(may_go(&k(2 * hour, "sent"), -1, now), Go::Sound);
        assert_eq!(may_go(&k(hour / 2, "sent"), 3, now), Go::Stays);
        for busy in ["recording", "sending"] {
            assert_eq!(may_go(&k(40 * DAY_MS, busy), 3, now), Go::Stays);
        }
        // An old one you sent just now counts from now.
        assert_eq!(may_go(&Kept { sent_at: now - hour / 2, ..k(4 * DAY_MS, "sent") }, 3, now), Go::Stays);
        // Only the quick words, or none: the sound is all there is.
        assert_eq!(may_go(&Kept { rough: true, ..k(2 * hour, "sent") }, 3, now), Go::Stays);
        assert_eq!(may_go(&Kept { text: " ".into(), ..k(2 * hour, "sent") }, 3, now), Go::Stays);
    }

    #[test]
    fn cleaning_takes_only_what_may_go() {
        let d = tmp("clean");
        let now = now_ms();
        let (old, sent, stopped) = ((now - 4 * DAY_MS).to_string(), (now - 2 * SENT_SOUND_MS).to_string(), (now - 3 * SENT_SOUND_MS).to_string());
        for (id, state) in [(&old, "unsent"), (&sent, "sent"), (&stopped, "unsent")] {
            put(&d, &Kept { id: id.clone(), state: state.into(), text: "x".into(), ..Default::default() }).unwrap();
            put_sound(&d, id, b"RIFF").unwrap();
        }
        // Left by a pass that couldn't delete it, and two files that only look alike.
        std::fs::write(d.join("hangar-voice-old-1600000000000.wav"), "x").unwrap();
        for mine in ["hangar-voice-old-notes.wav", "song.wav"] {
            std::fs::write(d.join(mine), "x").unwrap();
        }
        clean_up(&d, 3, true);
        let left: Vec<_> = all(&d).iter().map(|k| (k.id.clone(), k.sound, k.text.clone())).collect();
        assert_eq!(left, [(sent, false, "x".to_string()), (stopped, true, "x".to_string())]);
        assert!(d.join("song.wav").exists() && d.join("hangar-voice-old-notes.wav").exists());
        assert!(!d.join("hangar-voice-old-1600000000000.wav").exists());
        assert!(bytes(&d) > 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_copy_counts_only_when_it_is_the_same() {
        let d = tmp("same");
        let (x, y) = (d.join("x"), d.join("y"));
        let long = vec![7u8; 200_000];
        std::fs::write(&x, &long).unwrap();
        std::fs::write(&y, &long).unwrap();
        assert!(same(&x, &y));
        std::fs::write(&y, &long[..199_999]).unwrap();
        assert!(!same(&x, &y) && !same(&y, &x) && !same(&x, &d.join("none")));
        // A move that stopped before its last step is finished; a different file stays.
        std::fs::write(&y, &long).unwrap();
        assert!(move_file(&x, &y) && !x.exists() && y.exists());
        std::fs::write(&x, "newer").unwrap();
        assert!(!move_file(&x, &y) && x.exists());
        assert!(reachable(&d) && reachable(&d.join("none")));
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
        put(&a, &Kept { text: "other words".into(), ..rec(A) }).unwrap();
        assert!(move_all(&a, &b).is_err());
        assert_eq!((all(&a)[0].text.as_str(), all(&b)[0].text.as_str()), ("other words", "add a cou"));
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
