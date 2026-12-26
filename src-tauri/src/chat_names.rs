//! Names you give Claude chats in Hangar, kept in <app data>/chat-names.json so the Chats view and
//! the phone page show the same ones. Claude Code has no way to rename a session from outside
//! it, so this is Hangar's own label: session id (or the job id of a chat that has no session id
//! yet) -> name. A chat that is picked back up as a new session is started under this name.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use tauri::Manager;

const FILE: &str = "chat-names.json";
const MAX_CHARS: usize = 80;

pub type Names = BTreeMap<String, String>;

static LOCK: Mutex<()> = Mutex::new(());

/// One line, no control characters, at most 80 characters. Empty means "no name of its own".
pub fn tidy(name: &str) -> String {
    let one_line: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    one_line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_CHARS).collect::<String>().trim().to_string()
}

fn load(dir: &Path) -> Result<Names, String> {
    let map: Names = crate::fsx::read_json(&dir.join(FILE))?.unwrap_or_default();
    Ok(map.into_iter().filter(|(k, v)| crate::chats::metadata_id(k) && !v.is_empty()).collect())
}

/// The saved names to show; none when they can't be read right now.
pub fn read(dir: &Path) -> Names {
    load(dir).unwrap_or_default()
}

/// A chat's own name, when it was renamed: saved under its session id, or its job id while it has none.
pub fn name_of<'a>(map: &'a Names, id: &str, session_id: &str) -> Option<&'a str> {
    map.get(session_id).filter(|_| !session_id.is_empty()).or_else(|| map.get(id)).map(String::as_str)
}

/// Renames one chat (an empty name gives it back the name Claude Code has for it) and returns all saved names.
pub fn set(dir: &Path, id: &str, session_id: &str, name: &str) -> Result<Names, String> {
    if !crate::chats::metadata_id(id) || !(session_id.is_empty() || crate::chats::metadata_id(session_id)) {
        return Err("Not a chat id".into());
    }
    let name = tidy(name);
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut map = load(dir)?;
    map.remove(id);
    map.remove(session_id);
    if !name.is_empty() {
        map.insert(if session_id.is_empty() { id } else { session_id }.to_string(), name);
    }
    crate::fsx::write_atomic(&dir.join(FILE), serde_json::to_string_pretty(&map).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())?;
    Ok(map)
}

fn dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn chat_names_get(app: tauri::AppHandle) -> Result<Names, String> {
    load(&dir(&app)?)
}

#[tauri::command]
pub fn chat_name_set(app: tauri::AppHandle, id: String, session_id: String, name: String) -> Result<Names, String> {
    set(&dir(&app)?, &id, &session_id, &name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("hangar-chat-names-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn rename_read_and_reset() {
        let d = scratch("set");
        assert!(read(&d).is_empty());
        set(&d, "job1", "sess-1", "  Garden   planner\n fix ").unwrap();
        let m = read(&d);
        assert_eq!(name_of(&m, "job1", "sess-1"), Some("Garden planner fix"), "tidied to one line");
        assert_eq!(name_of(&m, "job2", "sess-1"), Some("Garden planner fix"), "same session under another job id");
        assert_eq!(name_of(&m, "job3", "sess-3"), None);
        assert!(set(&d, "job1", "sess-1", "   ").unwrap().is_empty(), "an empty name takes the rename off");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_chat_without_a_session_id_keeps_its_name_when_it_gets_one() {
        let d = scratch("late");
        set(&d, "job1", "", "Early").unwrap();
        assert_eq!(name_of(&read(&d), "job1", "sess-1"), Some("Early"));
        let m = set(&d, "job1", "sess-1", "Later").unwrap();
        assert_eq!(m.len(), 1, "the job-id entry is replaced, not left behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn long_names_are_cut_and_odd_ids_refused() {
        let d = scratch("bad");
        let m = set(&d, "job1", "sess-1", &"x".repeat(300)).unwrap();
        assert_eq!(m["sess-1"].chars().count(), 80);
        assert!(set(&d, "../x", "", "name").is_err());
        assert!(set(&d, "job1", "a b", "name").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_damaged_file_is_kept_aside_not_saved_over() {
        let d = std::env::temp_dir().join(format!("hangar-names-damaged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let half = b"{\"sess-1\": \"Alpha\", \"sess-2\": \"Beta";
        std::fs::write(d.join(FILE), half).unwrap();
        set(&d, "job3", "sess-3", "New").unwrap();
        let kept: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".broken-")).collect();
        assert_eq!(kept.len(), 1, "the damaged names are kept to recover by hand");
        assert_eq!(std::fs::read(d.join(&kept[0])).unwrap(), half);
        assert_eq!(read(&d).len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
