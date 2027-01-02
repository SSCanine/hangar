//! Desktop-owned Codex conversations. The CLI owns authentication and thread
//! persistence. Hangar stores only explicit chat text and harmless tool labels,
//! never the CLI event stream, credentials, command output, or hidden reasoning.
use super::{now_ms, signature, workspace, ymd, ChatSession};
use crate::child_tree;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Stdio},
    sync::{
        mpsc::{self, Receiver, Sender},
        LazyLock, Mutex,
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

#[derive(Serialize, Deserialize)]
struct Record {
    id: String,
    cwd: String,
    name: String,
    // Set only from a validated app-server thread response, never from the UI.
    thread: Option<String>,
    #[serde(default)]
    effort: String,
    updated: i64,
    archived: bool,
    stopped: bool,
    failed: bool,
    /// Set for a chat linked with a friend's assistant through Crew.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    partner: Option<Partner>,
}

/// Such a chat gets the link's rules, may write in its own folder and the link's way out, and has
/// no network, no task list and no requests to Hangar.
#[derive(Serialize, Deserialize, Clone)]
struct Partner {
    link: String,
    rules: String,
}

struct Turn {
    child: Child,
    events: Sender<Event>,
    cancelled: bool,
}
static LIVE: LazyLock<Mutex<HashMap<String, Turn>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

pub(crate) fn valid_id(id: &str) -> bool {
    account(id).is_some()
}

fn account(id: &str) -> Option<u8> {
    let (slot, thread) = id.strip_prefix("codex:")?.split_once('-')?;
    if !uuid(thread) {
        return None;
    }
    match slot {
        "1" => Some(1),
        "2" => Some(2),
        _ => None,
    }
}

fn root() -> Result<PathBuf, String> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("app.hangar.desktop").join("codex-chats"))
        .ok_or_else(|| "No local app data folder.".into())
}

fn file(id: &str, extension: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("Invalid Codex chat.".into());
    }
    Ok(root()?
        .join(&id["codex:".len()..])
        .with_extension(extension))
}

// The worker holds a snapshot throughout a turn. Preserve any new preference
// when it saves the transcript status, even during a long reply.
static METADATA: Mutex<()> = Mutex::new(());

fn check_effort(effort: &str) -> Result<(), String> {
    match effort {
        "" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra" | "persistent" => Ok(()),
        _ => Err("Unknown Codex effort level.".into()),
    }
}

pub(super) fn set_effort(id: &str, effort: String) -> Result<(), String> {
    check_effort(&effort)?;
    let _guard = METADATA.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Record::load(id)?;
    if r.archived { return Err("This chat has been archived.".into()); }
    r.effort = effort;
    r.write()
}

impl Record {
    fn load(id: &str) -> Result<Self, String> {
        let bytes = fs::read(file(id, "json")?).map_err(|_| "Could not open this Codex chat.")?;
        let record: Self = serde_json::from_slice(&bytes).map_err(|_| "Unreadable Codex chat.")?;
        if record.id != id || record.thread.as_deref().is_some_and(|v| !uuid(v)) {
            return Err("Invalid Codex chat metadata.".into());
        }
        Ok(record)
    }

    fn save(&self) -> Result<(), String> {
        let _guard = METADATA.lock().unwrap_or_else(|e| e.into_inner());
        if file(&self.id, "json")?.try_exists().map_err(|e| e.to_string())? {
            let mut latest = Record::load(&self.id)?;
            latest.thread.clone_from(&self.thread);
            latest.updated = self.updated;
            latest.archived |= self.archived;
            latest.stopped = self.stopped;
            latest.failed = self.failed;
            return latest.write();
        }
        self.write()
    }

    fn write(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        crate::fsx::write_atomic(&file(&self.id, "json")?, &bytes)
            .map_err(|_| "Could not save Codex chat metadata.".into())
    }

    fn append(&mut self, role: &str, text: &str) -> Result<(), String> {
        self.append_message(role, text, None)
    }

    fn append_message(&mut self, role: &str, text: &str, origin: Option<&str>) -> Result<(), String> {
        let ms = now_ms();
        let at = format!(
            "{}T{:02}:{:02}:{:02}.{:03}Z",
            ymd(ms),
            ms / 3600000 % 24,
            ms / 60000 % 60,
            ms / 1000 % 60,
            ms % 1000
        );
        let mut entry = json!({"role": role,"text": text,"at": at});
        if let Some(source) = origin { entry["origin"] = json!(source); }
        let mut line = entry.to_string();
        line.push('\n');
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(file(&self.id, "jsonl")?)
            .and_then(|mut f| f.write_all(line.as_bytes()))
            .map_err(|_| "Could not save the Codex conversation.")?;
        self.updated = ms;
        Ok(())
    }
}

fn records() -> Result<Vec<Record>, String> {
    let entries = match fs::read_dir(root()?) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err("Could not list Codex chats.".into()),
    };
    Ok(entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "json" {
                return None;
            }
            Record::load(&format!("codex:{}", path.file_stem()?.to_str()?)).ok()
        })
        .collect())
}

/// One of Hangar's own Codex chats, for the chat search.
pub(crate) struct Searchable {
    pub id: String,
    pub name: String,
    pub thread: Option<String>,
    pub archived: bool,
    pub path: PathBuf,
}

pub(crate) fn searchable() -> Result<Vec<Searchable>, String> {
    Ok(records()?
        .into_iter()
        .filter_map(|r| Some(Searchable { path: file(&r.id, "jsonl").ok()?, id: r.id, name: r.name, thread: r.thread, archived: r.archived }))
        .collect())
}

pub(super) fn archived() -> Vec<String> {
    records()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.archived)
        .map(|r| r.id)
        .collect()
}

pub(super) fn working() -> usize {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).len()
}

/// The chat a Codex thread belongs to: (id, name).
pub(super) fn by_thread(thread: &str) -> Option<(String, String)> {
    records().ok()?.into_iter().find(|r| r.thread.as_deref() == Some(thread)).map(|r| (r.id, r.name))
}

/// Every Codex thread with a chat: thread -> (id, name, archived).
pub(super) fn threads() -> std::collections::HashMap<String, (String, String, bool)> {
    records().unwrap_or_default().into_iter().filter_map(|r| Some((r.thread?, (r.id, r.name, r.archived)))).collect()
}

pub(super) fn personal(id: &str) -> bool {
    Record::load(id).is_ok_and(|r| r.partner.is_none() && !r.archived)
}

