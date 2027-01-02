//! Pictures on Claude chats: a small picture you give one chat, or every chat of a project
//! folder, shown on its row in Chats and on the board. The page shrinks the picture you pick
//! and hands the bytes over; they are kept in <app data>/chat-thumbs/ and listed in
//! chat-thumbs.json. Your original file is never touched. A picture that is replaced or taken
//! off goes to the Recycle Bin.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;

const FILE: &str = "chat-thumbs.json";
const FOLDER: &str = "chat-thumbs";
/// The page sends a 512 px JPEG (well under 200 KB); anything much bigger is not one of those.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_KEY: usize = 400;

/// What is saved: key -> file name inside `chat-thumbs/`.
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq)]
pub struct Saved {
    /// Session id (or job id while a chat has none) -> file name.
    #[serde(default)]
    chats: BTreeMap<String, String>,
    /// Project folder key (see `project_key`) -> file name.
    #[serde(default)]
    projects: BTreeMap<String, String>,
}

/// What the page gets: the same keys, each with the picture's full path.
#[derive(Serialize, Default, Debug, Clone, PartialEq)]
pub struct Thumbs {
    pub chats: BTreeMap<String, String>,
    pub projects: BTreeMap<String, String>,
}

/// Serializes read-modify-write of the list.
static LOCK: Mutex<()> = Mutex::new(());

/// A project folder as a key: forward slashes, lower case, no trailing slash, so the same
/// folder typed two ways is one project. (The page builds its keys the same way.)
pub fn project_key(cwd: &str) -> String {
    cwd.trim().replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// Only names this file made itself: 8 hex characters and `.jpg` or `.png`.
fn file_ok(name: &str) -> bool {
    match name.rsplit_once('.') {
        Some((stem, ext)) => stem.len() == 8 && stem.bytes().all(|b| b.is_ascii_hexdigit()) && matches!(ext, "jpg" | "png"),
        None => false,
    }
}

fn load(dir: &Path) -> Result<Saved, String> {
    let mut s: Saved = crate::fsx::read_json(&dir.join(FILE))?.unwrap_or_default();
    s.chats.retain(|k, v| crate::chats::metadata_id(k) && file_ok(v));
    s.projects.retain(|k, v| !k.is_empty() && k.len() <= MAX_KEY && file_ok(v));
    Ok(s)
}

fn store(dir: &Path, s: &Saved) -> Result<(), String> {
    crate::fsx::write_atomic(&dir.join(FILE), serde_json::to_string_pretty(s).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())
}

fn with_paths(dir: &Path, s: &Saved) -> Thumbs {
    let folder = dir.join(FOLDER);
    let full = |m: &BTreeMap<String, String>| m.iter().filter(|(_, f)| folder.join(f).is_file()).map(|(k, f)| (k.clone(), folder.join(f).to_string_lossy().into_owned())).collect();
    Thumbs { chats: full(&s.chats), projects: full(&s.projects) }
}

pub fn read(dir: &Path) -> Thumbs {
    with_paths(dir, &saved(dir))
}

/// The saved list as it is (file names), for the phone page's chat list.
pub fn saved(dir: &Path) -> Saved {
    load(dir).unwrap_or_default()
}

impl Saved {
    pub fn is_empty(&self) -> bool {
        self.chats.is_empty() && self.projects.is_empty()
    }

    /// The picture file a chat shows: its own (by session id, else job id), else its project folder's.
    pub fn name_of(&self, id: &str, session_id: &str, cwd: &str) -> Option<&str> {
        let own = self.chats.get(session_id).filter(|_| !session_id.is_empty()).or_else(|| self.chats.get(id));
        own.or_else(|| self.projects.get(&project_key(cwd)).filter(|_| !cwd.trim().is_empty())).map(String::as_str)
    }
}

/// Where a picture file of that name is, if it is one of Hangar's own and still there.
pub fn path_of(dir: &Path, name: &str) -> Option<PathBuf> {
    let p = dir.join(FOLDER).join(name);
    (file_ok(name) && p.is_file()).then_some(p)
}

/// JPEG or PNG, by the first bytes.
fn kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("png")
    } else {
        None
    }
}

