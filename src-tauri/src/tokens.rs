//! Where the tokens went: what every Claude and Codex chat on this PC used, per day.
//!
//! Counted from the logs both assistants keep on this PC, never from an account or the internet:
//! - Claude Code: the `usage` on each reply in `~/.claude/projects` and `~/.claude/chat-archive`
//!   (where Hangar moves a finished chat). Helpers a chat started count as that chat.
//! - Codex: the `token_count` events in `sessions` and `archived_sessions` of each of Hangar's
//!   account folders and of Codex's own (`~/.codex`).
//!
//! The logs are large, so what was read is remembered (`token-counts.json` in Hangar's data folder:
//! numbers, a chat's name and its folder, never its text) and only new lines are read after that.
//! Replies are counted once, also when a resumed chat's log repeats them.

use crate::chat_projects::{self, Project};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

const FILE: &str = "token-counts.json";
/// Raise it when what is remembered changes its meaning: everything is counted again then.
const VERSION: u32 = 1;
/// Logs nobody wrote to for longer than this aren't read, and are forgotten.
const KEEP_DAYS: i64 = 32;
const READERS: usize = 4;
/// What Done & wipe keeps of a chat (wipe.rs).
const WIPED: &str = "usage.jsonl";
const DAY_MS: i64 = 86_400_000;

/// One reply: which one it is, when (epoch minutes), and its tokens.
/// `fresh` = new input (also what was put in the cache), `output`, `reread` = read from the cache.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
struct Reply(u64, u32, u64, u64, u64);

/// What is remembered of one log.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct Log {
    /// Bytes read so far: up to the end of a complete line.
    read: u64,
    /// The start of the log, to notice when it was written anew.
    head: u64,
    codex: bool,
    session: String,
    /// When the log was begun (epoch ms): of two with the same replies, the first one's they are.
    born: i64,
    /// A helper's log; `session` is the chat that started it (Codex: see `parent`).
    helper: bool,
    /// In the archive: a finished chat.
    done: bool,
    /// All that is left of a wiped chat.
    wiped: bool,
    /// Codex: the chat that started this one as a helper.
    parent: String,
    /// Codex: the chat this one was split off from.
    forked: String,
    name: String,
    cwd: String,
    /// Codex: the last running total, so an event that only repeats it isn't a new reply.
    total: u64,
    replies: Vec<Reply>,
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    version: u32,
    logs: BTreeMap<String, Log>,
}

impl Log {
    fn new(path: &Path, codex: bool) -> Self {
        if codex {
            return Log { codex, ..Default::default() };
        }
        // Whose log it is: `<session>.jsonl`, or `<session>/subagents/...` for a helper. Not read from
        // the lines: a resumed chat's log begins with the lines of the chat it continues.
        let parts: Vec<_> = path.iter().map(|p| p.to_string_lossy()).collect();
        let sub = parts.iter().position(|p| p == "subagents").filter(|i| *i > 0);
        let mut log = Log {
            session: sub.map_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), |i| parts[i - 1].to_string()),
            helper: sub.is_some(),
            born: std::fs::metadata(path).and_then(|m| m.created()).map_or(0, ms),
            ..Default::default()
        };
        if let Some(i) = parts.iter().rposition(|p| p == "chat-archive") {
            log.done = true;
            let info = path.iter().take(i + 2).collect::<PathBuf>().join("info.json");
            let info: serde_json::Value = std::fs::read_to_string(info).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            let text = |k: &str| info[k].as_str().unwrap_or("").to_string();
            if !log.helper {
                (log.name, log.cwd) = (text("name"), text("cwd"));
            }
            // Its name isn't the chat's, and it is newer than the chat.
            if path.file_name().is_some_and(|n| n == WIPED) {
                (log.session, log.born, log.wiped) = (text("session_id"), 0, true);
            }
        }
        log
    }
}

