//! Which project a Claude chat belongs to. Nearly every chat is started in the workspace root,
//! so the folder says nothing. Instead the chat's transcript is read for the project folders
//! Claude actually worked in (file reads, edits, commands): the project whose folder comes up
//! clearly most often is the chat's project. The answer is kept in <app data>/chat-projects.json
//! and worked out again only when the transcript has grown a good deal. You can also pick a
//! project by hand (Chats > right-click > Project); that is never overwritten.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::Mutex;
use tauri::Manager;

const FILE: &str = "chat-projects.json";
/// A project needs at least this many mentions in Claude's own actions...
const MIN_HITS: u64 = 8;
/// ...and half again as many as the runner-up (top * 2 >= second * 3).
const LEAD: (u64, u64) = (2, 3);

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Project {
    pub name: String,
    pub group: String,
    pub path: String,
}

/// What is saved per chat (key: session id).
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
struct Entry {
    /// Project name; empty = none.
    #[serde(default)]
    project: String,
    /// Transcript size when it was worked out.
    #[serde(default)]
    size: u64,
    /// Picked by hand: never worked out again.
    #[serde(default)]
    manual: bool,
}

type Saved = BTreeMap<String, Entry>;

/// What the page gets per chat.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Assigned {
    pub name: String,
    pub group: String,
    pub path: String,
    pub manual: bool,
}

#[derive(Deserialize)]
pub struct ChatRef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub cwd: String,
}

/// Serializes the whole read, work out, write round, so two refreshes never scan the same transcripts twice.
static LOCK: Mutex<()> = Mutex::new(());

/// A folder as it is compared: forward slashes, lower case, no trailing slash.
fn norm(path: &str) -> String {
    path.trim().replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// The projects of the Projects tab that have a folder (archives left out).
pub fn projects_from(index: &serde_json::Value) -> Vec<Project> {
    let mut out = Vec::new();
    for g in index["groups"].as_array().into_iter().flatten() {
        let group = g["name"].as_str().unwrap_or("").to_string();
        for p in g["projects"].as_array().into_iter().flatten() {
            let (name, path) = (p["name"].as_str().unwrap_or("").trim(), p["path"].as_str().unwrap_or("").trim());
            // A real folder path only: "D:\..." (some old entries lost their slashes).
            if name.is_empty() || name.starts_with("Archive") || !norm(path).contains(":/") {
                continue;
            }
            out.push(Project { name: name.to_string(), group: group.clone(), path: path.to_string() });
        }
    }
    out
}

fn projects() -> Vec<Project> {
    crate::system::projects_get().map(|v| projects_from(&v)).unwrap_or_default()
}

/// The project a folder is inside of (the deepest one), if any.
fn project_of_folder<'a>(projects: &'a [Project], cwd: &str) -> Option<&'a Project> {
    let c = norm(cwd);
    projects
        .iter()
        .filter(|p| {
            let k = norm(&p.path);
            c == k || c.starts_with(&format!("{k}/"))
        })
        .max_by_key(|p| p.path.len())
}

/// Counts, per project, how often its folder shows up in the lines where Claude used a tool.
pub fn count(lines: impl Iterator<Item = String>, projects: &[Project]) -> Vec<u64> {
    let keys: Vec<String> = projects.iter().map(|p| norm(&p.path)).collect();
    let mut hits = vec![0u64; keys.len()];
    for line in lines {
        if !line.contains("\"tool_use\"") {
            continue;
        }
        // Paths sit in JSON, so a backslash is written twice (four times inside a nested string).
        let l = line.to_lowercase().replace("\\\\\\\\", "/").replace("\\\\", "/").replace('\\', "/");
        if !l.contains(":/") {
            continue;
        }
        for (i, k) in keys.iter().enumerate() {
            let mut from = 0;
            while let Some(at) = l[from..].find(k.as_str()) {
                let end = from + at + k.len();
                // The folder itself or something inside it, not a longer name that starts the same.
                if matches!(l.as_bytes().get(end), None | Some(b'/' | b'"' | b' ' | b'\'')) {
                    hits[i] += 1;
                }
                from = end;
            }
        }
    }
    // A mention of a project nested in another counted for both: take it off the outer one.
    let nested: Vec<u64> = keys
        .iter()
        .map(|k| keys.iter().zip(&hits).filter(|(k2, _)| k2.starts_with(&format!("{k}/"))).map(|(_, h)| *h).sum())
        .collect();
    hits.iter().zip(nested).map(|(h, n)| h.saturating_sub(n)).collect()
}

/// The clear winner, if there is one.
pub fn winner(hits: &[u64]) -> Option<usize> {
    let (mut top, mut second) = ((0usize, 0u64), 0u64);
    for (i, &h) in hits.iter().enumerate() {
        if h > top.1 {
            second = top.1;
            top = (i, h);
        } else if h > second {
            second = h;
        }
    }
    (top.1 >= MIN_HITS && top.1 * LEAD.0 >= second * LEAD.1).then_some(top.0)
}

