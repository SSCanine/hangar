//! Tasks: things left open after a piece of work, either waiting on you ("me") or for a later
//! Claude session to pick up ("claude"). One JSON file in Hangar's data folder (tasks.json),
//! written by the Tasks page and by `hangar.exe task ...`, which Claude Code sessions run.
//! The command line works with or without Hangar running; the page re-reads the file.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const WHO: [&str; 2] = ["me", "claude"];
pub const STATUSES: [&str; 3] = ["open", "done", "dropped"];
pub const PRIORITIES: [&str; 3] = ["high", "normal", "low"];
const MAX_TEXT: usize = 20_000;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LogEntry {
    pub at: String,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Task {
    pub id: u64,
    pub title: String,
    /// A folder path or a project name ("" = none).
    #[serde(default)]
    pub project: String,
    /// "me" (waiting on you) or "claude" (a later Claude session can do it).
    #[serde(default = "me")]
    pub who: String,
    /// open, done or dropped.
    #[serde(default = "open")]
    pub status: String,
    /// high, normal or low.
    #[serde(default = "normal")]
    pub priority: String,
    /// One concrete next step.
    #[serde(default)]
    pub next: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub log: Vec<LogEntry>,
    pub created: String,
    pub updated: String,
    /// What was done (or why it was dropped).
    #[serde(default)]
    pub done_note: String,
    /// The session id of the Claude chat that made it ("" = none).
    #[serde(default)]
    pub chat: String,
}

/// What `add` did: `existing` means an open task with that title and project was already on the
/// list, so it got a log note instead of a duplicate.
#[derive(Serialize, Debug)]
pub struct Added {
    #[serde(flatten)]
    pub task: Task,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub existing: bool,
}

#[derive(Deserialize, Default, Debug, Clone)]
pub struct Fields {
    pub title: Option<String>,
    pub project: Option<String>,
    pub who: Option<String>,
    pub priority: Option<String>,
    pub next: Option<String>,
    pub notes: Option<String>,
    pub chat: Option<String>,
    /// Only `update` uses it: "open" reopens a finished task.
    pub status: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    next_id: u64,
    #[serde(default)]
    tasks: Vec<Task>,
}

pub struct Tasks {
    file: PathBuf,
    lock: Mutex<()>,
}

static STORE: OnceLock<Tasks> = OnceLock::new();

/// Sets where tasks are kept (Hangar's data folder). Call once at startup.
pub fn init(dir: PathBuf) {
    let _ = STORE.set(Tasks::new(dir.join("tasks.json")));
}

pub fn store() -> Result<&'static Tasks, String> {
    STORE.get().ok_or_else(|| "Tasks aren't ready yet.".to_string())
}

/// Hangar's data folder without Tauri (for the command line): %APPDATA%\app.hangar.desktop.
pub fn default_dir() -> PathBuf {
    PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("app.hangar.desktop")
}

fn me() -> String {
    "me".into()
}
fn open() -> String {
    "open".into()
}
fn normal() -> String {
    "normal".into()
}

fn now() -> String {
    crate::notes::now()
}

fn check(f: &Fields) -> Result<(), String> {
    for v in [&f.title, &f.project, &f.next, &f.notes, &f.chat].into_iter().flatten() {
        if v.len() > MAX_TEXT {
            return Err(format!("That is too long: up to {MAX_TEXT} characters."));
        }
    }
    if f.who.as_ref().is_some_and(|w| !WHO.contains(&w.as_str())) {
        return Err("Who must be me or claude.".into());
    }
    if f.priority.as_ref().is_some_and(|p| !PRIORITIES.contains(&p.as_str())) {
        return Err("Priority must be high, normal or low.".into());
    }
    if f.status.as_ref().is_some_and(|s| !STATUSES.contains(&s.as_str())) {
        return Err("Status must be open, done or dropped.".into());
    }
    Ok(())
}