fn ms(t: std::time::SystemTime) -> i64 {
    t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// One count at a time; what is remembered stays in memory between counts.
static STATE: Mutex<Option<Saved>> = Mutex::new(None);

// ------------------------------------------------------------------ reading a log

fn hash(parts: &[&[u8]]) -> u64 {
    // FNV-1a: the same in every version of Hangar, unlike the standard hasher.
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for p in parts {
        for b in p.iter().chain(&[0xff]) {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

#[derive(Deserialize)]
struct ClaudeLine {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    timestamp: String,
    #[serde(default, rename = "sessionId")]
    session: String,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    uuid: String,
    message: Option<ClaudeMessage>,
}

#[derive(Deserialize)]
struct ClaudeMessage {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    usage: Option<ClaudeUse>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ClaudeUse {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
}

fn minutes(iso: &str) -> Option<u32> {
    crate::chats::parse_iso_ms(iso).and_then(|ms| u32::try_from(ms / 60_000).ok())
}

fn claude_line(log: &mut Log, line: &str) {
    // Cheap looks first: most lines are text and tool results, and some are megabytes long.
    let start = line.get(..300.min(line.len())).unwrap_or(line);
    if start.contains("-title\"") {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
            // A name given by hand wins over one Claude came up with.
            let named = v["customTitle"].as_str().or(v["aiTitle"].as_str().filter(|_| log.name.is_empty()));
            // The archive's own note of the name is the one Hangar showed.
            if let Some(n) = named.map(str::trim).filter(|n| !n.is_empty() && !(log.done && !log.name.is_empty())) {
                log.name = n.chars().take(120).collect();
            }
        }
        return;
    }
    if !line.contains("\"usage\"") || !line.contains("\"assistant\"") {
        return;
    }
    let Ok(d) = serde_json::from_str::<ClaudeLine>(line) else { return };
    let Some(m) = d.message.filter(|_| d.kind == "assistant") else { return };
    let Some(u) = m.usage else { return };
    if m.model.as_deref().is_none_or(|m| m.is_empty() || m == "<synthetic>") {
        return;
    }
    let Some(at) = minutes(&d.timestamp) else { return };
    let id = m.id.unwrap_or(d.uuid);
    if id.is_empty() {
        return;
    }
    if log.session.is_empty() {
        log.session = d.session;
    }
    if log.cwd.is_empty() {
        log.cwd = d.cwd;
    }
    let key = hash(&[b"claude", id.as_bytes()]);
    let n = |v: Option<u64>| v.unwrap_or(0);
    let new = Reply(key, at, n(u.input_tokens) + n(u.cache_creation_input_tokens), n(u.output_tokens), n(u.cache_read_input_tokens));
    // One reply is several lines (text, then each tool) with the same numbers; now and then a later
    // line knows of more.
    match log.replies.iter_mut().rev().take(20).find(|r| r.0 == key) {
        Some(r) => (r.2, r.3, r.4) = (r.2.max(new.2), r.3.max(new.3), r.4.max(new.4)),
        None => log.replies.push(new),
    }
    if log.wiped {
        // A chat's log is begun just before its first reply. Here they aren't in order.
        let first = (i64::from(at) + 1) * 60_000;
        log.born = if log.born == 0 { first } else { log.born.min(first) };
    }
}

fn codex_line(log: &mut Log, line: &str) {
    let start = line.get(..300.min(line.len())).unwrap_or(line);
    if log.session.is_empty() && start.contains("\"session_meta\"") {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
            let text = |k: &str| v["payload"][k].as_str().unwrap_or("").to_string();
            (log.session, log.cwd, log.parent, log.forked) = (text("id"), text("cwd"), text("parent_thread_id"), text("forked_from_id"));
            log.born = crate::chats::parse_iso_ms(&text("timestamp")).unwrap_or(0);
        }
        return;
    }
    if !start.contains("\"token_count\"") {
        return;
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { return };
    let info = &v["payload"]["info"];
    let (total, last) = (&info["total_token_usage"], &info["last_token_usage"]);
    let (Some(sum), Some(at)) = (total["total_tokens"].as_u64(), v["timestamp"].as_str()) else { return };
    // The limits changed, not the count.
    if sum == log.total {
        return;
    }
    log.total = sum;
    // A chat that was split off can begin with the other one's lines, dated the moment of the split.
    let split = !log.forked.is_empty() && log.parent.is_empty();
    if split && crate::chats::parse_iso_ms(at).is_some_and(|t| t - log.born < 2000) {
        return;
    }
    let Some(minute) = minutes(at) else { return };
    let n = |k: &str| last[k].as_u64().unwrap_or(0);
    let cached = n("cached_input_tokens").min(n("input_tokens"));
    // A chat that was split off can start with a copy of these lines, dated anew: the running total
    // and its last step tell them, among the chats split off from one another (see `chats`).
    let key = hash(&[b"codex", &sum.to_le_bytes(), &n("input_tokens").to_le_bytes(), &n("output_tokens").to_le_bytes()]);
    log.replies.push(Reply(key, minute, n("input_tokens") - cached, n("output_tokens"), cached));
}

/// Reads what is new in one log. Answers whether anything was.
fn read_log(path: &Path, log: &mut Log) -> std::io::Result<bool> {
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    if size == log.read {
        return Ok(false);
    }
    let mut first = [0u8; 256];
    let got = std::io::Read::read(&mut f, &mut first)?;
    let head = hash(&[&first[..got]]);
    // Shorter than before, or it begins differently: another log under the same name.
    if size < log.read || (log.read >= 256 && head != log.head) {
        *log = Log::new(path, log.codex);
    }
    log.head = head;
    f.seek(SeekFrom::Start(log.read))?;
    let mut r = BufReader::with_capacity(1 << 20, f);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let n = r.read_until(b'\n', &mut buf)?;
        // The last line may still be being written: next time.
        if n == 0 || buf.last() != Some(&b'\n') {
            break;
        }
        log.read += n as u64;
        let line = String::from_utf8_lossy(&buf);
        if log.codex {
            codex_line(log, &line);
        } else {
            claude_line(log, &line);
        }
    }
    Ok(true)
}

// ------------------------------------------------------------------ finding the logs

fn walk(dir: &Path, deep: usize, out: &mut Vec<(PathBuf, i64)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        // Links aren't followed: a loop, or the same log twice.
        let Ok(t) = e.file_type() else { continue };
        // A finished chat's scratch folder can hold copies of logs that aren't chats.
        if t.is_dir() && deep > 0 && e.file_name() != "tmp" {
            walk(&e.path(), deep - 1, out);
        } else if t.is_file() && e.path().extension().is_some_and(|x| x == "jsonl") {
            if let Ok(m) = e.metadata() {
                out.push((e.path(), m.modified().map_or(0, ms)));
            }
        }
    }
}

fn claude_home() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join(".claude")
}

/// Hangar's account folders and Codex's own, each once: several can lead to the same one.
fn codex_homes() -> Vec<PathBuf> {
    let own = Some(claude_home().with_file_name(".codex"));
    let mut out: Vec<PathBuf> = [1, 2].into_iter().map(|p| crate::accounts::codex_home(p).ok()).chain([own]).filter_map(|p| p?.canonicalize().ok()).collect();
    out.sort();
    out.dedup();
    out
}

/// Every log that was written to lately: (path, is it Codex's).
fn logs(claude: &Path, codex: &[PathBuf], now: i64) -> Vec<(PathBuf, bool)> {
    let mut out = Vec::new();
    let mut add = |dir: PathBuf, is_codex: bool| {
        let mut found = Vec::new();
        walk(&dir, 6, &mut found);
        out.extend(found.into_iter().filter(|f| f.1 > now - KEEP_DAYS * DAY_MS).map(|f| (f.0, is_codex)));
    };
    for d in ["projects", "chat-archive"] {
        add(claude.join(d), false);
    }
    for h in codex {
        for d in ["sessions", "archived_sessions"] {
            add(h.join(d), true);
        }
    }
    out
}

fn now_ms() -> i64 {
    ms(std::time::SystemTime::now())
}

fn load(file: &Path) -> Saved {
    crate::fsx::read_json::<Saved>(file).ok().flatten().filter(|s| s.version == VERSION).unwrap_or(Saved { version: VERSION, ..Default::default() })
}

/// Brings what is remembered up to date. `tell(done, all)` while it reads.
fn refresh(saved: &mut Saved, logs: &[(PathBuf, bool)], now: i64, mut tell: impl FnMut(usize, usize)) -> bool {
    let here: HashSet<String> = logs.iter().map(|(p, _)| p.to_string_lossy().into_owned()).collect();
    let before = saved.logs.len();
    saved.logs.retain(|p, _| here.contains(p));
    let mut changed = saved.logs.len() != before;
    for (path, codex) in logs {
        saved.logs.entry(path.to_string_lossy().into_owned()).or_insert_with(|| Log::new(path, *codex));
    }
    // A few at a time: waiting for the disk is most of the work. Each takes the next log in line.
    let all = saved.logs.len();
    let line = Mutex::new(saved.logs.iter_mut());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        for _ in 0..READERS {
            let (line, tx) = (&line, tx.clone());
            s.spawn(move || loop {
                let next = line.lock().unwrap_or_else(|e| e.into_inner()).next();
                let Some((path, log)) = next else { break };
                let _ = tx.send(read_log(Path::new(path), log).unwrap_or(false));
            });
        }
        drop(tx);
        for (i, new) in rx.into_iter().enumerate() {
            changed |= new;
            tell(i + 1, all);
        }
    });
    let oldest = ((now - KEEP_DAYS * DAY_MS) / 60_000).max(0) as u32;
    for l in saved.logs.values_mut() {
        l.replies.retain(|r| r.1 >= oldest);
    }
    changed
}