fn new_name(folder: &Path, ext: &str) -> Result<PathBuf, String> {
    for _ in 0..5 {
        let mut id = [0u8; 4];
        getrandom::fill(&mut id).map_err(|e| e.to_string())?;
        let name: String = id.iter().map(|b| format!("{b:02x}")).collect();
        let p = folder.join(format!("{name}.{ext}"));
        if !p.exists() {
            return Ok(p);
        }
    }
    Err("Couldn't find a free name for the picture.".into())
}

/// Sets (`bytes` given) or takes off (None) the picture of one chat or one project folder.
/// `remove` is what happens to the picture file that is no longer used (the Recycle Bin in the app).
pub fn set_with(dir: &Path, scope: &str, key: &str, bytes: Option<&[u8]>, remove: impl Fn(&Path)) -> Result<Thumbs, String> {
    let key = match scope {
        "chat" if crate::chats::metadata_id(key) => key.to_string(),
        "project" => {
            let k = project_key(key);
            if k.is_empty() || k.len() > MAX_KEY {
                return Err("Not a project folder.".into());
            }
            k
        }
        _ => return Err("Not a chat or a project folder.".into()),
    };
    let ext = match bytes {
        Some(b) if b.is_empty() || b.len() > MAX_BYTES => return Err("That picture is too big.".into()),
        Some(b) => Some(kind(b).ok_or("That isn't a JPEG or PNG picture.")?),
        None => None,
    };
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let folder = dir.join(FOLDER);
    let mut s = load(dir)?;
    let map = if scope == "chat" { &mut s.chats } else { &mut s.projects };
    let old = map.remove(&key);
    if let (Some(b), Some(ext)) = (bytes, ext) {
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let path = new_name(&folder, ext)?;
        std::fs::write(&path, b).map_err(|e| format!("Couldn't save the picture: {e}"))?;
        map.insert(key, path.file_name().unwrap_or_default().to_string_lossy().into_owned());
    }
    store(dir, &s)?;
    if let Some(old) = old {
        // Only when nothing else still shows it.
        if !s.chats.values().chain(s.projects.values()).any(|f| *f == old) && folder.join(&old).is_file() {
            remove(&folder.join(&old));
        }
    }
    Ok(with_paths(dir, &s))
}

