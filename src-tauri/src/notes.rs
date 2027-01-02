//! Notes: a notepad of sticky notes for ideas that aren't tasks. One JSON file in Hangar's data
//! folder, used by the Notes tab of Tasks, the phone page and `hangar.exe task jot`. A note's first line is its title.
//! Deleting a note only marks it deleted; it stays restorable from Deleted notes.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub const COLORS: [&str; 10] = ["", "gold", "orange", "red", "pink", "purple", "blue", "teal", "green", "gray"];
pub const PRIORITIES: [&str; 3] = ["high", "normal", "low"];
/// Card size on the board: small, medium, large (two columns, taller), wide (the whole row).
pub const SIZES: [&str; 4] = ["s", "m", "l", "w"];
const MAX_TEXT: usize = 100_000;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub project: String,
    /// high, normal or low. Notes saved before priorities existed read as normal.
    #[serde(default = "normal")]
    pub priority: String,
    /// s, m, l or w. Notes saved before sizes existed read as m.
    #[serde(default = "medium")]
    pub size: String,
    pub created: String,
    pub updated: String,
    /// When it was deleted; None while it is on the notepad.
    #[serde(default)]
    pub deleted: Option<String>,
}

/// What a save changed. `conflict`: the note's text had changed elsewhere since the writer last
/// saw it, so the writer's text was kept as a new note (`note`) instead of overwriting.
#[derive(Serialize, Debug)]
pub struct Saved {
    #[serde(flatten)]
    pub note: Note,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub conflict: bool,
}

#[derive(Deserialize, Default, Debug)]
pub struct Fields {
    pub text: Option<String>,
    pub color: Option<String>,
    pub pinned: Option<bool>,
    pub project: Option<String>,
    pub priority: Option<String>,
    pub size: Option<String>,
    /// The `updated` stamp the writer started from.
    pub base: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    notes: Vec<Note>,
}

pub struct Notes {
    file: PathBuf,
    lock: Mutex<()>,
}

static STORE: OnceLock<Notes> = OnceLock::new();

/// Sets where notes are kept (Hangar's data folder). Call once at startup.
pub fn init(dir: PathBuf) {
    let _ = STORE.set(Notes::new(dir.join("notes.json")));
}

pub fn store() -> Result<&'static Notes, String> {
    STORE.get().ok_or_else(|| "Notes aren't ready yet.".to_string())
}

pub(crate) fn now() -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    iso_utc(ms)
}

/// Epoch milliseconds as `2026-12-07T01:30:05.123Z`.
pub(crate) fn iso_utc(ms: i64) -> String {
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let (h, mi, s, milli) = (rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{milli:03}Z")
}

fn new_id() -> String {
    let mut b = [0u8; 5];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn check(f: &Fields) -> Result<(), String> {
    if f.text.as_ref().is_some_and(|t| t.len() > MAX_TEXT) {
        return Err(format!("A note can hold up to {MAX_TEXT} characters."));
    }
    if f.color.as_ref().is_some_and(|c| !COLORS.contains(&c.as_str())) {
        return Err("Unknown color.".into());
    }
    if f.priority.as_ref().is_some_and(|p| !PRIORITIES.contains(&p.as_str())) {
        return Err("Priority must be high, normal or low.".into());
    }
    if f.size.as_ref().is_some_and(|s| !SIZES.contains(&s.as_str())) {
        return Err("Unknown card size.".into());
    }
    Ok(())
}

fn normal() -> String {
    "normal".into()
}

fn medium() -> String {
    "m".into()
}

impl Notes {
    pub fn new(file: PathBuf) -> Self {
        Notes { file, lock: Mutex::new(()) }
    }

    fn load(&self) -> Result<File, String> {
        match std::fs::read_to_string(&self.file) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| format!("notes.json is damaged: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(File::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, f: &File) -> Result<(), String> {
        if let Some(d) = self.file.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let bytes = serde_json::to_vec_pretty(f).map_err(|e| e.to_string())?;
        if self.file.exists() {
            let _ = std::fs::copy(&self.file, self.file.with_extension("json.bak"));
        }
        crate::fsx::write_atomic(&self.file, &bytes).map_err(|e| e.to_string())
    }

    fn edit<T>(&self, f: impl FnOnce(&mut File) -> Result<T, String>) -> Result<T, String> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        // `hangar.exe task jot` writes this file too, from another process.
        let _l = crate::tasks::FileLock::take(&self.file);
        let mut file = self.load()?;
        let out = f(&mut file)?;
        self.save(&file)?;
        Ok(out)
    }

    pub fn list(&self) -> Result<Vec<Note>, String> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self.load()?.notes)
    }

    pub fn add(&self, f: Fields) -> Result<Note, String> {
        check(&f)?;
        self.edit(|file| {
            let t = now();
            let n = Note {
                id: new_id(),
                text: f.text.unwrap_or_default(),
                color: f.color.unwrap_or_default(),
                pinned: f.pinned.unwrap_or(false),
                project: f.project.unwrap_or_default().trim().to_string(),
                priority: f.priority.unwrap_or_else(normal),
                size: f.size.unwrap_or_else(medium),
                created: t.clone(),
                updated: t,
                deleted: None,
            };
            file.notes.push(n.clone());
            Ok(n)
        })
    }

    pub fn update(&self, id: &str, f: Fields) -> Result<Saved, String> {
        check(&f)?;
        self.edit(|file| {
            let i = file.notes.iter().position(|n| n.id == id).ok_or("No such note.")?;
            let n = &file.notes[i];
            if let (Some(base), Some(text)) = (&f.base, &f.text) {
                if *base != n.updated && *text != n.text {
                    let t = now();
                    let copy = Note {
                        id: new_id(),
                        text: text.clone(),
                        color: n.color.clone(),
                        pinned: false,
                        project: n.project.clone(),
                        priority: n.priority.clone(),
                        size: n.size.clone(),
                        created: t.clone(),
                        updated: t,
                        deleted: None,
                    };
                    file.notes.push(copy.clone());
                    return Ok(Saved { note: copy, conflict: true });
                }
            }
            let n = &mut file.notes[i];
            let before = n.clone();
            if let Some(v) = f.text {
                n.text = v;
            }
            if let Some(v) = f.color {
                n.color = v;
            }
            if let Some(v) = f.pinned {
                n.pinned = v;
            }
            if let Some(v) = f.project {
                n.project = v.trim().to_string();
            }
            if let Some(v) = f.priority {
                n.priority = v;
            }
            if let Some(v) = f.size {
                n.size = v;
            }
            if *n != before {
                n.updated = now();
            }
            Ok(Saved { note: n.clone(), conflict: false })
        })
    }

    pub fn set_deleted(&self, id: &str, deleted: bool) -> Result<Note, String> {
        self.edit(|file| {
            let n = file.notes.iter_mut().find(|n| n.id == id).ok_or("No such note.")?;
            n.deleted = deleted.then(now);
            if !deleted {
                n.updated = now();
            }
            Ok(n.clone())
        })
    }
}