fn detect(transcript: &Path, projects: &[Project]) -> String {
    let Ok(f) = std::fs::File::open(transcript) else { return String::new() };
    // Transcripts can hold broken UTF-8 where a long line was cut: read bytes, convert loosely.
    let lines = BufReader::with_capacity(1 << 20, f).split(b'\n').map_while(Result::ok).map(|b| String::from_utf8_lossy(&b).into_owned());
    winner(&count(lines, projects)).map(|i| projects[i].name.clone()).unwrap_or_default()
}

fn load(dir: &Path) -> Result<Saved, String> {
    let s: Saved = crate::fsx::read_json(&dir.join(FILE))?.unwrap_or_default();
    Ok(s.into_iter().filter(|(k, _)| crate::chats::metadata_id(k)).collect())
}

fn store(dir: &Path, s: &Saved) -> Result<(), String> {
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    crate::fsx::write_atomic(&dir.join(FILE), text.as_bytes()).map_err(|e| format!("Couldn't save chat projects: {e}"))
}

/// Worth reading the transcript again: it grew by a quarter and at least 256 KB.
fn stale(e: &Entry, size: u64) -> bool {
    !e.manual && size >= e.size + e.size / 4 + 256 * 1024
}

fn assigned(projects: &[Project], name: &str, manual: bool) -> Option<Assigned> {
    let p = projects.iter().find(|p| p.name == name)?;
    Some(Assigned { name: p.name.clone(), group: p.group.clone(), path: p.path.clone(), manual })
}

/// Each chat's project (key: session id, or the job id of a chat without one). Chats with none are left out.
pub fn resolve(dir: &Path, chats: &[ChatRef], projects: &[Project], transcript: impl Fn(&str, &str) -> Option<std::path::PathBuf>) -> BTreeMap<String, Assigned> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Not readable right now: worked out afresh for this answer, but never saved over the file.
    let (mut saved, readable) = load(dir).map_or_else(|_| (Saved::default(), false), |s| (s, true));
    let (mut out, mut changed) = (BTreeMap::new(), false);
    for c in chats {
        let key = if c.session_id.is_empty() { &c.id } else { &c.session_id };
        if !crate::chats::metadata_id(key) {
            continue;
        }
        if let Some(e) = saved.get(key).filter(|e| e.manual) {
            if let Some(a) = assigned(projects, &e.project, true) {
                out.insert(key.clone(), a);
            }
            continue;
        }
        // Started inside a project's own folder: that is its project.
        if let Some(p) = project_of_folder(projects, &c.cwd) {
            out.insert(key.clone(), Assigned { name: p.name.clone(), group: p.group.clone(), path: p.path.clone(), manual: false });
            continue;
        }
        if let Some(path) = transcript(&c.session_id, &c.cwd) {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if saved.get(key).is_none_or(|e| stale(e, size)) {
                saved.insert(key.clone(), Entry { project: detect(&path, projects), size, manual: false });
                changed = true;
            }
        }
        if let Some(a) = saved.get(key).and_then(|e| assigned(projects, &e.project, false)) {
            out.insert(key.clone(), a);
        }
    }
    if changed && readable {
        let _ = store(dir, &saved);
    }
    out
}

