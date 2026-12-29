//! Short-lived account connection for metadata and archive requests only.
//! Never resume a conversation, submit a turn or grant a permission.
use super::{account, file, records, review, Record};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

struct Connection {
    child: Child,
    replies: Receiver<Value>,
    serial: u64,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Connection {
    fn open(profile: u8) -> Result<Self, String> {
        let mut child = crate::accounts::codex(profile)?
            .arg("app-server")
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Cannot reach the local Codex account.")?;
        let stdout = child.stdout.take().expect("piped stdout");
        let (tx, replies) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str(&line) {
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        let mut conn = Self {
            child,
            replies,
            serial: 0,
        };
        conn.request(
            "initialize",
            json!({"clientInfo":{"name":"hangar","version":env!("CARGO_PKG_VERSION")}}),
        )?;
        conn.send(json!({"method":"initialized"}))?;
        Ok(conn)
    }

    fn send(&mut self, msg: Value) -> Result<(), String> {
        writeln!(self.child.stdin.as_mut().expect("piped stdin"), "{msg}")
            .map_err(|_| "Codex disconnected.".into())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.serial += 1;
        self.send(json!({"id":self.serial, "method":method, "params":params}))?;
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let v = self
                .replies
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .map_err(|_| "Codex did not confirm the request.")?;
            if let (Some(id), Some(method)) = (v.get("id"), v["method"].as_str()) {
                self.send(super::refuse(id, method))?;
            } else if v["id"] == self.serial {
                return v
                    .get("result")
                    .cloned()
                    .ok_or_else(|| format!("Codex refused {method}. Check the account."));
            }
        }
    }
}

fn matching_file(home: &Path, thread: &str, metadata: &Value) -> Result<PathBuf, String> {
    let why = "Could not confirm this chat's own idle Codex transcript.";
    if metadata["id"] != thread
        || !matches!(
            metadata["status"]["type"].as_str(),
            Some("notLoaded" | "idle")
        )
    {
        return Err(why.into());
    }
    let path = PathBuf::from(metadata["path"].as_str().ok_or(why)?);
    let parts: Vec<_> = path
        .strip_prefix(home.join("sessions"))
        .map_err(|_| why)?
        .components()
        .collect();
    if parts.len() != 4
        || parts[..3].iter().any(|c| {
            !c.as_os_str()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
    {
        return Err(why.into());
    }
    let name = path.file_name().and_then(|s| s.to_str()).ok_or(why)?;
    if !name.starts_with("rollout-") || !name.ends_with(&format!("-{thread}.jsonl")) {
        return Err(why.into());
    }
    review::check_transcript(&path)?;
    Ok(path)
}

fn archive_native(chat: &Record) -> Result<(), String> {
    let Some(thread) = chat.thread.as_deref() else {
        return Ok(());
    };
    if records()?
        .iter()
        .any(|r| r.id != chat.id && r.thread.as_deref() == Some(thread))
    {
        return Err("Another chat uses that thread. Both transcripts kept.".into());
    }
    let profile = account(&chat.id).ok_or("Missing account.")?;
    let home = crate::accounts::codex_home(profile)?;
    let mut connection = Connection::open(profile)?;
    let params = json!({"threadId":thread});
    let metadata = connection.request("thread/read", params.clone())?;
    let path = matching_file(&home, thread, &metadata["thread"])?;
    let original = fs::read(&path).map_err(|_| "Cannot read the native transcript.")?;
    let first = original
        .split(|b| *b == b'\n')
        .next()
        .ok_or("Missing header.")?;
    let mut header: Value =
        serde_json::from_slice(first).map_err(|_| "Invalid transcript header.")?;
    if header["type"] != "session_meta" || header["payload"]["id"] != thread {
        return Err("Transcript belongs to a different chat.".into());
    }
    header["payload"]
        .as_object_mut()
        .ok_or("Invalid metadata.")?
        .retain(|key, _| {
            matches!(
                key.as_str(),
                "id" | "timestamp"
                    | "cwd"
                    | "cli_version"
                    | "originator"
                    | "model_provider"
                    | "source"
            )
        });
    let folder = home.join("archived_sessions");
    if folder.try_exists().map_err(|_| "Cannot verify archive.")? {
        review::ordinary(&folder)?;
    }
    let destination = folder.join(path.file_name().ok_or("No filename.")?);
    if crate::bin::path_len(&destination) >= 240
        || fs::symlink_metadata(&destination).is_ok()
        || destination
            .try_exists()
            .map_err(|_| "Cannot verify archive.")?
    {
        return Err("Unsafe or occupied archive location.".into());
    }
    crate::codex_meter::preserve(&home, &path)?;
    connection.request("thread/archive", params.clone())?;
    let recycle = || -> Result<(), String> {
        review::check_transcript(&destination)?;
        if fs::read(&destination).ok().as_ref() != Some(&original) {
            return Err("The transcript changed.".into());
        }
        review::recycle_transcript(&destination)
    };
    if let Err(e) = recycle() {
        let _ = connection.request("thread/unarchive", params);
        return Err(format!("Check the Codex archive before retrying. {e}"));
    }
    // Keep the account's archive entry readable without retaining any conversation.
    fs::File::create_new(destination)
        .and_then(|mut f| writeln!(f, "{header}"))
        .map_err(|_| "Transcript recycled. Could not save the archive header.".into())
}

pub(super) fn close(
    chat: &Record,
    typed: bool,
    save: impl FnOnce(Option<&str>) -> Result<String, String>,
    verify: impl FnOnce() -> Result<(), String>,
) -> Result<String, String> {
    let path = file(&chat.id, "jsonl")?;
    close_copy(
        &path,
        (!typed).then_some(&crate::wipe::ask_haiku as &NoteWriter),
        verify,
        save,
        || archive_native(chat),
        review::recycle_transcript,
    )
}

type NoteWriter = dyn Fn(&str) -> Result<String, String>;

fn close_copy(
    path: &Path,
    writer: Option<&NoteWriter>,
    verify: impl FnOnce() -> Result<(), String>,
    save: impl FnOnce(Option<&str>) -> Result<String, String>,
    archive: impl FnOnce() -> Result<(), String>,
    recycle: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<String, String> {
    review::check_transcript(path)?;
    let data = fs::read_to_string(&path).map_err(|_| "Could not read conversation.")?;
    let note = writer
        .map(|ask| crate::wipe::summarize_codex(&data, ask))
        .transpose()?;
    verify()?;
    let receipt = save(note.as_deref())?;
    archive().map_err(|e| format!("Note saved. {e}"))?;
    review::check_transcript(&path)?;
    if !fs::read_to_string(&path).is_ok_and(|current| current == data) {
        return Err("Note saved. Chat changed, local copy kept.".into());
    }
    recycle(path).map_err(|e| format!("Note saved. Local copy kept. {e}"))?;
    Ok(receipt)
}

#[test]
fn note_precedes_recycling_and_failures_leave_the_chat_in_place() {
    use std::cell::Cell;
    let dir = std::env::temp_dir().join(format!("archive-{:016x}", getrandom::u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let own = dir.join("chosen.jsonl");
    let other = dir.join("unrelated.jsonl");
    fs::write(&own, r#"{"role":"user","text":"fixture"}"#).unwrap();
    fs::write(&other, "preserve").unwrap();
    let stage = Cell::new(0);
    let archive = || {
        assert_eq!(stage.get(), 1);
        stage.set(2);
        Ok(())
    };
    let bin = |p: &Path| {
        assert_eq!(stage.get(), 2);
        assert_eq!(p, own);
        fs::rename(p, dir.join("fake-bin")).unwrap();
        Ok(())
    };
    let save = |note: Option<&str>| {
        assert!(note.unwrap().contains("Result") && own.exists());
        stage.set(1);
        Ok("saved".to_owned())
    };
    let ask = |_: &str| Ok("- Request\n- Result\n- Next steps".to_owned());
    assert!(close_copy(
        &own,
        Some(&|_| Err("offline".into())),
        || Ok(()),
        save,
        archive,
        bin
    )
    .is_err());
    assert!(close_copy(
        &own,
        Some(&ask),
        || Ok(()),
        |_| Err("no space".into()),
        archive,
        bin
    )
    .is_err());
    assert!(own.exists() && stage.get() == 0);
    close_copy(&own, Some(&ask), || Ok(()), save, archive, bin).unwrap();
    assert_eq!(fs::read_to_string(other).unwrap(), "preserve");
}

#[test]
fn refuses_another_session_or_a_live_thread() {
    let home = std::env::temp_dir();
    for (id, status) in [
        ("elsewhere", "idle"),
        ("test", "active"),
        ("test", "unknown"),
    ] {
        let metadata = json!({"id":id,"status":{"type":status},"path":home.join("other.jsonl")});
        assert!(matching_file(&home, "test", &metadata).is_err());
    }
}
