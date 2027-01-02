//! Chat search: type a word and get every chat on this PC where you or the assistant said it.
//!
//! What is searched:
//! - Claude chats, open or finished: the transcripts in ~/.claude/projects;
//! - Claude chats taken off the list with Done: their transcripts in ~/.claude/chat-archive;
//! - Hangar's own Codex chats, open or done: the conversation Hangar keeps of each;
//! - other Codex chats in the folders of Hangar's two Codex accounts. Hangar can only show these;
//! - chats that were wiped: only the short note kept of each.
//!
//! Transcripts are big (tool output, pictures) but the typed text in them is small, so that text is
//! kept on its own: one small file per chat in the app data folder (cache/chat-search). A search
//! reads what was added to the transcripts since the last one. When a transcript is gone, its copy
//! here goes to the Recycle Bin: with the next search, and once a day. Nothing leaves the PC.

use crate::{accounts, chats::codex_chat, sessions, wipe};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// Raise this when what is kept per message changes: every chat is then read again.
const VERSION: u32 = 1;
/// How many chats a search returns, and how many matching messages per chat.
const MAX_CHATS: usize = 80;
const MAX_HITS: usize = 40;
/// Typing searches again with every pause; the folders are looked through at most this often.
const LOOK_AGAIN: Duration = Duration::from_secs(3);

// ---------- What was said ----------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Said {
    /// "u" = you, "a" = the assistant.
    #[serde(rename = "r")]
    role: String,
    #[serde(rename = "t", default)]
    at: String,
    #[serde(rename = "x")]
    text: String,
    /// Lower case, for matching. Not saved.
    #[serde(skip)]
    low: String,
}

impl Said {
    fn new(role: &str, at: &str, text: &str) -> Self {
        Said { role: role.into(), at: at.into(), text: text.into(), low: text.to_lowercase() }
    }
}

/// The first line of a chat's saved file: which transcript it is of and how far it was read.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
struct Head {
    v: u32,
    path: String,
    /// Bytes read so far (always the end of a whole line).
    size: u64,
    /// The transcript's modified time (ms) when it was read.
    mtime: u64,
    /// A fingerprint of the first bytes, to notice a different file under the same name.
    start: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    cwd: String,
}

#[derive(Clone, Debug, Default)]
struct Doc {
    head: Head,
    said: Vec<Said>,
}

// Only the parts of a transcript line that matter; tool output and pictures are skipped without
// being built in memory.
#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    timestamp: String,
    #[serde(rename = "isMeta", default)]
    is_meta: bool,
    #[serde(rename = "isSidechain", default)]
    is_sidechain: bool,
    #[serde(rename = "isCompactSummary", default)]
    is_summary: bool,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(rename = "aiTitle", default)]
    ai_title: Option<String>,
    #[serde(rename = "customTitle", default)]
    custom_title: Option<String>,
    #[serde(default)]
    message: Option<Body>,
    #[serde(default)]
    attachment: Option<Attachment>,
}

#[derive(Deserialize)]
struct Body {
    #[serde(default)]
    content: Texts,
}

#[derive(Deserialize)]
struct Attachment {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    prompt: Texts,
    #[serde(default)]
    timestamp: Option<String>,
}

/// A message's text: a plain string, or the "text" blocks of a list (tool blocks are skipped).
#[derive(Default)]
struct Texts(Vec<String>);

impl<'de> Deserialize<'de> for Texts {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Texts;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("text or a list of blocks")
            }
            fn visit_str<E>(self, s: &str) -> Result<Texts, E> {
                Ok(Texts(vec![s.to_string()]))
            }
            fn visit_string<E>(self, s: String) -> Result<Texts, E> {
                Ok(Texts(vec![s]))
            }
            fn visit_unit<E>(self) -> Result<Texts, E> {
                Ok(Texts::default())
            }
            fn visit_none<E>(self) -> Result<Texts, E> {
                Ok(Texts::default())
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Texts, A::Error> {
                let mut out = Vec::new();
                while let Some(b) = seq.next_element::<Block>()? {
                    if let Block::Text(t) = b {
                        out.push(t);
                    }
                }
                Ok(Texts(out))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Texts, A::Error> {
                while map.next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?.is_some() {}
                Ok(Texts::default())
            }
        }
        d.deserialize_any(V)
    }
}

