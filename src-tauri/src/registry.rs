//! The tool list: one JSON file (registry/tools.json) that says what every
//! tool is, which theme it belongs to, and how to start, check and open it.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StartSpec {
    pub cmd: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// hidden | minimized | console
    #[serde(default = "default_window")]
    pub window: String,
    /// Extra environment. PATH_PREPEND is put in front of PATH.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

fn default_window() -> String {
    "hidden".into()
}

/// A tool that is also a tab inside another app (e.g. a helper page shown as a tab of its main app).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Hosted {
    pub tool: String,
    pub tab: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct View {
    pub name: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Tool {
    pub id: String,
    pub name: String,
    pub theme: String,
    #[serde(default)]
    pub description: String,
    /// web | app | service
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<String>,
    #[serde(default)]
    pub embed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<StartSpec>,
    #[serde(default)]
    pub stoppable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<View>,
    #[serde(default)]
    pub gpu: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub env_strip_claude: bool,
    /// JSON file whose "token" value is added to the page address as ?k=TOKEN.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Hangar starts it when Hangar itself starts (`autostarts`). Off unless the person turns it on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub autostart: bool,
    /// Extra themes this tool also shows up in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_themes: Vec<String>,
    /// The app that hosts this tool as a tab; Hangar nests it under that app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosted_in: Option<Hosted>,
    /// Helper services that only exist for this tool; shown nested inside it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
    /// The hub app this tool has been merged into (a tool id). Theme lists hide the
    /// tool and show it on the hub's row as "Includes: ..."; start, stop and checks still work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_of: Option<String>,
    /// The phone may open this page through Hangar Remote (`/t/<id>/`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phone_open: bool,
    /// Turn on restarts the tool when its start exe is running but its port stays dead
    /// (e.g. Ollama's tray app after a failed self-update stopped the server).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restart_stuck: bool,
    /// Keeps fields Hangar doesn't know about when it saves the file.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub icon: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Registry {
    #[serde(default = "one")]
    pub version: u32,
    pub themes: Vec<Theme>,
    pub tools: Vec<Tool>,
}

fn one() -> u32 {
    1
}

#[derive(Serialize)]
pub struct RegistryPayload {
    pictures: BTreeMap<String, String>,
    pub path: String,
    pub registry: Registry,
}

/// The example lists, built into the exe so a copy of Hangar away from its repo still starts.
const TOOLS_EXAMPLE: &str = include_str!("../../registry/tools.example.json");
const ROLES_EXAMPLE: &str = include_str!("../../registry/model-roles.example.json");

/// The Hangar folder, found at run time (not baked in at build time):
/// 1. HANGAR_HOME, when set;
/// 2. the repo the exe sits in (src-tauri\target\release\hangar.exe -> the repo), found by walking up
///    from the exe to a folder that has registry\tools.example.json, so a moved or renamed clone works;
/// 3. otherwise `%APPDATA%\app.hangar.desktop`, with its own registry folder (an exe copied elsewhere).
pub fn hangar_home() -> PathBuf {
    static HOME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    HOME.get_or_init(|| {
        if let Ok(h) = std::env::var("HANGAR_HOME") {
            if !h.trim().is_empty() {
                return PathBuf::from(h);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            for dir in exe.ancestors().skip(1).take(6) {
                if dir.join("registry").join("tools.example.json").is_file() {
                    return dir.to_path_buf();
                }
            }
        }
        PathBuf::from(std::env::var("APPDATA").unwrap_or_else(|_| ".".into())).join("app.hangar.desktop")
    })
    .clone()
}

/// The folder holding tools.json, model-roles.json and the optional projects.json.
/// HANGAR_REGISTRY (a tools.json path) overrides where tools.json lives; the other files stay here.
pub fn registry_dir() -> PathBuf {
    hangar_home().join("registry")
}

pub fn registry_path() -> PathBuf {
    if let Ok(p) = std::env::var("HANGAR_REGISTRY") {
        return PathBuf::from(p);
    }
    registry_dir().join("tools.json")
}

/// Your own lists are never committed. On first run each starts as a copy of its example
/// (the file next to it, or the copy built into the exe), which you or your Claude then edit.
pub fn ensure_from_example(path: &std::path::Path, example_name: &str) {
    if path.exists() {
        return;
    }
    let Some(text) = example_text(path, example_name) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = write_aside(path, &text);
}

/// The example: the file next to your list (updated with Hangar), else the copy built into the exe.
fn example_text(path: &Path, example_name: &str) -> Option<String> {
    match std::fs::read_to_string(path.with_file_name(example_name)) {
        Ok(t) => Some(t),
        Err(_) if example_name == "tools.example.json" => Some(TOOLS_EXAMPLE.to_string()),
        Err(_) if example_name == "model-roles.example.json" => Some(ROLES_EXAMPLE.to_string()),
        Err(_) => None,
    }
}

/// Written aside and renamed into place, so a reader never sees half a file.
fn write_aside(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Which built-in items each of your lists has already been offered, kept next to them.
const SEEN_FILE: &str = "defaults-seen.json";

/// When an update brings new built-in items (a theme, a tool, a model job), they are added to
/// your own list once, at the end. Nothing you have is changed, and an item you removed is never
/// put back: Hangar remembers every built-in it has offered. The first time this runs on a list
/// it only takes note of today's built-ins, so nothing you deleted before reappears.
/// Runs once per list per start. Returns the names of what it added.
pub fn add_new_defaults(path: &Path, example_name: &str, lists: &[&str]) -> Vec<String> {
    static DONE: std::sync::Mutex<Option<HashSet<PathBuf>>> = std::sync::Mutex::new(None);
    {
        let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
        if !done.get_or_insert_with(HashSet::new).insert(path.to_path_buf()) {
            return Vec::new();
        }
    }
    let (Some(ex_text), Ok(user_text)) = (example_text(path, example_name), std::fs::read_to_string(path)) else {
        return Vec::new();
    };
    let (Ok(example), Ok(mut user)) = (serde_json::from_str::<Value>(&ex_text), serde_json::from_str::<Value>(&user_text)) else {
        return Vec::new();
    };
    let seen_path = path.with_file_name(SEEN_FILE);
    let mut seen_all = std::fs::read_to_string(&seen_path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Map::new()));
    let key = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let (added, seen) = merge_new_defaults(&mut user, &example, seen_all.get(&key), lists);
    if !added.is_empty() {
        let Ok(text) = serde_json::to_string_pretty(&user) else { return Vec::new() };
        // Not noted as offered unless your list really got them, so a failed write tries again.
        if write_aside(path, &(text + "\n")).is_err() {
            return Vec::new();
        }
    }
    if seen_all.get(&key) != Some(&seen) {
        seen_all[key.as_str()] = seen;
        if let Ok(text) = serde_json::to_string_pretty(&seen_all) {
            let _ = write_aside(&seen_path, &(text + "\n"));
        }
    }
    added
}

/// The merge behind `add_new_defaults`: appends each built-in (matched by `id`) that is neither
/// in `seen` nor already in your list. Returns what it added and the new `seen` for this file.
/// With no `seen` yet for a list, nothing is added there: today's built-ins are only noted.
fn merge_new_defaults(user: &mut Value, example: &Value, seen: Option<&Value>, lists: &[&str]) -> (Vec<String>, Value) {
    let ids = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| x.get("id").or(Some(x)).and_then(Value::as_str).map(String::from)).collect())
            .unwrap_or_default()
    };
    let mut out = Map::new();
    let mut added = Vec::new();
    for list in lists {
        let built_in: Vec<Value> = example.get(*list).and_then(Value::as_array).cloned().unwrap_or_default();
        let before = seen.and_then(|s| s.get(*list));
        let mut noted = ids(before);
        if before.is_some() {
            if let Some(mine) = user.get_mut(*list).and_then(Value::as_array_mut) {
                let have: HashSet<String> = ids(Some(&Value::Array(mine.clone()))).into_iter().collect();
                for item in &built_in {
                    let Some(id) = item.get("id").and_then(Value::as_str) else { continue };
                    if !noted.iter().any(|n| n == id) && !have.contains(id) {
                        mine.push(item.clone());
                        added.push(item.get("name").and_then(Value::as_str).unwrap_or(id).to_string());
                    }
                }
            }
        }
        for id in ids(Some(&Value::Array(built_in))) {
            if !noted.contains(&id) {
                noted.push(id);
            }
        }
        out.insert(list.to_string(), Value::from(noted));
    }
    (added, Value::Object(out))
}

