//! Several apps on one PC can change its sound: this one when a person moves a slider or a mute switch,
//! and an app that turns the PC down for a while (during a call, say) and puts it back. They agree
//! through small files in one folder, `%LOCALAPPDATA%\pc-sound`, one per app and written only by that app:
//!
//! ```json
//! { "format": 1,
//!   "holds":   { "output:<device id>": { "level": 0.8, "muted": false, "set_level": 0.2, "set_muted": true, "at": 1700000000000 } },
//!   "touched": { "program:<full path, lower case>|<device id>": 1700000005000 },
//!   "touched_mute": { "output:<device id>": { "at": 1700000005000, "muted": true } } }
//! ```
//!
//! `holds` is what an app means to undo by itself: how it was before, and what the app set. It counts
//! only while what the app set is still there. Hangar has none; it reads the others' to save the right
//! usual level (levels.rs). `touched` is when the person last moved a level in this app, also to the
//! value it had; `touched_mute` the last mute switch and how the person wants it. Level and mute are
//! two separate things: a slider writes only the one, a switch only the other. Hangar writes them right
//! before each change, after it has read the holds, and takes them back when the change failed. The
//! other app then leaves that alone. Times are milliseconds since 1970; one that lies more than a minute
//! ahead says nothing.
//!
//! None of the apps needs another. A file that is missing, damaged or of a newer format says nothing,
//! and one that can't be written stops nothing.

use crate::fsx;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// This app's own file there. The only one it ever writes.
const OWN_FILE: &str = "hangar.json";
const FORMAT: u64 = 1;
/// Touches older than this are dropped.
const KEEP_MS: i64 = 30 * 24 * 3600 * 1000;

/// A clock may be off by this much.
const AHEAD_MS: i64 = 60 * 1000;
/// Hardware may round a level to steps of its own; this is within one of 6.25% (16 steps).
const ROUND: f32 = 0.032;

/// How an output or a program was before another app changed it for a while, and what that app set.
/// None: it didn't change that part.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Held {
    pub level: Option<(f32, f32)>,
    pub muted: Option<(bool, bool)>,
    pub at: i64,
}

impl Held {
    /// The level from before, if the one the other app set is still there.
    pub fn level_before(&self, now: f32) -> Option<f32> {
        self.level.filter(|(_, set)| (set - now).abs() <= ROUND).map(|(before, _)| before)
    }
    /// Whether it is muted only because the other app muted it.
    pub fn only_muted_here(&self) -> bool {
        self.muted == Some((false, true))
    }
}

pub type Holds = HashMap<String, Held>;

/// The folder all apps share.
#[cfg(not(test))]
fn folder(_data: &Path) -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("pc-sound"))
}

/// Tests have one inside their own data folder, never the real one.
#[cfg(test)]
pub fn folder(data: &Path) -> Option<PathBuf> {
    Some(data.join("pc-sound"))
}

/// `program` is empty for an output's own level. None when Windows didn't say the program's path.
pub fn key(output: &str, program: &str) -> Option<String> {
    match program {
        "" => Some(format!("output:{output}")),
        p if p.contains('\\') => Some(format!("program:{}|{output}", p.to_lowercase())),
        _ => None,
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The other app may be replacing its file right now.
fn patient(path: &Path) -> Option<Vec<u8>> {
    for _ in 0..5 {
        match std::fs::read(path) {
            Ok(b) => return Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(40)),
        }
    }
    None
}

fn read(path: &Path) -> Option<Value> {
    let v: Value = serde_json::from_slice(&patient(path)?).ok()?;
    (v["format"].as_u64() == Some(FORMAT)).then_some(v)
}

/// What the other apps hold now. Of two holds on one thing the older one knows how it was before both.
pub fn holds(data: &Path) -> Holds {
    let mut out = Holds::new();
    let now = now_ms();
    let files = folder(data).and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|f| f.path());
    for path in files.filter(|p| p.extension().is_some_and(|x| x == "json") && !p.ends_with(OWN_FILE)) {
        let Some(v) = read(&path) else { continue };
        for (k, h) in v["holds"].as_object().into_iter().flatten() {
            let level = |name: &str| h[name].as_f64().filter(|l| (0.0..=1.0).contains(l)).map(|l| l as f32);
            let Some(at) = h["at"].as_i64().filter(|at| at - now <= AHEAD_MS) else { continue };
            let held = Held { level: level("level").zip(level("set_level")), muted: h["muted"].as_bool().zip(h["set_muted"].as_bool()), at };
            out.entry(k.clone()).and_modify(|o| if held.at < o.at { *o = held }).or_insert(held);
        }
    }
    out
}