pub(super) fn list() -> Result<Vec<ChatSession>, String> {
    let rows = records()?;
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let mut chats: Vec<_> = rows
        .into_iter()
        .filter(|r| !r.archived)
        .map(|r| {
            let busy = live.contains_key(&r.id);
            let asks = busy && crate::codex_ask::waiting(&r.id);
            ChatSession {
                effort: r.effort,
                session_id: r.id.clone(),
                id: r.id,
                name: r.name,
                cwd: r.cwd,
                kind: "background".into(),
                status: if busy { "busy" } else { "idle" }.into(),
                // Shown under "Needs you". It stays busy: Steer and Stop still work.
                state: if asks {
                    "blocked"
                } else if busy {
                    "working"
                } else if r.failed {
                    "failed"
                } else {
                    "idle"
                }
                .into(),
                detail: if r.failed && !busy {
                    "Codex could not complete the last turn.".into()
                } else {
                    String::new()
                },
                updated: r.updated,
                running: busy || !r.stopped,
            }
        })
        .collect();
    chats.sort_by_key(|c| std::cmp::Reverse(c.updated));
    Ok(chats)
}

pub(super) fn archive(id: &str) -> Result<String, String> {
    let _guard=crate::close_review::reserve(id)?;
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    if live.contains_key(id) {
        return Err("Stop Codex before archiving this chat.".into());
    }
    let mut r = Record::load(id)?;
    r.archived = true;
    r.save()?;
    Ok(root()?.display().to_string())
}

pub(super) fn stamp(id: &str) -> Option<(u64, u64)> {
    let meta = fs::metadata(file(id, "jsonl").ok()?).ok()?;
    Some((
        meta.len(),
        meta.modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis() as u64,
    ))
}

pub(super) fn read(id: &str, limit: usize, tools: bool) -> Result<Value, String> {
    read_timeline(id, limit, tools, false)
}

fn visible_to_reader(m: &Value, private: bool, tools: bool) -> bool {
    (private || m.get("origin").is_none()) && (tools || m["role"] != "tool")
}

pub(super) fn read_timeline(id: &str, limit: usize, tools: bool, private: bool) -> Result<Value, String> {
    let r = Record::load(id)?;
    let path = file(id, "jsonl")?;
    let mut messages = std::collections::VecDeque::new();
    let mut total = 0_usize;
    match fs::File::open(&path) {
        Ok(f) => {
            for line in BufReader::new(f).lines() {
                let line = line.map_err(|_| "Could not read this Codex conversation.")?;
                let Ok(m) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if !visible_to_reader(&m, private && r.partner.is_none(), tools) {
                    continue;
                }
                total += 1;
                messages.push_back(m);
                if messages.len() > limit {
                    messages.pop_front();
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => return Err("Could not open this Codex conversation.".into()),
    }
    Ok(
        json!({"session_id": id,"title":r.name,"cwd":r.cwd,"path":path,
        "modified":r.updated/1000,"total":total,"messages":messages}),
    )
}

pub(super) fn new(cwd: &str, name: &str, prompt: &str, profile: u8, effort: String) -> Result<String, String> {
    if !matches!(profile, 1 | 2) { return Err("Pick Codex 1 or Codex 2.".into()); }
    check_effort(&effort)?;
    start(cwd, name, prompt, profile, effort, None)
}

/// The chat for a Crew link. `rules` explains the link, `first` is its first message.
pub(super) fn new_partner(cwd: &str, name: &str, first: &str, profile: u8, link: &str, rules: &str) -> Result<String, String> {
    if !matches!(profile, 1 | 2) {
        return Err("Pick Codex 1 or Codex 2.".into());
    }
    start(cwd, name, first, profile, String::new(), Some(Partner { link: link.into(), rules: rules.into() }))
}

fn start(cwd: &str, name: &str, prompt: &str, profile: u8, effort: String, partner: Option<Partner>) -> Result<String, String> {
    if cwd.trim().is_empty() {
        return Err("Choose a workspace before starting Codex.".into());
    }
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| "Could not create a chat identifier.")?;
    let raw = u128::from_be_bytes(bytes);
    let hex = format!("{raw:032x}");
    let id = format!(
        "codex:{profile}-{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    );
    let r = Record {
        id: id.clone(),
        effort,
        cwd: workspace(cwd)?,
        name: if name.trim().is_empty() {
            "Codex chat".into()
        } else {
            name.trim().to_owned()
        },
        thread: None,
        updated: now_ms(),
        archived: false,
        stopped: false,
        failed: false,
        partner,
    };
    if prompt.trim().is_empty() {
        r.save()?;
    } else {
        submit(&id, Some(r), prompt, false, &|| true)?;
    }
    Ok(id)
}

pub(super) fn send(id: &str, text: &str) -> Result<(), String> {
    send_if(id, text, &|| true)
}

/// The caller may revoke permission while the app server is starting. The
/// worker asks for a final check just before submitting the user's text.
pub(super) fn send_if(id: &str, text: &str, still: &dyn Fn() -> bool) -> Result<(), String> {
    submit(id, None, text, false, still)
}

pub(super) const BUSY: &str = "Codex is still working. Kept for the next turn.";

pub(super) fn send_personal(id: &str, text: &str, still: &dyn Fn() -> bool) -> Result<(), String> {
    submit(id, None, text, true, still)
}

pub(super) fn send_when_idle(id: &str, text: &str) -> Result<(), String> {
    submit(id, None, text, true, &|| true)
}

pub(super) fn stop(id: &str) -> Result<(), String> {
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(turn) = live.get_mut(id) {
        child_tree::kill(&mut turn.child).map_err(|_| "Could not stop this Codex turn.")?;
        turn.cancelled = true;
        // A program Codex opened can hold its output open, so the pipe may never say it ended.
        let _ = turn.events.send(Event::Closed);
        Ok(())
    } else {
        let mut r = Record::load(id)?;
        r.stopped = true;
        r.save()
    }
}

/// Hangar is quitting: ends every Codex at work, with its tools. The chats stay as they were saved,
/// because the lock is kept and no worker gets to call its turn failed.
pub(crate) fn shutdown() {
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    for turn in live.values_mut() {
        let _ = child_tree::kill(&mut turn.child);
    }
    std::mem::forget(live);
}

/// Codex is gone, also when something it started still holds its output open.
fn ended(id: &str) -> bool {
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    live.get_mut(id).is_some_and(|t| matches!(t.child.try_wait(), Ok(Some(_))))
}

enum Reply {
    Check(Sender<bool>),
    Sent,
    Failed(String),
    Ended,
}
struct Submission {
    text: String,
    reply: Sender<Reply>,
}

enum Event {
    Frame(Value),
    Closed,
    Message(Submission),
    /// The owner's answer to something Codex asked, ready to send.
    Answer(Value),
}

fn check_queue(idle_only: bool, stopped: bool, failed: bool) -> Result<(), String> {
    if idle_only && (stopped || failed) {
        return Err("The previous turn stopped or failed. Edit the queued message to send it manually.".into());
    }
    Ok(())
}

const WAIT: Duration = Duration::from_secs(45);
const STOPPED: &str = "Codex stopped before this message could be sent.";
const PROTOCOL: &str = "Could not connect to Codex. Check the CLI version, sign-in and workspace.";

fn open_worker(
    live: &mut HashMap<String, Turn>, id: &str, profile: u8, r: &mut Record,
) -> Result<(Receiver<Event>, Sender<String>), String> {
    let cwd = workspace(&r.cwd)?;
    #[cfg(not(test))]
    let mut cmd = crate::accounts::codex(profile)?;
    #[cfg(test)]
    let mut cmd = {
        let _ = profile;
        worker_tests::fake_codex()
    };
    r.failed = false;
    r.stopped = false;
    r.updated = now_ms();
    r.save()?;
    let mut child = cmd
        .current_dir(cwd)
        .arg("app-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| PROTOCOL)?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let (events, rx) = mpsc::channel();
    let (write, lines) = mpsc::channel::<String>();
    live.insert(
        id.into(),
        Turn {
            child,
            cancelled: false,
            events: events.clone(),
        },
    );
    // Independent pipes keep a large paste from blocking stdout or Stop.
    let closed = events.clone();
    std::thread::spawn(move || {
        for line in lines {
            if writeln!(stdin, "{line}").is_err() {
                let _ = closed.send(Event::Closed);
                break;
            }
        }
    });
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str(&line) {
                if events.send(Event::Frame(v)).is_err() {
                    break;
                }
            }
        }
        let _ = events.send(Event::Closed);
    });
    Ok((rx, write))
}

fn submit(
    id: &str,
    mut initial: Option<Record>,
    text: &str,
    idle_only: bool,
    still: &dyn Fn() -> bool,
) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Nothing to send.".into());
    }
    let profile = account(id).ok_or("Invalid Codex account.")?;
    // Retry only when the old worker positively confirms non-delivery.
    for _ in 0..2 {
        if !still() {
            return Err("Permission to send has changed.".into());
        }
        let (reply, replies) = mpsc::channel();
        let message = Submission {
            text: text.to_owned(),
            reply,
        };
        let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(turn) = live.get(id) {
            if idle_only {
                return Err(BUSY.into());
            }
            if turn.cancelled {
                return Err(STOPPED.into());
            }
            turn.events
                .send(Event::Message(message))
                .map_err(|_| STOPPED)?;
        } else {
            drop(live);
            if !crate::accounts::connected(profile)? {
                return Err(format!(
                    "Sign in to Codex {profile} in Settings before sending a message."
                ));
            }
            live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
            if crate::close_review::reserved(id) { return Err("This chat is closing.".into()) }
            if live.contains_key(id) {
                continue;
            }
            let mut r = match initial.take() {
                Some(r) => r,
                None => Record::load(id)?,
            };
            if r.archived {
                return Err("This chat has been archived.".into());
            }
            check_queue(idle_only, r.stopped, r.failed)?;
            let (rx, write) = open_worker(&mut live, id, profile, &mut r)?;
            std::thread::spawn(move || run(r, rx, write, message));
        }
        drop(live);
        let mut permitted = false;
        loop {
            match replies.recv_timeout(WAIT + Duration::from_secs(5)) {
                Ok(Reply::Check(tx)) => {
                    let allowed = still();
                    permitted = tx.send(allowed).is_ok() && allowed;
                }
                Ok(Reply::Sent) => return Ok(()),
                Ok(Reply::Failed(e)) => return Err(e),
                Ok(Reply::Ended) => break,
                _ if permitted => return Err(super::CODEX_UNCONFIRMED.into()),
                _ => return Err(STOPPED.into()),
            }
        }
    }
    Err("The active Codex turn changed. Try sending again.".into())
}