// ------------------------------------------------------------------ adding it up

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Tokens {
    fresh: u64,
    output: u64,
    reread: u64,
}

impl Tokens {
    fn add(&mut self, r: &Reply) {
        self.fresh += r.2;
        self.output += r.3;
        self.reread += r.4;
    }
}

/// One chat's use, per day it was used on.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ChatUse {
    /// What Chats opens: a session id, or a Codex chat's id. Empty = it can't be opened there.
    id: String,
    /// Finished (Done): it is under Past chats.
    done: bool,
    session: String,
    codex: bool,
    name: String,
    cwd: String,
    /// A project's name; empty = none is known.
    project: String,
    /// When it was last used (epoch ms).
    last: i64,
    /// Number of the day asked for -> tokens.
    days: BTreeMap<usize, Tokens>,
}

/// Adds up per chat and day. `days`: when each day begins (epoch ms, oldest first).
fn chats(saved: &Saved, days: &[i64]) -> Vec<ChatUse> {
    let mut seen = HashSet::new();
    let mut out: HashMap<(bool, String), ChatUse> = HashMap::new();
    let parents: HashMap<&str, &str> = saved.logs.values().filter(|l| !l.parent.is_empty()).map(|l| (l.session.as_str(), l.parent.as_str())).collect();
    // A helper that was split off starts its own count, so only other chats can hold a copy.
    let forks: HashMap<&str, &str> = saved.logs.values().filter(|l| !l.forked.is_empty() && l.parent.is_empty()).map(|l| (l.session.as_str(), l.forked.as_str())).collect();
    // A reply found in two logs belongs to the chat that was there first: the other one continued it.
    let mut logs: Vec<_> = saved.logs.values().filter(|l| !l.session.is_empty()).collect();
    logs.sort_by_key(|l| l.born);
    for l in logs {
        // A helper's helper, and so on, up to the chat itself.
        let (mut session, mut family) = (l.session.as_str(), l.session.as_str());
        for _ in 0..8 {
            session = parents.get(session).copied().unwrap_or(session);
            family = forks.get(family).copied().unwrap_or(family);
        }
        let (session, helper) = (session.to_string(), l.helper || session != l.session);
        // Claude's replies have a name of their own; Codex's are told apart within their family.
        let family = if l.codex { family } else { "" };
        for r in &l.replies {
            let at = i64::from(r.1) * 60_000;
            if !seen.insert((family, r.0)) {
                continue;
            }
            let Some(day) = days.partition_point(|d| *d <= at).checked_sub(1) else { continue };
            let c = out.entry((l.codex, session.clone())).or_insert_with(|| ChatUse {
                id: String::new(),
                done: false,
                session: session.clone(),
                codex: l.codex,
                name: String::new(),
                cwd: l.cwd.clone(),
                project: String::new(),
                last: 0,
                days: BTreeMap::new(),
            });
            c.days.entry(day).or_default().add(r);
            c.last = c.last.max(at);
        }
        if let Some(c) = out.get_mut(&(l.codex, session)).filter(|_| !helper) {
            // Both in the archive and not: it was taken up again.
            if l.done {
                c.done = c.id.is_empty();
            } else if !l.codex {
                (c.id, c.done) = (c.session.clone(), false);
            }
            if !l.name.is_empty() {
                c.name = l.name.clone();
            }
            if !l.cwd.is_empty() {
                c.cwd = l.cwd.clone(); // a helper may have worked in another folder
            }
        }
    }
    let mut out: Vec<_> = out.into_values().collect();
    out.sort_by(|a, b| b.last.cmp(&a.last).then(a.session.cmp(&b.session)));
    out
}