/// Picks a chat's project by hand (`Some("")` = none), or hands it back to the automatic pick (`None`).
pub fn set(dir: &Path, key: &str, project: Option<&str>) -> Result<(), String> {
    if !crate::chats::metadata_id(key) {
        return Err("Not a chat id".into());
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut saved = load(dir)?;
    match project {
        Some(name) => {
            saved.insert(key.to_string(), Entry { project: name.chars().take(120).collect(), size: 0, manual: true });
        }
        None => {
            saved.remove(key);
        }
    }
    store(dir, &saved)
}

/// For the phone page: a chat's project as last worked out (nothing is read or worked out here).
pub fn known(dir: &Path, projects: &[Project], id: &str, session_id: &str, cwd: &str) -> Option<Project> {
    if let Some(p) = project_of_folder(projects, cwd) {
        return Some(p.clone());
    }
    let saved = load(dir).unwrap_or_default();
    let e = saved.get(session_id).filter(|_| !session_id.is_empty()).or_else(|| saved.get(id))?;
    projects.iter().find(|p| p.name == e.project).cloned()
}

/// `known` for many chats: the lists are read once.
pub fn lookup(dir: &Path) -> impl Fn(&str, &str, &str) -> Option<Project> {
    let (projects, saved) = (projects(), load(dir).unwrap_or_default());
    move |id, session_id, cwd| {
        if let Some(p) = project_of_folder(&projects, cwd) {
            return Some(p.clone());
        }
        let e = [session_id, id].into_iter().filter(|k| !k.is_empty()).find_map(|k| saved.get(k))?;
        projects.iter().find(|p| p.name == e.project).cloned()
    }
}

pub fn all_projects() -> Vec<Project> {
    projects()
}

fn data_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn chat_projects_get(app: tauri::AppHandle, chats: Vec<ChatRef>) -> Result<BTreeMap<String, Assigned>, String> {
    let dir = data_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || resolve(&dir, &chats, &projects(), crate::sessions::find_transcript))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn chat_project_set(app: tauri::AppHandle, key: String, project: Option<String>) -> Result<(), String> {
    set(&data_dir(&app)?, &key, project.as_deref())
}

/// The projects a chat can be given, for the menu.
#[tauri::command]
pub fn chat_projects_list() -> Vec<Project> {
    projects()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("hangar-chatproj-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn three() -> Vec<Project> {
        projects_from(&json!({ "groups": [
            { "name": "Tools", "projects": [
                { "name": "Hangar", "path": "D:\\Code\\apps\\notes" },
                { "name": "Hangar Extras", "path": "D:\\Code\\apps\\hangar-extras" },
                { "name": "Suite", "path": "D:\\Code\\suite" },
                { "name": "Inner", "path": "D:\\Code\\suite\\inner" },
                { "name": "Broken", "path": "D:Codecreativebroken" },
                { "name": "Archive 2026", "path": "D:\\Code\\_archive" },
                { "name": "No folder" }
            ] }
        ] }))
    }

    fn tool(path: &str) -> String {
        json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "name": "Read", "input": { "file_path": path } }] } }).to_string()
    }

    #[test]
    fn only_projects_with_a_real_folder_are_listed() {
        let names: Vec<String> = three().into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Hangar", "Hangar Extras", "Suite", "Inner"]);
    }

    #[test]
    fn counts_claudes_own_work_not_text_that_names_a_folder() {
        let p = three();
        let lines = vec![
            tool("D:\\Code\\apps\\notes\\src\\main.rs"),
            tool("d:/code/apps/notes/README.md"),
            tool("D:\\Code\\apps\\hangar-extras\\a.txt"),
            tool("D:\\Code\\suite\\inner\\x.py"),
            json!({ "type": "user", "message": { "content": "see D:\\Code\\apps\\notes\\notes" } }).to_string(),
            // A command line inside a tool call: the path is a string inside a string.
            json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "name": "Bash", "input": { "command": "cd \"D:\\Code\\apps\\notes\" && ls" } }] } }).to_string(),
        ];
        assert_eq!(count(lines.into_iter(), &p), [3, 1, 0, 1], "notes, hangar-extras, suite (inner taken off), inner");
    }

    #[test]
    fn a_project_wins_only_when_it_clearly_leads() {
        assert_eq!(winner(&[40, 3, 0]), Some(0));
        assert_eq!(winner(&[7, 0, 0]), None, "too few");
        assert_eq!(winner(&[20, 16, 0]), None, "no clear lead");
        assert_eq!(winner(&[20, 30, 0]), Some(1));
        assert_eq!(winner(&[]), None);
    }

    #[test]
    fn works_out_once_then_keeps_it_until_the_chat_grows_or_you_pick() {
        let d = scratch("resolve");
        let p = three();
        let t = d.join("t.jsonl");
        let body: String = (0..10).map(|_| tool("D:\\Code\\apps\\notes\\src\\a.rs") + "\n").collect();
        std::fs::write(&t, &body).unwrap();
        let chats = [ChatRef { id: "job1".into(), session_id: "sess-1".into(), cwd: "D:\\Code".into() }, ChatRef { id: "job2".into(), session_id: "".into(), cwd: "D:\\Code\\suite\\inner\\src".into() }];
        let find = |s: &str, _: &str| (s == "sess-1").then(|| t.clone());
        let got = resolve(&d, &chats, &p, find);
        assert_eq!(got["sess-1"].name, "Hangar");
        assert_eq!(got["job2"].name, "Inner", "a chat started inside a project folder");
        // The transcript now says something else, but has not grown enough to be read again.
        std::fs::write(&t, body.replace("apps\\\\notes", "suite")).unwrap();
        assert_eq!(resolve(&d, &chats, &p, find)["sess-1"].name, "Hangar");
        // Picked by hand: kept; "none" by hand: left out; back to automatic: read again.
        set(&d, "sess-1", Some("Suite")).unwrap();
        let got = resolve(&d, &chats, &p, find);
        assert!(got["sess-1"].manual && got["sess-1"].name == "Suite");
        assert_eq!(known(&d, &p, "job1", "sess-1", "D:\\Code").unwrap().name, "Suite");
        set(&d, "sess-1", Some("")).unwrap();
        assert!(!resolve(&d, &chats, &p, find).contains_key("sess-1"));
        set(&d, "sess-1", None).unwrap();
        assert_eq!(resolve(&d, &chats, &p, find)["sess-1"].name, "Suite");
        assert!(set(&d, "../x", None).is_err());
    }

    #[test]
    fn grows_enough_to_look_again() {
        let e = Entry { project: String::new(), size: 1_000_000, manual: false };
        assert!(!stale(&e, 1_200_000));
        assert!(stale(&e, 1_600_000));
        assert!(!stale(&Entry { manual: true, ..e }, 9_000_000));
    }
}