/// Hands the owner's answer to the turn that waits for it.
pub(crate) fn answer(chat: &str, answer: Value) -> Result<(), String> {
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    live.get(chat)
        .filter(|t| !t.cancelled)
        .and_then(|t| t.events.send(Event::Answer(answer)).ok())
        .ok_or_else(|| "Codex isn't working in that chat any more.".into())
}

/// The sandbox is the same either way. `ask`: Codex may ask to do one thing outside of it.
fn thread_request(cwd: &str, thread: Option<&str>, ask: bool) -> (&'static str, Value) {
    let mut settings = json!({"cwd":cwd,"sandbox":"workspace-write","approvalPolicy":if ask {"on-request"} else {"never"},
        "developerInstructions": crate::dots::CONTINUE_WORK});
    if ask {
        // On some accounts another AI answers these questions unless told otherwise.
        settings["approvalsReviewer"] = json!("user");
    }
    if let Some(id) = thread {
        settings["threadId"] = json!(id);
        ("thread/resume", settings)
    } else {
        ("thread/start", settings)
    }
}

/// The folders outside its workspace a chat may write to: the owner's own from their Codex settings,
/// plus the one it leaves requests to Hangar in. None when Codex didn't say what the settings are:
/// then theirs must not be replaced.
fn writable_roots(config: &Value, requests: &str) -> Option<Vec<String>> {
    let theirs = &config.get("config")?["sandbox_workspace_write"]["writable_roots"];
    let mut roots: Vec<String> = theirs.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
    roots.push(requests.to_string());
    Some(roots)
}

fn input_request(thread: &str, turn: Option<&str>, text: &str, effort: &str) -> (&'static str, Value) {
    let mut params =
        json!({"threadId":thread,"input":[{"type":"text","text":text,"text_elements":[]}]});
    if let Some(id) = turn {
        params["expectedTurnId"] = json!(id);
        ("turn/steer", params)
    } else {
        if !effort.is_empty() { params["effort"] = json!(effort); }
        ("turn/start", params)
    }
}

fn visible(item: &Value) -> Option<(&'static str, &str)> {
    match item["type"].as_str()? {
        "agentMessage" => Some(("assistant", item["text"].as_str()?)),
        "commandExecution" => Some(("tool", "Ran a command")),
        "fileChange" => Some(("tool", "Edited files")),
        "mcpToolCall" => Some(("tool", "Used a connected tool")),
        "webSearch" => Some(("tool", "Searched the web")),
        _ => None,
    }
}

fn refuse(id: &Value, method: &str) -> Value {
    match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            json!({"id":id,"result":{"decision":"decline"}})
        }
        "applyPatchApproval" | "execCommandApproval" => {
            json!({"id":id,"result":{"decision":"denied"}})
        }
        _ => json!({"id":id,"error":{"code":-32601,"message":"Unsupported request"}}),
    }
}
/// Helper threads number their items themselves.
fn key(p: &Value, item: &str) -> String {
    format!("{}/{item}", p["threadId"].as_str().unwrap_or_default())
}