pub fn load() -> Result<Registry, String> {
    let path = registry_path();
    ensure_from_example(&path, "tools.example.json");
    add_new_defaults(&path, "tools.example.json", &["themes", "tools"]);
    load_from(&path)
}

pub fn load_from(path: &std::path::Path) -> Result<Registry, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Couldn't read the tool list at {}: {e}", path.display()))?;
    let mut reg: Registry = serde_json::from_str(&text).map_err(|e| format!("The tool list has a JSON error: {e}"))?;
    let root = hangar_home().display().to_string();
    for t in &mut reg.tools {
        expand_tool(t, &root);
    }
    Ok(reg)
}

/// `%NAME%` becomes that environment variable (left as is when it isn't set) and `{hangar}`
/// the Hangar folder, so a shared tool list needs no user names or drive letters.
pub fn expand(s: &str, root: &str) -> String {
    let s = s.replace("{hangar}", root);
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 && after[..j].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '(' || c == ')') => {
                let name = &after[..j];
                match std::env::var(name) {
                    Ok(v) => out.push_str(&v),
                    Err(_) => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn expand_tool(t: &mut Tool, root: &str) {
    if let Some(s) = &mut t.start {
        for a in &mut s.cmd {
            *a = expand(a, root);
        }
        if let Some(c) = &mut s.cwd {
            *c = expand(c, root);
        }
        for v in s.env.values_mut() {
            *v = expand(v, root);
        }
    }
    for f in [&mut t.exe, &mut t.folder, &mut t.token_file] {
        if let Some(v) = f {
            *v = expand(v, root);
        }
    }
}

fn save(reg: &Registry) -> Result<(), String> {
    let path = registry_path();
    let text = serde_json::to_string_pretty(reg).map_err(|e| e.to_string())? + "\n";
    crate::fsx::write_atomic(&path, text.as_bytes()).map_err(|e| e.to_string())
}

/// Problems with `part_of` links: a tool that is part of itself, of an id that isn't in
/// the list, or of a chain that loops back. Empty when every link is fine.
pub fn part_of_problems(reg: &Registry) -> Vec<String> {
    let by_id: HashMap<&str, &Tool> = reg.tools.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut out = Vec::new();
    for t in &reg.tools {
        let Some(parent) = t.part_of.as_deref() else { continue };
        if parent == t.id {
            out.push(format!("{} is set as part of itself", t.name));
            continue;
        }
        if !by_id.contains_key(parent) {
            out.push(format!("{} is set as part of '{parent}', but no tool has that id", t.name));
            continue;
        }
        let mut seen = vec![t.id.as_str()];
        let mut cur = Some(parent);
        while let Some(id) = cur {
            if seen.contains(&id) {
                out.push(format!("{} is in a part_of loop ({} -> {id})", t.name, seen.join(" -> ")));
                break;
            }
            seen.push(id);
            cur = by_id.get(id).and_then(|x| x.part_of.as_deref());
        }
    }
    out
}

fn check_part_of(reg: &Registry) -> Result<(), String> {
    match part_of_problems(reg).into_iter().next() {
        Some(p) => Err(p),
        None => Ok(()),
    }
}

/// The tools to start with Hangar, in list order. Without a port or a program to look for, Hangar
/// can't tell whether one is running and would start another copy each time, so those are left out.
pub fn autostarts(reg: &Registry) -> Vec<Tool> {
    reg.tools
        .iter()
        .filter(|t| t.autostart && (t.start.is_some() || t.exe.is_some()) && (t.port.is_some() || t.exe.is_some()))
        .cloned()
        .collect()
}

pub fn find(id: &str) -> Result<Tool, String> {
    load()?
        .tools
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("No tool with id '{id}' in the tool list"))
}

#[tauri::command]
pub fn registry_get() -> Result<RegistryPayload, String> {
    Ok(RegistryPayload {
        path: registry_path().display().to_string(),
        registry: load()?,
        pictures: registry_path().parent().map(pictures).unwrap_or_default(),
    })
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const PICTURE_MAX: u64 = 128 * 1024;

fn picture_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// Sets (`bytes`, a small PNG) or takes off (None) the picture of one tool or theme (`kind` is the
/// folder). The one it had goes through `remove` first; if that fails, nothing changes.
pub fn picture_set(beside: &Path, kind: &str, id: &str, bytes: Option<&[u8]>, remove: &dyn Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    if !picture_id(id) {
        return Err(format!("'{id}' can't have a picture: its id may only hold letters, numbers, dots, dashes and underscores."));
    }
    if bytes.is_some_and(|b| b.len() as u64 > PICTURE_MAX || !b.starts_with(PNG)) {
        return Err("That picture is too big for a tool or a theme.".into());
    }
    let path = beside.join("pictures").join(kind).join(format!("{id}.png"));
    if path.is_file() {
        remove(&path)?;
    }
    match bytes {
        Some(b) => crate::fsx::write_atomic(&path, b).map_err(|e| format!("Couldn't save the picture: {e}")),
        None => Ok(()),
    }
}

/// A tool that gets a new id keeps its picture.
pub fn picture_rename(beside: &Path, old: &str, new: &str) {
    let tools = beside.join("pictures").join("tools");
    let (from, to) = (tools.join(format!("{old}.png")), tools.join(format!("{new}.png")));
    if picture_id(old) && picture_id(new) && from.is_file() && !to.exists() {
        let _ = std::fs::rename(from, to);
    }
}

/// Your own pictures for tools and themes: `pictures/tools/<id>.png` and `pictures/themes/<id>.png`
/// beside tools.json, as "tools/<id>" -> data URL. Only small, real PNG files with an id for a name.
pub fn pictures(beside: &Path) -> BTreeMap<String, String> {
    use base64::Engine;
    const MAX_FILES: usize = 500;
    let mut out = BTreeMap::new();
    for kind in ["themes", "tools"] {
        let Ok(files) = std::fs::read_dir(beside.join("pictures").join(kind)) else { continue };
        for file in files.flatten().take(MAX_FILES) {
            let path = file.path();
            let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let png = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
            let small = file.metadata().is_ok_and(|m| m.is_file() && m.len() <= PICTURE_MAX);
            if !(picture_id(id) && png && small) {
                continue;
            }
            if let Some(bytes) = std::fs::read(&path).ok().filter(|b| b.starts_with(PNG)) {
                let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                out.insert(format!("{kind}/{id}"), format!("data:image/png;base64,{data}"));
            }
        }
    }
    out
}

/// Adds a tool, or replaces the one with the same id (or `previous_id` when renaming).
#[tauri::command]
pub fn registry_upsert(tool: Tool, previous_id: Option<String>) -> Result<(), String> {
    if tool.id.trim().is_empty() || tool.name.trim().is_empty() {
        return Err("A tool needs an id and a name".into());
    }
    let mut reg = load()?;
    let key = previous_id.unwrap_or_else(|| tool.id.clone());
    if key != tool.id && reg.tools.iter().any(|t| t.id == tool.id) {
        return Err(format!("Another tool already uses the id '{}'", tool.id));
    }
    let new_id = tool.id.clone();
    match reg.tools.iter_mut().find(|t| t.id == key) {
        Some(slot) => *slot = tool,
        None => reg.tools.push(tool),
    }
    // A renamed hub keeps the tools merged into it.
    if key != new_id {
        for t in reg.tools.iter_mut().filter(|t| t.part_of.as_deref() == Some(key.as_str())) {
            t.part_of = Some(new_id.clone());
        }
    }
    check_part_of(&reg)?;
    save(&reg)?;
    if let Some(beside) = registry_path().parent().filter(|_| key != new_id) {
        picture_rename(beside, &key, &new_id);
    }
    Ok(())
}

#[tauri::command]
pub fn registry_delete(id: String) -> Result<(), String> {
    let mut reg = load()?;
    let before = reg.tools.len();
    reg.tools.retain(|t| t.id != id);
    if reg.tools.len() == before {
        return Err(format!("No tool with id '{id}'"));
    }
    // Tools merged into the deleted one go back to being listed on their own.
    for t in reg.tools.iter_mut().filter(|t| t.part_of.as_deref() == Some(id.as_str())) {
        t.part_of = None;
    }
    save(&reg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_pictures_are_small_pngs_named_after_an_id() {
        let dir = std::env::temp_dir().join(format!("hangar-pictures-{:x}", getrandom::u64().unwrap()));
        assert!(pictures(&dir).is_empty(), "no folder, no pictures");
        let tools = dir.join("pictures").join("tools");
        let themes = dir.join("pictures").join("themes");
        std::fs::create_dir_all(tools.join("folder.png")).unwrap();
        std::fs::create_dir_all(&themes).unwrap();
        let png = b"\x89PNG\r\n\x1a\nrest";
        std::fs::write(tools.join("my-tool.png"), png).unwrap();
        std::fs::write(themes.join("games.PNG"), png).unwrap();
        std::fs::write(tools.join("not a name.png"), png).unwrap();
        std::fs::write(tools.join("text.png"), "<svg/>").unwrap();
        std::fs::write(tools.join("other.jpg"), png).unwrap();
        std::fs::write(tools.join("big.png"), [&png[..], &vec![0; 128 * 1024]].concat()).unwrap();
        let found = pictures(&dir);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["themes/games", "tools/my-tool"]);
        assert!(found["tools/my-tool"].starts_with("data:image/png;base64,iVBORw0KGgp"));
    }

    /// New built-ins reach an existing list once; what you removed or changed stays as you left it.
    #[test]
    fn updates_add_only_new_built_ins() {
        let v1 = serde_json::json!({"version":1,"themes":[{"id":"ai","name":"AI"}],"tools":[{"id":"a","name":"A"},{"id":"b","name":"B"}]});
        let v2 = serde_json::json!({"version":1,"themes":[{"id":"ai","name":"AI"},{"id":"games","name":"Games"}],
            "tools":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}]});
        let lists = ["themes", "tools"];
        // Someone's own list: renamed A, deleted B, added their own tool.
        let mut mine = serde_json::json!({"version":1,"themes":[{"id":"ai","name":"AI"}],
            "tools":[{"id":"a","name":"My A","port":7001},{"id":"mine","name":"Mine"}]});

        // First run with this feature: nothing added (B stays deleted), today's built-ins noted.
        let (added, seen) = merge_new_defaults(&mut mine, &v1, None, &lists);
        assert!(added.is_empty());
        assert_eq!(seen["tools"], serde_json::json!(["a", "b"]));

        // An update brings Games and C: added at the end, B still not back, A still theirs.
        let (added, seen) = merge_new_defaults(&mut mine, &v2, Some(&seen), &lists);
        assert_eq!(added, vec!["Games", "C"]);
        assert_eq!(ids(&mine["tools"]), vec!["a", "mine", "c"]);
        assert_eq!(mine["tools"][0]["name"], "My A");
        assert_eq!(mine["tools"][0]["port"], 7001);
        assert_eq!(ids(&mine["themes"]), vec!["ai", "games"]);

        // They delete C. The next start does not put it back.
        mine["tools"].as_array_mut().unwrap().retain(|t| t["id"] != "c");
        let (added, _) = merge_new_defaults(&mut mine, &v2, Some(&seen), &lists);
        assert!(added.is_empty());
        assert_eq!(ids(&mine["tools"]), vec!["a", "mine"]);
    }

    fn ids(v: &Value) -> Vec<&str> {
        v.as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect()
    }

    /// The whole round trip on disk: a list from an older Hangar, then an update's example.
    #[test]
    fn new_built_ins_land_in_the_file() {
        let dir = std::env::temp_dir().join(format!("hangar-defaults-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mine = dir.join("tools.json");
        let example = dir.join("tools.example.json");
        std::fs::write(&example, r#"{"version":1,"themes":[{"id":"ai","name":"AI"}],"tools":[{"id":"a","name":"A"}]}"#).unwrap();
        std::fs::write(&mine, r#"{"version":1,"themes":[{"id":"ai","name":"AI"}],"tools":[{"id":"mine","name":"Mine"}]}"#).unwrap();
        assert!(add_new_defaults(&mine, "tools.example.json", &["themes", "tools"]).is_empty());
        assert!(dir.join(SEEN_FILE).is_file());
        // The update: a new theme and tool in the example. (Once per start, so clear that mark.)
        std::fs::write(&example, r#"{"version":1,"themes":[{"id":"ai","name":"AI"},{"id":"art","name":"Art"}],"tools":[{"id":"a","name":"A"},{"id":"n","name":"New"}]}"#).unwrap();
        let other = dir.join("again").join("tools.json");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        for f in ["tools.json", "tools.example.json", SEEN_FILE] {
            std::fs::copy(dir.join(f), other.with_file_name(f)).unwrap();
        }
        assert_eq!(add_new_defaults(&other, "tools.example.json", &["themes", "tools"]), vec!["Art", "New"]);
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&other).unwrap()).unwrap();
        assert_eq!(ids(&saved["tools"]), vec!["mine", "n"]);
        assert_eq!(ids(&saved["themes"]), vec!["ai", "art"]);
        // Key order in the file is kept (version first), not alphabetized.
        assert!(std::fs::read_to_string(&other).unwrap().trim_start().starts_with("{\n  \"version\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn registry_file_parses_and_ids_are_unique() {
        let reg = load_from(&registry_dir().join("tools.example.json")).expect("registry/tools.example.json must parse");
        let mut ids: Vec<_> = reg.tools.iter().map(|t| t.id.as_str()).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(n, ids.len(), "duplicate tool ids");
        let themes: Vec<_> = reg.themes.iter().map(|t| t.id.as_str()).collect();
        for t in &reg.tools {
            assert!(themes.contains(&t.theme.as_str()), "{} has unknown theme {}", t.id, t.theme);
            assert!(["web", "app", "service"].contains(&t.kind.as_str()), "{} bad kind", t.id);
            if t.kind == "web" {
                assert!(t.url.is_some(), "{} is web but has no url", t.id);
            }
            for th in &t.also_themes {
                assert!(themes.contains(&th.as_str()), "{} also_themes has unknown {}", t.id, th);
            }
            if let Some(h) = &t.hosted_in {
                assert!(ids.contains(&h.tool.as_str()), "{} hosted_in unknown tool {}", t.id, h.tool);
            }
        }
        let mut seen_parts: Vec<&str> = Vec::new();
        for t in &reg.tools {
            for p in &t.parts {
                assert!(ids.contains(&p.as_str()), "{} has unknown part {}", t.id, p);
                assert!(!seen_parts.contains(&p.as_str()), "{} is a part of two tools", p);
                seen_parts.push(p);
            }
        }
        let problems = part_of_problems(&reg);
        assert!(problems.is_empty(), "part_of problems: {problems:?}");
    }

    #[test]
    fn expands_env_vars_and_hangar_root() {
        std::env::set_var("HANGAR_TEST_VAR", "X");
        assert_eq!(expand(r"%HANGAR_TEST_VAR%\a", "R"), r"X\a");
        assert_eq!(expand(r"{hangar}\stt", r"D:\h"), r"D:\h\stt");
        assert_eq!(expand("%NOT_SET_HANGAR_XYZ%/b", "R"), "%NOT_SET_HANGAR_XYZ%/b");
        assert_eq!(expand("100% sure", "R"), "100% sure");
        assert_eq!(expand("%%", "R"), "%%");
    }

    #[test]
    fn finds_its_own_folder_at_run_time() {
        // The test exe lives under src-tauri/target, inside the repo: walking up finds it.
        assert!(hangar_home().join("registry").join("tools.example.json").is_file());
    }

    fn reg_of(links: &[(&str, Option<&str>)]) -> Registry {
        let tools = links
            .iter()
            .map(|(id, parent)| {
                let mut v = json_tool(id);
                if let Some(p) = parent {
                    v["part_of"] = (*p).into();
                }
                serde_json::from_value(v).unwrap()
            })
            .collect();
        Registry { version: 1, themes: vec![], tools }
    }

    fn json_tool(id: &str) -> Value {
        serde_json::json!({ "id": id, "name": id, "theme": "image", "kind": "service" })
    }

    #[test]
    fn part_of_links_are_checked() {
        assert!(part_of_problems(&reg_of(&[("hub", None), ("a", Some("hub")), ("b", Some("hub"))])).is_empty());
        assert!(part_of_problems(&reg_of(&[("hub", None), ("mid", Some("hub")), ("a", Some("mid"))])).is_empty());
        assert_eq!(part_of_problems(&reg_of(&[("a", Some("a"))])).len(), 1, "self");
        assert_eq!(part_of_problems(&reg_of(&[("a", Some("nope"))])).len(), 1, "unknown parent");
        assert_eq!(part_of_problems(&reg_of(&[("a", Some("b")), ("b", Some("a"))])).len(), 2, "two-tool loop");
        let p = part_of_problems(&reg_of(&[("a", Some("b")), ("b", Some("c")), ("c", Some("a")), ("d", Some("a"))]));
        assert_eq!(p.len(), 4, "three-tool loop, plus a tool hanging off it: {p:?}");
    }

    #[test]
    fn part_of_is_optional_and_round_trips() {
        let t: Tool = serde_json::from_value(json_tool("x")).unwrap();
        assert!(t.part_of.is_none());
        assert!(!serde_json::to_string(&t).unwrap().contains("part_of"));
        let mut v = json_tool("x");
        v["part_of"] = "hub".into();
        let t: Tool = serde_json::from_value(v).unwrap();
        assert_eq!(t.part_of.as_deref(), Some("hub"));
        assert!(!t.extra.contains_key("part_of"));
        assert_eq!(serde_json::to_value(&t).unwrap()["part_of"], "hub");
    }

    #[test]
    fn unknown_fields_survive_a_round_trip() {
        let json = r#"{"id":"x","name":"X","theme":"ai","kind":"service","port":1,"custom":{"a":1}}"#;
        let t: Tool = serde_json::from_str(json).unwrap();
        let back = serde_json::to_value(&t).unwrap();
        assert_eq!(back["custom"]["a"], 1);
    }

    #[test]
    fn phone_open_defaults_false_and_round_trips() {
        let base = r#"{"id":"a","name":"A","theme":"utility","kind":"web","url":"http://127.0.0.1:1/"}"#;
        let t: Tool = serde_json::from_str(base).unwrap();
        assert!(!t.phone_open);
        assert!(!serde_json::to_string(&t).unwrap().contains("phone_open"));
        let t: Tool = serde_json::from_str(&base.replace("}", r#","phone_open":true}"#)).unwrap();
        assert!(t.phone_open && !t.extra.contains_key("phone_open"));
        assert!(serde_json::to_string(&t).unwrap().contains(r#""phone_open":true"#));
    }

    #[test]
    fn only_tools_switched_on_start_with_hangar() {
        let reg = |tools: &str| -> Registry { serde_json::from_str(&format!(r#"{{"themes":[],"tools":[{tools}]}}"#)).unwrap() };
        let tool = |id: &str, more: &str| format!(r#"{{"id":"{id}","name":"A","theme":"ai","kind":"service"{more}}}"#);
        let r = reg(&[
            tool("off", r#","port":1,"start":{"cmd":["a"]}"#),
            tool("gpu-off", r#","port":1,"gpu":true,"start":{"cmd":["a"]}"#),
            tool("gpu-on", r#","port":1,"gpu":true,"autostart":true,"start":{"cmd":["a"]}"#),
            tool("app", r#","exe":"C:\\a.exe","autostart":true"#),
            tool("nothing-to-start", r#","port":1,"autostart":true"#),
            tool("cannot-tell", r#","autostart":true,"start":{"cmd":["a"]}"#),
        ]
        .join(","));
        assert_eq!(autostarts(&r).iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["gpu-on", "app"]);
        let json = serde_json::to_string(&r.tools).unwrap();
        assert_eq!(json.matches(r#""autostart":true"#).count(), 4, "saved only where it is on: {json}");
        // The built-in list, which updates add to, never switches it on.
        assert!(!TOOLS_EXAMPLE.contains("autostart"));
    }

    #[test]
    fn load_from_reads_given_file() {
        let path = std::env::temp_dir().join(format!("hangar-registry-{}.json", std::process::id()));
        let text = r##"{"themes":[{"id":"utility","name":"U","color":"#fff"}],"tools":[{"id":"a","name":"A","theme":"utility","kind":"web","url":"http://127.0.0.1:1/"}]}"##;
        std::fs::write(&path, text).unwrap();
        let reg = load_from(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(reg.tools.len(), 1);
        assert_eq!(reg.tools[0].id, "a");
    }
}
