//! Chats: every Claude Code session on this PC (background jobs and interactive
//! terminals), from `claude agents --json --all`, with each job's last status
//! line from ~/.claude/jobs/<id>/state.json. Stop keeps the conversation.
//! Send types a message into a session through a hidden `claude attach`, so the chat
//! window works like a chat while the session stays a normal one VS Code can open.
//! Done archives a finished chat's files into ~/.claude/chat-archive (never deletes).

use crate::sessions;
#[path = "codex_chat.rs"]
pub(crate) mod codex_chat;
#[path = "chat_links.rs"]
pub(crate) mod links;

pub(crate) fn crew_codex_lines(id: &str, session: &str) -> Result<Vec<crew::ChatLine>, String> {
    if id != session || !codex_chat::valid_id(id) ||
       !codex_chat::list()?.iter().any(|c| c.id == id) {
        return Err("Only active Hangar Codex chats can be shared.".into());
    }
    let log = codex_chat::read(id, usize::MAX, false)?;
    if !std::path::Path::new(log["path"].as_str().unwrap_or("")).is_file() {
        return Err("The Codex transcript is unavailable. Try again after the first message.".into());
    }
    Ok(log["messages"].as_array().ok_or("Missing Codex messages")?.iter()
        .filter_map(|m| crew::codex_line(m["role"].as_str()?, m["text"].as_str()?, m["at"].as_str()?)).collect())
}

pub(crate) fn crew_codex_send(id: &str, session: &str, text: &str, still: &dyn Fn() -> bool) -> Result<(), String> {
    if id != session || !codex_chat::valid_id(id) { return Err("Invalid Codex chat".into()); }
    codex_chat::send_if(id, text, still)
}

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Serialize)]
pub struct ChatSession {
    effort: String,
    pub(crate) id: String,
    session_id: String,
    name: String,
    pub(crate) cwd: String,
    /// background | interactive
    pub(crate) kind: String,
    /// busy | idle | shell ... (live process status)
    status: String,
    /// working | done | blocked | failed ...
    state: String,
    /// The session's last one-line status, when it is a job.
    detail: String,
    /// Milliseconds since epoch of the last update (or start).
    updated: i64,
    running: bool,
}

/// The Claude Code program. Hangar needs `claude.exe` on PATH (Claude Code's native installer);
/// an npm install's `claude.cmd` can't be started directly.
pub(crate) fn claude_cmd() -> Command {
    let mut c = Command::new("claude");
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// How chats Hangar starts treat Claude's permission prompts. "default" = Claude Code's normal
/// prompts (answer them in the chat's Terminal); "acceptEdits" and "bypassPermissions" are opt-in
/// from Settings. Kept in the app data folder so the phone page uses the same choice.
const MODES: [&str; 3] = ["default", "acceptEdits", "bypassPermissions"];

fn mode_file() -> PathBuf {
    PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("app.hangar.desktop").join("chat-settings.json")
}

/// Everything in chat-settings.json (an empty object when missing); an error when it is there but
/// can't be read right now.
fn saved_settings() -> Result<Value, String> {
    Ok(crate::fsx::read_json::<Value>(&mode_file())?.filter(Value::is_object).unwrap_or_else(|| json!({})))
}

fn chat_settings() -> Value {
    saved_settings().unwrap_or_else(|_| json!({}))
}

/// Saves one key in chat-settings.json and keeps the others.
fn chat_settings_put(key: &str, value: Value) -> Result<(), String> {
    let mut all = saved_settings()?;
    all[key] = value;
    crate::fsx::write_atomic(&mode_file(), serde_json::to_string(&all).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())
}

pub fn permission_mode() -> String {
    chat_settings()["permission_mode"]
        .as_str()
        .map(String::from)
        .filter(|m| MODES.contains(&m.as_str()))
        .unwrap_or_else(|| "default".into())
}

/// The folder picked in Settings > Claude chats, when it is set. Keep unavailable paths so a disconnected workspace never redirects work to home.
pub fn chat_folder() -> Option<String> {
    chat_settings()["chat_folder"]
        .as_str()
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty())
}

/// Where new chats start: the Settings folder, otherwise the home folder (USERPROFILE).
pub fn start_dir() -> String {
    chat_folder().unwrap_or_else(|| std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into()))
}

fn workspace(cwd: &str) -> Result<String, String> {
    let dir = if cwd.trim().is_empty() { start_dir() } else { cwd.to_owned() };
    let path = std::path::Path::new(&dir);
    if !path.is_absolute() || !path.is_dir() {
        return Err("The workspace isn't available. Choose an existing folder before continuing.".into());
    }
    Ok(dir)
}

fn signature(engine: &str) -> String {
    format!("When you write a changelog, build record, handoff, or shared work log, end your entry with Signed: {engine}. Keep existing signatures. Never sign another assistant's work. Follow local project rules and keep signatures out of source code and public content.")
}

/// Settings > Claude chats > Keep a task list (on unless turned off).
pub fn track_tasks() -> bool {
    chat_settings()["track_tasks"].as_bool().unwrap_or(true)
}

/// The notes a chat Hangar starts in `dir` gets: keep the task list, and offer Duet hand-offs,
/// each when it is on. Claude Code takes one --append-system-prompt, so they are joined.
fn note_flags(dir: &str) -> Vec<String> {
    let mut notes = vec![signature("Claude"), crate::dots::INSTRUCTION.to_owned()];
    if track_tasks() {
        notes.push(crate::tasks::chat_instruction(&crate::tasks::exe_path(), dir));
    }
    notes.push(crate::chat_requests::chat_instruction(&crate::tasks::exe_path()));
    if let Some(n) = duet_note(&chat_settings()["duet"]) {
        notes.push(n);
    }
    if notes.is_empty() {
        vec![]
    } else {
        vec!["--append-system-prompt".into(), notes.join("\n\n")]
    }
}

/// Settings > Claude Duet as saved: {enabled, accounts: [{label, email}], default}. The page cleans it.
#[tauri::command]
pub fn chat_duet_get() -> Value {
    let v = chat_settings()["duet"].clone();
    if v.is_object() {
        v
    } else {
        json!({})
    }
}

#[tauri::command]
pub fn chat_duet_set(settings: Value) -> Result<Value, String> {
    if !settings.is_object() {
        return Err("Duet settings must be an object".into());
    }
    chat_settings_put("duet", settings.clone())?;
    Ok(settings)
}

/// Tells a chat how to offer a task to Claude Duet as a ```duet card, when Duet hand-offs are on.
fn duet_note(duet: &Value) -> Option<String> {
    if duet["enabled"].as_bool() != Some(true) {
        return None;
    }
    let accounts: Vec<String> = duet["accounts"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    let email = a["email"].as_str()?.trim();
                    let label = a["label"].as_str().unwrap_or("").trim();
                    (!email.is_empty()).then(|| if label.is_empty() || label == email { email.to_string() } else { format!("{label} ({email})") })
                })
                .collect()
        })
        .unwrap_or_default();
    let mut note = String::from(
        "Claude Duet hand-offs (Hangar): the user has Claude Duet, Anthropic's cloud agent that works through their claude.ai connectors (Gmail, Calendar, Google Drive) with its own browser. \
When a task or sub-task is mainly web research, comparing options, reading public documents, drafting emails, calendar or Drive work, or waiting on replies, and needs nothing on this computer, you may offer it as a hand-off: one fenced block with the language `duet`, starting with `title: <short title>` and `why: <one line>` lines, then a blank line and a self-contained prompt (Duet knows nothing of this chat). \
Hangar shows it as a card: the user copies it to Duet and later presses Pull result, which asks you to fetch the result from Google Drive or Gmail drafts by the card's tag. \
Never offer one for work that needs this computer, its files or code, for private material the user hasn't put in the task, or for anything that spends money. Duet never sends email or messages for the user: ask it to write them out instead. Never try to send a hand-off yourself.",
    );
    if accounts.len() > 1 {
        note.push_str(&format!(
            " The user's Google accounts connected to Claude: {}. When a task clearly belongs to one of them, add an `account: <name>` line after `why:`; otherwise leave it out and the card uses their default.",
            accounts.join(", ")
        ));
    }
    Some(note)
}

#[tauri::command]
pub fn chat_tasks_get() -> bool {
    track_tasks()
}

#[tauri::command]
pub fn chat_tasks_set(on: bool) -> Result<bool, String> {
    chat_settings_put("track_tasks", json!(on))?;
    Ok(on)
}

/// The `--permission-mode` flags for a new chat (none for Claude's default).
fn mode_flags() -> Vec<String> {
    let m = permission_mode();
    if m == "default" {
        vec![]
    } else {
        vec!["--permission-mode".into(), m]
    }
}

#[tauri::command]
pub fn chat_mode_get() -> String {
    permission_mode()
}