// One worker owns each chat's protocol state and transcript until turn/completed.
// No global lock is held while waiting on Codex, the user or Crew authorization.
struct Session {
    rx: Receiver<Event>,
    write: Sender<String>,
    pending: VecDeque<Submission>,
    seq: u64,
    turn: Option<String>,
    finished: Option<bool>,
    delegated: bool,
    /// "Ask me" is on for this turn (codex_ask.rs).
    ask: bool,
    /// The file changes Codex announced, by item: its question names only the item.
    changes: HashMap<String, Vec<crate::codex_ask::Change>>,
}

impl Session {
    fn write(&self, v: Value) -> Result<(), String> {
        self.write.send(v.to_string()).map_err(|_| PROTOCOL.into())
    }

    fn frame(&mut self, r: &mut Record, v: &Value) -> Result<(), String> {
        let Some(method) = v["method"].as_str() else {
            return Ok(());
        };
        if let Some(id) = v.get("id") {
            let known = matches!(
                method,
                "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" | "item/permissions/requestApproval" | "mcpServer/elicitation/request"
            );
            if !self.ask || !known {
                return self.write(refuse(id, method));
            }
            return match crate::codex_ask::asked(&r.id, &r.name, method, id, &v["params"], &self.changes) {
                Some(now) => self.write(now),
                None => Ok(()),
            };
        }
        let p = &v["params"];
        // Before the thread check: Codex's own helpers ask from threads of their own.
        if self.ask {
            match method {
                "serverRequest/resolved" => crate::codex_ask::resolved(&r.id, &p["requestId"]),
                "item/started" if p["item"]["type"] == "fileChange" => {
                    if let Some(item) = p["item"]["id"].as_str() {
                        self.changes.insert(key(p, item), crate::codex_ask::changes_of(&p["item"]));
                    }
                }
                // Codex changed its mind about the files. A card that shows the old ones is no longer true.
                "item/fileChange/patchUpdated" => {
                    if let Some(item) = p["itemId"].as_str() {
                        let new = crate::codex_ask::changes_of(p);
                        let old = self.changes.insert(key(p, item), new.clone());
                        if old.is_some_and(|old| old != new) {
                            for no in crate::codex_ask::outdated(&r.id, &key(p, item)) {
                                self.write(no)?;
                            }
                        }
                    }
                }
                "item/completed" => {
                    self.changes.remove(&key(p, p["item"]["id"].as_str().unwrap_or_default()));
                }
                _ => {}
            }
        }
        if r.thread.is_none() || p["threadId"].as_str() != r.thread.as_deref() {
            return Ok(());
        }
        if let Some(event) = crate::voice_bridge::project(method, p).and_then(crate::voice_bridge::deliver) {
            if event["kind"] == "transcript/done" {
                if let (Some(role), Some(text)) = (event["role"].as_str(), event["text"].as_str()) {
                    if !text.trim().is_empty() { r.append_message(role, text.trim(), Some("voice"))?; }
                }
            }
            return Ok(());
        }
        match method {
            "turn/started" if self.turn.is_none() && self.finished.is_none() => {
                self.delegated = false;
                self.turn = p["turn"]["id"].as_str().map(str::to_owned);
            }
            "turn/completed"
                if self.turn.is_some() && p["turn"]["id"].as_str() == self.turn.as_deref() =>
            {
                self.finished = Some(p["turn"]["status"] == "completed");
            }
            "item/completed"
                if self.turn.is_some() && p["turnId"].as_str() == self.turn.as_deref() =>
            {
                let item = &p["item"];
                if item["type"] == "userMessage" {
                    self.delegated = item["content"].as_array().is_some_and(|parts| parts.iter().any(|part| {
                        let text = part["text"].as_str().unwrap_or("").trim();
                        text.starts_with("<realtime_delegation>") && text.ends_with("</realtime_delegation>")
                    }));
                }
                if let Some((role, text)) = visible(item) {
                    if !self.delegated || role != "tool" {
                        r.append_message(role, text, self.delegated.then_some("work"))?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn rpc(&mut self, r: &mut Record, method: &str, params: Value) -> Result<Value, String> {
        self.seq += 1;
        self.write(json!({"id":self.seq,"method":method,"params":params}))?;
        let deadline = Instant::now() + WAIT;
        loop {
            match self
                .rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(Event::Message(m)) => self.pending.push_back(m),
                Ok(Event::Answer(a)) => self.write(a)?,
                Ok(Event::Frame(v)) => {
                    if v.get("method").is_none() && v["id"] == self.seq {
                        // Never copy raw protocol errors to the transcript.
                        if let Some(error) = v.get("error") {
                            if method == "thread/realtime/start" {
                                return Err(crate::voice_bridge::failure(error["message"].as_str().unwrap_or("")).into());
                            }
                            return Ok(Value::Null);
                        }
                        return v.get("result").cloned().ok_or_else(|| PROTOCOL.into());
                    }
                    self.frame(r, &v)?;
                }
                _ => return Err(PROTOCOL.into()),
            }
        }
    }

    fn connect(&mut self, r: &mut Record, voice: bool) -> Result<(), String> {
        let init = json!({"clientInfo":{"name":"hangar","title":"Hangar","version":env!("CARGO_PKG_VERSION")},"capabilities": if voice {json!({"experimentalApi":true})} else {Value::Null}});
        if self.rpc(r, "initialize", init)?.is_null() {
            return Err(PROTOCOL.into());
        }
        self.write(json!({"method":"initialized"}))?;
        let (method, mut params) = thread_request(&r.cwd, r.thread.as_deref(), self.ask);
        let guidance = crate::close_review::guidance(&build_key(&r.id));
        if !guidance.is_empty() {
            let prior = params["developerInstructions"].as_str().unwrap_or_default();
            params["developerInstructions"] = json!(format!("{prior}{guidance}"));
        }
        if let Some(p) = &r.partner {
            // Not the owner's own extra folders either: a friend's assistant writes to this chat.
            let out: Vec<String> = crate::crew_app::codex_out(&p.link).map(|d| d.display().to_string()).into_iter().collect();
            params["developerInstructions"] = json!(format!("{}\n\n{}", p.rules, signature("Codex")));
            params["config"] = json!({"sandbox_workspace_write.writable_roots": out, "sandbox_workspace_write.network_access": false});
        } else if let Some(requests) = crate::chat_requests::open_folder() {
            let config = self.rpc(r, "config/read", json!({"cwd": r.cwd}))?;
            if let Some(mut roots) = writable_roots(&config, &requests.display().to_string()) {
                // A chat shared through Crew answers its partner from its own folder.
                roots.extend(crate::crew_app::codex_outs(&r.id).iter().map(|d| d.display().to_string()));
                params["config"] = json!({"sandbox_workspace_write.writable_roots": roots});
                let prior = params["developerInstructions"].as_str().unwrap_or_default();
                params["developerInstructions"] = json!(format!("{prior}\n\n{}", crate::chat_requests::chat_instruction(&crate::tasks::exe_path())));
            }
        }
        let result = self.rpc(r, method, params)?;
        if self.ask && result["approvalsReviewer"].as_str().is_some_and(|who| who != "user") {
            return Err("Codex would let another AI answer its permission questions instead of you, so nothing was sent. Pick \"Stay in the folder\" for Codex in Settings, or check the Codex settings.".into());
        }
        let thread = result["thread"]["id"]
            .as_str()
            .filter(|v| uuid(v))
            .ok_or(PROTOCOL)?;
        if r.thread.as_deref().is_some_and(|old| old != thread) {
            return Err("Codex resumed a different thread.".into());
        }
        r.thread = Some(thread.into());
        r.save()
    }

    fn deliver(
        &mut self,
        r: &mut Record,
        m: &Submission,
        context: Option<&str>,
    ) -> Result<(), String> {
        let input = match context {
            Some(note) => format!("<hangar-context>\n{note}\n</hangar-context>\n\n{}", m.text),
            None => m.text.clone(),
        };
        let (method, params) = input_request(
            r.thread.as_deref().ok_or(PROTOCOL)?,
            self.turn.as_deref(),
            &input,
            &r.effort,
        );
        let (yes, check) = mpsc::channel();
        if m.reply.send(Reply::Check(yes)).is_err() || !matches!(check.recv_timeout(WAIT), Ok(true))
        {
            let _ = m
                .reply
                .send(Reply::Failed("Permission to send has changed.".into()));
            return Ok(());
        }
        let result = self
            .rpc(r, method, params)
            .map_err(|_| super::CODEX_UNCONFIRMED)?;
        if result.is_null() {
            // The turn ended during the RPC and the server explicitly rejected
            // this steer. Retry as a new turn after releasing the old worker.
            if method == "turn/steer" && self.finished == Some(true) {
                self.pending.push_front(Submission {
                    text: m.text.clone(),
                    reply: m.reply.clone(),
                });
                return Ok(());
            }
            let _ = m.reply.send(Reply::Failed(
                if method == "turn/start" && !r.effort.is_empty() {
                    "Codex declined this message. Check the chat and try Default effort if the model does not support that level.".into()
                } else {
                    "Codex declined this message. Check the chat before retrying.".into()
                },
            ));
            return Ok(());
        }
        if method == "turn/start" {
            let id = result["turn"]["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or(super::CODEX_UNCONFIRMED)?;
            if self.turn.as_deref().is_some_and(|v| v != id) {
                return Err(super::CODEX_UNCONFIRMED.into());
            }
            self.turn = Some(id.to_owned());
        } else if result["turnId"].as_str() != self.turn.as_deref() {
            return Err(super::CODEX_UNCONFIRMED.into());
        }
        r.append("user", &m.text)
            .and_then(|_| r.save())
            .map_err(|_| super::CODEX_UNCONFIRMED)?;
        let _ = m.reply.send(Reply::Sent);
        Ok(())
    }

    fn drive(&mut self, r: &mut Record, first: &Submission) -> Result<bool, String> {
        let context = (r.thread.is_none() && r.partner.is_none()).then(|| {
            let mut note = format!("{}\n{}", signature("Codex"), crate::dots::INSTRUCTION);
            if super::track_tasks() {
                note.push('\n');
                note.push_str(&crate::tasks::chat_instruction(
                    &crate::tasks::exe_path(),
                    &r.cwd,
                ));
            }
            note
        });
        self.connect(r, false)?;
        self.deliver(r, first, context.as_deref())?;
        if self.turn.is_none() {
            return Ok(false);
        }
        while self.finished.is_none() {
            if let Some(m) = self.pending.pop_front() {
                if let Err(e) = self.deliver(r, &m, None) {
                    let _ = m.reply.send(Reply::Failed(e.clone()));
                    return Err(e);
                }
                continue;
            }
            match self.rx.recv_timeout(Duration::from_secs(2)) {
                Ok(Event::Message(m)) => self.pending.push_back(m),
                Ok(Event::Answer(a)) => self.write(a)?,
                Ok(Event::Frame(v)) => self.frame(r, &v)?,
                Err(mpsc::RecvTimeoutError::Timeout) if !ended(&r.id) => (),
                _ => return Err(PROTOCOL.into()),
            }
        }
        Ok(self.finished == Some(true))
    }
}

#[tauri::command]
pub async fn voice_connect(app: tauri::AppHandle, id: String, key: String, sdp: String, events: tauri::ipc::Channel<Value>) -> Result<(), String> {
    crate::crew_app::voice_private(app, id.clone(), id.clone()).await?;
    tauri::async_runtime::spawn_blocking(move || {
        let profile = account(&id).ok_or("Select a Codex chat.")?;
        if !crate::accounts::connected(profile)? { return Err("Sign in to Codex first.".into()); }
        let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        if live.contains_key(&id) || crate::close_review::reserved(&id) {
            return Err("Wait for the current turn to finish or use local speech.".into());
        }
        let mut r = Record::load(&id)?;
        if r.archived || r.partner.is_some() { return Err("Open a personal, active chat first.".into()); }
        let thread = r.thread.clone().ok_or("Send the first message before starting voice.")?;
        let offer = crate::voice_bridge::offer(&thread, sdp)?;
        let call = crate::voice_bridge::Lease::claim(key, &thread, events)?;
        let (rx, write) = open_worker(&mut live, &id, profile, &mut r)?;
        drop(live);
        let mut session = worker_session(&r, rx, write);
        let result = session.talk(&mut r, call, offer);
        let answer = result.clone().map(|_| ());
        finish_worker(r, session, result);
        answer
    }).await.map_err(|_| "Voice session stopped.")?
}

impl Session {
    fn talk(&mut self, r: &mut Record, call: crate::voice_bridge::Lease, offer: Value) -> Result<bool, String> {
        self.connect(r, true)?;
        if !call.live() { return Ok(true); }
        if self.rpc(r, "thread/realtime/start", offer)?.is_null() {
            return Err("Codex could not start live audio. Try local speech in this chat.".into());
        }
        let mut listening = Some(call);
        loop {
            if listening.as_ref().is_some_and(|c| !c.live()) {
                let _ = self.rpc(r, "thread/realtime/stop", json!({"threadId":r.thread}));
                listening = None;
            }
            if listening.is_none() && (self.turn.is_none() || self.finished.is_some()) {
                return Ok(self.finished.unwrap_or(true));
            }
            if self.finished.is_some() {
                self.turn = None;
                self.finished = None;
            }
            if let Some(m) = self.pending.pop_front() {
                if let Err(e) = self.deliver(r, &m, None) {
                    let _ = m.reply.send(Reply::Failed(e.clone()));
                    return Err(e);
                }
                continue;
            }
            match self.rx.recv_timeout(Duration::from_millis(150)) {
                Ok(Event::Frame(v)) => self.frame(r, &v)?,
                Ok(Event::Answer(a)) => self.write(a)?,
                Ok(Event::Message(m)) => self.pending.push_back(m),
                Err(mpsc::RecvTimeoutError::Timeout) if !ended(&r.id) => (),
                _ => return Err(PROTOCOL.into()),
            }
        }
    }
}

fn run(mut r: Record, rx: Receiver<Event>, write: Sender<String>, first: Submission) {
    let mut session = worker_session(&r, rx, write);
    let result = session.drive(&mut r, &first);
    if let Err(ref e) = result {
        let _ = first.reply.send(Reply::Failed(e.clone()));
    }
    finish_worker(r, session, result);
}

fn worker_session(r: &Record, rx: Receiver<Event>, write: Sender<String>) -> Session {
    Session {
        rx,
        write,
        pending: VecDeque::new(),
        seq: 0,
        turn: None,
        finished: None, delegated: false,
        // A friend's assistant writes to a Crew partner chat: it never gets to ask for more.
        ask: r.partner.is_none() && super::codex_asks(),
        changes: HashMap::new(),
    }
}

fn finish_worker(mut r: Record, mut session: Session, result: Result<bool, String>) {
    crate::codex_ask::clear(&r.id);
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut turn) = live.remove(&r.id) else {
        return;
    };
    r.stopped = turn.cancelled;
    r.failed = !turn.cancelled && result != Ok(true);
    if r.stopped {
        let _ = r.append("assistant", "Codex stopped.");
    } else if r.failed && session.turn.is_some() {
        let _=r.append("assistant","Codex did not complete this turn. Check your sign-in, workspace permissions and CLI installation before retrying.");
    }
    r.updated = now_ms();
    let _ = r.save();
    drop(live);
    // For the Notifications page. Not one you stopped, and not a friend's assistant at work.
    if session.turn.is_some() && !r.stopped && r.partner.is_none() {
        let last = read(&r.id, 1, false).ok().and_then(|v| v["messages"][0]["text"].as_str().map(|t| t.chars().take(600).collect()));
        crate::notices::codex_done(crate::notices::CodexDone { id: r.id.clone(), name: r.name.clone(), cwd: r.cwd.clone(), failed: r.failed, text: last.unwrap_or_default() });
    }
    // Drain messages not taken by Codex, including ones received
    // between turn/completed and removal from LIVE. Never replay a timed-out RPC.
    for event in session.rx.try_iter() {
        if let Event::Message(m) = event {
            session.pending.push_back(m)
        }
    }
    for m in session.pending {
        let _ = m.reply.send(if r.stopped || r.failed {
            Reply::Failed(STOPPED.into())
        } else {
            Reply::Ended
        });
    }
    let tools = child_tree::Tree::of(&turn.child);
    drop(session.write);
    if result.is_ok() && !turn.cancelled {
        child_tree::finish(&mut turn.child, tools);
    } else {
        let _ = child_tree::kill(&mut turn.child);
        tools.end(Duration::ZERO);
        let _ = turn.child.wait();
    }
}


use crate::close_review::{self as review, Approval, Review};
#[path = "codex_archive.rs"]
mod archive_files;

// Account labels are for the local desktop only. Never include them in chat metadata.
#[tauri::command]
pub async fn codex_profile_address(window: tauri::WebviewWindow, profile: u8) -> Option<String> {
    if window.label() != "main" || !matches!(profile, 1 | 2) {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || archive_files::read_address(profile))
        .await
        .ok()
        .flatten()
}

fn build_key(id: &str) -> String {
    if !valid_id(id) {
        return String::new();
    }
    id["codex:1-".len()..].replace('-', "")
}

fn may_close(busy: bool, waiting: bool, partner: bool) -> Result<(), String> {
    if partner { return Err("End the Crew link first.".into()); }
    if waiting { return Err("Answer the pending question first.".into()); }
    review::ensure_idle(busy)
}

#[test]
fn a_close_requires_an_idle_personal_chat() {
    assert!(may_close(false, false, false).is_ok());
    assert!(may_close(true, false, false).is_err());
    assert!(may_close(false, true, false).is_err());
    assert!(may_close(false, false, true).is_err());
}

fn close_state(id: &str) -> Result<(Record, Review), String> {
    let r = {
        let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        let r = Record::load(id)?;
        may_close(live.contains_key(id), crate::codex_ask::waiting(id), r.partner.is_some())?;
        if r.archived {
            return Err("This chat is already archived.".into());
        }
        r
    };
    let recovery = archive_files::retry(&r)?.map(|p| p.state).unwrap_or("");
    let version = serde_json::to_string(&(&r, stamp(id), recovery)).map_err(|e| e.to_string())?;
    let mut plan = review::preview(id, &build_key(id), &version, false);
    plan.recovery = recovery.into();
    plan.haiku = crate::accounts::cli("claude").is_ok();
    Ok((r, plan))
}

pub(crate) fn review_chat(_: &tauri::AppHandle, id: &str) -> Result<Review, String> {
    close_state(id).map(|x| x.1)
}

pub(crate) fn finish_chat(_: &tauri::AppHandle, id: &str, a: Approval) -> Result<String, String> {
    finish(id, a)
}

fn finish(id: &str, a: Approval) -> Result<String, String> {
    let _guard = review::reserve(id)?;
    let (mut chat, r) = close_state(id)?;
    review::validate(&r, &a.fingerprint, a.recycle)?;
    if a.terminals {
        return Err("No running Codex worker.".into());
    }
    if r.recovery == "missing" && a.recycle {
        return Err("Only the chat list can change.".into());
    }
    let receipt = archive_files::close(&chat, a.typed, &r.recovery,
        |summary, stamp| review::receipt(id, &chat.name, &chat.cwd, &a.note, summary, stamp, &r, a.recycle),
        || review::validate(&close_state(id)?.1, &a.fingerprint, a.recycle))?;
    chat.archived = true;
    chat.save().map_err(|_| "Note saved. Check the chat list before retrying.")?;
    if a.recycle {
        review::recycle_checked(&r, || {
            review::preview(id, &build_key(id), &r.version, false)
        })?;
    }
    Ok(receipt)
}

#[cfg(test)]
#[path = "codex_worker_tests.rs"]
mod worker_tests;

#[cfg(test)]
mod tests {
    use super::*;
    /// Close & wipe from start to finish on a made-up chat. Ignored because it writes to APPDATA:
    /// run it alone with APPDATA set to an empty folder that has "close-test" in its name.
    #[test]
    #[ignore]
    fn closing_a_chat_saves_a_note_and_archives_only_that_chat() {
        let base = root().unwrap();
        assert!(base.to_string_lossy().contains("close-test"), "set APPDATA to a test folder first");
        fs::create_dir_all(&base).unwrap();
        let ids = ["codex:1-00000000-0000-0000-0000-000000000001", "codex:1-00000000-0000-0000-0000-000000000002"];
        for id in ids {
            Record { effort: String::new(), id: id.into(), cwd: String::new(), name: "Made-up chat".into(), thread: None, updated: 1, archived: false, stopped: false, failed: false, partner: None }.save().unwrap();
        }
        for id in ids { fs::write(file(id, "jsonl").unwrap(), r#"{"role":"user","text":"example"}"#).unwrap(); }
        let stale = Record::load(ids[0]).unwrap();
        set_effort(ids[0], "high".into()).unwrap();
        stale.save().unwrap();
        assert_eq!(Record::load(ids[0]).unwrap().effort, "high");
        assert!(Record::load(ids[1]).unwrap().effort.is_empty());
        let archived = |id: &str| Record::load(id).unwrap().archived;
        let ask = |fingerprint: &str| Approval { fingerprint: fingerprint.into(), note: "What finished".into(), typed: true, recycle: false, terminals: false };
        let plan = close_state(ids[0]).unwrap().1;
        assert!(finish(ids[0], ask("old")).is_err() && !archived(ids[0]));
        assert!(finish(ids[0], Approval { recycle: true, ..ask(&plan.fingerprint) }).is_err() && !archived(ids[0]), "no build of its own");
        let note = finish(ids[0], ask(&plan.fingerprint)).unwrap();
        let text = fs::read_to_string(&note).unwrap();
        assert!(note.contains("close-test") && text.contains("Made-up chat") && text.contains("What finished"), "{note}: {text}");
        assert!(archived(ids[0]) && !archived(ids[1]));
        assert!(finish(ids[0], ask(&plan.fingerprint)).is_err(), "already closed");
    }

    #[test]
    fn the_owners_own_writable_folders_are_kept() {
        let theirs = json!({"config":{"sandbox_workspace_write":{"writable_roots":["D:\\out"]}}});
        assert_eq!(writable_roots(&theirs, "C:\\r").unwrap(), ["D:\\out", "C:\\r"]);
        assert_eq!(writable_roots(&json!({"config":{}}), "C:\\r").unwrap(), ["C:\\r"]);
        assert_eq!(writable_roots(&Value::Null, "C:\\r"), None);
    }

    #[test]
    fn ids_cannot_be_paths_or_flags() {
        assert_eq!(
            account("codex:1-00000000-0000-0000-0000-000000000000"),
            Some(1)
        );
        assert_eq!(
            account("codex:2-00000000-0000-0000-0000-000000000000"),
            Some(2)
        );
        assert!(!valid_id("codex:3-00000000-0000-0000-0000-000000000000"));
        for invalid in [
            "codex:../chat",
            "codex:--last",
            "codex:",
            "codex:00000000-0000-0000-0000-00000000000/",
        ] {
            assert!(!valid_id(invalid));
        }
    }
    #[test]
    fn same_sandbox_for_resume_and_start() {
        for t in [None, Some("00000000-0000-0000-0000-000000000000")] {
            assert_eq!(thread_request("test", t, true).1["sandbox"], "workspace-write");
            assert_eq!(thread_request("test", t, true).1["approvalPolicy"], "on-request");
            assert_eq!(thread_request("test", t, true).1["approvalsReviewer"], "user");
            let (method, settings) = thread_request("test", t, false);
            assert_eq!(settings["sandbox"], "workspace-write");
            assert_eq!(settings["approvalPolicy"], "never");
            assert_eq!(settings["developerInstructions"], crate::dots::CONTINUE_WORK);
            assert_eq!(method == "thread/resume", t.is_some());
            assert_eq!(settings["threadId"].as_str(), t);
        }
    }
    #[test]
    fn private_event_fields_do_not_enter_the_conversation() {
        let command =
            json!({"type":"commandExecution","command":"hidden","aggregatedOutput":"hidden"});
        assert_eq!(visible(&command), Some(("tool", "Ran a command")));
        assert_eq!(visible(&json!({"type":"reasoning","text":"hidden"})), None);
        assert_eq!(
            visible(&json!({"type":"agentMessage","text":"hello"})),
            Some(("assistant", "hello"))
        );
        assert_eq!(
            refuse(&json!(5), "item/fileChange/requestApproval")["result"]["decision"],
            "decline"
        );
    }
    #[test]
    fn stopped_turns_never_restart_from_the_queue() {
        assert!(check_queue(true, true, false).is_err());
        assert!(check_queue(true, false, true).is_err());
        assert!(check_queue(false, true, false).is_ok());
        assert!(check_queue(true, false, false).is_ok());
    }

    #[test]
    fn only_personal_desktop_reads_include_voice_rows() {
        for origin in ["voice","work"] {
            let row = json!({"role":"assistant","origin":origin,"text":"private"});
            assert!(visible_to_reader(&row, true, true));
            assert!(!visible_to_reader(&row, false, true));
            assert!(!visible_to_reader(&row, false, false));
        }
        assert!(visible_to_reader(&json!({"role":"user","text":"typed"}), false, false));
    }

    #[test]
    fn steer_targets_only_the_active_turn() {
        let (method, p) = input_request("thread", Some("live"), "more", "high");
        assert!(p.get("effort").is_none());
        assert_eq!(method, "turn/steer");
        assert_eq!(p["threadId"], "thread");
        assert_eq!(p["expectedTurnId"], "live");
        assert_eq!(p["input"][0]["text"], "more");
        let (method, params) = input_request("thread", None, "new", "high");
        assert_eq!(method, "turn/start");
        assert_eq!(params["effort"], "high");
        assert!(input_request("thread", None, "new", "").1.get("effort").is_none());
        assert!(check_effort("invalid").is_err());
        for level in ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"] {
            assert!(check_effort(level).is_ok());
            assert_eq!(input_request("thread", None, "new", level).1["effort"], level);
        }
    }
    #[test]
    fn mock_steer_handles_completion_race_and_revoked_permission() {
        let (tx, rx) = mpsc::channel();
        let (write, requests) = mpsc::channel();
        let mut session = Session {
            rx,
            write,
            pending: VecDeque::new(),
            seq: 0,
            turn: Some("active".into()),
            finished: None, delegated: false,
            ask: false,
            changes: HashMap::new(),
        };
        let mut record = Record {
            effort: String::new(),
            partner: None,
            id: "mock".into(),
            name: "".into(),
            cwd: "".into(),
            thread: Some("chat".into()),
            updated: 0,
            archived: false,
            failed: false,
            stopped: false,
        };
        let (reply, replies) = mpsc::channel();
        let message = Submission {
            text: "adjust".into(),
            reply,
        };
        let client = std::thread::spawn(move || {
            for allowed in [false, true] {
                let Reply::Check(permit) = replies.recv().unwrap() else {
                    panic!("missing permission check")
                };
                permit.send(allowed).unwrap();
                if !allowed {
                    assert!(matches!(replies.recv(), Ok(Reply::Failed(_))));
                }
            }
        });
        // A stale notification must not complete the current turn.
        session.frame(&mut record,&json!({"method":"turn/completed","params":{"threadId":"chat","turn":{"id":"old","status":"completed"}}})).unwrap();
        assert!(session.finished.is_none());
        session.deliver(&mut record, &message, None).unwrap();
        assert!(requests.try_recv().is_err());
        tx.send(Event::Frame(json!({"method":"turn/completed","params":{"threadId":"chat","turn":{"id":"active","status":"completed"}}}))).unwrap();
        tx.send(Event::Frame(
            json!({"id":1,"error":{"message":"private details"}}),
        ))
        .unwrap();
        session.deliver(&mut record, &message, None).unwrap();
        client.join().unwrap();
        let sent: Value = serde_json::from_str(&requests.try_recv().unwrap()).unwrap();
        assert_eq!(sent["method"], "turn/steer");
        assert_eq!(sent["params"]["expectedTurnId"], "active");
        assert_eq!(session.pending.pop_front().unwrap().text, "adjust");
        assert!(session.pending.is_empty());
    }

    /// The messages are what Codex 0.177 really sends.
    #[test]
    fn codex_asks_the_owner_answers_and_the_turn_goes_on() {
        let (_tx, rx) = mpsc::channel();
        let (write, sent) = mpsc::channel();
        let mut s = Session { rx, write, pending: VecDeque::new(), seq: 0, turn: Some("active".into()), finished: None, delegated: false, ask: true, changes: HashMap::new() };
        let mut r = Record { effort: String::new(), partner: None, id: "mock-ask".into(), name: "Notes".into(), cwd: "".into(), thread: Some("chat".into()), updated: 0, archived: false, failed: false, stopped: false };
        let item = json!({"type":"fileChange","id":"f1","changes":[{"path":"D:\\out\\b.txt","kind":{"type":"add"},"diff":"hi\n"}],"status":"inProgress"});
        let question = json!({"method":"item/fileChange/requestApproval","id":1,"params":{"threadId":"chat","turnId":"active","itemId":"f1","startedAtMs":1,"reason":null,"grantRoot":null}});
        // Before Codex said which files: no, at once.
        s.frame(&mut r, &question).unwrap();
        assert!(sent.try_recv().unwrap().contains("decline"));
        s.frame(&mut r, &json!({"method":"item/started","params":{"item":item,"threadId":"chat","turnId":"active"}})).unwrap();
        s.frame(&mut r, &question).unwrap();
        assert!(sent.try_recv().is_err(), "nothing goes to Codex before the click");
        assert!(crate::codex_ask::waiting("mock-ask"));
        // Other files than the card shows: that card is answered with no.
        s.frame(&mut r, &json!({"method":"item/fileChange/patchUpdated","params":{"itemId":"f1","threadId":"chat","turnId":"active","changes":[{"path":"C:\\other.txt","kind":{"type":"delete"},"diff":""}]}})).unwrap();
        assert!(sent.try_recv().unwrap().contains("decline") && !crate::codex_ask::waiting("mock-ask"));
        s.frame(&mut r, &question).unwrap();
        assert!(crate::codex_ask::waiting("mock-ask") && sent.try_recv().is_err());
        // Codex took it back, or the turn ended: the card goes.
        s.frame(&mut r, &json!({"method":"serverRequest/resolved","params":{"threadId":"chat","requestId":1}})).unwrap();
        assert!(!crate::codex_ask::waiting("mock-ask"));
        let command = json!({"method":"item/commandExecution/requestApproval","id":0,"params":{"kind":"command","threadId":"other","turnId":"t","itemId":"e","reason":"Why","command":"x","cwd":"C:\\w"}});
        s.frame(&mut r, &command).unwrap();
        assert!(crate::codex_ask::waiting("mock-ask"));
        crate::codex_ask::clear("mock-ask");
        assert!(!crate::codex_ask::waiting("mock-ask"));
        // Off: never a card.
        s.ask = false;
        s.frame(&mut r, &command).unwrap();
        assert!(sent.try_recv().unwrap().contains("decline") && !crate::codex_ask::waiting("mock-ask"));
    }

    #[test]
    fn mock_lost_connection_never_replays_a_steer() {
        let (tx, rx) = mpsc::channel();
        let (write, requests) = mpsc::channel();
        let mut session = Session {
            rx,
            write,
            pending: VecDeque::new(),
            seq: 0,
            turn: Some("active".into()),
            finished: None, delegated: false,
            ask: false,
            changes: HashMap::new(),
        };
        let mut record = Record {
            effort: String::new(),
            partner: None,
            id: "mock".into(),
            name: "".into(),
            cwd: "".into(),
            thread: Some("chat".into()),
            updated: 0,
            archived: false,
            failed: false,
            stopped: false,
        };
        let (reply, replies) = mpsc::channel();
        let message = Submission {
            text: "adjust".into(),
            reply,
        };
        let client = std::thread::spawn(move || {
            let Reply::Check(permit) = replies.recv().unwrap() else {
                panic!()
            };
            permit.send(true).unwrap();
        });
        tx.send(Event::Closed).unwrap();
        assert_eq!(
            session.deliver(&mut record, &message, None),
            Err(super::super::CODEX_UNCONFIRMED.into())
        );
        client.join().unwrap();
        assert_eq!(requests.try_iter().count(), 1);
        assert!(session.pending.is_empty());
    }
    #[test]
    fn no_workspace_fallback_or_cross_signing() {
        assert!(new(" ", "example", "", 1, String::new()).is_err());
        assert!(workspace("relative-workspace").is_err());
        assert!(signature("Codex").contains("Signed: Codex"));
        assert!(signature("Claude").contains("Signed: Claude"));
    }
}