/// What `touch` wrote, and what was there before it.
pub struct Touched {
    map: &'static str,
    was: Vec<(String, Option<Value>)>,
    put: Value,
}

/// Changes this app's own file. Failing to must not stop the person.
fn edit(data: &Path, f: impl FnOnce(&mut Map<String, Value>)) {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(path) = folder(data).map(|d| d.join(OWN_FILE)) else { return };
    let now = now_ms();
    let old = read(&path).unwrap_or_default();
    let known = |at: &Value| at.as_i64().is_some_and(|at| (-AHEAD_MS..KEEP_MS).contains(&(now - at)));
    let map = |name: &str| old[name].as_object().cloned().unwrap_or_default();
    let (mut touched, mut mutes) = (map("touched"), map("touched_mute"));
    touched.retain(|_, at| known(at));
    mutes.retain(|_, m| known(&m["at"]));
    let mut all = Map::from_iter([("touched".to_string(), touched.into()), ("touched_mute".to_string(), mutes.into())]);
    f(&mut all);
    all.insert("format".into(), FORMAT.into());
    all.insert("holds".into(), json!({}));
    let _ = fsx::write_atomic(&path, Value::from(all).to_string().as_bytes());
}

/// The person is about to change these: their level, or with `mute` their mute switch, to that.
pub fn touch(data: &Path, keys: impl IntoIterator<Item = String>, mute: Option<bool>) -> Touched {
    let now = now_ms();
    let (map, put) = match mute {
        Some(muted) => ("touched_mute", json!({ "at": now, "muted": muted })),
        None => ("touched", now.into()),
    };
    let mut was = Vec::new();
    edit(data, |all| {
        for k in keys {
            was.push((k.clone(), all[map].as_object_mut().and_then(|m| m.insert(k, put.clone()))));
        }
    });
    Touched { map, was, put }
}