/// A project as compared: slashes one way, no trailing slash, any case.
fn norm(p: &str) -> String {
    p.trim().trim_matches('"').replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn is_path(p: &str) -> bool {
    p.contains('/') || p.contains(':')
}

/// Whether a task's project belongs to the folder or name asked for: the same folder, a folder
/// above it (a chat in a subfolder sees its project's tasks), or a name that matches the folder's name.
pub fn project_matches(task_project: &str, wanted: &str) -> bool {
    let (t, w) = (norm(task_project), norm(wanted));
    if t.is_empty() || w.is_empty() {
        return t == w;
    }
    if t == w {
        return true;
    }
    match (is_path(&t), is_path(&w)) {
        (true, true) => w.starts_with(&format!("{t}/")),
        (false, true) => w.rsplit('/').next() == Some(t.as_str()),
        (true, false) => t.rsplit('/').next() == Some(w.as_str()),
        (false, false) => false,
    }
}

fn same_task(t: &Task, title: &str, project: &str) -> bool {
    t.status == "open" && t.title.trim().eq_ignore_ascii_case(title.trim()) && norm(&t.project) == norm(project)
}

fn clean(s: Option<String>) -> String {
    s.unwrap_or_default().trim().to_string()
}

/// A lock older than this was left behind by a crash.
const LOCK_STALE: Duration = Duration::from_secs(10);

/// Keeps other Hangar processes (the app and a `task` command) from writing at the same moment:
/// the lock file's path and the token written in it. Dropping it removes the lock file while it
/// still holds that token.
pub(crate) struct FileLock(PathBuf, String);

impl FileLock {
    pub(crate) fn take(file: &Path) -> FileLock {
        let lock = file.with_extension("json.lock");
        // The very first write: without its folder the lock could never be made.
        if let Some(d) = lock.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let mut b = [0u8; 8];
        let _ = getrandom::fill(&mut b);
        let token = format!("{}-{:016x}", std::process::id(), u64::from_le_bytes(b));
        let start = Instant::now();
        loop {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&lock) {
                Ok(mut f) => {
                    let _ = std::io::Write::write_all(&mut f, token.as_bytes());
                    break;
                }
                Err(_) if start.elapsed() < Duration::from_secs(3) => {
                    if stale(&lock) {
                        break_stale(&lock);
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                Err(_) => break, // go ahead rather than hang
            }
        }
        FileLock(lock, token)
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // This one may never have got the lock (see `take`), or had it broken: leave another writer's.
        if std::fs::read_to_string(&self.0).is_ok_and(|t| t == self.1) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// Whether the file is older than LOCK_STALE. A missing file is not stale.
fn stale(path: &Path) -> bool {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > LOCK_STALE)
}

/// Removes a stale lock. Writers that find the same stale lock at once take turns under
/// `<lock>.break` and look again under it, so none removes the fresh lock another has just taken
/// in its place. A break lock left by a crash is itself broken once stale.
fn break_stale(path: &Path) {
    let guard = path.with_extension("lock.break");
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&guard) {
        Ok(f) => {
            drop(f);
            if stale(path) {
                let _ = std::fs::remove_file(path);
            }
            let _ = std::fs::remove_file(&guard);
        }
        Err(_) if stale(&guard) => {
            let _ = std::fs::remove_file(&guard);
        }
        Err(_) => {}
    }
}

impl Tasks {
    pub fn new(file: PathBuf) -> Self {
        Tasks { file, lock: Mutex::new(()) }
    }

    fn path(&self) -> &Path {
        &self.file
    }

    fn load(&self) -> Result<File, String> {
        match std::fs::read_to_string(&self.file) {
            Ok(t) if t.trim().is_empty() => Ok(File::default()),
            Ok(t) => serde_json::from_str(&t).map_err(|e| format!("tasks.json is damaged ({e}). The last good copy is tasks.json.bak next to it.")),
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
        // Tried again for a moment when a reader holds the file.
        crate::fsx::write_atomic(&self.file, &bytes).map_err(|e| e.to_string())
    }

    fn edit<T>(&self, f: impl FnOnce(&mut File) -> Result<T, String>) -> Result<T, String> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let _l = FileLock::take(&self.file);
        let mut file = self.load()?;
        let out = f(&mut file)?;
        self.save(&file)?;
        Ok(out)
    }

    fn with_task<T>(&self, id: u64, f: impl FnOnce(&mut Task) -> Result<T, String>) -> Result<T, String> {
        self.edit(|file| {
            let t = file.tasks.iter_mut().find(|t| t.id == id).ok_or_else(|| format!("There is no task {id}."))?;
            f(t)
        })
    }

    pub fn list(&self) -> Result<Vec<Task>, String> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self.load()?.tasks)
    }

    pub fn add(&self, f: Fields) -> Result<Added, String> {
        check(&f)?;
        let title = clean(f.title.clone());
        if title.is_empty() {
            return Err("A task needs a title.".into());
        }
        self.edit(|file| {
            let project = clean(f.project.clone());
            let t = now();
            if let Some(old) = file.tasks.iter_mut().find(|x| same_task(x, &title, &project)) {
                let mut text = "Logged again".to_string();
                let next = clean(f.next.clone());
                if !next.is_empty() && next != old.next {
                    text.push_str(&format!(". Next step: {next}"));
                }
                let notes = clean(f.notes.clone());
                if !notes.is_empty() && notes != old.notes {
                    text.push_str(&format!(". Notes: {notes}"));
                }
                old.log.push(LogEntry { at: t.clone(), text });
                old.updated = t;
                return Ok(Added { task: old.clone(), existing: true });
            }
            let id = file.next_id.max(file.tasks.iter().map(|x| x.id).max().unwrap_or(0)) + 1;
            file.next_id = id;
            let task = Task {
                id,
                title,
                project,
                who: f.who.clone().unwrap_or_else(me),
                status: "open".into(),
                priority: f.priority.clone().unwrap_or_else(normal),
                next: clean(f.next.clone()),
                notes: clean(f.notes.clone()),
                log: vec![],
                created: t.clone(),
                updated: t,
                done_note: String::new(),
                chat: clean(f.chat.clone()),
            };
            file.tasks.push(task.clone());
            Ok(Added { task, existing: false })
        })
    }

    pub fn update(&self, id: u64, f: Fields) -> Result<Task, String> {
        check(&f)?;
        if f.title.as_ref().is_some_and(|t| t.trim().is_empty()) {
            return Err("A task needs a title.".into());
        }
        self.with_task(id, |t| {
            let before = t.clone();
            if let Some(v) = f.title {
                t.title = v.trim().to_string();
            }
            if let Some(v) = f.project {
                t.project = v.trim().to_string();
            }
            if let Some(v) = f.who {
                t.who = v;
            }
            if let Some(v) = f.priority {
                t.priority = v;
            }
            if let Some(v) = f.next {
                t.next = v.trim().to_string();
            }
            if let Some(v) = f.notes {
                t.notes = v.trim().to_string();
            }
            if let Some(v) = f.chat {
                t.chat = v.trim().to_string();
            }
            if let Some(v) = f.status {
                t.status = v;
            }
            if *t != before {
                let at = now();
                if t.who != before.who {
                    t.log.push(LogEntry { at: at.clone(), text: if t.who == "claude" { "Handed to Claude".into() } else { "Handed back to you".into() } });
                }
                if t.status != before.status {
                    if t.status == "open" {
                        // Reopened: the old "what was done" stays in the log.
                        t.done_note.clear();
                    }
                    t.log.push(LogEntry { at: at.clone(), text: format!("Marked {}", t.status) });
                }
                t.updated = at;
            }
            Ok(t.clone())
        })
    }

    pub fn done(&self, id: u64, what: &str) -> Result<Task, String> {
        self.finish(id, "done", what)
    }

    pub fn drop_task(&self, id: u64, why: &str) -> Result<Task, String> {
        self.finish(id, "dropped", why)
    }

    fn finish(&self, id: u64, status: &str, note: &str) -> Result<Task, String> {
        self.with_task(id, |t| {
            let at = now();
            let note = note.trim();
            t.status = status.into();
            t.done_note = note.to_string();
            let word = if status == "done" { "Done" } else { "Dropped" };
            t.log.push(LogEntry { at: at.clone(), text: if note.is_empty() { word.to_string() } else { format!("{word}: {note}") } });
            t.updated = at;
            Ok(t.clone())
        })
    }

    pub fn note(&self, id: u64, text: &str) -> Result<Task, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("The note is empty.".into());
        }
        if text.len() > MAX_TEXT {
            return Err(format!("That is too long: up to {MAX_TEXT} characters."));
        }
        self.with_task(id, |t| {
            let at = now();
            t.log.push(LogEntry { at: at.clone(), text: text.to_string() });
            t.updated = at;
            Ok(t.clone())
        })
    }
}