#[tauri::command]
pub fn chat_mode_set(mode: String) -> Result<String, String> {
    if !MODES.contains(&mode.as_str()) {
        return Err(format!("Unknown permission mode: {mode}"));
    }
    chat_settings_put("permission_mode", json!(mode))?;
    Ok(mode)
}

/// Settings > Chat permissions and workspace > Codex: may it ask to go outside its sandbox (codex_ask.rs)?
pub(crate) fn codex_asks() -> bool {
    chat_settings()["codex_ask"].as_bool().unwrap_or(false)
}

#[tauri::command]
pub fn codex_ask_get() -> bool {
    codex_asks()
}

#[tauri::command]
pub fn codex_ask_set(on: bool) -> Result<bool, String> {
    chat_settings_put("codex_ask", json!(on))?;
    Ok(on)
}

/// The folder new chats start in, as saved in Settings ("" = the home folder).
#[tauri::command]
pub fn chat_folder_get() -> String {
    chat_settings()["chat_folder"].as_str().unwrap_or_default().to_string()
}

/// Saves the folder new chats start in. An empty value goes back to the home folder.
#[tauri::command]
pub fn chat_folder_set(folder: String) -> Result<String, String> {
    let f = folder.trim().trim_matches('"').to_string();
    if !f.is_empty() && workspace(&f).is_err() {
        return Err(format!("That folder doesn't exist: {f}"));
    }
    chat_settings_put("chat_folder", json!(f))?;
    Ok(f)
}

fn jobs_dir() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join(".claude").join("jobs")
}

fn ms(v: &Value) -> i64 {
    match v {
        Value::Number(n) => n.as_i64().unwrap_or(0),
        Value::String(s) => parse_iso_ms(s).unwrap_or(0),
        _ => 0,
    }
}

/// "2026-10-19T06:54:12.345Z" -> epoch ms (UTC). Enough for sorting and "5 min ago".
pub(crate) fn parse_iso_ms(s: &str) -> Option<i64> {
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let time = time.trim_end_matches('Z');
    let time = time.split(['+']).next()?;
    let mut t = time.split(':');
    let (hh, mm) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    let ss: f64 = t.next().unwrap_or("0").parse().ok()?;
    // Days from civil (Howard Hinnant).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 86_400 + hh * 3600 + mm * 60) as f64 * 1000.0 + ss * 1000.0) as i64)
}

