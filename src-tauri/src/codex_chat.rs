//! Desktop-owned Codex conversations. The CLI owns authentication and thread
//! persistence. Hangar stores only explicit chat text and harmless tool labels,
//! never the CLI event stream, credentials, command output, or hidden reasoning.
use super::{now_ms, signature, workspace, ymd, ChatSession};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Stdio},
    sync::{LazyLock, Mutex},
    time::UNIX_EPOCH,
};

#[derive(Serialize, Deserialize)]
struct Record {
    id: String,
    cwd: String,
    name: String,
    // Set only from a validated thread.started event, never from the UI.
    thread: Option<String>,
    updated: i64,
    archived: bool,
    stopped: bool,
    failed: bool,
}

struct Turn {
    child: Child,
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

pub(super) fn valid_id(id: &str) -> bool {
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
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        crate::fsx::write_atomic(&file(&self.id, "json")?, &bytes)
            .map_err(|_| "Could not save Codex chat metadata.".into())
    }

    fn append(&mut self, role: &str, text: &str) -> Result<(), String> {
        let ms = now_ms();
        let at = format!(
            "{}T{:02}:{:02}:{:02}.{:03}Z",
            ymd(ms),
            ms / 3600000 % 24,
            ms / 60000 % 60,
            ms / 1000 % 60,
            ms % 1000
        );
        let mut line = json!({"role": role,"text": text,"at": at}).to_string();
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

pub(super) fn archived() -> Vec<String> {
    records()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.archived)
        .map(|r| r.id)
        .collect()
}

pub(super) fn list() -> Result<Vec<ChatSession>, String> {
    let rows = records()?;
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let mut chats: Vec<_> = rows
        .into_iter()
        .filter(|r| !r.archived)
        .map(|r| {
            let busy = live.contains_key(&r.id);
            ChatSession {
                session_id: r.id.clone(),
                id: r.id,
                name: r.name,
                cwd: r.cwd,
                kind: "background".into(),
                status: if busy { "busy" } else { "idle" }.into(),
                state: if busy {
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
                if !tools && m["role"] == "tool" {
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

pub(super) fn new(cwd: &str, name: &str, prompt: &str, profile: u8) -> Result<String, String> {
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
    };
    if prompt.trim().is_empty() {
        r.save()?;
    } else {
        launch(&id, Some(r), prompt)?;
    }
    Ok(id)
}

pub(super) fn send(id: &str, text: &str) -> Result<(), String> {
    launch(id, None, text)
}

pub(super) fn stop(id: &str) -> Result<(), String> {
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(turn) = live.get_mut(id) {
        turn.child
            .kill()
            .map_err(|_| "Could not stop this Codex turn.")?;
        turn.cancelled = true;
        Ok(())
    } else {
        let mut r = Record::load(id)?;
        r.stopped = true;
        r.save()
    }
}

// Keep the prompt off the command line. Never accept arbitrary flags from
// callers. Apply the same sandbox on the first turn and every resume.
fn arguments(thread: Option<&str>) -> Vec<&str> {
    let mut args = vec![
        "exec",
        "--json",
        "--sandbox",
        "workspace-write",
        "--skip-git-repo-check",
    ];
    if let Some(thread) = thread {
        args.extend(["resume", thread]);
    }
    args.push("-");
    args
}

fn launch(id: &str, initial: Option<Record>, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Nothing to send.".into());
    }
    let profile = account(id).ok_or("Invalid Codex account.")?;
    if !crate::accounts::connected(profile)? {
        return Err(format!(
            "Sign in to Codex {profile} in Settings before sending a message."
        ));
    }
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    if live.contains_key(id) {
        return Err("Codex is working. Wait for it to finish before sending again.".into());
    }
    let mut r = match initial {
        Some(new) => new,
        None => Record::load(id)?,
    };
    if r.archived {
        return Err("This chat has been archived.".into());
    }
    let cwd = workspace(&r.cwd)?;
    let mut cmd = crate::accounts::codex(profile)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(super::CREATE_NO_WINDOW);
    }
    cmd.current_dir(&cwd)
        .args(arguments(r.thread.as_deref()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let input = if r.thread.is_none() {
        let mut note = signature("Codex");
        if super::track_tasks() {
            note.push('\n');
            note.push_str(&crate::tasks::chat_instruction(
                &crate::tasks::exe_path(),
                &cwd,
            ));
        }
        format!("<hangar-context>\n{note}\n</hangar-context>\n\n{text}")
    } else {
        text.to_owned()
    };
    let mut child = cmd
        .spawn()
        .map_err(|_| "Could not start Codex. Check the CLI installation.")?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    r.failed = false;
    r.stopped = false;
    r.updated = now_ms();
    if let Err(e) = r.save().and_then(|_| r.append("user", text)) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    live.insert(
        id.into(),
        Turn {
            child,
            cancelled: false,
        },
    );
    drop(live);
    std::thread::spawn(move || {
        // Drain stdout while the input pipe is written. Large pastes must not
        // deadlock against a full pipe of startup notifications.
        let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
        let result = consume(&mut r, BufReader::new(stdout));
        if result.is_err() {
            let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(turn) = live.get_mut(&r.id) {
                let _ = turn.child.kill();
            }
        }
        let wrote = matches!(writer.join(), Ok(Ok(())));
        loop {
            let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
            let Some(turn) = live.get_mut(&r.id) else {
                return;
            };
            let success = match turn.child.try_wait() {
                Ok(None) => {
                    drop(live);
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
                Ok(Some(status)) => status.success(),
                Err(_) => false,
            };
            r.stopped = turn.cancelled;
            r.failed = !turn.cancelled && !(success && wrote && result == Ok(true));
            if r.failed {
                let _ = r.append("assistant","Codex did not complete this turn. Check your sign-in, workspace permissions and CLI installation before retrying.");
            } else if r.stopped {
                let _ = r.append("assistant", "Codex stopped.");
            }
            r.updated = now_ms();
            let _ = r.save();
            live.remove(&r.id);
            break;
        }
    });
    Ok(())
}

// This allowlist intentionally excludes raw errors, reasoning, shell commands,
// MCP arguments and tool output, which may include sensitive local data.
fn visible(event: &Value) -> Option<(&'static str, &str)> {
    if event["type"] != "item.completed" {
        return None;
    }
    let item = &event["item"];
    match item["type"].as_str()? {
        "agent_message" => Some(("assistant", item["text"].as_str()?)),
        "command_execution" => Some(("tool", "Ran a command")),
        "file_change" => Some(("tool", "Edited files")),
        "mcp_tool_call" => Some(("tool", "Used a connected tool")),
        "web_search" => Some(("tool", "Searched the web")),
        _ => None,
    }
}

fn consume(r: &mut Record, source: impl BufRead) -> Result<bool, String> {
    let mut completed = false;
    for line in source.lines() {
        let line = line.map_err(|_| "Codex output interrupted.")?;
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match event["type"].as_str() {
            Some("thread.started") => {
                let thread = event["thread_id"]
                    .as_str()
                    .filter(|s| uuid(s))
                    .ok_or("Invalid Codex thread.")?;
                if r.thread.as_deref().is_some_and(|prior| prior != thread) {
                    return Err("Codex resumed a different thread.".into());
                }
                r.thread = Some(thread.into());
                r.save()?;
            }
            Some("turn.completed") => completed = true,
            Some("turn.failed") => completed = false,
            _ => {
                if let Some((role, text)) = visible(&event) {
                    r.append(role, text)?;
                }
            }
        }
    }
    Ok(completed && r.thread.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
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
            let args = arguments(t);
            assert!(args
                .windows(2)
                .any(|w| w == ["--sandbox", "workspace-write"]));
            assert_eq!(args.contains(&"resume"), t.is_some());
            assert_eq!(args.last(), Some(&"-"));
        }
    }
    #[test]
    fn private_event_fields_do_not_enter_the_conversation() {
        let command = json!({"type":"item.completed","item":{"type":"command_execution","command":"hidden","aggregated_output":"hidden"}});
        assert_eq!(visible(&command), Some(("tool", "Ran a command")));
        assert_eq!(
            visible(&json!({"type":"item.completed","item":{"type":"reasoning","text":"hidden"}})),
            None
        );
        assert_eq!(
            visible(
                &json!({"type":"item.completed","item":{"type":"agent_message","text":"hello"}})
            ),
            Some(("assistant", "hello"))
        );
    }
    #[test]
    fn no_workspace_fallback_or_cross_signing() {
        assert!(new(" ", "example", "", 1).is_err());
        assert!(workspace("relative-workspace").is_err());
        assert!(signature("Codex").contains("Signed: Codex"));
        assert!(signature("Claude").contains("Signed: Claude"));
    }
}