/// The full path of this hangar.exe, with forward slashes so it works in bash, PowerShell and cmd.
pub fn exe_path() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "hangar.exe".into()).replace('\\', "/")
}

/// The note added to the system prompt of chats Hangar starts (Settings > Claude chats > Keep a task list).
pub fn chat_instruction(exe: &str, folder: &str) -> String {
    let folder = folder.replace('\\', "/");
    format!(
        "Hangar keeps a task list for the owner, through the command \"{exe}\" task. \
At the start, check the open tasks for this folder with \"{exe}\" task list -p \"{folder}\". \
When you finish work, log anything left open-ended with \"{exe}\" task add \"<title>\" -p \"{folder}\" -w me|claude -n \"<one concrete next step>\". \
Use -w me when it waits on the owner (an approval, a test or a decision) and -w claude for a follow-up a later session can do. \
Mark tasks you finished with \"{exe}\" task done <id> -m \"<what was done>\". \
When the owner mentions an idea to remember that isn't a task, note it with \"{exe}\" task jot \"<idea>\" -p \"{folder}\". \
Skip trivia, and never put secrets in a task."
    )
}

#[tauri::command]
pub fn tasks_list() -> Result<Vec<Task>, String> {
    store()?.list()
}

#[tauri::command]
pub fn tasks_add(fields: Fields) -> Result<Added, String> {
    store()?.add(fields)
}

#[tauri::command]
pub fn tasks_update(id: u64, fields: Fields) -> Result<Task, String> {
    store()?.update(id, fields)
}

#[tauri::command]
pub fn tasks_done(id: u64, note: String) -> Result<Task, String> {
    store()?.done(id, &note)
}

#[tauri::command]
pub fn tasks_note(id: u64, text: String) -> Result<Task, String> {
    store()?.note(id, &text)
}

#[tauri::command]
pub fn tasks_drop(id: u64, note: String) -> Result<Task, String> {
    store()?.drop_task(id, &note)
}

/// The command Claude sessions run to log tasks: this hangar.exe's full path.
#[tauri::command]
pub fn tasks_cli() -> String {
    exe_path()
}

// ---------------------------------------------------------------------------------------------
// The command line: `hangar.exe task ...`