/// The change failed for the keys `failed` names: what was there before `touch` holds again, unless
/// something newer has been written since.
pub fn untouch(data: &Path, t: &Touched, failed: impl Fn(&str) -> bool) {
    if !t.was.iter().any(|(k, _)| failed(k)) {
        return;
    }
    edit(data, |all| {
        let Some(m) = all[t.map].as_object_mut() else { return };
        for (k, was) in t.was.iter().filter(|(k, _)| failed(k)) {
            if m.get(k) == Some(&t.put) {
                match was {
                    Some(v) => m.insert(k.clone(), v.clone()),
                    None => m.remove(k),
                };
            }
        }
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::levels::tests::Dir;

    /// The other app's file: for each key the level and mute from before, and what the other app set.
    pub fn other_holds(data: &Path, holds: &[(&str, (f32, f32), (bool, bool))]) {
        let hold = |l: &(f32, f32), m: &(bool, bool)| json!({ "level": l.0, "set_level": l.1, "muted": m.0, "set_muted": m.1, "at": 1700000000000i64.min(now_ms()) });
        let all: Map<String, Value> = holds.iter().map(|(k, l, m)| (k.to_string(), hold(l, m))).collect();
        let dir = folder(data).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("other-app.json"), json!({ "format": 1, "holds": all, "touched": {} }).to_string()).unwrap();
    }

    pub fn touched(data: &Path) -> Vec<String> {
        let v = read(&folder(data).unwrap().join(OWN_FILE)).unwrap_or_default();
        v["touched"].as_object().map(|t| t.keys().cloned().collect()).unwrap_or_default()
    }

    /// The mute switches the person moved, and how they want them.
    pub fn touched_mute(data: &Path) -> Vec<(String, bool)> {
        let v = read(&folder(data).unwrap().join(OWN_FILE)).unwrap_or_default();
        v["touched_mute"].as_object().map(|t| t.iter().map(|(k, m)| (k.clone(), m["muted"].as_bool().unwrap())).collect()).unwrap_or_default()
    }

    #[test]
    fn a_time_ahead_of_the_clock_says_nothing() {
        let d = Dir::new("note");
        let dir = folder(&d.0).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let (soon, far) = (now_ms() + 30_000, now_ms() + 3_600_000);
        std::fs::write(dir.join(OWN_FILE), json!({"format":1,"holds":{},"touched":{"a":far,"b":soon},"touched_mute":{"a":{"at":far,"muted":true}}}).to_string()).unwrap();
        std::fs::write(dir.join("other-app.json"), json!({"format":1,"holds":{"a":{"level":0.8,"set_level":0.2,"muted":false,"set_muted":true,"at":far}}}).to_string()).unwrap();
        touch(&d.0, ["c".to_string()], None);
        let mut all = touched(&d.0);
        all.sort();
        assert_eq!((all, touched_mute(&d.0).len(), holds(&d.0).len()), (vec!["b".to_string(), "c".to_string()], 0, 0));
    }

    #[test]
    fn a_touch_that_is_taken_back_leaves_what_was_there() {
        let d = Dir::new("note-back");
        let dir = folder(&d.0).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let old = now_ms() - 5000;
        std::fs::write(dir.join(OWN_FILE), json!({"format":1,"holds":{},"touched":{"a":old}}).to_string()).unwrap();
        let t = touch(&d.0, ["a".to_string(), "b".to_string(), "c".to_string()], None);
        untouch(&d.0, &t, |k| k != "c");
        let v = read(&dir.join(OWN_FILE)).unwrap();
        assert_eq!((v["touched"]["a"].as_i64(), v["touched"].get("b")), (Some(old), None));
        assert!(v["touched"]["c"].as_i64().unwrap() > old);
    }

    #[test]
    fn missing_damaged_and_newer_files_say_nothing_and_stop_nothing() {
        let d = Dir::new("pcs-bad");
        assert!(holds(&d.0).is_empty() && touched(&d.0).is_empty());
        other_holds(&d.0, &[("output:x", (0.8, 0.2), (false, false))]);
        let dir = folder(&d.0).unwrap();
        std::fs::write(dir.join("other.json"), "{ half").unwrap();
        std::fs::write(dir.join("newer.json"), r#"{"format":2,"holds":{"output:y":{"level":0.5,"muted":false,"at":1}}}"#).unwrap();
        std::fs::write(dir.join("odd.json"), r#"{"format":1,"holds":{"output:z":7,"output:x":{"level":0.7,"set_level":0.2,"muted":false,"at":5}}}"#).unwrap();
        let h = holds(&d.0);
        assert_eq!((h.len(), h["output:x"].level_before(0.2), h["output:x"].muted), (1, Some(0.7), None), "the older of the two");
        // The own file damaged: written anew. The others' files are never written.
        std::fs::write(dir.join(OWN_FILE), "{ half").unwrap();
        touch(&d.0, ["output:x".to_string()], None);
        assert_eq!(touched(&d.0), ["output:x"]);
        assert_eq!(std::fs::read_to_string(dir.join("other.json")).unwrap(), "{ half");
        // The folder can't be made: nothing happens.
        let d = Dir::new("pcs-file");
        std::fs::write(d.0.join("pc-sound"), "x").unwrap();
        touch(&d.0, ["output:x".to_string()], None);
        assert!(holds(&d.0).is_empty());
    }

    #[test]
    fn old_touches_are_dropped_and_keys_are_as_agreed() {
        let d = Dir::new("pcs-old");
        let path = folder(&d.0).unwrap().join(OWN_FILE);
        touch(&d.0, [], None);
        std::fs::write(&path, r#"{"format":1,"holds":{},"touched":{"output:old":1000},"touched_mute":{"output:old":{"at":1000,"muted":true}}}"#).unwrap();
        touch(&d.0, ["output:new".to_string()], Some(true));
        touch(&d.0, ["output:level".to_string()], None);
        let mut all = touched(&d.0);
        all.sort();
        assert_eq!(all, ["output:level"], "a mute switch says nothing about the level");
        assert_eq!(touched_mute(&d.0), [("output:new".to_string(), true)]);
        assert_eq!(key("{0.0}.{ab}", "").unwrap(), "output:{0.0}.{ab}");
        assert_eq!(key("{0.0}.{ab}", r"C:\Apps\Play.exe").unwrap(), r"program:c:\apps\play.exe|{0.0}.{ab}");
        assert_eq!(key("{0.0}.{ab}", "guarded.exe"), None);
    }
}