#[tauri::command]
pub fn notes_list() -> Result<Vec<Note>, String> {
    store()?.list()
}

#[tauri::command]
pub fn notes_add(fields: Fields) -> Result<Note, String> {
    store()?.add(fields)
}

#[tauri::command]
pub fn notes_update(id: String, fields: Fields) -> Result<Saved, String> {
    store()?.update(&id, fields)
}

#[tauri::command]
pub fn notes_delete(id: String, deleted: bool) -> Result<Note, String> {
    store()?.set_deleted(&id, deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> Notes {
        let d = std::env::temp_dir().join(format!("hangar-notes-{}-{}", std::process::id(), new_id()));
        Notes::new(d.join("notes.json"))
    }

    #[test]
    fn dates_are_iso_utc() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_utc(1_796_604_605_123), "2026-12-07T00:50:05.123Z");
        assert_eq!(iso_utc(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn add_edit_delete_restore() {
        let s = temp();
        let n = s.add(Fields { text: Some("Idea\nmore".into()), color: Some("blue".into()), ..Default::default() }).unwrap();
        let m = s.update(&n.id, Fields { text: Some("Idea!".into()), pinned: Some(true), base: Some(n.updated.clone()), ..Default::default() }).unwrap();
        assert!(!m.conflict);
        assert_eq!(m.note.text, "Idea!");
        assert!(m.note.pinned);
        assert!(s.set_deleted(&n.id, true).unwrap().deleted.is_some());
        assert_eq!(s.list().unwrap().len(), 1, "a deleted note is kept");
        assert!(s.set_deleted(&n.id, false).unwrap().deleted.is_none());
        assert!(s.update(&n.id, Fields { color: Some("neon".into()), ..Default::default() }).is_err());
        assert_eq!((n.priority.as_str(), n.size.as_str()), ("normal", "m"));
        let m = s.update(&n.id, Fields { priority: Some("high".into()), size: Some("w".into()), color: Some("teal".into()), ..Default::default() }).unwrap().note;
        assert_eq!((m.priority.as_str(), m.size.as_str(), m.color.as_str()), ("high", "w", "teal"));
        assert!(s.update(&n.id, Fields { priority: Some("urgent".into()), ..Default::default() }).is_err());
        assert!(s.update(&n.id, Fields { size: Some("huge".into()), ..Default::default() }).is_err());
        assert!(s.update("nope", Fields::default()).is_err());
    }

    #[test]
    fn a_stale_edit_never_overwrites_newer_text() {
        let s = temp();
        let n = s.add(Fields { text: Some("shopping".into()), ..Default::default() }).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let newer = s.update(&n.id, Fields { text: Some("shopping: eggs".into()), base: Some(n.updated.clone()), ..Default::default() }).unwrap();
        assert!(!newer.conflict);
        // Another device still has the first version.
        let r = s.update(&n.id, Fields { text: Some("shopping: bread".into()), base: Some(n.updated.clone()), ..Default::default() }).unwrap();
        assert!(r.conflict);
        let all = s.list().unwrap();
        assert_eq!(all.iter().find(|x| x.id == n.id).unwrap().text, "shopping: eggs");
        assert!(all.iter().any(|x| x.text == "shopping: bread" && x.id != n.id));
    }
}