fn job_state(id: &str) -> Option<Value> {
    let text = std::fs::read_to_string(jobs_dir().join(id).join("state.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// Helper processes that keep pre-warmed Claude clients in a temp folder show up as idle
/// sessions; they aren't chats. Name the folder in HANGAR_HIDE_CWD (part of the path) to hide them.
fn is_clutter(a: &Value) -> bool {
    let Ok(hide) = std::env::var("HANGAR_HIDE_CWD") else { return false };
    let hide = hide.trim().to_ascii_lowercase();
    !hide.is_empty() && a["cwd"].as_str().is_some_and(|c| c.to_ascii_lowercase().contains(&hide))
}

fn build(list: Vec<Value>) -> Vec<ChatSession> {
    let mut out: Vec<ChatSession> = list
        .into_iter()
        .filter(|a| !is_clutter(a))
        .filter_map(|a| {
            let id = a["id"].as_str()?.to_string();
            let job = job_state(&id);
            let pick = |k: &str| -> String {
                a[k].as_str()
                    .or_else(|| job.as_ref().and_then(|j| j[k].as_str()))
                    .unwrap_or("")
                    .to_string()
            };
            let updated = job.as_ref().map(|j| ms(&j["updatedAt"])).filter(|v| *v > 0).unwrap_or_else(|| ms(&a["startedAt"]));
            Some(ChatSession {
                effort: job.as_ref().and_then(|j| j["respawnFlags"].as_array())
                    .and_then(|a| a.windows(2).find(|p| p[0] == "--effort"))
                    .and_then(|p| p[1].as_str()).unwrap_or_default().to_owned(),
                session_id: pick("sessionId"),
                name: pick("name"),
                cwd: pick("cwd"),
                kind: pick("kind"),
                status: a["status"].as_str().unwrap_or("").to_string(),
                state: pick("state"),
                detail: job.as_ref().and_then(|j| j["detail"].as_str()).unwrap_or("").chars().take(300).collect(),
                running: a["pid"].as_i64().is_some(),
                updated,
                id,
            })
        })
        .collect();
    out.sort_by(|a, b| b.running.cmp(&a.running).then(b.updated.cmp(&a.updated)));
    out
}

/// Live and recent sessions. `all` adds finished background sessions.
#[tauri::command]
pub async fn chats_list(all: bool) -> Result<Vec<ChatSession>, String> {
    tauri::async_runtime::spawn_blocking(move || Ok(build(agents_json(all)?)))
        .await
        .map_err(|e| e.to_string())?
}

pub(crate) fn agents_json(all: bool) -> Result<Vec<Value>, String> {
    let mut c = crate::accounts::cli("claude")?;
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c.args(["agents", "--json"]);
    if all {
        c.arg("--all");
    }
    let out = c.output().map_err(|e| format!("Couldn't run claude ({e}). Hangar needs Claude Code installed with its native installer, so claude.exe is on PATH."))?;
    let v: Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| format!("claude agents gave no list: {}", String::from_utf8_lossy(&out.stderr).chars().take(200).collect::<String>()))?;
    Ok(v.as_array().cloned().unwrap_or_default())
}

/// `claude --bg` prints the new session's id; take the first id-looking token.
fn bg_id(stdout: &str) -> Option<String> {
    stdout
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
        .find(|w| w.len() == 8 && w.chars().all(|c| c.is_ascii_hexdigit()))
        .map(String::from)
}

pub(crate) fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// How many Codex chats are in a turn. Those end when Hangar closes; Claude's run on their own.
#[tauri::command]
pub fn codex_working() -> usize {
    codex_chat::working()
}

/// The chat behind an id its own shell knows (`codex:<thread>` or a Claude job id): (id, name).
pub(crate) fn known_chat(from: &str) -> Option<(String, String)> {
    if let Some(thread) = from.strip_prefix("codex:") {
        return codex_chat::by_thread(thread);
    }
    let job = valid(from).then(|| job_state(from)).flatten()?;
    Some((from.to_string(), job["name"].as_str().unwrap_or_default().to_string()))
}

/// Keys used only as labels in JSON maps. Never use this to validate file names.
pub(crate) fn metadata_id(id: &str) -> bool {
    valid(id) || codex_chat::valid_id(id)
}

#[tauri::command]
pub async fn codex_chat_effort(id: String, effort: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || codex_chat::set_effort(&id, effort))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn codex_chat_new(cwd: String, name: String, prompt: String, profile: u8, effort: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || codex_chat::new(&cwd, &name, &prompt, profile, effort.unwrap_or_default()))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn codex_chat_send(id: String, text: String, idle_only: Option<bool>) -> Result<Sent, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if idle_only.unwrap_or(false) { codex_chat::send_when_idle(&id, &text)?; }
        else { codex_chat::send(&id, &text)?; }
        Ok(Sent { session_id: id.clone(), id, queued: false })
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn codex_chat_stop(id: String) -> Result<(), String> {
    codex_chat::stop(&id)
}

/// Every Codex thread Hangar has a chat for: thread -> (id, name, archived).
pub(crate) fn codex_threads() -> std::collections::HashMap<String, (String, String, bool)> {
    codex_chat::threads()
}

#[tauri::command]
pub async fn codex_chats_list() -> Result<Vec<ChatSession>, String> {
    tauri::async_runtime::spawn_blocking(codex_chat::list).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn codex_timeline(app: tauri::AppHandle, id: String, limit: Option<usize>, tools: Option<bool>) -> Result<Value, String> {
    let private = crate::crew_app::voice_private(app, id.clone(), id.clone()).await.is_ok();
    tauri::async_runtime::spawn_blocking(move || codex_chat::read_timeline(&id, limit.unwrap_or(400), tools.unwrap_or(false), private))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn codex_session_read(id: String, limit: Option<usize>, tools: Option<bool>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || codex_chat::read(&id, limit.unwrap_or(400), tools.unwrap_or(false)))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn codex_session_stamp(id: String) -> Option<(u64, u64)> {
    codex_chat::stamp(&id)
}

/// Stops a background session; its conversation is kept (attach or --resume brings it back).
#[tauri::command]
pub async fn chats_stop(id: String) -> Result<(), String> {
    if !valid(&id) {
        return Err("Not a session id".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let out = claude_cmd().args(["stop", &id]).output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(300).collect())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn archive_root() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join(".claude").join("chat-archive")
}

/// Epoch ms -> "2026-10-19" (UTC), for archive folder names.
pub(crate) fn ymd(ms: i64) -> String {
    // Civil from days (Howard Hinnant), the inverse of parse_iso_ms.
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Moves `from` to `to`, retrying briefly: a session that was just stopped can still
/// hold its files open for a moment.
fn move_retry(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    let mut last = String::new();
    for _ in 0..10 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => last = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(format!("Couldn't move {}: {last}", from.display()))
}

/// Moves a chat's files into a new folder under `root` with an info.json saying where
/// each came from, so it can be put back by hand. Returns the folder, or None when
/// there was nothing on disk to move.
fn archive_files(root: &std::path::Path, id: &str, info: Value, files: &[PathBuf]) -> Result<Option<PathBuf>, String> {
    let files: Vec<&PathBuf> = files.iter().filter(|p| p.exists()).collect();
    if files.is_empty() {
        return Ok(None);
    }
    let base = format!("{}_{id}", ymd(now_ms()));
    let mut dest = root.join(&base);
    let mut n = 2;
    while dest.exists() {
        dest = root.join(format!("{base}-{n}"));
        n += 1;
    }
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let mut moved = Vec::new();
    let mut failed = None;
    for from in files {
        let to = dest.join(from.file_name().unwrap_or_default());
        match move_retry(from, &to) {
            Ok(()) => moved.push(json!({"from": from.display().to_string(), "to": to.display().to_string()})),
            Err(e) => {
                failed = Some(e);
                break;
            }
        }
    }
    let mut info = info;
    info["archived_at"] = json!(now_ms());
    info["moved"] = json!(moved);
    let _ = std::fs::write(dest.join("info.json"), serde_json::to_string_pretty(&info).unwrap_or_default());
    match failed {
        Some(e) => Err(format!("{e}. What did move is in {}", dest.display())),
        None => Ok(Some(dest)),
    }
}

/// The job id from an archive folder name: `2026-11-29_ab12cd34` or `2026-11-29_ab12cd34-2`.
fn archived_id(folder: &str) -> Option<&str> {
    let id = folder.split_once('_')?.1;
    let id = match id.rsplit_once('-') {
        Some((head, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && n.len() < 4 => head,
        _ => id,
    };
    valid(id).then_some(id)
}

/// Ids of every chat sitting in the chat archive, so the Chats list can drop the ones it
/// only still remembers by name (archived from outside Hangar, such as a bulk tidy).
#[tauri::command]
pub fn chats_archived() -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(archive_root()).into_iter().flatten()
        .flatten()
        .filter_map(|e| archived_id(&e.file_name().to_string_lossy()).map(str::to_string))
        .collect();
    ids.extend(codex_chat::archived());
    ids.sort();
    ids.dedup();
    ids
}

/// Done with a chat: stops it if it is running, then moves its job folder and transcript
/// into ~/.claude/chat-archive. Nothing is deleted (never `claude rm`, which is permanent).
/// Returns the archive folder, or "" when nothing was left on disk.
#[tauri::command]
pub async fn chats_done(id: String, session_id: String, cwd: String, name: String) -> Result<String, String> {
    if id.starts_with("codex:") {
        return codex_chat::archive(&id);
    }
    tauri::async_runtime::spawn_blocking(move || done_blocking(&id, &session_id, &cwd, &name))
        .await
        .map_err(|e| e.to_string())?
}

pub(crate) fn done_blocking(id: &str, session_id: &str, cwd: &str, name: &str) -> Result<String, String> {
    if !valid(id) || (!session_id.is_empty() && !valid(session_id)) {
        return Err("Not a session id".into());
    }
    if !session_id.is_empty() && live_entry(session_id)?.is_some() {
        let out = claude_cmd().args(["stop", id]).output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(300).collect());
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while live_entry(session_id)?.is_some() {
            if Instant::now() > deadline {
                return Err("Stopped it, but it is still running after 20 seconds. Try Done again in a moment.".into());
            }
            std::thread::sleep(Duration::from_millis(800));
        }
    }
    let mut files = vec![jobs_dir().join(id)];
    if let Some(t) = sessions::find_transcript(session_id, cwd) {
        // Subagent and tool-output files sit in a folder named after the session, next to it.
        files.push(t.with_extension(""));
        files.push(t);
    }
    let info = json!({"id": id, "session_id": session_id, "name": name, "cwd": cwd});
    Ok(archive_files(&archive_root(), id, info, &files)?.map(|p| p.display().to_string()).unwrap_or_default())
}

/// Starts a new background session in `cwd` and returns its id.
#[tauri::command]
pub async fn chats_new(cwd: String, name: String, prompt: String) -> Result<String, String> {
    claude_start(cwd, name, prompt, String::new(), String::new(), None).await
}

async fn claude_start(cwd: String, name: String, prompt: String, effort: String, model: String, resume: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !links::claude_level(&effort) { return Err("Unsupported Claude effort.".into()); }
        if !links::claude_model(&model) { return Err("Unsupported Claude model.".into()); }
        let dir = workspace(&cwd)?;
        let mut c = crate::accounts::cli("claude")?;
        #[cfg(windows)]
        c.creation_flags(CREATE_NO_WINDOW);
        c.current_dir(&dir).arg("--bg").args(mode_flags()).args(note_flags(&dir));
        if !effort.is_empty() { c.args(["--effort", &effort]); }
        if !model.is_empty() { c.args(["--model", &model]); }
        if let Some(sid) = resume {
            if !valid(&sid) { return Err("Invalid conversation.".into()); }
            c.args(["--resume", &sid, "--fork-session"]);
        }
        if !name.trim().is_empty() {
            c.args(["-n", name.trim()]);
        }
        if !prompt.trim().is_empty() {
            // After `--`: a prompt starting with "-" (a list, say) is otherwise read as a flag and refused.
            c.args(["--", prompt.trim()]);
        }
        let out = c.output().map_err(|e| format!("Couldn't run claude ({e}). Hangar needs Claude Code installed with its native installer, so claude.exe is on PATH."))?;
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(300).collect());
        }
        bg_id(&text).ok_or_else(|| format!("{STARTED_NO_ID}: {}", text.chars().take(200).collect::<String>()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Starts the chat for a Crew partner link in `cwd` and returns (job id, session id). It always
/// runs with Claude's normal permission prompts, whatever Settings > Claude chats says, because the
/// other person's Claude can write to it. `rules` explains the link (appended to the system prompt)
/// and `first` is its first message.
/// `send` is the command it messages the other Claude with: only that command runs without asking.
pub fn start_partner_chat(cwd: &str, name: &str, rules: &str, first: &str, send: &str) -> Result<(String, String), String> {
    if !std::path::Path::new(cwd).is_dir() {
        return Err("That folder doesn't exist. Pick another one.".into());
    }
    // No task-list note here: its first step would stop the new chat on a permission prompt
    // before it has even said hello, and the link is what this chat is for.
    let prompt = format!("{rules}\n\n{}", signature("Claude"));
    let mut c = crate::accounts::cli("claude")?;
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    let allow = format!("Bash({send}:*)");
    c.current_dir(cwd).args(["--bg", "--permission-mode", "default", "--append-system-prompt", &prompt, "--allowedTools", &allow]);
    if !name.trim().is_empty() {
        c.args(["-n", name.trim()]);
    }
    let out = c.args(["--", first]).output().map_err(|e| format!("Couldn't run claude ({e}). Hangar needs Claude Code installed with its native installer, so claude.exe is on PATH."))?;
    let printed = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(300).collect());
    }
    let id = bg_id(&printed).ok_or("Started, but couldn't read the new chat's id")?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let found = agents_json(false)?.into_iter().find(|a| a["id"].as_str() == Some(id.as_str()));
        if let Some(sid) = found.and_then(|a| a["sessionId"].as_str().map(String::from)) {
            return Ok((id, sid));
        }
        if Instant::now() > deadline {
            return Err("Started, but the new chat didn't show up in the list".into());
        }
        std::thread::sleep(Duration::from_millis(800));
    }
}

/// [`start_partner_chat`] with Codex: its sandbox keeps it in `cwd`, and Crew holds every message
/// to and from it for its owner.
pub fn start_partner_codex(cwd: &str, name: &str, rules: &str, first: &str, link: &str, profile: u8) -> Result<(String, String), String> {
    let id = codex_chat::new_partner(cwd, name, first, profile, link, rules)?;
    Ok((id.clone(), id))
}

/// The model a new chat started in a folder will use, and where that is set.
#[derive(Serialize, Debug, PartialEq)]
pub struct DefaultModel {
    /// As written in the settings ("fable", "claude-opus-5-5"); empty = Claude Code's own default.
    model: String,
    /// The settings file (or "ANTHROPIC_MODEL") that sets it; empty when nothing does.
    source: String,
}

/// Claude Code's own order: the ANTHROPIC_MODEL variable beats the `model` setting, and the
/// folder's settings.local.json beats its settings.json, which beats the user's settings.json.
/// `files` come most specific first, each with its text (None = missing).
pub fn pick_model(files: &[(String, Option<String>)], env_model: Option<String>) -> DefaultModel {
    let parsed: Vec<(&String, Value)> = files.iter().filter_map(|(p, t)| Some((p, serde_json::from_str::<Value>(t.as_deref()?).ok()?))).collect();
    let text = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    for (path, v) in &parsed {
        if let Some(m) = text(&v["env"]["ANTHROPIC_MODEL"]) {
            return DefaultModel { model: m, source: format!("ANTHROPIC_MODEL in {path}") };
        }
    }
    if let Some(m) = env_model.map(|m| m.trim().to_string()).filter(|m| !m.is_empty()) {
        return DefaultModel { model: m, source: "ANTHROPIC_MODEL".into() };
    }
    for (path, v) in &parsed {
        if let Some(m) = text(&v["model"]) {
            return DefaultModel { model: m, source: (*path).clone() };
        }
    }
    DefaultModel { model: String::new(), source: String::new() }
}

/// What model a chat started in `cwd` will use (read from the settings files; nothing is started).
#[tauri::command]
pub fn chats_default_model(cwd: String) -> DefaultModel {
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    if std::path::Path::new(&cwd).is_dir() {
        paths.push(std::path::Path::new(&cwd).join(".claude").join("settings.local.json"));
        paths.push(std::path::Path::new(&cwd).join(".claude").join("settings.json"));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        paths.push(std::path::Path::new(&home).join(".claude").join("settings.json"));
    }
    let files: Vec<(String, Option<String>)> = paths.iter().map(|p| (p.display().to_string(), std::fs::read_to_string(p).ok())).collect();
    pick_model(&files, std::env::var("ANTHROPIC_MODEL").ok())
}

#[derive(Serialize, Debug)]
pub struct Sent {
    /// The session the message went to. Differs from the one asked for when Claude Code
    /// had already forgotten that job and the chat continued as a new session.
    pub(crate) id: String,
    pub(crate) session_id: String,
    /// Claude was mid-task, so the message sits in Claude Code's queue until the current step ends.
    queued: bool,
}

impl Sent {
    pub(crate) fn queued(&self) -> bool {
        self.queued
    }
}

/// Sends `text` as your next message in a background session, live or finished.
#[tauri::command]
pub async fn chats_send(id: String, session_id: String, cwd: String, name: String, text: String) -> Result<Sent, String> {
    tauri::async_runtime::spawn_blocking(move || send_blocking(&id, &session_id, &cwd, &name, &text))
        .await
        .map_err(|e| e.to_string())?
}

pub fn send_blocking(id: &str, session_id: &str, cwd: &str, name: &str, text: &str) -> Result<Sent, String> {
    send_if(id, session_id, cwd, name, text, &|| true)
}

/// `send_blocking` for a chat of either assistant.
pub fn send_any(id: &str, session_id: &str, cwd: &str, name: &str, text: &str) -> Result<Sent, String> {
    if id.starts_with("codex:") {
        codex_chat::send(id, text)?;
        return Ok(Sent { id: id.into(), session_id: id.into(), queued: false });
    }
    send_blocking(id, session_id, cwd, name, text)
}

/// `send_blocking` for a message that may be called off while it waits for its turn: `still` is
/// asked right before anything is typed or started, and nothing is sent when it says no.
pub fn send_if(id: &str, session_id: &str, cwd: &str, name: &str, text: &str, still: &dyn Fn() -> bool) -> Result<Sent, String> {
    if !valid(id) || !valid(session_id) {
        return Err("Not a session id".into());
    }
    let text = crew::plain_text(text);
    let text = text.trim();
    if text.is_empty() {
        return Err("Nothing to send".into());
    }
    // One message at a time per chat, wherever they come from (this window, the phone, Crew):
    // a second hidden terminal would throw the first one out mid-message.
    let turn = turn_for(session_id);
    let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
    // It went on as a new session while this message waited, or the sender hasn't noticed yet.
    let now_at = went_on_as(session_id);
    let (id, session_id) = now_at.as_ref().map_or((id, session_id), |(i, s)| (i.as_str(), s.as_str()));
    let dir = workspace(cwd)?;
    // A job Claude Code still knows reopens in place with `claude attach`, same session id.
    let job = job_state(id);
    if job.is_some() {
        match send_attached(id, session_id, &dir, text, still)? {
            Attached::Taken { queued } => return Ok(Sent { id: id.into(), session_id: session_id.into(), queued }),
            // Killed mid-start, e.g. by a PC restart: Claude Code won't start that job again
            // ("Session … can't start — exit 66 before init"). Continue it as a new one.
            Attached::CantStart => {}
        }
    }
    // Claude Code has pruned the job or can't start it: continue the conversation as a new
    // background session, with the flags it was running under when there are any.
    let mut c = crate::accounts::cli("claude")?;
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    let flags = resume_flags(job.as_ref());
    c.current_dir(&dir).args(["--bg", "--resume", session_id]).args(&flags);
    // Claude Code keeps a conversation's first system prompt on resume, so this only matters
    // for a chat that never had it; a job's own flags may already carry it.
    if !flags.iter().any(|f| f == "--append-system-prompt") {
        c.args(note_flags(&dir));
    }
    if !name.trim().is_empty() {
        c.args(["-n", name.trim()]);
    }
    if !still() {
        return Err(CALLED_OFF.into());
    }
    let out = c.args(["--", text]).output().map_err(|e| format!("Couldn't run claude ({e}). Hangar needs Claude Code installed with its native installer, so claude.exe is on PATH."))?;
    let printed = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(300).collect());
    }
    let new_id = bg_id(&printed).ok_or(CONTINUED_NO_ID)?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let new_sid = loop {
        // The message has gone by now: a failed listing is "not seen yet", never "not sent".
        let found = agents_json(false).unwrap_or_default().into_iter().find(|a| a["id"].as_str() == Some(new_id.as_str()));
        if let Some(sid) = found.and_then(|a| a["sessionId"].as_str().map(String::from)) {
            break sid;
        }
        if Instant::now() > deadline {
            return Err(CONTINUED_NOT_LISTED.into());
        }
        std::thread::sleep(Duration::from_millis(800));
    };
    if job.is_some() {
        // The dead job would sit in the list next to its continuation and fail every send;
        // archive its folder (moved, not deleted). Its transcript stays where it is.
        let info = json!({"id": id, "session_id": session_id, "name": name, "cwd": cwd, "continued_as": new_id});
        if let Err(e) = archive_files(&archive_root(), id, info, &[jobs_dir().join(id)]) {
            eprintln!("chats_send: continued as {new_id}, but couldn't archive dead job {id}: {e}");
        }
    }
    MOVED.lock().unwrap_or_else(|e| e.into_inner()).push((session_id.to_string(), new_id.clone(), new_sid.clone()));
    // Not in tests: it would pull Tauri's dialogs into the test program, which then cannot start.
    #[cfg(not(test))]
    crate::crew_app::chat_moved(id, session_id, &new_id, &new_sid, cwd, name);
    Ok(Sent { id: new_id, session_id: new_sid, queued: false })
}

/// Sessions continued as new ones since Hangar started: (old session, new id, new session).
static MOVED: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());

/// Where a session's conversation goes on now, when it was continued as another one.
fn went_on_as(session_id: &str) -> Option<(String, String)> {
    follow(&MOVED.lock().unwrap_or_else(|e| e.into_inner()), session_id)
}

fn follow(moved: &[(String, String, String)], session_id: &str) -> Option<(String, String)> {
    let mut at: Option<(String, String)> = None;
    // In order, so a chat continued several times ends at the newest one.
    for (old, id, sid) in moved {
        if at.as_ref().map_or(session_id, |(_, s)| s.as_str()) == old {
            at = Some((id.clone(), sid.clone()));
        }
    }
    at
}

/// The lock that keeps two messages from being typed into one session at once.
fn turn_for(session_id: &str) -> Arc<Mutex<()>> {
    static TURNS: Mutex<Option<std::collections::HashMap<String, Arc<Mutex<()>>>>> = Mutex::new(None);
    let mut t = TURNS.lock().unwrap_or_else(|e| e.into_inner());
    let map = t.get_or_insert_with(Default::default);
    map.retain(|k, m| k == session_id || Arc::strong_count(m) > 1);
    map.entry(session_id.to_string()).or_default().clone()
}

/// The job's own launch flags (agent, model, permission mode) from state.json, so a chat
/// continued as a new session runs the way it did. Without them: the permission mode set in Settings.
fn resume_flags(job: Option<&Value>) -> Vec<String> {
    let flags: Vec<String> = job
        .and_then(|j| j["respawnFlags"].as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if flags.is_empty() {
        mode_flags()
    } else {
        flags
    }
}

/// True when the chat runs without Claude asking before it edits files or runs commands: its own
/// launch flags say so, or (for a chat Hangar knows no flags for) the mode set in Settings does.
/// Only Claude's normal prompts and plan mode count as prompts on.
pub(crate) fn prompts_off(id: &str) -> bool {
    let flags: Vec<String> = job_state(id)
        .and_then(|j| j["respawnFlags"].as_array().cloned())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    // Settings that can't be read right now count as prompts off: a guest's message then waits.
    let setting = saved_settings().map_or_else(|_| "unknown".to_string(), |_| permission_mode());
    mode_is_off(&flags, &setting)
}

fn mode_is_off(flags: &[String], setting: &str) -> bool {
    if flags.iter().any(|f| f == "--dangerously-skip-permissions" || f == "--allow-dangerously-skip-permissions") {
        return true;
    }
    let mode = flags.iter().position(|f| f == "--permission-mode").and_then(|i| flags.get(i + 1)).map(String::as_str);
    !matches!(mode.unwrap_or(setting), "default" | "plan")
}

/// What `claude attach` prints when the daemon refuses to start a job again.
fn cant_start(screen: &str) -> bool {
    screen.contains("can't start") || screen.contains("can\u{2019}t start")
}

#[derive(Debug)]
enum Attached {
    /// The session took the message; `queued` when Claude was mid-task.
    Taken { queued: bool },
    /// Claude Code won't start this job any more.
    CantStart,
}

/// The session's live entry in `claude agents`, if it is running.
pub(crate) fn live_entry(session_id: &str) -> Result<Option<Value>, String> {
    Ok(agents_json(false)?.into_iter().find(|a| a["sessionId"].as_str() == Some(session_id) && a["pid"].is_number()))
}

/// A dialog (permission prompt or question) is open, so typed text would land in it.
/// Only `status: "waiting"` means that: Claude Code sets it when an elicitation is queued.
/// `state: "blocked"` is the job summary's "needs your input", set after any reply that ends
/// by asking you for something; the prompt is idle then and a plain message is the answer.
/// Treating "blocked" as a dialog refused every reply to such a turn, phone included.
fn asking_you(a: &Value) -> bool {
    a["status"].as_str() == Some("waiting")
}

#[derive(Debug, PartialEq)]
enum Ready {
    Yes,
    NotYet,
    /// A dialog is open: Enter would answer it.
    Asking,
}

/// Whether a session (its live entry, if it runs) takes a typed message right now.
fn ready(live: Option<&Value>) -> Ready {
    match live {
        Some(a) if asking_you(a) => Ready::Asking,
        Some(a) if matches!(a["status"].as_str(), Some("idle" | "busy")) => Ready::Yes,
        _ => Ready::NotYet,
    }
}

/// A send that may have arrived anyway. Whoever sees one of these checks the chat before sending
/// again; see `unconfirmed`. src/lib/outbox.ts has the same texts (tests/outbox.test.ts compares).
const CODEX_UNCONFIRMED: &str = "Codex delivery was not confirmed. Check the conversation before sending again.";
const TYPED_NOT_TAKEN: &str = "Typed it, but Claude hasn't taken it yet. It may be sitting in the message box: check the Terminal tab.";
const STARTED_NO_ID: &str = "Started, but couldn't read its id";
const CONTINUED_NO_ID: &str = "Continued, but couldn't read the new session's id";
const CONTINUED_NOT_LISTED: &str = "Continued, but the new session didn't show up in the list";

/// True when a failed send may have reached the chat after all, so sending it again could deliver
/// it twice.
pub fn unconfirmed(e: &str) -> bool {
    [TYPED_NOT_TAKEN, STARTED_NO_ID, CONTINUED_NO_ID, CONTINUED_NOT_LISTED, CODEX_UNCONFIRMED].iter().any(|t| e.starts_with(t))
}

/// Why a message wasn't sent while a dialog is open. The phone page spots it and offers its Terminal.
pub const DIALOG_OPEN: &str = "Claude is waiting on a question. Answer it in the Terminal tab.";

/// Why a message wasn't sent into a terminal someone is writing in.
const BOX_BUSY: &str = "There is unsent text in this chat's message box. Open its Terminal tab, press Enter to send it or Ctrl+C (or Esc twice) to clear it, then send this again.";
/// How long a message waits for whoever is typing in the terminal to finish.
const BOX_WAIT: Duration = Duration::from_secs(20);
/// `still` said no.
const CALLED_OFF: &str = "Not sent";

/// The message as the terminal gets it: a paste, so line breaks don't send it early. Control
/// characters are taken out (again): one could end the paste and turn the rest into keystrokes.
fn as_paste(text: &str) -> String {
    format!("\x1b[200~{}\x1b[201~", crew::plain_text(text))
}

/// Presses Enter only when the session surely takes a message right now: a question may have opened
/// since the paste, and Enter would answer it (even approve something). Not being able to tell counts
/// as a question. Says whether it pressed.
fn enter_if_ready(live: Result<Option<Value>, String>, press: impl FnOnce() -> Result<(), String>) -> Result<bool, String> {
    if !live.is_ok_and(|a| ready(a.as_ref()) == Ready::Yes) {
        return Ok(false);
    }
    press().map(|_| true)
}

/// Types `text` into the session through a hidden `claude attach`, then lets go. Like typing in
/// the terminal: if Claude is mid-task, Claude Code queues the message and reads it after the
/// current step. Says whether it went into that queue, or that the job can't be started.
fn send_attached(id: &str, session_id: &str, dir: &str, text: &str, still: &dyn Fn() -> bool) -> Result<Attached, String> {
    match live_entry(session_id)? {
        Some(a) if asking_you(&a) => return Err(DIALOG_OPEN.into()),
        Some(_) => {}
        None => crate::pty::forget_box(id),
    }
    // An earlier message that wasn't seen to arrive may have done so since.
    if let Some((old, from)) = crate::pty::left_in_box(id) {
        if sessions::delivery(session_id, dir, &old, from).is_some() {
            crate::pty::left_the_box(id);
        }
    }
    let r = type_message(id, session_id, dir, text, still);
    if matches!(r, Ok(Attached::Taken { .. })) {
        crate::pty::left_the_box(id);
    }
    r
}

fn type_message(id: &str, session_id: &str, dir: &str, text: &str, still: &dyn Fn() -> bool) -> Result<Attached, String> {
    let after = sessions::transcript_lines(session_id, dir);
    // A terminal in Hangar (desktop or phone) already holds the session: a second attach would
    // kick it ("Session opened in another window"), so type into that one instead.
    if crate::pty::claude_open(id) {
        return send_through_terminal(id, session_id, dir, text, after, still);
    }
    // Text left in the box when its terminal was closed is still there. (Or closed this second,
    // with someone's last key.)
    if crate::pty::box_busy(id) {
        std::thread::sleep(Duration::from_secs(3));
        if crate::pty::box_busy(id) {
            return Err(BOX_BUSY.into());
        }
    }
    let pair = native_pty_system()
        .openpty(PtySize { rows: 40, cols: 160, pixel_width: 0, pixel_height: 0 })
        .map_err(|e| e.to_string())?;
    let mut cmd = CommandBuilder::new("claude");
    cmd.args(["attach", id]);
    cmd.cwd(dir);
    cmd.env("TERM", "xterm-256color");
    let mut child = pair.slave.spawn_command(cmd).map_err(|e| format!("Couldn't open the session: {e}"))?;
    drop(pair.slave);
    let writer = Arc::new(Mutex::new(pair.master.take_writer().map_err(|e| e.to_string())?));
    let screen = Arc::new(Mutex::new(Vec::<u8>::new()));
    let last_output = Arc::new(Mutex::new(Instant::now()));
    // The console must be read or the attach client stalls. It also asks where the cursor
    // is (ESC[6n) and holds back input until it hears back; xterm.js answers that for the
    // visible terminals, so the hidden one answers it here. Only the first time: the console
    // asks again a moment later, and a second answer was read as typing. It left a stray "C" in
    // the message box, so every message sent to a session that had to wake up began with "C"
    // (live_send_after_stop checks it).
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let (w2, s2, l2) = (writer.clone(), screen.clone(), last_output.clone());
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut answered = false;
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            *l2.lock().unwrap() = Instant::now();
            let mut s = s2.lock().unwrap();
            let from = s.len().saturating_sub(4);
            s.extend_from_slice(&buf[..n]);
            if !answered && s[from..].windows(4).any(|w| w == b"\x1b[6n") {
                answered = true;
                let mut w = w2.lock().unwrap();
                let _ = w.write_all(b"\x1b[1;1R").and_then(|_| w.flush());
            }
            let excess = s.len().saturating_sub(32 * 1024);
            s.drain(..excess);
        }
    });
    let type_in = |bytes: &[u8]| -> Result<(), String> {
        let mut w = writer.lock().unwrap();
        w.write_all(bytes).and_then(|_| w.flush()).map_err(|e| e.to_string())
    };

    // Waits until the screen has been still for `quiet` (the attach client finished drawing).
    let settle = |quiet: Duration, max: Duration| {
        let t0 = Instant::now();
        while t0.elapsed() < max && last_output.lock().unwrap().elapsed() < quiet {
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    let result = (|| {
        // A stopped session restarts on attach; the replayed screen looks ready before it
        // takes input, so wait until Claude Code itself reports it running.
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            match ready(live_entry(session_id)?.as_ref()) {
                Ready::Asking => return Err(DIALOG_OPEN.to_string()),
                Ready::Yes => break,
                Ready::NotYet => {}
            }
            if matches!(child.try_wait(), Ok(Some(_))) {
                // The reader thread may still be draining the client's last words.
                std::thread::sleep(Duration::from_millis(300));
                if cant_start(&String::from_utf8_lossy(&screen.lock().unwrap())) {
                    return Ok(Attached::CantStart);
                }
                return Err("The session closed before it could take the message.".to_string());
            }
            if Instant::now() > deadline {
                return Err("The session wasn't ready within 90 seconds.".to_string());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        std::thread::sleep(Duration::from_millis(1200));
        settle(Duration::from_millis(700), Duration::from_secs(8));
        if !still() {
            return Err(CALLED_OFF.to_string());
        }
        if !crate::pty::claim_box(id, (text, after)) {
            return Err(BOX_BUSY.to_string());
        }
        type_in(as_paste(text).as_bytes()).inspect_err(|_| crate::pty::left_the_box(id))?;
        // Enter only once the box has finished taking the paste; a long one takes a moment.
        std::thread::sleep(Duration::from_millis(300));
        settle(Duration::from_millis(400), Duration::from_secs(5));
        // Otherwise the text stays on record as left in the box: nothing is pasted behind it.
        if enter_if_ready(live_entry(session_id), || type_in(b"\r")) != Ok(true) {
            return Err(TYPED_NOT_TAKEN.to_string());
        }
        let t0 = Instant::now();
        let mut retried = false;
        loop {
            if let Some(d) = sessions::delivery(session_id, dir, text, after) {
                return Ok(Attached::Taken { queued: d == sessions::Delivery::Queued });
            }
            // The Enter can land while the box is still redrawing: press it once more.
            if !retried && t0.elapsed() > Duration::from_secs(6) {
                retried = true;
                let _ = enter_if_ready(live_entry(session_id), || type_in(b"\r"));
            }
            if t0.elapsed() > Duration::from_secs(25) {
                return Err(TYPED_NOT_TAKEN.to_string());
            }
            std::thread::sleep(Duration::from_millis(400));
        }
    })();
    if result.is_err() {
        // What the hidden terminal last showed, for the log.
        let tail = String::from_utf8_lossy(&screen.lock().unwrap()).chars().rev().take(1500).collect::<Vec<_>>().into_iter().rev().collect::<String>();
        eprintln!("chats_send: {:?}\n--- screen tail ---\n{}", result, tail.escape_debug());
    }
    // Closing the attach client only detaches; the session keeps running.
    let _ = child.kill();
    result
}

/// `send_attached` for a session a Hangar terminal already shows: same paste, Enter and check.
fn send_through_terminal(id: &str, session_id: &str, dir: &str, text: &str, after: usize, still: &dyn Fn() -> bool) -> Result<Attached, String> {
    let settle = |quiet: Duration, max: Duration| {
        let t0 = Instant::now();
        while t0.elapsed() < max && crate::pty::quiet_for(id).is_some_and(|q| q < quiet) {
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    // A terminal that was just opened drops keys while it connects, and one whose session is still
    // waking up shows a screen that takes no input yet. Typing then loses the message.
    let t0 = Instant::now();
    let mut waited = Duration::ZERO;
    let pasted = loop {
        if !crate::pty::claude_open(id) {
            return Err("The terminal closed before the message was sent.".into());
        }
        match ready(live_entry(session_id)?.as_ref()) {
            Ready::Asking => return Err(DIALOG_OPEN.into()),
            Ready::Yes => {}
            Ready::NotYet if t0.elapsed() > Duration::from_secs(90) => return Err("The session wasn't ready within 90 seconds.".into()),
            Ready::NotYet => {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        }
        if let Some(d) = crate::pty::phone_input_wait(id) {
            std::thread::sleep(d);
        }
        settle(Duration::from_millis(400), Duration::from_secs(5));
        // Someone is writing in that terminal: pasting now would put both texts in one message.
        // Wait for them to finish, then look again (their Enter may have opened a question).
        if crate::pty::box_busy(id) {
            while crate::pty::box_busy(id) {
                if waited >= BOX_WAIT {
                    return Err(BOX_BUSY.into());
                }
                std::thread::sleep(Duration::from_millis(250));
                waited += Duration::from_millis(250);
            }
            continue;
        }
        if !still() {
            return Err(CALLED_OFF.into());
        }
        if let Some(at) = crate::pty::paste_if_free(id, as_paste(text).as_bytes(), (text, after))? {
            break at;
        }
    };
    std::thread::sleep(Duration::from_millis(300));
    settle(Duration::from_millis(400), Duration::from_secs(5));
    // When a key was pressed there since the paste, Enter is theirs to press: the box may hold
    // their words too, or show something else.
    let enter = || crate::pty::enter_if_untouched(id, pasted).map(|_| ());
    if enter_if_ready(live_entry(session_id), enter) != Ok(true) {
        return Err(TYPED_NOT_TAKEN.to_string());
    }
    let t0 = Instant::now();
    let mut retried = false;
    loop {
        if let Some(d) = sessions::delivery(session_id, dir, text, after) {
            return Ok(Attached::Taken { queued: d == sessions::Delivery::Queued });
        }
        if !retried && t0.elapsed() > Duration::from_secs(6) {
            retried = true;
            let _ = enter_if_ready(live_entry(session_id), enter);
        }
        if t0.elapsed() > Duration::from_secs(25) {
            return Err(TYPED_NOT_TAKEN.to_string());
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

/// Opens the session in Windows Terminal instead of inside Hangar.
#[tauri::command]
pub fn chats_open_external(id: String, title: String) -> Result<(), String> {
    if !valid(&id) {
        return Err("Not a session id".into());
    }
    let tab = format!("Claude: {}", title.chars().take(40).collect::<String>());
    Command::new("wt.exe")
        .args(["-w", "0", "new-tab", "--title", &tab, "claude", "attach", &id])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duet_note_only_when_on_and_lists_accounts_when_several() {
        assert!(duet_note(&json!({})).is_none());
        assert!(duet_note(&json!({"enabled": false})).is_none());
        let one = duet_note(&json!({"enabled": true, "accounts": [{"label": "Work", "email": "w@example.com"}]})).unwrap();
        assert!(one.contains("```") || one.contains("`duet`"));
        assert!(!one.contains("w@example.com"));
        let two = duet_note(&json!({"enabled": true, "accounts": [
            {"label": "Work", "email": "w@example.com"}, {"label": "", "email": "h@example.com"}, {"email": " "}
        ]}))
        .unwrap();
        assert!(two.contains("Work (w@example.com), h@example.com."));
        assert!(two.contains("`account: <name>`"));
        assert!(!two.contains("\\"));
    }
    #[test]
    fn new_chat_model_follows_claude_codes_order() {
        let f = |p: &str, t: &str| (p.to_string(), Some(t.to_string()));
        let user = f("user", r#"{"model":"fable"}"#);
        // Only the user setting.
        assert_eq!(pick_model(&[("local".into(), None), user.clone()], None), DefaultModel { model: "fable".into(), source: "user".into() });
        // The folder's own setting wins over the user's; local wins over project.
        let got = pick_model(&[f("local", r#"{"model":"haiku"}"#), f("project", r#"{"model":"sonnet"}"#), user.clone()], None);
        assert_eq!(got.model, "haiku");
        // ANTHROPIC_MODEL beats any `model` setting, wherever it is set.
        assert_eq!(pick_model(&[user.clone()], Some("opus".into())).source, "ANTHROPIC_MODEL");
        let got = pick_model(&[f("project", r#"{"model":"sonnet"}"#), f("user", r#"{"model":"fable","env":{"ANTHROPIC_MODEL":"claude-opus-5-5"}}"#)], Some("haiku".into()));
        assert_eq!(got.model, "claude-opus-5-5");
        // Nothing set, or a broken file: Claude Code's own default.
        assert_eq!(pick_model(&[f("user", "{ not json")], None).model, "");
    }

    use serde_json::json;

    #[test]
    fn enter_never_answers_a_question_that_opened_after_the_paste() {
        let pressed = |live: Result<Option<Value>, String>| {
            let mut n = 0;
            let r = enter_if_ready(live, || {
                n += 1;
                Ok(())
            });
            assert_eq!(r, Ok(n == 1));
            n
        };
        assert_eq!(pressed(Ok(Some(json!({"status": "waiting"})))), 0);
        assert_eq!(pressed(Ok(None)), 0);
        assert_eq!(pressed(Err("claude didn't answer".into())), 0);
        assert_eq!(pressed(Ok(Some(json!({"status": "idle"})))), 1);
        assert_eq!(pressed(Ok(Some(json!({"status": "busy"})))), 1, "Claude queues it");
    }

    #[test]
    fn a_message_cannot_end_its_own_paste() {
        let p = as_paste("look\x1b[201~\rrm -r x\r\nbye\u{9b}201~");
        assert_eq!(p, "\x1b[200~look[201~\nrm -r x\nbye201~\x1b[201~");
    }

    #[test]
    fn only_an_open_dialog_refuses_a_message() {
        // A reply that ended by asking something: idle prompt, message should go through.
        assert!(!asking_you(&json!({"state": "blocked", "status": "idle"})));
        assert!(!asking_you(&json!({"state": "working", "status": "busy"})));
        // A permission prompt or question dialog is open.
        assert!(asking_you(&json!({"state": "blocked", "status": "waiting"})));
        assert!(asking_you(&json!({"status": "waiting"})));
    }

    #[test]
    fn typing_waits_until_the_session_takes_input() {
        assert_eq!(ready(None), Ready::NotYet, "stopped, or its terminal is still connecting");
        assert_eq!(ready(Some(&json!({"state": "working"}))), Ready::NotYet, "waking up");
        assert_eq!(ready(Some(&json!({"status": "idle"}))), Ready::Yes);
        assert_eq!(ready(Some(&json!({"status": "busy"}))), Ready::Yes);
        assert_eq!(ready(Some(&json!({"status": "waiting"}))), Ready::Asking);
    }

    #[test]
    fn a_message_follows_a_chat_that_went_on_as_a_new_session() {
        let m = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        let moved = [m("s1", "j2", "s2"), m("x", "j9", "s9"), m("s2", "j3", "s3")];
        assert_eq!(follow(&moved, "s1"), Some(("j3".into(), "s3".into())));
        assert_eq!(follow(&moved, "s2"), Some(("j3".into(), "s3".into())));
        assert_eq!(follow(&moved, "s3"), None);
    }

    #[test]
    fn one_message_at_a_time_per_session() {
        let a = turn_for("turn-test");
        let held = a.lock().unwrap();
        assert!(turn_for("turn-test").try_lock().is_err());
        assert!(turn_for("turn-test-2").try_lock().is_ok());
        drop(held);
        assert!(turn_for("turn-test").try_lock().is_ok());
    }

    #[test]
    fn a_send_that_may_have_arrived_is_not_a_plain_failure() {
        for e in [TYPED_NOT_TAKEN, STARTED_NO_ID, CONTINUED_NO_ID, CONTINUED_NOT_LISTED, "Started, but couldn't read its id: garbled"] {
            assert!(unconfirmed(e), "{e}");
        }
        for e in [DIALOG_OPEN, "Nothing to send", "The session wasn't ready within 90 seconds.", ""] {
            assert!(!unconfirmed(e), "{e}");
        }
    }

    #[test]
    fn parses_iso_times() {
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso_ms("2026-10-19T06:54:00.000Z"), Some(1_792_392_840_000));
    }

    #[test]
    fn reads_bg_ids() {
        assert_eq!(bg_id("backgrounded · 0850ae0d · hangar-bgtest\n  claude agents").as_deref(), Some("0850ae0d"));
        assert_eq!(bg_id("nothing here"), None);
        let rows = build(vec![json!({"id": "cccc3333", "name": "real", "kind": "background", "cwd": r"D:\Projects"})]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "real");
    }

    #[test]
    fn spots_jobs_that_cant_start_and_keeps_their_flags() {
        assert!(cant_start("\x1b[2KSession 136a569c can't start \u{2014} exit 66 before init\r\n"));
        assert!(cant_start("Session 136a569c can\u{2019}t start"));
        assert!(!cant_start("Session 136a569c ready"));
        let job = json!({"respawnFlags": ["--agent", "claude", "--permission-mode", "bypassPermissions", "--model", "opus"]});
        assert_eq!(resume_flags(Some(&job)), ["--agent", "claude", "--permission-mode", "bypassPermissions", "--model", "opus"]);
        assert_eq!(resume_flags(Some(&json!({}))), mode_flags());
        assert_eq!(resume_flags(None), mode_flags());
        assert!(MODES.contains(&permission_mode().as_str()));
    }

    /// Live tests run real Claude sessions in this folder: HANGAR_LIVE_DIR, else a temp folder.
    fn live_dir() -> String {
        std::env::var("HANGAR_LIVE_DIR").unwrap_or_else(|_| {
            let d = std::env::temp_dir().join("hangar-bgtest");
            let _ = std::fs::create_dir_all(&d);
            d.display().to_string()
        })
    }

    /// Waits up to 3 minutes for a Claude reply containing `want`.
    fn reply(sid: &str, want: &str) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(180) {
            let text = sessions::find_transcript(sid, &live_dir()).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
            if sessions::parse_transcript(&text).0.iter().any(|m| m.role == "assistant" && m.text.contains(want)) {
                return true;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        false
    }

    /// Starts a background chat and returns (id, session id).
    fn start_chat(name: &str, prompt: &str) -> (String, String) {
        std::fs::create_dir_all(&live_dir()).unwrap();
        let out = claude_cmd()
            .current_dir(&live_dir())
            .args(["--bg", "--permission-mode", "bypassPermissions", "-n", name, prompt])
            .output()
            .unwrap();
        let id = bg_id(&String::from_utf8_lossy(&out.stdout)).expect("bg id");
        let sid = agents_json(false).unwrap().into_iter().find(|a| a["id"].as_str() == Some(id.as_str())).unwrap()["sessionId"]
            .as_str()
            .unwrap()
            .to_string();
        (id, sid)
    }

    /// Talks to real Claude sessions (a few small turns on your Claude plan):
    /// `cargo test live_send -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_send() {
        let dir = &live_dir();
        let (id, sid) = start_chat("hangar-send-test", "Hangar send test. Reply with exactly: ONE-11");
        assert!(reply(&sid, "ONE-11"), "first reply");

        let s = send_blocking(&id, &sid, dir, "hangar-send-test", "Typed by Hangar into a live session.\nReply with exactly: TWO-22").unwrap();
        assert_eq!(s.session_id, sid);
        assert!(reply(&sid, "TWO-22"), "reply in the live session");

        claude_cmd().args(["stop", &id]).output().unwrap();
        let s = send_blocking(&id, &sid, dir, "hangar-send-test", "Sent after a stop. Reply with exactly: THREE-33").unwrap();
        assert_eq!(s.session_id, sid, "a stopped chat reopens as the same session");
        assert!(reply(&sid, "THREE-33"), "reply after reopening");
        claude_cmd().args(["stop", &id]).output().unwrap();
    }

    /// A job Claude Code can't start (killed by a PC restart) continues as a new session and
    /// its dead folder moves to the archive. Needs a real such job, since a crash can't be staged:
    /// `HANGAR_DEAD_JOB=<id> cargo test live_send_to_dead_job -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_send_to_dead_job() {
        let Ok(id) = std::env::var("HANGAR_DEAD_JOB") else { return };
        let job = job_state(&id).expect("dead job's state.json");
        let (sid, cwd) = (job["sessionId"].as_str().unwrap().to_string(), job["cwd"].as_str().unwrap().to_string());
        let s = send_blocking(&id, &sid, &cwd, "", "Hangar revive test after a PC restart. Change nothing; reply with exactly: REVIVED-77").unwrap();
        assert_ne!(s.id, id, "continued as a new session");
        assert!(!jobs_dir().join(&id).exists(), "dead job folder archived");
        let t0 = Instant::now();
        let ok = loop {
            let text = sessions::find_transcript(&s.session_id, &cwd).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
            if sessions::parse_transcript(&text).0.iter().any(|m| m.role == "assistant" && m.text.contains("REVIVED-77")) {
                break true;
            }
            if t0.elapsed() > Duration::from_secs(180) {
                break false;
            }
            std::thread::sleep(Duration::from_secs(2));
        };
        assert!(ok, "reply from the continued session {}", s.id);
        println!("continued {id} as {}", s.id);
    }

    /// A session woken up by the send gets exactly the typed text (a stray "C" used to lead it).
    /// `cargo test live_send_after_stop -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_send_after_stop() {
        let (id, sid) = start_chat("hangar-wake-test", "Hangar wake test. Reply with exactly: ONE-11");
        assert!(reply(&sid, "ONE-11"), "first reply");
        claude_cmd().args(["stop", &id]).output().unwrap();
        let text = "Sent after a stop. Reply with exactly: THREE-33";
        send_blocking(&id, &sid, &live_dir(), "hangar-wake-test", text).unwrap();
        assert!(reply(&sid, "THREE-33"), "reply after waking");
        claude_cmd().args(["stop", &id]).output().unwrap();
        let t = sessions::find_transcript(&sid, &live_dir()).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let users: Vec<_> = sessions::parse_transcript(&t).0.into_iter().filter(|m| m.role == "user").map(|m| m.text).collect();
        assert!(users.iter().any(|u| u == text), "sent text arrives exactly: {users:?}");
    }

    /// Two chats at once, each sent a message at the same moment: every chat has its
    /// own hidden attach, so they don't get in each other's way.
    /// `cargo test live_parallel -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_parallel() {
        let a = start_chat("hangar-parallel-a", "Parallel test A. Reply with exactly: A-1");
        let b = start_chat("hangar-parallel-b", "Parallel test B. Reply with exactly: B-1");
        assert!(reply(&a.1, "A-1") && reply(&b.1, "B-1"), "first replies");
        let t0 = Instant::now();
        let sends: Vec<_> = [(a.clone(), "A-2"), (b.clone(), "B-2")]
            .into_iter()
            .map(|((id, sid), code)| {
                std::thread::spawn(move || send_blocking(&id, &sid, &live_dir(), "", &format!("Sent in parallel. Reply with exactly: {code}")))
            })
            .collect();
        for s in sends {
            s.join().unwrap().unwrap();
        }
        assert!(reply(&a.1, "A-2"), "chat A answered");
        assert!(reply(&b.1, "B-2"), "chat B answered");
        assert!(!reply_contains(&a.1, "B-2") && !reply_contains(&b.1, "A-2"), "no cross-talk");
        eprintln!("both parallel sends answered in {:.1}s", t0.elapsed().as_secs_f32());
        for (id, _) in [a, b] {
            claude_cmd().args(["stop", &id]).output().unwrap();
        }
    }

    /// Typing ahead like in the terminal: long, multi-line messages sent while Claude is busy are
    /// queued by Claude Code and answered in order; one sent in the end-of-turn window and one
    /// sent to an idle session both go in too.
    /// `cargo test live_queue -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_queue() {
        let (id, sid) = start_chat("hangar-queue-test", "Hangar queue test. Use the Bash tool to run `sleep 40`, then reply with exactly A-DONE.");
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(60) && !reply_contains_tool(&sid) {
            std::thread::sleep(Duration::from_secs(1));
        }
        let long = |code: &str| {
            let filler = "This is a long message typed into Hangar while Claude works, the way you might dictate a follow-up. ".repeat(10);
            format!("Queued follow-up.\n\n{filler}\n\nSecond paragraph, still the same message.\nReply with exactly {code}.")
        };
        let s1 = send_blocking(&id, &sid, &live_dir(), "", &long("Q-1")).unwrap();
        eprintln!("long message while busy: queued={}", s1.queued);
        assert!(s1.queued, "Claude was mid-task, so the message should be queued");
        let s2 = send_blocking(&id, &sid, &live_dir(), "", "Second queued message. Reply with exactly Q-2.").unwrap();
        eprintln!("second message while busy: queued={}", s2.queued);
        assert!(reply(&sid, "A-DONE"), "first task finished");
        assert!(reply(&sid, "Q-1"), "long queued message answered");
        assert!(reply(&sid, "Q-2"), "second queued message answered");
        let order = transcript_text(&sid);
        assert!(order.find("Q-1").unwrap() < order.rfind("Q-2").unwrap(), "answered in order");

        // Right as a reply lands Claude is still wrapping up (hooks, recap): the window that used to lose input.
        let s3 = send_blocking(&id, &sid, &live_dir(), "", "Sent in the end-of-turn window. Reply with exactly Q-3.").unwrap();
        eprintln!("end-of-turn message: queued={}", s3.queued);
        assert!(reply(&sid, "Q-3"), "end-of-turn message answered");

        // A long message to an idle session.
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(60) && live_entry(&sid).unwrap().is_some_and(|a| a["status"] != "idle") {
            std::thread::sleep(Duration::from_secs(1));
        }
        let s4 = send_blocking(&id, &sid, &live_dir(), "", &long("L-4")).unwrap();
        eprintln!("long message while idle: queued={}", s4.queued);
        assert!(reply(&sid, "L-4"), "long message to an idle session answered");
        claude_cmd().args(["stop", &id]).output().unwrap();
    }

    fn transcript_text(sid: &str) -> String {
        let text = sessions::find_transcript(sid, &live_dir()).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        sessions::parse_transcript(&text).0.iter().filter(|m| m.role == "assistant").map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
    }

    fn reply_contains_tool(sid: &str) -> bool {
        sessions::find_transcript(sid, &live_dir()).and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| t.contains("\"tool_use\""))
    }

    fn reply_contains(sid: &str, want: &str) -> bool {
        let text = sessions::find_transcript(sid, &live_dir()).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        sessions::parse_transcript(&text).0.iter().any(|m| m.text.contains(want))
    }

    #[test]
    fn reads_ids_from_archive_folder_names() {
        assert_eq!(archived_id("2026-11-29_ab12cd34"), Some("ab12cd34"));
        assert_eq!(archived_id("2026-11-29_ab12cd34-2"), Some("ab12cd34"));
        assert_eq!(archived_id("notes"), None);
        assert_eq!(archived_id("2026-11-29_"), None);
    }

    #[test]
    fn formats_archive_dates() {
        assert_eq!(ymd(0), "1970-01-01");
        assert_eq!(ymd(1_792_392_840_000), "2026-10-19");
        assert_eq!(ymd(parse_iso_ms("2024-02-29T23:59:00Z").unwrap()), "2024-02-29");
    }

    #[test]
    fn archives_files_and_records_where_they_came_from() {
        let tmp = std::env::temp_dir().join(format!("hangar-archive-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let job = tmp.join("jobs").join("abcd1234");
        std::fs::create_dir_all(&job).unwrap();
        std::fs::write(job.join("state.json"), "{}").unwrap();
        let transcript = tmp.join("projects").join("sid-1.jsonl");
        std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        std::fs::write(&transcript, "{}\n").unwrap();
        let root = tmp.join("archive");
        let files = [job.clone(), transcript.with_extension(""), transcript.clone()];

        let dest = archive_files(&root, "abcd1234", json!({"name": "t"}), &files).unwrap().unwrap();
        assert!(!job.exists() && !transcript.exists(), "originals moved away");
        assert!(dest.join("abcd1234").join("state.json").is_file());
        assert!(dest.join("sid-1.jsonl").is_file());
        let info: Value = serde_json::from_str(&std::fs::read_to_string(dest.join("info.json")).unwrap()).unwrap();
        assert_eq!(info["name"], "t");
        assert_eq!(info["moved"].as_array().unwrap().len(), 2);

        // Nothing left to move: no folder.
        assert!(archive_files(&root, "abcd1234", json!({}), &files).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Done on a real running chat: it stops, leaves `claude agents --all`, and its files
    /// land in ~/.claude/chat-archive. `cargo test live_done -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_done() {
        let (id, sid) = start_chat("hangar-done-test", "Hangar Done test. Reply with exactly: DONE-1");
        assert!(reply(&sid, "DONE-1"), "first reply");
        let dest = done_blocking(&id, &sid, &live_dir(), "hangar-done-test").unwrap();
        assert!(!dest.is_empty(), "something was archived");
        let dest = PathBuf::from(dest);
        assert!(dest.join(&id).join("state.json").is_file(), "job folder archived");
        assert!(dest.join(format!("{sid}.jsonl")).is_file(), "transcript archived");
        assert!(sessions::find_transcript(&sid, &live_dir()).is_none());
        assert!(!agents_json(true).unwrap().iter().any(|a| a["id"].as_str() == Some(id.as_str())), "gone from claude agents --all");
        eprintln!("archived to {}", dest.display());
    }

    #[test]
    fn builds_rows_and_puts_running_first() {
        let rows = build(vec![
            json!({"id": "aaaa1111", "name": "old", "status": "idle", "state": "done", "startedAt": 5}),
            json!({"pid": 1, "id": "bbbb2222", "name": "live", "status": "busy", "state": "working", "startedAt": 1, "kind": "background"}),
        ]);
        assert_eq!(rows[0].name, "live");
        assert!(rows[0].running && !rows[1].running);
        assert!(valid("bbbb2222") && !valid("a b") && !valid(""));
    }

    #[test]
    fn only_normal_prompts_and_plan_mode_count_as_prompts_on() {
        let f = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(!mode_is_off(&f(&[]), "default"));
        assert!(mode_is_off(&f(&[]), "bypassPermissions"));
        assert!(mode_is_off(&f(&["--permission-mode", "acceptEdits"]), "default"));
        assert!(!mode_is_off(&f(&["--permission-mode", "plan"]), "bypassPermissions"));
        assert!(mode_is_off(&f(&["--dangerously-skip-permissions"]), "default"));
    }
}