/// One block of a message: its text when it is a text block, nothing otherwise.
enum Block {
    Text(String),
    Other,
}

impl<'de> Deserialize<'de> for Block {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Block;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a message block")
            }
            fn visit_str<E>(self, s: &str) -> Result<Block, E> {
                Ok(Block::Text(s.to_string()))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Block, A::Error> {
                let (mut kind, mut text) = (None::<String>, None::<String>);
                while let Some(k) = map.next_key::<String>()? {
                    match k.as_str() {
                        "type" => kind = map.next_value::<Option<String>>().unwrap_or(None),
                        "text" => text = map.next_value::<Option<String>>().unwrap_or(None),
                        _ => {
                            map.next_value::<serde::de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(match (kind.as_deref(), text) {
                    (Some("text"), Some(t)) => Block::Text(t),
                    _ => Block::Other,
                })
            }
        }
        d.deserialize_any(V)
    }
}

/// A message another chat handed over (chat_links.rs): only what was new in it. The conversation it
/// carried along is found in the chat where it was said.
fn handed_over(text: &str) -> Option<&str> {
    let (meta, body) = text.strip_prefix("[Hangar chat] ")?.split_once('\n')?;
    let meta: Value = serde_json::from_str(meta).ok()?;
    if meta["kind"] == "continue" {
        return body.rsplit_once("\n[New message]\n").map(|(_, new)| new.trim());
    }
    Some(body.split_once("\n\n").map_or(body, |(_, said)| said).trim())
}

/// Adds something you typed. Notices written by the assistant's own program are left out.
fn push_user(said: &mut Vec<Said>, at: &str, raw: &str) {
    const NOT_YOU: [&str; 6] = [
        "This session is being continued from a previous conversation",
        "[Request interrupted",
        "<bash-stdout",
        "<bash-stderr",
        "<realtime_delegation>",
        "<environment_context>",
    ];
    if raw.contains("<task-notification") {
        return;
    }
    let Some(clean) = sessions::clean_user_text(raw) else { return };
    let text = handed_over(&clean).unwrap_or(&clean);
    if !NOT_YOU.iter().any(|p| text.starts_with(p)) {
        push(said, "u", at, text);
    }
}

/// Adds a message, unless it repeats the one before it: one sent while Claude was working is saved
/// twice, and so are some of Codex's.
fn push(said: &mut Vec<Said>, role: &str, at: &str, text: &str) {
    let text = text.trim();
    if text.is_empty() || matches!(said.last(), Some(l) if l.role == role && l.text == text) {
        return;
    }
    said.push(Said::new(role, at, text));
}

/// Takes what one line of a Claude transcript says into `doc`, and the chat's title and folder.
fn take_claude(line: &str, doc: &mut Doc) {
    // Looked for before the line is parsed: lines can be megabytes long.
    const WANTED: [&str; 5] = [r#""type":"user""#, r#""type":"assistant""#, r#""type":"attachment""#, r#""type":"ai-title""#, r#""type":"custom-title""#];
    if !WANTED.iter().any(|w| line.contains(w)) {
        return;
    }
    let Ok(l) = serde_json::from_str::<Line>(line) else { return };
    if let Some(t) = l.ai_title.or(l.custom_title).filter(|t| !t.trim().is_empty()) {
        doc.head.title = t.trim().to_string();
    }
    if let Some(c) = l.cwd.filter(|c| !c.is_empty()) {
        doc.head.cwd = c;
    }
    if l.is_meta || l.is_sidechain || l.is_summary {
        return;
    }
    match l.kind.as_str() {
        "user" => {
            for t in l.message.map(|m| m.content.0).unwrap_or_default() {
                push_user(&mut doc.said, &l.timestamp, &t);
            }
        }
        "attachment" => {
            let Some(a) = l.attachment.filter(|a| a.kind == "queued_command") else { return };
            let at = a.timestamp.unwrap_or(l.timestamp);
            for t in a.prompt.0 {
                push_user(&mut doc.said, &at, &t);
            }
        }
        "assistant" => {
            let t = l.message.map(|m| m.content.0).unwrap_or_default().join("\n\n");
            if !t.trim().trim_end_matches('.').eq_ignore_ascii_case("no response requested") {
                push(&mut doc.said, "a", &l.timestamp, &t);
            }
        }
        _ => {}
    }
}

/// The same for the conversation Hangar keeps of its own Codex chats.
fn take_own(line: &str, doc: &mut Doc) {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return };
    // "work" is what Codex did for a voice call, not something said in the chat.
    if v["origin"] == "work" {
        return;
    }
    let (at, text) = (v["at"].as_str().unwrap_or(""), v["text"].as_str().unwrap_or(""));
    match v["role"].as_str() {
        Some("user") => push_user(&mut doc.said, at, text),
        Some("assistant") => push(&mut doc.said, "a", at, text),
        _ => {}
    }
}

/// The same for a transcript Codex itself saved. Codex writes a message as a finished item, as an
/// event, or as both (then it counts once).
fn take_codex(line: &str, doc: &mut Doc) {
    const WANTED: [&str; 6] = ["\"session_meta\"", "\"turn_context\"", "serMessage\"", "gentMessage\"", "\"user_message\"", "\"agent_message\""];
    if !WANTED.iter().any(|w| line.contains(w)) {
        return;
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else { return };
    let p = &v["payload"];
    let at = v["timestamp"].as_str().unwrap_or("");
    match v["type"].as_str() {
        Some("session_meta" | "turn_context") => {
            if let Some(c) = p["cwd"].as_str().filter(|c| !c.is_empty()) {
                doc.head.cwd = c.to_string();
            }
        }
        Some("event_msg") => match p["type"].as_str() {
            Some("user_message") => push_user(&mut doc.said, at, p["message"].as_str().unwrap_or("")),
            Some("agent_message") => push(&mut doc.said, "a", at, p["message"].as_str().unwrap_or("")),
            Some("item_completed") => {
                let text = p["item"]["content"].as_array().map(|a| a.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n\n")).unwrap_or_default();
                match p["item"]["type"].as_str() {
                    Some("UserMessage" | "userMessage") => push_user(&mut doc.said, at, &text),
                    Some("AgentMessage" | "agentMessage") => push(&mut doc.said, "a", at, &text),
                    _ => {}
                }
            }
            _ => {}
        },
        _ => {}
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// The fingerprint of a transcript's first bytes (its first line never changes).
fn start_of(path: &Path) -> u64 {
    let mut first = Vec::new();
    let _ = std::fs::File::open(path).and_then(|f| f.take(256).read_to_end(&mut first));
    fnv(&first)
}

fn mtime_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}

/// Reads what was added to a transcript since `doc` last read it. Stops before a last line that is
/// still being written.
fn read_on(path: &Path, kind: Kind, doc: &mut Doc) -> std::io::Result<()> {
    let mut f = std::fs::File::open(path)?;
    // Taken before reading: lines added meanwhile are picked up next time.
    let mtime = mtime_ms(&f.metadata()?);
    f.seek(SeekFrom::Start(doc.head.size))?;
    let mut r = BufReader::with_capacity(1 << 20, f);
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = r.read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            break;
        }
        doc.head.size += n as u64;
        let text = String::from_utf8_lossy(&line);
        match kind {
            Kind::Claude => take_claude(&text, doc),
            Kind::Own => take_own(&text, doc),
            Kind::Codex => take_codex(&text, doc),
        }
    }
    doc.head.mtime = mtime;
    Ok(())
}

// ---------- The saved copy ----------

fn file_for(dir: &Path, path: &str) -> PathBuf {
    let stem: String = Path::new(path).file_stem().map(|s| s.to_string_lossy().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect()).unwrap_or_default();
    dir.join(format!("{stem}-{:016x}.ndjson", fnv(path.to_lowercase().as_bytes())))
}

fn save(dir: &Path, doc: &Doc) -> Result<(), String> {
    let mut out = serde_json::to_string(&doc.head).map_err(|e| e.to_string())? + "\n";
    for s in &doc.said {
        out.push_str(&serde_json::to_string(s).map_err(|e| e.to_string())?);
        out.push('\n');
    }
    let dest = file_for(dir, &doc.head.path);
    let part = dest.with_extension("part");
    std::fs::File::create(&part).and_then(|mut f| f.write_all(out.as_bytes())).and_then(|_| std::fs::rename(&part, &dest)).map_err(|e| e.to_string())
}

fn head_of(file: &Path) -> Option<(Head, std::io::Lines<BufReader<std::fs::File>>)> {
    let mut lines = BufReader::new(std::fs::File::open(file).ok()?).lines();
    let head = serde_json::from_str(&lines.next()?.ok()?).ok()?;
    Some((head, lines))
}

fn load(file: &Path) -> Option<Doc> {
    let (head, lines) = head_of(file)?;
    if head.v != VERSION {
        return None;
    }
    // A line that can't be read would leave a hole in the chat: read the transcript again instead.
    let said = lines.map(|l| serde_json::from_str::<Said>(&l.ok()?).ok().map(|s| Said::new(&s.role, &s.at, &s.text))).collect::<Option<Vec<_>>>()?;
    Some(Doc { head, said })
}

fn saved_files(dir: &Path) -> Vec<PathBuf> {
    inside(dir).into_iter().filter(|p| p.extension().is_some_and(|x| x == "ndjson")).collect()
}

/// Really gone, not merely unreadable right now (a drive that is asleep, a file in use).
fn gone(path: &str) -> bool {
    matches!(Path::new(path).try_exists(), Ok(false))
}

/// Copies of chats that no longer exist go to the Recycle Bin (left in place if it refuses).
#[cfg(not(test))]
fn discard(files: &[PathBuf]) {
    let Some(first) = files.first() else { return };
    let mut room = crate::bin::room(first);
    for f in files {
        let _ = crate::voice_keep::to_bin(f, &mut room);
    }
}

/// Tests clear their own scratch files, so they leave nothing in the Recycle Bin.
#[cfg(test)]
fn discard(files: &[PathBuf]) {
    for f in files {
        let _ = std::fs::remove_file(f);
    }
}

// ---------- Where the chats are ----------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Claude,
    /// A Codex chat Hangar started.
    Own,
    /// Any other chat in a Codex account's folder.
    Codex,
}

#[derive(Clone, Debug)]
struct Source {
    path: PathBuf,
    kind: Kind,
    /// Claude's session id, Hangar's id of its own Codex chat, or Codex's thread id.
    session_id: String,
    name: String,
    /// Taken off the list with Done.
    archived: bool,
}

/// What a folder holds (nothing when it isn't there).
fn inside(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

fn claude_sources(projects: &Path, archive: &Path) -> Vec<Source> {
    let mut out = Vec::new();
    for (root, archived) in [(projects, false), (archive, true)] {
        for dir in inside(root) {
            let found: Vec<PathBuf> = inside(&dir).into_iter().filter(|p| p.extension().is_some_and(|x| x == "jsonl") && p.file_name().is_some_and(|n| n != "usage.jsonl")).collect();
            let info: Value = if archived && !found.is_empty() { std::fs::read(dir.join("info.json")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default() } else { Value::Null };
            for path in found {
                let session_id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                out.push(Source { path, kind: Kind::Claude, session_id, name: info["name"].as_str().unwrap_or("").into(), archived });
            }
        }
    }
    out
}

/// Whether a Codex transcript is a chat someone had in Codex itself, from its first line. One-off
/// runs and helpers of another chat are not, and what Hangar starts is listed from its own record.
/// The line never changes, so it is read once.
fn is_codex_chat(path: &Path) -> bool {
    static KNOWN: Mutex<Option<HashMap<PathBuf, bool>>> = Mutex::new(None);
    let mut guard = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = guard.get_or_insert_with(HashMap::new);
    if let Some(yes) = known.get(path) {
        return *yes;
    }
    let mut line = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| BufReader::new(f).read_until(b'\n', &mut line));
    if read.is_err() || line.last() != Some(&b'\n') {
        return false; // still being written: looked at again next time
    }
    let v: Value = serde_json::from_slice(&line).unwrap_or_default();
    let yes = v["type"] == "session_meta" && matches!(v["payload"]["source"].as_str(), Some("cli" | "vscode")) && v["payload"]["originator"] != "hangar";
    known.insert(path.to_path_buf(), yes);
    yes
}

/// The chats in the Codex accounts' folders that Hangar didn't start. Two accounts can lead to the
/// same folder (a link), so a folder is read once and a chat is listed once.
fn codex_sources(homes: &[PathBuf], own: &HashSet<String>) -> Vec<Source> {
    let (mut folders, mut threads) = (HashSet::new(), own.clone());
    let mut out = Vec::new();
    for home in homes {
        let root = home.join("sessions");
        if !std::fs::canonicalize(&root).is_ok_and(|real| folders.insert(real)) {
            continue;
        }
        // Codex's own names for the chats; a rename adds a line.
        let names: HashMap<String, String> = std::fs::read_to_string(home.join("session_index.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter_map(|v| Some((v["id"].as_str()?.to_string(), v["thread_name"].as_str()?.trim().to_string())))
            .collect();
        // sessions/<year>/<month>/<day>/rollout-<time>-<thread>.jsonl
        let mut level = vec![root];
        for _ in 0..4 {
            level = level.iter().flat_map(|d| inside(d)).collect();
        }
        for path in level {
            let Some(stem) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("rollout-")?.strip_suffix(".jsonl")) else { continue };
            let Some(thread) = stem.len().checked_sub(36).and_then(|at| stem.get(at..)).map(String::from) else { continue };
            if threads.contains(&thread) || !is_codex_chat(&path) {
                continue;
            }
            threads.insert(thread.clone());
            out.push(Source { path, kind: Kind::Codex, name: names.get(&thread).cloned().unwrap_or_default(), session_id: thread, archived: false });
        }
    }
    out
}

/// Every chat to search.
fn all_sources() -> Result<Vec<Source>, String> {
    let own = codex_chat::searchable()?;
    let threads = own.iter().filter_map(|c| c.thread.clone()).collect();
    let homes: Vec<PathBuf> = [1, 2].into_iter().filter_map(|n| accounts::codex_home(n).ok()).collect();
    let mut out = claude_sources(&sessions::projects_dir(), &wipe::archive_root());
    out.extend(own.into_iter().map(|c| Source { path: c.path, kind: Kind::Own, session_id: c.id, name: c.name, archived: c.archived }));
    out.extend(codex_sources(&homes, &threads));
    Ok(out)
}

fn cache_dir() -> PathBuf {
    crate::tasks::default_dir().join("cache").join("chat-search")
}

// ---------- The index ----------

#[derive(Default)]
struct Index {
    docs: HashMap<String, Doc>,
    loaded: bool,
}

impl Index {
    /// Brings the index in line with the transcripts: new chats are read whole, grown ones from where
    /// they were left, and chats whose transcript is gone are let go. Returns how many were read.
    fn refresh(&mut self, dir: &Path, srcs: &[Source]) -> usize {
        let _ = std::fs::create_dir_all(dir);
        if !self.loaded {
            self.docs = saved_files(dir).iter().filter_map(|f| load(f)).map(|d| (d.head.path.clone(), d)).collect();
            self.loaded = true;
        }
        let mut work: Vec<(Kind, Doc)> = Vec::new();
        for s in srcs {
            let path = s.path.display().to_string();
            let Ok(meta) = std::fs::metadata(&s.path) else { continue };
            match self.docs.get(&path) {
                Some(d) if d.head.size == meta.len() && d.head.mtime == mtime_ms(&meta) => {}
                Some(d) if d.head.size <= meta.len() && d.head.start == start_of(&s.path) => work.push((s.kind, d.clone())),
                _ => work.push((s.kind, Doc { head: Head { v: VERSION, path, start: start_of(&s.path), ..Head::default() }, said: Vec::new() })),
            }
        }
        let read = work.len();
        // The first search reads every chat: leave most of the PC to whatever else is running.
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, 4);
        let (queue, done) = (Mutex::new(work), Mutex::new(Vec::new()));
        std::thread::scope(|sc| {
            for _ in 0..workers {
                sc.spawn(|| loop {
                    let Some((kind, mut doc)) = queue.lock().ok().and_then(|mut q| q.pop()) else { break };
                    if read_on(&PathBuf::from(&doc.head.path), kind, &mut doc).is_err() {
                        continue;
                    }
                    // Not saved only means this chat is read again after a restart.
                    let _ = save(dir, &doc);
                    if let Ok(mut d) = done.lock() {
                        d.push(doc);
                    }
                });
            }
        });
        for d in done.into_inner().unwrap_or_default() {
            self.docs.insert(d.head.path.clone(), d);
        }
        let listed: HashSet<String> = srcs.iter().map(|s| s.path.display().to_string()).collect();
        let dropped: Vec<String> = self.docs.keys().filter(|k| !listed.contains(*k) && gone(k)).cloned().collect();
        for k in &dropped {
            self.docs.remove(k);
        }
        discard(&dropped.iter().map(|k| file_for(dir, k)).filter(|f| f.is_file()).collect::<Vec<_>>());
        read
    }
}

/// Lets go of the copies of chats that are gone, for when nobody searches.
pub fn tidy() {
    tidy_in(&cache_dir());
}

/// The same, in the background, right after a chat was wiped or closed.
pub fn tidy_soon() {
    #[cfg(not(test))]
    std::thread::spawn(tidy);
}

fn tidy_in(dir: &Path) {
    discard(&saved_files(dir).into_iter().filter(|f| head_of(f).is_some_and(|(h, _)| gone(&h.path))).collect::<Vec<_>>());
}

// ---------- Searching ----------

/// The words to look for, lower case: plain words, and "quoted phrases" kept whole.
fn terms(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = query.trim();
    while !rest.is_empty() {
        let (term, after) = match rest.strip_prefix('"') {
            Some(r) => r.split_once('"').unwrap_or((r, "")),
            None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
        };
        rest = after.trim_start();
        let t = term.trim().to_lowercase();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out.truncate(8);
    out
}

/// The text around the first place a search word comes up, on one line.
fn snippet(text: &str, low: &str, words: &[String]) -> String {
    const BEFORE: usize = 70;
    const AFTER: usize = 190;
    let pos = words.iter().filter_map(|t| low.find(t.as_str())).min().unwrap_or(0);
    // Lower-casing nearly always keeps the number of characters, not the number of bytes.
    let from = low[..pos].chars().count().saturating_sub(BEFORE);
    let mut rest = text.chars().skip(from);
    let part: String = rest.by_ref().take(BEFORE + AFTER).collect();
    let line = part.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}{line}{}", if from > 0 { "…" } else { "" }, if rest.next().is_some() { "…" } else { "" })
}

#[derive(Serialize, Debug)]
pub struct Hit {
    /// Which message of the chat.
    n: usize,
    /// "user" | "assistant" | "note"
    role: &'static str,
    at: String,
    snippet: String,
}

#[derive(Serialize, Debug)]
pub struct ChatHits {
    /// What to ask `chat_search_said` with.
    key: String,
    session_id: String,
    title: String,
    cwd: String,
    /// "claude" | "codex"
    engine: &'static str,
    /// "open" = a Claude chat or one of Hangar's Codex chats, "archived" = taken off the list with
    /// Done, "other" = a Codex chat Hangar didn't start, "note" = wiped, only its note is left.
    place: &'static str,
    last_at: String,
    /// Matching messages in all; `hits` holds the newest ones.
    total: usize,
    hits: Vec<Hit>,
}

#[derive(Serialize, Debug, Default)]
pub struct Found {
    chats: Vec<ChatHits>,
    /// Chats and messages looked through.
    searched: usize,
    messages: usize,
}

fn role_name(r: &str) -> &'static str {
    if r == "u" { "user" } else { "assistant" }
}

/// One chat as the page lists it, with no messages yet.
fn listed(src: &Source, d: &Doc) -> ChatHits {
    let title = [&src.name, &d.head.title].into_iter().map(|t| t.trim()).find(|t| !t.is_empty()).map(String::from).unwrap_or_else(|| {
        // No name anywhere: the first thing you said.
        let first = d.said.iter().find(|s| s.role == "u").map_or("", |s| s.text.as_str());
        first.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(70).collect()
    });
    ChatHits {
        key: d.head.path.clone(),
        session_id: src.session_id.clone(),
        title,
        cwd: d.head.cwd.clone(),
        engine: if src.kind == Kind::Claude { "claude" } else { "codex" },
        place: if src.archived { "archived" } else if src.kind == Kind::Codex { "other" } else { "open" },
        last_at: d.said.last().map(|s| s.at.clone()).unwrap_or_default(),
        total: 0,
        hits: Vec::new(),
    }
}

/// The chats in which the assistant wrote a Duet card, newest chat first, with those messages in full.
fn with_cards(index: &Index, srcs: &[Source]) -> Vec<ChatHits> {
    let mut docs: Vec<(&Source, &Doc)> = srcs.iter().filter_map(|s| Some((s, index.docs.get(&s.path.display().to_string())?))).collect();
    docs.sort_by(|(_, a), (_, b)| b.head.mtime.cmp(&a.head.mtime).then(a.head.path.cmp(&b.head.path)));
    docs.into_iter()
        .filter_map(|(src, d)| {
            let card = |(n, s): (usize, &Said)| (s.role != "u" && s.low.contains("```duet")).then(|| Hit { n, role: role_name(&s.role), at: s.at.clone(), snippet: s.text.clone() });
            let hits: Vec<Hit> = d.said.iter().enumerate().filter_map(card).collect();
            (!hits.is_empty()).then(|| ChatHits { total: hits.len(), hits, ..listed(src, d) })
        })
        .collect()
}

/// The chats someone had in Codex itself, newest first. `total` is how many messages each holds.
fn codex_own(index: &Index, srcs: &[Source]) -> Vec<ChatHits> {
    let docs = srcs.iter().filter(|s| s.kind == Kind::Codex).filter_map(|s| Some((s, index.docs.get(&s.path.display().to_string())?)));
    let mut out: Vec<ChatHits> = docs.filter(|(_, d)| !d.said.is_empty()).map(|(s, d)| ChatHits { total: d.said.len(), ..listed(s, d) }).collect();
    out.sort_by(|a, b| b.last_at.cmp(&a.last_at));
    out
}

/// `who`: "you", "claude" or "codex" for what only they said, anything else for everyone.
fn search(index: &Index, srcs: &[Source], past: &[wipe::PastChat], query: &str, who: &str) -> Found {
    let words = terms(query);
    let mut docs: Vec<(&Source, &Doc)> = srcs.iter().filter_map(|s| Some((s, index.docs.get(&s.path.display().to_string())?))).collect();
    let mut found = Found { chats: Vec::new(), searched: docs.len() + past.len(), messages: docs.iter().map(|(_, d)| d.said.len()).sum() };
    if words.is_empty() {
        return found;
    }
    let one = matches!(who, "you" | "claude" | "codex");
    // Newest chats first, so a message copied into a resumed chat counts once, for the newer chat.
    docs.sort_by(|(_, a), (_, b)| b.head.mtime.cmp(&a.head.mtime).then(a.head.path.cmp(&b.head.path)));
    let mut seen: HashSet<(&str, u64)> = HashSet::new();
    for (src, d) in docs {
        let engine = if src.kind == Kind::Claude { "claude" } else { "codex" };
        let mut hits: Vec<Hit> = Vec::new();
        for (n, s) in d.said.iter().enumerate() {
            let by = if s.role == "u" { "you" } else { engine };
            if (one && who != by) || !words.iter().all(|w| s.low.contains(w.as_str())) {
                continue;
            }
            if !s.at.is_empty() && !seen.insert((&s.at, fnv(s.text.as_bytes()))) {
                continue;
            }
            hits.push(Hit { n, role: role_name(&s.role), at: s.at.clone(), snippet: snippet(&s.text, &s.low, &words) });
        }
        if hits.is_empty() {
            continue;
        }
        let total = hits.len();
        hits.reverse();
        hits.truncate(MAX_HITS);
        found.chats.push(ChatHits { last_at: hits[0].at.clone(), total, hits, ..listed(src, d) });
    }
    // A note is neither your words nor the assistant's.
    for p in past.iter().filter(|_| !one) {
        let low = format!("{}\n{}", p.name, p.text).to_lowercase();
        if words.iter().all(|w| low.contains(w.as_str())) {
            found.chats.push(ChatHits {
                key: format!("note:{}", p.id),
                session_id: p.session_id.clone(),
                title: p.name.clone(),
                cwd: p.cwd.clone(),
                engine: if p.session_id.starts_with("codex:") { "codex" } else { "claude" },
                place: "note",
                last_at: format!("{}T23:59:59", p.date),
                total: 1,
                hits: vec![Hit { n: 0, role: "note", at: String::new(), snippet: snippet(&p.text, &p.text.to_lowercase(), &words) }],
            });
        }
    }
    found.chats.sort_by(|a, b| b.last_at.cmp(&a.last_at));
    found.chats.truncate(MAX_CHATS);
    found
}

#[derive(Serialize, Debug, PartialEq)]
pub struct SaidAt {
    n: usize,
    role: &'static str,
    at: String,
    text: String,
}

/// Message `n` of a chat with `before` earlier and `after` later ones.
fn around(index: &Index, key: &str, n: usize, before: usize, after: usize) -> Vec<SaidAt> {
    let said = index.docs.get(key).map(|d| d.said.as_slice()).unwrap_or_default();
    let from = n.saturating_sub(before);
    said.iter().enumerate().skip(from).take(n - from + after + 1).map(|(n, s)| SaidAt { n, role: role_name(&s.role), at: s.at.clone(), text: s.text.clone() }).collect()
}

// ---------- Commands ----------

/// The index, and the chats found when the folders were last looked through.
#[derive(Default)]
struct State {
    index: Index,
    srcs: Vec<Source>,
    past: Vec<wipe::PastChat>,
    looked: Option<Instant>,
}

impl State {
    /// Reads what is new in the chats, unless that was done a moment ago.
    fn look(&mut self) -> Result<(), String> {
        if self.looked.is_none_or(|t| t.elapsed() > LOOK_AGAIN) {
            self.srcs = all_sources()?;
            self.past = wipe::chats_past();
            self.index.refresh(&cache_dir(), &self.srcs);
            self.looked = Some(Instant::now());
        }
        Ok(())
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static NEWEST: AtomicU64 = AtomicU64::new(0);

#[tauri::command]
pub async fn chat_search(text: String, who: String) -> Result<Found, String> {
    let mine = NEWEST.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        // You typed on while an earlier search was reading: only the last one is still wanted.
        if NEWEST.load(Ordering::SeqCst) != mine {
            return Ok(Found::default());
        }
        let st = guard.get_or_insert_with(State::default);
        st.look()?;
        Ok(search(&st.index, &st.srcs, &st.past, &text, &who))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Every chat with Duet cards in it, for their board. `snippet` is the whole message here.
#[tauri::command]
pub async fn chat_search_duet() -> Result<Vec<ChatHits>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let st = guard.get_or_insert_with(State::default);
        st.look()?;
        Ok(with_cards(&st.index, &st.srcs))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The chats from the Codex app and its terminal, to read only.
#[tauri::command]
pub async fn codex_app_chats() -> Result<Vec<ChatHits>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let st = guard.get_or_insert_with(State::default);
        st.look()?;
        Ok(codex_own(&st.index, &st.srcs))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The messages around a found one, in full, to read a chat that isn't in the list. Only what the
/// search itself read can be asked for: `key` is looked up, never opened as a path.
#[tauri::command]
pub async fn chat_search_said(key: String, n: usize, before: usize, after: usize) -> Result<Vec<SaidAt>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(st) = guard.as_ref() else { return Vec::new() };
        if let Some(id) = key.strip_prefix("note:") {
            return st.past.iter().filter(|p| p.id == id).map(|p| SaidAt { n: 0, role: "note", at: String::new(), text: p.text.clone() }).collect();
        }
        around(&st.index, &key, n, before.min(5000), after.min(5000))
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "chat_search_tests.rs"]
mod tests;