#[derive(Serialize)]
pub struct TokenUse {
    at: i64,
    chats: Vec<ChatUse>,
}

fn project_of(known: &dyn Fn(&str, &str, &str) -> Option<Project>, c: &ChatUse) -> String {
    known(&c.id, &c.session, &c.cwd).map(|p| p.name).unwrap_or_default()
}

/// What every chat used since `days[0]`. The first count reads a month of logs and can take minutes;
/// `hangar://tokens` says how far it is.
#[tauri::command]
pub async fn token_use(app: AppHandle, days: Vec<i64>) -> Result<TokenUse, String> {
    if days.is_empty() || days.len() > 62 || days.windows(2).any(|w| w[0] >= w[1]) {
        return Err("Unknown days.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
        let file = dir.join(FILE);
        let now = now_ms();
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let saved = state.get_or_insert_with(|| load(&file));
        let found = logs(&claude_home(), &codex_homes(), now);
        let mut told = std::time::Instant::now();
        let changed = refresh(saved, &found, now, |done, all| {
            if told.elapsed().as_millis() > 300 {
                told = std::time::Instant::now();
                let _ = app.emit_to("main", "hangar://tokens", (done, all));
            }
        });
        if changed {
            if let Err(e) = serde_json::to_vec(saved).map_err(|e| e.to_string()).and_then(|b| crate::fsx::write_atomic(&file, &b).map_err(|e| e.to_string())) {
                eprintln!("tokens: couldn't remember the count: {e}"); // it is counted again next time
            }
        }
        let mut chats = chats(saved, &days);
        drop(state);
        let codex = crate::chats::codex_threads();
        let names = crate::chat_names::chat_names_get(app.clone()).unwrap_or_default();
        let known = chat_projects::lookup(&dir);
        for c in &mut chats {
            if c.codex {
                if let Some((id, name, archived)) = codex.get(&c.session) {
                    (c.name, c.done) = (name.clone(), *archived);
                    if !archived {
                        c.id = id.clone();
                    }
                }
            } else if let Some(n) = names.get(&c.session).or_else(|| names.get(c.session.get(..8)?)) {
                c.name = n.clone(); // renamed in Hangar
            }
            c.project = project_of(&known, c);
        }
        Ok(TokenUse { at: now, chats })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The end of a log that is looked through for its last reply.
const TAIL: u64 = 4 << 20;

/// What the last reply in a log had to read: the chat so far.
fn context_of(path: &Path, codex: bool) -> Option<u64> {
    let mut f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(f, TAIL), &mut buf).ok()?;
    let mut log = Log::default();
    buf.rsplit(|b| *b == b'\n').find_map(|line| {
        let line = String::from_utf8_lossy(line);
        if codex {
            codex_line(&mut log, &line);
        } else {
            claude_line(&mut log, &line);
        }
        log.replies.pop().map(|r| r.2 + r.4)
    })
}

/// The log of one of Hangar's Codex chats: `rollout-<time>-<thread>.jsonl`.
fn codex_log(id: &str) -> Option<PathBuf> {
    let thread = crate::chats::codex_threads().into_iter().find(|(_, c)| c.0 == id)?.0;
    let end = format!("-{thread}.jsonl");
    let mut found = Vec::new();
    for h in codex_homes() {
        walk(&h.join("sessions"), 6, &mut found);
    }
    found.into_iter().map(|f| f.0).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&end)))
}

