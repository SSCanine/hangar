//! Where each Claude Duet card stands: sent, result pulled, done or hidden, and a few facts to list it
//! by (its title and the chat it is from). One small file, `duet-log.json` in the app data folder:
//! card id (src/lib/duetCore.ts `duetId`) -> fields, every one optional. The prompts themselves stay
//! in the chats, so wiping a chat takes them along.

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;

const FILE: &str = "duet-log.json";
/// The most cards remembered; the ones nothing happened to for longest go first.
const MAX: usize = 2000;
/// Times in ms.
const TIMES: [&str; 5] = ["at", "sent", "pulled", "done", "hidden"];
const TEXTS: [&str; 5] = ["account", "title", "session_id", "chat", "cwd"];
const TEXT_MAX: usize = 400;

pub type Log = Map<String, Value>;

/// Only Hangar itself writes the file, so one lock in this process is enough.
static WRITING: Mutex<()> = Mutex::new(());

fn valid_id(id: &str) -> bool {
    id.len() == 6 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// A field's value as it is kept, or None when it doesn't belong in the log.
fn clean(field: &str, v: &Value) -> Option<Value> {
    if TIMES.contains(&field) {
        v.as_f64().filter(|n| n.is_finite() && *n > 0.0).map(|n| Value::from(n as i64))
    } else if TEXTS.contains(&field) {
        v.as_str().map(|s| Value::from(s.trim().chars().take(TEXT_MAX).collect::<String>()))
    } else {
        None
    }
}

pub fn read(dir: &Path) -> Result<Log, String> {
    let raw = crate::fsx::read_json::<Log>(&dir.join(FILE))?.unwrap_or_default();
    let fields = |v: &Value| Some(Value::Object(v.as_object()?.iter().filter_map(|(k, v)| Some((k.clone(), clean(k, v)?))).collect()));
    Ok(raw.iter().filter(|(id, _)| valid_id(id)).filter_map(|(id, v)| Some((id.clone(), fields(v)?))).collect())
}

fn touched(v: &Value) -> i64 {
    TIMES.iter().filter_map(|t| v[*t].as_i64()).max().unwrap_or(0)
}

/// Sets fields of cards (null takes one away). With `keep`, only fields a card doesn't have yet: for
/// cards found in chats, and for the log from before this file. Returns the whole log.
fn put(dir: &Path, changes: &Log, keep: bool) -> Result<Log, String> {
    let _writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut log = read(dir)?;
    let before = log.clone();
    for (id, change) in changes {
        let Some(change) = change.as_object().filter(|_| valid_id(id)) else { continue };
        let card = log.entry(id.clone()).or_insert_with(|| Value::Object(Map::new()));
        let Some(card) = card.as_object_mut() else { continue };
        for (k, v) in change {
            if v.is_null() && !keep {
                card.remove(k);
            } else if let Some(v) = clean(k, v).filter(|_| !(keep && card.contains_key(k))) {
                card.insert(k.clone(), v);
            }
        }
    }
    log.retain(|_, v| v.as_object().is_some_and(|o| !o.is_empty()));
    if log.len() > MAX {
        let mut ages: Vec<(i64, String)> = log.iter().map(|(id, v)| (touched(v), id.clone())).collect();
        ages.sort();
        for (_, id) in ages.iter().take(log.len() - MAX) {
            log.remove(id);
        }
    }
    if log != before {
        crate::fsx::write_atomic(&dir.join(FILE), &serde_json::to_vec(&log).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    Ok(log)
}

fn dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn duet_log_get(app: tauri::AppHandle) -> Result<Log, String> {
    read(&dir(&app)?)
}

#[tauri::command]
pub fn duet_log_put(app: tauri::AppHandle, changes: Log, keep: bool) -> Result<Log, String> {
    put(&dir(&app)?, &changes, keep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hangar-duet-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn map(v: Value) -> Log {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn marks_come_and_go_and_odd_input_is_left_out() {
        let d = scratch("marks");
        put(&d, &map(json!({"abc123": {"sent": 100.0, "title": " Trip ", "owner": "x"}, "../x": {"sent": 1}, "zzz999": {"sent": "soon"}})), false).unwrap();
        let log = put(&d, &map(json!({"abc123": {"done": 200}})), false).unwrap();
        assert_eq!(log, map(json!({"abc123": {"sent": 100, "title": "Trip", "done": 200}})));
        assert_eq!(read(&d).unwrap(), log);
        assert_eq!(put(&d, &map(json!({"abc123": {"done": null}})), false).unwrap()["abc123"], json!({"sent": 100, "title": "Trip"}));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_was_found_or_kept_before_never_replaces_what_is_there() {
        let d = scratch("keep");
        put(&d, &map(json!({"abc123": {"sent": 500}})), false).unwrap();
        let old = json!({"abc123": {"sent": 400, "pulled": 600, "account": "a@example.com"}, "new456": {"sent": 7}});
        let log = put(&d, &map(old), true).unwrap();
        assert_eq!(log["abc123"], json!({"sent": 500, "pulled": 600, "account": "a@example.com"}));
        assert_eq!(log["new456"]["sent"], 7);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_cards_left_alone_longest_go_first() {
        let d = scratch("trim");
        let many: Log = (0..MAX + 2).map(|i| (format!("{i:06}"), json!({"at": i + 1}))).collect();
        let log = put(&d, &many, false).unwrap();
        assert!(log.len() == MAX && !log.contains_key("000001") && log.contains_key("000002"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