/// A chat that goes on under a new id keeps its picture.
pub fn move_chat(dir: &Path, from: &[String], to: &str) -> Result<Thumbs, String> {
    if !crate::chats::metadata_id(to) {
        return Err("Not a chat.".into());
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = load(dir)?;
    if let Some(key) = from.iter().find(|k| *k != to && s.chats.contains_key(*k)) {
        if let Some(file) = s.chats.remove(key) {
            s.chats.entry(to.to_string()).or_insert(file);
            store(dir, &s)?;
        }
    }
    Ok(with_paths(dir, &s))
}

pub fn set(dir: &Path, scope: &str, key: &str, bytes: Option<&[u8]>) -> Result<Thumbs, String> {
    set_with(dir, scope, key, bytes, |p| {
        let _ = trash::delete(p); // left in place if the Recycle Bin refuses; never hard-deleted
    })
}

fn dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn chat_thumbs_get(app: tauri::AppHandle) -> Result<Thumbs, String> {
    Ok(read(&dir(&app)?))
}

/// `data` is the shrunken picture as base64; None takes the picture off.
#[tauri::command]
pub async fn chat_thumb_set(app: tauri::AppHandle, scope: String, key: String, data: Option<String>) -> Result<Thumbs, String> {
    use base64::Engine;
    let dir = dir(&app)?;
    let bytes = match data {
        Some(d) => Some(base64::engine::general_purpose::STANDARD.decode(d.as_bytes()).map_err(|e| e.to_string())?),
        None => None,
    };
    tauri::async_runtime::spawn_blocking(move || set(&dir, &scope, &key, bytes.as_deref())).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn chat_thumb_move(app: tauri::AppHandle, from: Vec<String>, to: String) -> Result<Thumbs, String> {
    move_chat(&dir(&app)?, &from, &to)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JPG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 9];

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hangar-chat-thumbs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// Test stand-in for the Recycle Bin: the file is moved aside, never deleted.
    fn aside(p: &Path) {
        let _ = std::fs::rename(p, p.with_extension("gone"));
    }

    #[test]
    fn set_replace_and_take_off() {
        let d = scratch("set");
        assert_eq!(read(&d), Thumbs::default());
        let t = set_with(&d, "chat", "sess-1", Some(JPG), aside).unwrap();
        let first = PathBuf::from(&t.chats["sess-1"]);
        assert_eq!(std::fs::read(&first).unwrap(), JPG);
        assert_eq!(first.parent().unwrap(), d.join(FOLDER));
        assert_eq!(first.extension().unwrap(), "jpg");
        // A new picture gets a new file; the old one is moved out, not left listed.
        let t = set_with(&d, "chat", "sess-1", Some(PNG), aside).unwrap();
        let second = PathBuf::from(&t.chats["sess-1"]);
        assert_ne!(first, second);
        assert_eq!(second.extension().unwrap(), "png");
        assert!(!first.exists() && first.with_extension("gone").exists());
        assert_eq!(read(&d), t);
        let t = set_with(&d, "chat", "sess-1", None, aside).unwrap();
        assert!(t.chats.is_empty() && !second.exists());
    }

    #[test]
    fn project_pictures_go_by_folder_however_it_is_typed() {
        let d = scratch("proj");
        let t = set_with(&d, "project", r"D:\Work\Game\", Some(JPG), aside).unwrap();
        assert_eq!(t.projects.keys().collect::<Vec<_>>(), ["d:/work/game"]);
        let t = set_with(&d, "project", "d:/work/game", None, aside).unwrap();
        assert!(t.projects.is_empty());
    }

    #[test]
    fn a_chat_shows_its_own_picture_before_its_projects() {
        let d = scratch("nameof");
        set_with(&d, "chat", "sess-1", Some(JPG), aside).unwrap();
        set_with(&d, "project", "D:/Work/Game", Some(PNG), aside).unwrap();
        let s = saved(&d);
        let own = s.name_of("job1", "sess-1", "D:/Work/Game").unwrap().to_string();
        let proj = s.name_of("job2", "sess-2", r"d:\work\game\").unwrap().to_string();
        assert!(own.ends_with(".jpg") && proj.ends_with(".png"));
        assert_eq!(s.name_of("job3", "", ""), None);
        assert_eq!(std::fs::read(path_of(&d, &own).unwrap()).unwrap(), JPG);
        for bad in ["../chat-thumbs.json", "nope.jpg", "0a1b2c3d.exe", ""] {
            assert!(path_of(&d, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_chat_under_a_new_id_keeps_its_picture() {
        let d = scratch("move");
        let t = set_with(&d, "chat", "job-1", Some(JPG), aside).unwrap();
        let moved = move_chat(&d, &["sess-1".into(), "job-1".into()], "sess-2").unwrap();
        assert_eq!(moved.chats.keys().collect::<Vec<_>>(), ["sess-2"]);
        assert_eq!(moved.chats["sess-2"], t.chats["job-1"]);
        assert_eq!(move_chat(&d, &["sess-9".into()], "sess-3").unwrap(), moved);
        assert!(move_chat(&d, &["sess-2".into()], "../x").is_err());
    }

    #[test]
    fn refuses_what_is_not_a_small_picture_or_a_real_key() {
        let d = scratch("bad");
        assert!(set_with(&d, "chat", "sess-1", Some(b"GIF89a"), aside).is_err());
        assert!(set_with(&d, "chat", "sess-1", Some(&[]), aside).is_err());
        let mut big = JPG.to_vec();
        big.resize(MAX_BYTES + 1, 0);
        assert!(set_with(&d, "chat", "sess-1", Some(&big), aside).is_err());
        assert!(set_with(&d, "chat", "../x", Some(JPG), aside).is_err());
        assert!(set_with(&d, "project", "  ", Some(JPG), aside).is_err());
        assert!(set_with(&d, "folder", "sess-1", Some(JPG), aside).is_err());
        assert_eq!(read(&d), Thumbs::default());
    }

    #[test]
    fn a_list_edited_by_hand_cannot_point_outside_the_folder() {
        let d = scratch("hand");
        std::fs::create_dir_all(d.join(FOLDER)).unwrap();
        std::fs::write(d.join("secret.jpg"), JPG).unwrap();
        std::fs::write(d.join(FILE), r#"{"chats":{"sess-1":"../secret.jpg","sess-2":"0a1b2c3d.jpg"},"projects":{}}"#).unwrap();
        assert_eq!(read(&d), Thumbs::default(), "one name is refused, the other has no file");
        std::fs::write(d.join(FOLDER).join("0a1b2c3d.jpg"), JPG).unwrap();
        assert_eq!(read(&d).chats.keys().collect::<Vec<_>>(), ["sess-2"]);
    }
}