/// How many tokens a chat reads again with its next message; 0 when that isn't known.
#[tauri::command]
pub async fn chat_context(id: String, session_id: String, cwd: String) -> u64 {
    tauri::async_runtime::spawn_blocking(move || {
        let codex = id.starts_with("codex:");
        let path = if codex { codex_log(&id) } else { crate::sessions::find_transcript(&session_id, &cwd) };
        path.and_then(|p| context_of(&p, codex)).unwrap_or(0)
    })
    .await
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("hangar-tokens-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn write(&self, name: &str, text: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::OpenOptions::new().create(true).append(true).open(&p).unwrap().write_all(text.as_bytes()).unwrap();
            p
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const DAY1: &str = "2026-11-12T10:00:00.000Z";
    const DAY2: &str = "2026-11-13T10:00:00.000Z";

    fn days() -> Vec<i64> {
        ["2026-11-12T00:00:00.000Z", "2026-11-13T00:00:00.000Z"].iter().map(|d| crate::chats::parse_iso_ms(d).unwrap()).collect()
    }

    fn reply(id: &str, session: &str, at: &str, input: u64, out: u64, read: u64) -> String {
        serde_json::json!({"type": "assistant", "timestamp": at, "sessionId": session, "cwd": "C:\\work\\shop", "uuid": "u",
            "message": {"id": id, "model": "claude-x", "usage": {"input_tokens": input, "output_tokens": out, "cache_creation_input_tokens": 5, "cache_read_input_tokens": read}}})
        .to_string()
            + "\n"
    }

    fn event(at: &str, total: u64, input: u64, cached: u64, out: u64) -> String {
        serde_json::json!({"timestamp": at, "type": "event_msg", "payload": {"type": "token_count", "info": {
            "total_token_usage": {"total_tokens": total}, "last_token_usage": {"input_tokens": input, "cached_input_tokens": cached, "output_tokens": out}}}})
        .to_string()
            + "\n"
    }

    fn count(files: &[(PathBuf, bool)], saved: &mut Saved) -> Vec<ChatUse> {
        let now = crate::chats::parse_iso_ms("2026-11-13T12:00:00.000Z").unwrap();
        refresh(saved, files, now, |_, _| {});
        chats(saved, &days())
    }

    #[test]
    fn a_chat_its_helpers_and_a_resumed_copy_count_once() {
        let d = Dir::new("claude");
        let main = d.write(
            "p/s1.jsonl",
            &[
                serde_json::json!({"type": "ai-title", "aiTitle": "Coupons", "sessionId": "s1"}).to_string() + "\n",
                reply("m1", "s1", DAY1, 10, 20, 1000),
                reply("m1", "s1", DAY1, 10, 20, 1000), // the same reply's next line
                "not json\n".into(),
                reply("m2", "s1", DAY2, 1, 2, 3),
            ]
            .concat(),
        );
        let helper = d.write("p/s1/subagents/a.jsonl", &reply("h1", "s1", DAY2, 100, 50, 0));
        let resumed = d.write("p/s2.jsonl", &[reply("m1", "s2", DAY1, 10, 20, 1000), reply("n1", "s2", DAY2, 7, 7, 7)].concat());
        let c = count(&[(main, false), (helper, false), (resumed, false)], &mut Saved::default());
        let s1 = c.iter().find(|c| c.session == "s1").unwrap();
        assert_eq!((s1.name.as_str(), s1.cwd.as_str()), ("Coupons", "C:\\work\\shop"));
        assert_eq!(s1.days[&0], Tokens { fresh: 15, output: 20, reread: 1000 });
        assert_eq!(s1.days[&1], Tokens { fresh: 6 + 105, output: 52, reread: 3 });
        let s2 = c.iter().find(|c| c.session == "s2").unwrap();
        assert_eq!(s2.days.len(), 1, "what it copied belongs to the first chat");
        assert_eq!(s2.days[&1], Tokens { fresh: 12, output: 7, reread: 7 });
    }

    #[test]
    fn codex_counts_new_totals_only() {
        let d = Dir::new("codex");
        let meta = serde_json::json!({"type": "session_meta", "payload": {"id": "t1", "cwd": "C:\\work\\site"}}).to_string() + "\n";
        let f = d.write("rollout-t1.jsonl", &[meta.clone(), event(DAY1, 100, 90, 60, 10), event(DAY1, 100, 90, 60, 10), event(DAY2, 250, 140, 90, 10)].concat());
        // Split off from it: a copy of the first line, dated anew, then its own.
        let split = serde_json::json!({"type": "session_meta", "payload": {"id": "t2", "forked_from_id": "t1", "timestamp": DAY2}}).to_string() + "\n";
        let fork = d.write("rollout-a2.jsonl", &[split, event(DAY2, 70, 60, 50, 10), event("2026-11-13T10:00:30.000Z", 100, 90, 60, 10), event("2026-11-13T10:05:00.000Z", 130, 25, 20, 5)].concat());
        // A chat of its own that happens to begin with the same numbers counts in full.
        let other = d.write("rollout-t3.jsonl", &[meta.replace("t1", "t3"), event(DAY1, 100, 90, 60, 10)].concat());
        let c = count(&[(f, true), (fork, true), (other, true)], &mut Saved::default());
        assert_eq!(c.iter().find(|c| c.session == "t3").unwrap().days[&0].fresh, 30);
        let t1 = c.iter().find(|c| c.session == "t1").unwrap();
        assert_eq!((t1.codex, t1.cwd.as_str()), (true, "C:\\work\\site"));
        assert_eq!((t1.days[&0], t1.days[&1]), (Tokens { fresh: 30, output: 10, reread: 60 }, Tokens { fresh: 50, output: 10, reread: 90 }));
        let t2 = c.iter().find(|c| c.session == "t2").unwrap();
        assert_eq!(t2.days.values().copied().collect::<Vec<_>>(), [Tokens { fresh: 5, output: 5, reread: 20 }]);
    }

    #[test]
    fn a_wiped_chat_keeps_its_name_and_a_finished_one_cant_be_opened() {
        let d = Dir::new("done");
        let info = |id: &str| serde_json::json!({"session_id": id, "name": format!("Job {id}"), "cwd": "C:\\work\\shop"}).to_string();
        let mut files = Vec::new();
        for id in ["w1", "w2"] {
            d.write(&format!("chat-archive/x_{id}/info.json"), &info(id));
            files.push((d.write(&format!("chat-archive/x_{id}/usage.jsonl"), &reply(&format!("m-{id}"), id, DAY1, 1, 1, 1)), false));
        }
        // A helper's later line comes first in there.
        files.push((d.write("chat-archive/x_w4/usage.jsonl", &[reply("h", "w4", DAY2, 1, 1, 1), reply("m-w4", "w4", DAY1, 1, 1, 1)].concat()), false));
        // No note beside it: the lines say whose it is.
        files.push((d.write("chat-archive/x_w3/usage.jsonl", &reply("m-w3", "w3", DAY1, 1, 1, 1)), false));
        d.write("chat-archive/x_s1/info.json", &info("s1"));
        let title = serde_json::json!({"type": "ai-title", "aiTitle": "Other"}).to_string() + "\n";
        files.push((d.write("chat-archive/x_s1/s1.jsonl", &(title + &reply("m1", "s1", DAY1, 1, 1, 1))), false));
        files.push((d.write("projects/p/s2.jsonl", &[reply("m1", "s2", DAY1, 1, 1, 1), reply("m2", "s2", DAY2, 1, 1, 1)].concat()), false));
        let mut s = Saved::default();
        let c = count(&files, &mut s);
        let of = |id: &str| c.iter().find(|c| c.session == id).unwrap();
        assert_eq!(c.len(), 6);
        assert_eq!(s.logs.values().find(|l| l.session == "w4").unwrap().born, crate::chats::parse_iso_ms(DAY1).unwrap() + 60_000);
        for id in ["w1", "w2", "s1"] {
            assert_eq!((of(id).name.as_str(), of(id).cwd.as_str(), of(id).done, of(id).id.as_str()), (format!("Job {id}").as_str(), "C:\\work\\shop", true, ""));
        }
        assert!(of("w3").done);
        assert_eq!((of("s2").done, of("s2").id.as_str(), of("s2").days.len()), (false, "s2", 1));
    }

    #[test]
    fn what_two_chats_share_belongs_to_the_one_that_was_there_first() {
        let log = |session: &str, born: i64, keys: &[u64]| {
            let at = (days()[0] / 60_000) as u32;
            Log { session: session.into(), born, replies: keys.iter().map(|k| Reply(*k, at, 1, 0, 0)).collect(), ..Default::default() }
        };
        // The first chat went on after the other one stopped, and its log's name sorts last.
        let s = Saved { version: VERSION, logs: [("z".to_string(), log("first", 1, &[1, 2, 3, 9])), ("a".to_string(), log("second", 2, &[1, 2, 3, 4]))].into() };
        let c = chats(&s, &days());
        let of = |id: &str| c.iter().find(|c| c.session == id).unwrap().days[&0].fresh;
        assert_eq!((of("first"), of("second")), (4, 1));
    }

    #[test]
    fn a_later_line_of_a_reply_can_know_more() {
        let d = Dir::new("more");
        let p = d.write("s1.jsonl", &[reply("m1", "s1", DAY1, 1, 3, 1), reply("m1", "s1", DAY1, 1, 40, 1), reply("m1", "s1", DAY1, 1, 3, 1)].concat());
        assert_eq!(count(&[(p, false)], &mut Saved::default())[0].days[&0].output, 40);
    }

    #[test]
    fn a_codex_helper_counts_as_the_chat_that_started_it() {
        let d = Dir::new("helper");
        let meta = |id: &str, parent: Option<&str>| {
            let mut p = serde_json::json!({"id": id, "cwd": format!("C:\\work\\{id}")});
            if let Some(x) = parent {
                p["parent_thread_id"] = x.into();
            }
            serde_json::json!({"type": "session_meta", "payload": p}).to_string() + "\n"
        };
        let files: Vec<_> = [("top", None, 10), ("mid", Some("top"), 20), ("low", Some("mid"), 40)]
            .into_iter()
            .map(|(id, parent, n)| (d.write(&format!("rollout-{id}.jsonl"), &(meta(id, parent) + &event(DAY1, n, n, 0, 0))), true))
            .collect();
        let c = count(&files, &mut Saved::default());
        assert_eq!((c.len(), c[0].session.as_str(), c[0].cwd.as_str(), c[0].days[&0].fresh), (1, "top", "C:\\work\\top", 70));
    }

    #[test]
    fn only_new_lines_are_read_and_a_half_line_waits() {
        let d = Dir::new("grow");
        let whole = reply("m2", "s1", DAY2, 1, 2, 3);
        let p = d.write("s1.jsonl", &(reply("m1", "s1", DAY1, 10, 20, 0) + &whole[..40]));
        let files = [(p, false)];
        let mut s = Saved::default();
        assert_eq!(count(&files, &mut s)[0].days.len(), 1);
        let read = s.logs.values().next().unwrap().read;
        d.write("s1.jsonl", &whole[40..]);
        assert_eq!(count(&files, &mut s)[0].days.len(), 2);
        assert!(s.logs.values().next().unwrap().read > read);
        // What is remembered comes back from the file the same.
        let back: Saved = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(chats(&back, &days()), chats(&s, &days()));
        // Written anew: counted anew, not on top.
        std::fs::write(&files[0].0, reply("x1", "s1", DAY1, 1, 1, 1)).unwrap();
        let c = count(&files, &mut s);
        assert_eq!((c.len(), c[0].days.len(), c[0].days[&0].output), (1, 1, 1));
        // Gone: forgotten.
        assert!(count(&[], &mut s).is_empty() && s.logs.is_empty());
    }

    #[test]
    fn a_name_given_by_hand_wins_and_old_replies_are_left_out() {
        let d = Dir::new("names");
        let title = |k: &str, kind: &str, n: &str| serde_json::json!({"type": kind, k: n}).to_string() + "\n";
        let p = d.write(
            "s1.jsonl",
            &[
                title("customTitle", "custom-title", "My name"),
                title("aiTitle", "ai-title", "Claude's"),
                reply("old", "s1", "2026-08-01T10:00:00.000Z", 9, 9, 9),
                reply("before", "s1", "2026-11-11T10:00:00.000Z", 9, 9, 9),
                reply("m1", "s1", DAY1, 1, 1, 1),
            ]
            .concat(),
        );
        let mut s = Saved::default();
        let c = count(&[(p, false)], &mut s);
        assert_eq!(c[0].name, "My name");
        assert_eq!(c[0].days.len(), 1, "before the first day asked for");
        assert_eq!(s.logs.values().next().unwrap().replies.len(), 2, "older than a month isn't remembered");
    }

    #[test]
    fn a_chats_size_is_what_its_last_reply_read() {
        let d = Dir::new("size");
        let p = d.write("s1.jsonl", &[reply("m1", "s1", DAY1, 10, 20, 1000), reply("m2", "s1", DAY2, 7, 9, 5000), "{\"type\":\"user\"}\n".into()].concat());
        assert_eq!(context_of(&p, false), Some(5012));
        let c = d.write("rollout-1.jsonl", &[event(DAY1, 100, 90, 60, 10), event(DAY2, 250, 140, 90, 10)].concat());
        assert_eq!(context_of(&c, true), Some(140));
        assert_eq!(context_of(&d.write("empty.jsonl", "x\n"), false), None);
    }

    #[test]
    fn logs_are_found_once_and_only_recent_ones() {
        let d = Dir::new("find");
        d.write(".claude/projects/p/s1.jsonl", "x\n");
        d.write(".claude/projects/p/s1/subagents/a.jsonl", "x\n");
        d.write(".claude/projects/p/notes.txt", "x\n");
        d.write(".claude/chat-archive/x/job/tmp/copy/s9.jsonl", "x\n");
        d.write("codex/sessions/y/m/d/rollout-1.jsonl", "x\n");
        let found = |now| logs(&d.0.join(".claude"), &[d.0.join("codex")], now);
        let all = found(now_ms());
        assert_eq!((all.len(), all.iter().filter(|f| f.1).count()), (3, 1));
        assert!(found(now_ms() + 40 * DAY_MS).is_empty());
    }

    /// `cargo test --lib tokens::tests::live -- --ignored --nocapture`: this PC's own logs, numbers only.
    #[test]
    #[ignore]
    fn live() {
        let now = now_ms();
        let t = std::time::Instant::now();
        let found = logs(&claude_home(), &codex_homes(), now);
        println!("{} logs found in {:.1} s", found.len(), t.elapsed().as_secs_f32());
        // TOKENS_SINCE=<epoch seconds>: one span, to compare with tools/claude-usage-scan.mjs --since.
        let days = match std::env::var("TOKENS_SINCE").ok().and_then(|s| s.parse::<i64>().ok()) {
            Some(s) => vec![s * 1000],
            None => (0..30).rev().map(|d| now - (d + 1) * DAY_MS).collect(),
        };
        let mut s = Saved::default();
        for run in ["first", "again"] {
            let t = std::time::Instant::now();
            refresh(&mut s, &found, now, |_, _| {});
            let c = chats(&s, &days);
            let sum = |codex: bool| c.iter().filter(|c| c.codex == codex).flat_map(|c| c.days.values()).fold(Tokens::default(), |a, b| Tokens { fresh: a.fresh + b.fresh, output: a.output + b.output, reread: a.reread + b.reread });
            let wiped = s.logs.iter().filter(|(p, _)| p.ends_with(WIPED)).count();
            println!("{wiped} wiped chats, {} finished, {} can be opened", c.iter().filter(|c| c.done).count(), c.iter().filter(|c| !c.id.is_empty()).count());
            println!("{run}: {:.1} s, {} chats, claude {:?}, codex {:?}, remembered {} KB", t.elapsed().as_secs_f32(), c.len(), sum(false), sum(true), serde_json::to_vec(&s).unwrap().len() / 1024);
        }
    }
}
