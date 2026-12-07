//! Color tags on Claude chats, kept in <app data>/chat-colors.json so the Chats view and the
//! phone page show and set the same ones. The file is a flat map: session id (or the job id of
//! a chat that has no session id yet) -> color id. The colors themselves (names, hex) live in
//! src/lib/chatColors.ts and the phone page; this side only knows the seven ids.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use tauri::Manager;

pub const COLORS: [&str; 7] = ["red", "orange", "yellow", "green", "blue", "purple", "pink"];
const FILE: &str = "chat-colors.json";

pub type Colors = BTreeMap<String, String>;

/// Serializes read-modify-write of the file (the desktop and the phone can both set a color).
static LOCK: Mutex<()> = Mutex::new(());

fn key_ok(k: &str) -> bool {
    crate::chats::valid(k)
}

/// The saved colors, or None when nothing was ever saved (the desktop then hands over its own).
pub fn read(dir: &Path) -> Option<Colors> {
    let text = std::fs::read_to_string(dir.join(FILE)).ok()?;
    let map: Colors = serde_json::from_str(&text).ok()?;
    Some(map.into_iter().filter(|(k, v)| key_ok(k) && COLORS.contains(&v.as_str())).collect())
}

fn write(dir: &Path, map: &Colors) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_string_pretty(map).unwrap_or_default()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(FILE)).map_err(|e| e.to_string())
}

/// A chat's color: saved under its session id, or its job id while it has none.
pub fn color_of<'a>(map: &'a Colors, id: &str, session_id: &str) -> Option<&'a str> {
    map.get(session_id).filter(|_| !session_id.is_empty()).or_else(|| map.get(id)).map(String::as_str)
}

/// Sets one chat's color (None takes it off) and returns all saved colors.
pub fn set(dir: &Path, id: &str, session_id: &str, color: Option<&str>) -> Result<Colors, String> {
    if !key_ok(id) || !(session_id.is_empty() || key_ok(session_id)) {
        return Err("Not a chat id".into());
    }
    if let Some(c) = color {
        if !COLORS.contains(&c) {
            return Err(format!("Not one of Hangar's chat colors: {c}"));
        }
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut map = read(dir).unwrap_or_default();
    map.remove(id);
    map.remove(session_id);
    if let Some(c) = color {
        map.insert(if session_id.is_empty() { id } else { session_id }.to_string(), c.to_string());
    }
    write(dir, &map)?;
    Ok(map)
}

/// Takes over colors the desktop saved before this file existed. Only when there is no file yet.
pub fn import(dir: &Path, colors: Colors) -> Result<Colors, String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(have) = read(dir) {
        return Ok(have);
    }
    let map: Colors = colors.into_iter().filter(|(k, v)| key_ok(k) && COLORS.contains(&v.as_str())).collect();
    write(dir, &map)?;
    Ok(map)
}

fn dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn chat_colors_get(app: tauri::AppHandle) -> Result<Option<Colors>, String> {
    Ok(read(&dir(&app)?))
}

#[tauri::command]
pub fn chat_color_set(app: tauri::AppHandle, id: String, session_id: String, color: Option<String>) -> Result<Colors, String> {
    set(&dir(&app)?, &id, &session_id, color.as_deref())
}

#[tauri::command]
pub fn chat_colors_import(app: tauri::AppHandle, colors: Colors) -> Result<Colors, String> {
    import(&dir(&app)?, colors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("hangar-chat-colors-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn set_read_and_take_off() {
        let d = scratch("set");
        assert!(read(&d).is_none(), "nothing saved yet");
        let m = set(&d, "job1", "sess-1", Some("red")).unwrap();
        assert_eq!(m.get("sess-1").map(String::as_str), Some("red"));
        assert_eq!(color_of(&read(&d).unwrap(), "job2", "sess-1"), Some("red"), "same session under another job id");
        assert!(set(&d, "job1", "sess-1", None).unwrap().is_empty());
        assert_eq!(read(&d), Some(Colors::new()), "an emptied file still counts as saved");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_chat_without_a_session_id_keeps_its_color_when_it_gets_one() {
        let d = scratch("late");
        set(&d, "job1", "", Some("blue")).unwrap();
        assert_eq!(color_of(&read(&d).unwrap(), "job1", "sess-1"), Some("blue"));
        let m = set(&d, "job1", "sess-1", Some("green")).unwrap();
        assert_eq!(m.len(), 1, "the job-id entry is replaced, not left behind");
        assert_eq!(m.get("sess-1").map(String::as_str), Some("green"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn refuses_unknown_colors_and_odd_ids() {
        let d = scratch("bad");
        assert!(set(&d, "job1", "sess-1", Some("teal")).is_err());
        assert!(set(&d, "../x", "", Some("red")).is_err());
        assert!(set(&d, "job1", "a b", Some("red")).is_err());
        assert!(read(&d).is_none(), "nothing was written");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn import_only_fills_an_empty_start() {
        let d = scratch("import");
        let mut old = Colors::new();
        old.insert("sess-1".into(), "pink".into());
        old.insert("sess-2".into(), "teal".into());
        let m = import(&d, old.clone()).unwrap();
        assert_eq!(m.len(), 1, "unknown colors are dropped");
        set(&d, "job3", "sess-3", Some("red")).unwrap();
        old.insert("sess-9".into(), "blue".into());
        let again = import(&d, old).unwrap();
        assert!(again.contains_key("sess-3") && !again.contains_key("sess-9"), "a second import changes nothing");
        let _ = std::fs::remove_dir_all(&d);
    }
}