#[derive(Debug, PartialEq)]
pub enum Cmd {
    Add(Fields),
    Done { id: u64, what: String },
    Drop { id: u64, why: String },
    Note { id: u64, text: String },
    Update { id: u64, fields: Fields },
    List { project: Option<String>, all: bool, who: Option<String>, json: bool },
    /// A note on the notepad, not a task (notes.rs).
    Jot { text: String, project: Option<String>, color: Option<String>, priority: Option<String> },
    Notes { project: Option<String>, words: Option<String>, deleted: bool, json: bool },
    Help,
}

impl PartialEq for Fields {
    fn eq(&self, o: &Self) -> bool {
        (&self.title, &self.project, &self.who, &self.priority, &self.next, &self.notes, &self.chat, &self.status)
            == (&o.title, &o.project, &o.who, &o.priority, &o.next, &o.notes, &o.chat, &o.status)
    }
}

pub const USAGE: &str = "Hangar tasks

  hangar task add \"<title>\" [-p project] [-w me|claude] [-n \"<next step>\"] [-d \"<notes>\"] [-P high|normal|low]
  hangar task done <id> [-m \"<what was done>\"]
  hangar task note <id> \"<text>\"
  hangar task update <id> [-t \"<title>\"] [-p project] [-w me|claude] [-n \"<next>\"] [-d \"<notes>\"] [-P priority] [--reopen]
  hangar task drop <id> [-m \"<why>\"]
  hangar task list [-p project] [-w me|claude] [--all] [--json]
  hangar task jot \"<idea>\" [-p project] [-c color] [-P high|normal|low]
  hangar task notes [-p project] [-q words] [--deleted] [--json]

jot writes a note on the owner's notepad: an idea or a thought that isn't a task.
-w me: waiting on you (an approval, a test, a decision). -w claude: a later Claude session can do it.
list shows open tasks; --all adds done and dropped ones.";

fn parse_id(s: Option<&String>) -> Result<u64, String> {
    let s = s.ok_or("Which task? Give its number, like: task done 3")?;
    s.trim_start_matches('#').parse().map_err(|_| format!("\"{s}\" isn't a task number."))
}

/// Reads the words after `task`. Options take the next word as their value.
pub fn parse(args: &[String]) -> Result<Cmd, String> {
    let Some(verb) = args.first() else { return Ok(Cmd::Help) };
    let rest = &args[1..];
    let mut pos: Vec<String> = Vec::new();
    let mut f = Fields::default();
    let (mut all, mut json, mut msg, mut reopen) = (false, false, None::<String>, false);
    let (mut color, mut words, mut deleted) = (None::<String>, None::<String>, false);
    let mut i = 0;
    while i < rest.len() {
        let a = rest[i].as_str();
        let mut val = || -> Result<String, String> {
            i += 1;
            rest.get(i).cloned().ok_or_else(|| format!("{a} needs a value."))
        };
        match a {
            "-p" | "--project" => f.project = Some(val()?),
            "-w" | "--who" => f.who = Some(val()?.to_lowercase()),
            "-n" | "--next" => f.next = Some(val()?),
            "-d" | "--notes" => f.notes = Some(val()?),
            "-P" | "--priority" => f.priority = Some(val()?.to_lowercase()),
            "-t" | "--title" => f.title = Some(val()?),
            "-m" | "--message" => msg = Some(val()?),
            "--chat" => f.chat = Some(val()?),
            "--all" | "-a" => all = true,
            "--json" => json = true,
            "--reopen" => reopen = true,
            "-c" | "--color" if verb == "jot" => color = Some(val()?.to_lowercase()),
            "-q" | "--search" if verb == "notes" => words = Some(val()?),
            "--deleted" if verb == "notes" => deleted = true,
            "-h" | "--help" => return Ok(Cmd::Help),
            _ if a.starts_with('-') && a.len() > 1 && a.parse::<i64>().is_err() => return Err(format!("Unknown option {a}.")),
            _ => pos.push(a.to_string()),
        }
        i += 1;
    }
    let extra = |n: usize| -> Result<(), String> {
        if pos.len() > n {
            Err(format!("Unexpected \"{}\". Put text with spaces in quotes.", pos[n]))
        } else {
            Ok(())
        }
    };
    let cmd = match verb.as_str() {
        "add" => {
            extra(1)?;
            f.title = Some(pos.first().cloned().or(f.title).ok_or("What is the task? Give a title, like: task add \"Test the export\"")?);
            if f.chat.is_none() {
                f.chat = std::env::var("CLAUDE_CODE_SESSION_ID").ok().filter(|s| !s.trim().is_empty());
            }
            Cmd::Add(f)
        }
        "done" => {
            extra(1)?;
            Cmd::Done { id: parse_id(pos.first())?, what: msg.unwrap_or_default() }
        }
        "drop" => {
            extra(1)?;
            Cmd::Drop { id: parse_id(pos.first())?, why: msg.unwrap_or_default() }
        }
        "note" => {
            extra(2)?;
            let id = parse_id(pos.first())?;
            let text = pos.get(1).cloned().or(msg).ok_or("What is the note? Like: task note 3 \"Waiting on the review\"")?;
            Cmd::Note { id, text }
        }
        "update" | "edit" => {
            extra(1)?;
            let id = parse_id(pos.first())?;
            if reopen {
                f.status = Some("open".into());
            }
            Cmd::Update { id, fields: f }
        }
        "list" | "ls" => {
            extra(0)?;
            Cmd::List { project: f.project, all, who: f.who, json }
        }
        "jot" => {
            extra(1)?;
            let text = pos.first().cloned().filter(|t| !t.trim().is_empty()).ok_or("What is the note? Like: task jot \"Idea: a darker theme\"")?;
            Cmd::Jot { text, project: f.project, color, priority: f.priority }
        }
        "notes" => {
            extra(0)?;
            Cmd::Notes { project: f.project, words, deleted, json }
        }
        "help" | "-h" | "--help" => Cmd::Help,
        other => return Err(format!("Unknown task command \"{other}\".")),
    };
    // Check values up front so a typo isn't half-applied.
    match &cmd {
        Cmd::Add(f) | Cmd::Update { fields: f, .. } => check(f)?,
        Cmd::List { who: Some(w), .. } if !WHO.contains(&w.as_str()) => return Err("Who must be me or claude.".into()),
        _ => {}
    }
    Ok(cmd)
}

fn line(t: &Task) -> String {
    let mut s = format!("#{} [{}] {}", t.id, if t.who == "claude" { "claude" } else { "me" }, t.title);
    if t.priority != "normal" {
        s.push_str(&format!(" ({} priority)", t.priority));
    }
    if t.status != "open" {
        s.push_str(&format!(" [{}]", t.status));
    }
    if !t.project.is_empty() {
        s.push_str(&format!("\n    project: {}", t.project));
    }
    if !t.next.is_empty() {
        s.push_str(&format!("\n    next: {}", t.next));
    }
    if !t.notes.is_empty() {
        s.push_str(&format!("\n    notes: {}", t.notes.replace('\n', "\n           ")));
    }
    if !t.done_note.is_empty() {
        s.push_str(&format!("\n    {}: {}", if t.status == "dropped" { "why" } else { "done" }, t.done_note));
    }
    s
}

fn pri_rank(p: &str) -> u8 {
    match p {
        "high" => 0,
        "low" => 2,
        _ => 1,
    }
}

/// The notepad next to this task list.
fn notepad(store: &Tasks) -> crate::notes::Notes {
    crate::notes::Notes::new(store.path().with_file_name("notes.json"))
}

fn note_line(n: &crate::notes::Note) -> String {
    let mut s = n.text.trim().replace('\n', "\n    ");
    if n.priority != "normal" {
        s.push_str(&format!(" ({} priority)", n.priority));
    }
    if !n.project.is_empty() {
        s.push_str(&format!("\n    project: {}", n.project));
    }
    s
}

/// Runs one `task` command against `store`. Returns what to print and the exit code.
pub fn run(store: &Tasks, cmd: Cmd) -> (String, i32) {
    let r: Result<String, String> = match cmd {
        Cmd::Help => Ok(USAGE.to_string()),
        Cmd::Add(f) => store.add(f).map(|a| {
            if a.existing {
                format!("Already open as #{}. Added a note to it.\n{}", a.task.id, line(&a.task))
            } else {
                format!("Added #{}.\n{}", a.task.id, line(&a.task))
            }
        }),
        Cmd::Done { id, what } => store.done(id, &what).map(|t| format!("Marked #{} done.", t.id)),
        Cmd::Drop { id, why } => store.drop_task(id, &why).map(|t| format!("Dropped #{}.", t.id)),
        Cmd::Jot { text, project, color, priority } => notepad(store)
            .add(crate::notes::Fields { text: Some(text), project, color: color.map(|c| if c == "plain" { String::new() } else { c }), priority, ..Default::default() })
            .map(|n| format!("Noted: {}", note_line(&n))),
        Cmd::Notes { project, words, deleted, json } => notepad(store).list().map(|list| {
            let words = words.unwrap_or_default().to_lowercase();
            let mut rows: Vec<_> = list
                .into_iter()
                .filter(|n| n.deleted.is_some() == deleted)
                .filter(|n| project.as_deref().is_none_or(|p| project_matches(&n.project, p)))
                .filter(|n| words.is_empty() || format!("{} {}", n.text, n.project).to_lowercase().contains(&words))
                .collect();
            rows.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(pri_rank(&a.priority).cmp(&pri_rank(&b.priority))).then(b.created.cmp(&a.created)));
            if json {
                serde_json::to_string_pretty(&rows).unwrap_or_default()
            } else if rows.is_empty() {
                "No notes.".to_string()
            } else {
                rows.iter().map(note_line).collect::<Vec<_>>().join("\n")
            }
        }),
        Cmd::Note { id, text } => store.note(id, &text).map(|t| format!("Added a note to #{}.", t.id)),
        Cmd::Update { id, fields } => store.update(id, fields).map(|t| format!("Updated #{}.\n{}", t.id, line(&t))),
        Cmd::List { project, all, who, json } => store.list().map(|list| {
            let mut rows: Vec<Task> = list
                .into_iter()
                .filter(|t| all || t.status == "open")
                .filter(|t| project.as_deref().is_none_or(|p| project_matches(&t.project, p)))
                .filter(|t| who.as_deref().is_none_or(|w| t.who == w))
                .collect();
            rows.sort_by(|a, b| (a.status != "open").cmp(&(b.status != "open")).then(pri_rank(&a.priority).cmp(&pri_rank(&b.priority))).then(a.id.cmp(&b.id)));
            if json {
                serde_json::to_string_pretty(&rows).unwrap_or_default()
            } else if rows.is_empty() {
                if all { "No tasks." } else { "No open tasks." }.to_string()
            } else {
                rows.iter().map(line).collect::<Vec<_>>().join("\n")
            }
        }),
    };
    match r {
        Ok(s) => (s, 0),
        Err(e) => (e, 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> Tasks {
        let mut b = [0u8; 5];
        let _ = getrandom::fill(&mut b);
        let tag: String = b.iter().map(|x| format!("{x:02x}")).collect();
        let d = std::env::temp_dir().join(format!("hangar-tasks-{}-{tag}", std::process::id()));
        Tasks::new(d.join("tasks.json"))
    }

    fn add(s: &Tasks, title: &str, project: &str, who: &str) -> Added {
        s.add(Fields { title: Some(title.into()), project: Some(project.into()), who: Some(who.into()), ..Default::default() }).unwrap()
    }

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn add_update_finish_and_keep_a_backup() {
        let s = temp();
        let a = add(&s, "Test the export", "C:/work/app", "me").task;
        assert_eq!((a.id, a.status.as_str(), a.priority.as_str()), (1, "open", "normal"));
        let b = add(&s, "Write docs", "", "claude").task;
        assert_eq!(b.id, 2);
        let u = s.update(1, Fields { who: Some("claude".into()), priority: Some("high".into()), ..Default::default() }).unwrap();
        assert_eq!((u.who.as_str(), u.priority.as_str()), ("claude", "high"));
        assert_eq!(u.log.last().unwrap().text, "Handed to Claude");
        let n = s.note(1, "Halfway there").unwrap();
        assert_eq!(n.log.last().unwrap().text, "Halfway there");
        let d = s.done(1, "Exported and checked").unwrap();
        assert_eq!((d.status.as_str(), d.done_note.as_str()), ("done", "Exported and checked"));
        let r = s.drop_task(2, "").unwrap();
        assert_eq!(r.status, "dropped");
        let r = s.drop_task(2, "Not needed").unwrap();
        assert_eq!(r.done_note, "Not needed");
        let re = s.update(2, Fields { status: Some("open".into()), ..Default::default() }).unwrap();
        assert_eq!((re.status.as_str(), re.done_note.as_str()), ("open", ""));
        assert!(re.log.iter().any(|l| l.text == "Dropped: Not needed"), "the reason stays in the log");
        assert!(s.path().with_extension("json.bak").is_file(), "a backup is kept");
        assert!(!s.path().with_extension("json.lock").exists(), "the lock is let go");
        assert_eq!(s.list().unwrap().len(), 2);
    }

    #[test]
    fn ideas_go_on_the_notepad_not_on_the_list() {
        let s = temp();
        let (out, code) = run(&s, parse(&args(&["jot", "Idea: a darker theme\nlike slate", "-p", "C:/work/app", "-c", "Blue", "-P", "high"])).unwrap());
        assert_eq!(code, 0, "{out}");
        assert_eq!(out, "Noted: Idea: a darker theme\n    like slate (high priority)\n    project: C:/work/app");
        run(&s, parse(&args(&["jot", "Buy milk"])).unwrap());
        assert!(s.list().unwrap().is_empty(), "no task came of it");
        let pad = notepad(&s).list().unwrap();
        assert_eq!((pad.len(), pad[0].color.as_str()), (2, "blue"));
        let notes = |v: &[&str]| run(&s, parse(&args(v)).unwrap()).0;
        assert!(notes(&["notes"]).starts_with("Idea"), "high priority first");
        assert_eq!(notes(&["notes", "-q", "milk"]), "Buy milk");
        assert!(!notes(&["notes", "-p", "C:/work/app/sub"]).contains("milk"));
        assert_eq!(notes(&["notes", "--deleted"]), "No notes.");
        notepad(&s).set_deleted(&pad[1].id, true).unwrap();
        assert_eq!(notes(&["notes", "--deleted"]), "Buy milk");
        // A color that doesn't exist, no text, and options of other commands are refused.
        assert_eq!(run(&s, parse(&args(&["jot", "x", "-c", "mauve"])).unwrap()).1, 1);
        assert!(parse(&args(&["jot"])).is_err() && parse(&args(&["jot", " "])).is_err());
        assert!(parse(&args(&["add", "x", "-c", "blue"])).is_err() && parse(&args(&["list", "--deleted"])).is_err());
    }

    #[test]
    fn two_processes_can_write_notes_at_once() {
        let s = temp();
        let file = s.path().with_file_name("notes.json");
        // Two stores on one file share no memory lock, like the app and a chat's command.
        let writers: Vec<_> = (0..2)
            .map(|w| {
                let file = file.clone();
                std::thread::spawn(move || {
                    let pad = crate::notes::Notes::new(file);
                    for i in 0..10 {
                        pad.add(crate::notes::Fields { text: Some(format!("{w}-{i}")), ..Default::default() }).unwrap();
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        assert_eq!(notepad(&s).list().unwrap().len(), 20);
    }

    #[test]
    fn ids_keep_counting_up() {
        let s = temp();
        add(&s, "one", "", "me");
        add(&s, "two", "", "me");
        assert_eq!(add(&s, "three", "", "me").task.id, 3);
    }

    #[test]
    fn the_same_open_task_is_not_added_twice() {
        let s = temp();
        let first = add(&s, "Review the PR", "C:\\work\\app", "me");
        assert!(!first.existing);
        let again = s
            .add(Fields { title: Some("review the PR ".into()), project: Some("c:/work/app/".into()), next: Some("Read the diff".into()), ..Default::default() })
            .unwrap();
        assert!(again.existing);
        assert_eq!(again.task.id, first.task.id);
        assert!(again.task.log.last().unwrap().text.contains("Read the diff"));
        assert_eq!(s.list().unwrap().len(), 1);
        // Another project, or a finished task, makes a new one.
        assert!(!add(&s, "Review the PR", "C:/work/other", "me").existing);
        s.done(first.task.id, "").unwrap();
        assert!(!add(&s, "Review the PR", "C:/work/app", "me").existing);
    }

    #[test]
    fn bad_values_are_refused() {
        let s = temp();
        assert!(s.add(Fields { title: Some("  ".into()), ..Default::default() }).is_err());
        assert!(s.add(Fields { title: Some("x".into()), who: Some("bob".into()), ..Default::default() }).is_err());
        assert!(s.add(Fields { title: Some("x".into()), priority: Some("urgent".into()), ..Default::default() }).is_err());
        assert!(s.done(99, "").is_err());
        assert!(s.note(1, "").is_err());
    }

    #[test]
    fn a_damaged_file_is_reported_not_wiped() {
        let s = temp();
        std::fs::create_dir_all(s.path().parent().unwrap()).unwrap();
        std::fs::write(s.path(), "{ not json").unwrap();
        assert!(s.list().is_err());
        assert!(s.add(Fields { title: Some("x".into()), ..Default::default() }).is_err());
        assert_eq!(std::fs::read_to_string(s.path()).unwrap(), "{ not json");
    }

    #[test]
    fn projects_match_by_folder_or_name() {
        assert!(project_matches("C:\\work\\app", "c:/work/app/"));
        assert!(project_matches("C:/work/app", "C:/work/app/src"), "a subfolder sees its project's tasks");
        assert!(!project_matches("C:/work/app", "C:/work/apple"));
        assert!(project_matches("app", "C:/work/app"));
        assert!(project_matches("C:/work/app", "app"));
        assert!(!project_matches("", "C:/work/app"));
        assert!(project_matches("", ""));
    }

    #[test]
    fn parses_the_command_line() {
        let c = parse(&args(&["add", "Test it", "-p", "C:/x", "-w", "Claude", "-n", "Run the tests", "-d", "notes", "-P", "high", "--chat", "abc"])).unwrap();
        let Cmd::Add(f) = c else { panic!("add") };
        assert_eq!(f.title.as_deref(), Some("Test it"));
        assert_eq!(f.project.as_deref(), Some("C:/x"));
        assert_eq!(f.who.as_deref(), Some("claude"));
        assert_eq!(f.next.as_deref(), Some("Run the tests"));
        assert_eq!(f.notes.as_deref(), Some("notes"));
        assert_eq!(f.priority.as_deref(), Some("high"));
        assert_eq!(f.chat.as_deref(), Some("abc"));
        assert_eq!(parse(&args(&["done", "3", "-m", "Shipped"])).unwrap(), Cmd::Done { id: 3, what: "Shipped".into() });
        assert_eq!(parse(&args(&["done", "#4"])).unwrap(), Cmd::Done { id: 4, what: String::new() });
        assert_eq!(parse(&args(&["note", "3", "Waiting on review"])).unwrap(), Cmd::Note { id: 3, text: "Waiting on review".into() });
        assert_eq!(parse(&args(&["drop", "5", "-m", "Not needed"])).unwrap(), Cmd::Drop { id: 5, why: "Not needed".into() });
        assert_eq!(parse(&args(&["list", "-p", "C:/x", "--all"])).unwrap(), Cmd::List { project: Some("C:/x".into()), all: true, who: None, json: false });
        assert_eq!(parse(&args(&["list", "--json", "-w", "me"])).unwrap(), Cmd::List { project: None, all: false, who: Some("me".into()), json: true });
        let Cmd::Update { id, fields } = parse(&args(&["update", "2", "-w", "me", "-t", "New title", "--reopen"])).unwrap() else { panic!("update") };
        assert_eq!((id, fields.who.as_deref(), fields.title.as_deref(), fields.status.as_deref()), (2, Some("me"), Some("New title"), Some("open")));
        assert_eq!(parse(&args(&[])).unwrap(), Cmd::Help);
        assert_eq!(parse(&args(&["list", "--help"])).unwrap(), Cmd::Help);
    }

    #[test]
    fn refuses_bad_command_lines() {
        for bad in [
            vec!["add"],
            vec!["add", "x", "-w", "bob"],
            vec!["add", "x", "-P", "urgent"],
            vec!["add", "two", "words"],
            vec!["add", "x", "-p"],
            vec!["done"],
            vec!["done", "three"],
            vec!["note", "3"],
            vec!["list", "--bogus"],
            vec!["list", "-w", "bob"],
            vec!["frobnicate"],
        ] {
            assert!(parse(&args(&bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn runs_commands_and_prints_plain_text() {
        let s = temp();
        let (out, code) = run(&s, parse(&args(&["add", "Check the backup", "-p", "C:/work/app", "-w", "me", "-n", "Open the log"])).unwrap());
        assert_eq!(code, 0);
        assert!(out.starts_with("Added #1."), "{out}");
        let (out, _) = run(&s, parse(&args(&["add", "Check the backup", "-p", "C:/work/app"])).unwrap());
        assert!(out.starts_with("Already open as #1."), "{out}");
        let (out, _) = run(&s, parse(&args(&["list", "-p", "C:/work/app/sub"])).unwrap());
        assert!(out.contains("#1 [me] Check the backup") && out.contains("next: Open the log"), "{out}");
        let (out, _) = run(&s, parse(&args(&["list", "-p", "C:/elsewhere"])).unwrap());
        assert_eq!(out, "No open tasks.");
        assert_eq!(run(&s, parse(&args(&["done", "1", "-m", "Looked fine"])).unwrap()), ("Marked #1 done.".into(), 0));
        assert_eq!(run(&s, parse(&args(&["list"])).unwrap()).0, "No open tasks.");
        assert!(run(&s, parse(&args(&["list", "--all"])).unwrap()).0.contains("[done]"));
        let (out, code) = run(&s, parse(&args(&["done", "9"])).unwrap());
        assert_eq!((out.as_str(), code), ("There is no task 9.", 1));
        let (json, _) = run(&s, parse(&args(&["list", "--all", "--json"])).unwrap());
        let v: Vec<Task> = serde_json::from_str(&json).unwrap();
        assert_eq!(v[0].done_note, "Looked fine");
    }

    #[test]
    fn the_chat_instruction_names_the_folder_and_the_commands() {
        let s = chat_instruction("C:/apps/hangar.exe", "C:\\work\\app");
        assert!(s.contains("\"C:/apps/hangar.exe\" task list -p \"C:/work/app\""));
        assert!(s.contains("task done <id>"));
        assert!(s.contains("-w me") && s.contains("-w claude"));
        assert!(!s.contains('\u{2014}') && !s.contains(';'), "no em dashes, and no semicolons for Windows Terminal");
        assert!(s.len() < 1000, "kept short");
    }

    #[test]
    fn a_lock_held_by_another_writer_is_left_to_it() {
        let s = temp();
        let dir = s.path().parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        let mine = FileLock::take(s.path());
        let lock = mine.0.clone();
        // Held too long: another writer broke it and holds a lock of its own now.
        std::fs::write(&lock, "another writer").unwrap();
        drop(mine);
        assert!(lock.exists(), "dropping a lock never removes another writer's lock");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_one_writer_at_a_time_when_several_break_a_stale_lock() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Barrier};
        for round in 0..20 {
            let s = temp();
            let dir = s.path().parent().unwrap().to_path_buf();
            std::fs::create_dir_all(&dir).unwrap();
            let f = std::fs::File::create(s.path().with_extension("json.lock")).unwrap();
            f.set_modified(std::time::SystemTime::now() - Duration::from_secs(11)).unwrap();
            drop(f);
            let (inside, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
            let start = Arc::new(Barrier::new(6));
            let writers: Vec<_> = (0..6)
                .map(|_| {
                    let (file, inside, most, start) = (s.path().to_path_buf(), inside.clone(), most.clone(), start.clone());
                    std::thread::spawn(move || {
                        start.wait();
                        let lock = FileLock::take(&file);
                        most.fetch_max(inside.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(5));
                        inside.fetch_sub(1, Ordering::SeqCst);
                        drop(lock);
                    })
                })
                .collect();
            for w in writers {
                w.join().unwrap();
            }
            assert_eq!(most.load(Ordering::SeqCst), 1, "round {round}: two writers held the lock at once");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
