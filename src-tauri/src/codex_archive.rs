//! Short-lived account connection for metadata and archive requests only.
//! Never resume a conversation, submit a turn or grant a permission.
use super::{account, file, records, review, Record};
use crate::wipe::CloseStamp;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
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

fn profile_address(response: &Value) -> Option<String> {
    let account = response.get("account")?;
    if account["type"] != "chatgpt" {
        return None;
    }
    let address = account["email"].as_str()?.trim();
    let (local, host) = address.split_once('@')?;
    if local.is_empty() || host.is_empty() || host.contains('@')
        || address.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    Some(address.to_string())
}

pub(super) fn read_address(slot: u8) -> Option<String> {
    let mut connection = Connection::open(slot).ok()?;
    let response = connection
        .request("account/read", json!({"refreshToken": false}))
        .ok()?;
    profile_address(&response)
}

#[test]
fn profile_address_requires_a_signed_in_user() {
    let example = json!({"account":{"type":"chatgpt","email":"alex@example.com"}});
    assert_eq!(profile_address(&example).as_deref(), Some("alex@example.com"));
    assert!(profile_address(&json!({"account":null})).is_none());
    assert!(profile_address(&json!({"account":{"type":"apiKey"}})).is_none());
    assert!(profile_address(&json!({"account":{"type":"chatgpt","email":"  "}})).is_none());
}

/// Windows writes one file as `C:\dir\file` and as `\\?\C:\dir\file`, and Rust's path comparisons
/// treat those as different. Returns the plain form, but only when Windows would read the same name:
/// network, device and volume paths stay as they are, and so does any name the plain form would
/// read differently (`/`, `.`, `..`, an empty part, or a trailing dot or space).
fn plain(path: &Path) -> PathBuf {
    let same = || {
        let rest = path.to_str()?.strip_prefix(r"\\?\")?;
        let b = rest.as_bytes();
        if b.len() < 4 || !b[0].is_ascii_alphabetic() || &b[1..3] != br":\" {
            return None;
        }
        rest[3..]
            .split('\\')
            .all(|part| !part.is_empty() && !part.contains(['/', ':']) && !part.ends_with(['.', ' ']))
            .then(|| PathBuf::from(rest))
    };
    same().unwrap_or_else(|| path.to_path_buf())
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
    let path = plain(Path::new(metadata["path"].as_str().ok_or(why)?));
    let parts: Vec<_> = path
        .strip_prefix(plain(home).join("sessions"))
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

type Native = (PathBuf, String, String);

fn hash(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn identity(chat: &Record) -> Result<String, String> {
    serde_json::to_vec(chat)
        .map(hash)
        .map_err(|e| e.to_string())
}

// Read the idle thread before saving. On the second pass require exactly the
// file seen then, including its contents, before requesting any change.
fn native(chat: &Record, expected: Option<&Native>) -> Result<Option<Native>, String> {
    let Some(thread) = chat.thread.as_deref() else {
        return Ok(None);
    };
    if records()?
        .iter()
        .any(|r| r.id != chat.id && r.thread.as_deref() == Some(thread))
    {
        return Err("Another chat uses that thread. Both transcripts kept.".into());
    }
    let profile = account(&chat.id).ok_or("Missing account.")?;
    // Also because Windows refuses to recycle a file given in its long form.
    let home = plain(&crate::accounts::codex_home(profile)?);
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
    let stamp = (path.clone(), hash(&original), hash(format!("{header}\n")));
    let Some(expected) = expected else {
        return Ok(Some(stamp));
    };
    // A note saved earlier can hold the other form of the same path.
    if (&stamp.0, &stamp.1, &stamp.2) != (&plain(&expected.0), &expected.1, &expected.2) {
        return Err("The native transcript changed. Both copies kept.".into());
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
        .map_err(|_| "Transcript recycled. Could not save the archive header.")?;
    Ok(Some(stamp))
}

pub(super) struct Retry {
    pub state: &'static str,
    note: String,
    stamp: CloseStamp,
}

fn present(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            review::check_transcript(path)?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err("Could not check transcript. Chat kept.".into()),
    }
}

fn stage(home: &Path, thread: &str, stamp: &Native) -> Result<&'static str, String> {
    let (path, body, header) = stamp;
    let (home, path) = (&plain(home), &plain(path));
    let name = path
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("Missing file name.")?;
    if !path.starts_with(home.join("sessions"))
        || !name.starts_with("rollout-")
        || !name.ends_with(&format!("-{thread}.jsonl"))
    {
        return Err("The previous note belongs to another transcript.".into());
    }
    let archived = home.join("archived_sessions").join(name);
    if present(path)? {
        if hash(fs::read(path).map_err(|_| "Cannot read transcript.")?) != *body {
            return Err("The Codex transcript has changed since the note was saved.".into());
        }
        return Ok("saved");
    }
    if !present(&archived)? {
        return Ok("missing");
    }
    let bytes = fs::read(archived).map_err(|_| "Cannot read archived transcript.")?;
    if bytes.is_empty() {
        return Ok("missing");
    }
    let meta: Value = serde_json::from_slice(&bytes).map_err(|_| "Unexpected archive data.")?;
    if hash(&bytes) != *header || meta["type"] != "session_meta" || meta["payload"]["id"] != thread
    {
        return Err("Cannot verify the archived header. Local copy kept.".into());
    }
    Ok("finish")
}

pub(super) fn retry(chat: &Record) -> Result<Option<Retry>, String> {
    let root = crate::tasks::default_dir().join("codex-past");
    let Some(row) = crate::wipe::read_past(&root)
        .into_iter()
        .find(|row| row.session_id == chat.id)
    else {
        return Ok(None);
    };
    let Some(stamp) = row.retry else {
        return Ok(None);
    };
    if identity(chat)? != stamp.record || !Path::new(&row.note).is_file() {
        return Ok(None);
    }
    let path = file(&chat.id, "jsonl")?;
    let local = present(&path)?;
    if local && hash(fs::read(&path).map_err(|_| "Cannot read the chat copy.")?) != stamp.copy {
        return Ok(None);
    }
    let state = match (&chat.thread, &stamp.native) {
        (Some(thread), Some(info)) => {
            let home = crate::accounts::codex_home(account(&chat.id).ok_or("Missing account.")?)?;
            stage(&home, thread, info)?
        }
        (None, None) => "finish",
        _ => return Err("The chat account changed.".into()),
    };
    if !local && state == "saved" {
        return Err("The local chat copy is missing.".into());
    }
    Ok(Some(Retry {
        note: row.note,
        stamp,
        state,
    }))
}

fn resume(
    path: &Path,
    prior: Retry,
    archive: impl FnOnce(&Native) -> Result<(), String>,
    recycle: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<String, String> {
    if prior.state == "missing" {
        return Ok(prior.note);
    }
    if prior.state == "saved" {
        archive(
            prior
                .stamp
                .native
                .as_ref()
                .ok_or("Missing transcript details.")?,
        )?;
    }
    if present(path)? {
        if hash(fs::read(path).map_err(|_| "Cannot read chat copy.")?) != prior.stamp.copy {
            return Err("Local copy changed. Review again.".into());
        }
        recycle(path)?;
    }
    Ok(prior.note)
}

pub(super) fn close(
    chat: &Record,
    typed: bool,
    expected: &str,
    save: impl FnOnce(Option<&str>, CloseStamp) -> Result<String, String>,
    verify: impl FnOnce() -> Result<(), String>,
) -> Result<String, String> {
    let path = plain(&file(&chat.id, "jsonl")?);
    let prior = retry(chat)?;
    if prior.as_ref().map(|p| p.state).unwrap_or("") != expected {
        return Err("Chat changed. Review again.".into());
    }
    if let Some(prior) = prior {
        verify()?;
        return resume(
            &path,
            prior,
            |info| native(chat, Some(info)).map(|_| ()),
            review::recycle_transcript,
        );
    }
    let info = native(chat, None)?;
    close_copy(
        &path,
        (!typed).then_some(&crate::wipe::ask_haiku as &NoteWriter),
        verify,
        |text, copy| {
            save(
                text,
                CloseStamp {
                    record: identity(chat)?,
                    copy,
                    native: info.clone(),
                },
            )
        },
        || native(chat, info.as_ref()).map(|_| ()),
        review::recycle_transcript,
    )
}

type NoteWriter = dyn Fn(&str) -> Result<String, String>;

fn close_copy(
    path: &Path,
    writer: Option<&NoteWriter>,
    verify: impl FnOnce() -> Result<(), String>,
    save: impl FnOnce(Option<&str>, String) -> Result<String, String>,
    archive: impl FnOnce() -> Result<(), String>,
    recycle: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<String, String> {
    review::check_transcript(path)?;
    let data = fs::read_to_string(&path).map_err(|_| "Could not read conversation.")?;
    let note = writer
        .map(|ask| crate::wipe::summarize_codex(&data, ask))
        .transpose()?;
    verify()?;
    let receipt = save(note.as_deref(), hash(&data))?;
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
    let save = |note: Option<&str>, _: String| {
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
        |_, _| Err("no space".into()),
        archive,
        bin
    )
    .is_err());
    assert!(own.exists() && stage.get() == 0);
    close_copy(&own, Some(&ask), || Ok(()), save, archive, bin).unwrap();
    assert_eq!(fs::read_to_string(other).unwrap(), "preserve");
}

#[test]
fn interrupted_close_reuses_the_note_and_recycles_only_the_remaining_copy() {
    let home = std::env::temp_dir().join(format!("retry-{:x}", getrandom::u64().unwrap()));
    let active = home.join("sessions").join("rollout-fixture-test.jsonl");
    let archived = home
        .join("archived_sessions")
        .join(active.file_name().unwrap());
    fs::create_dir_all(active.parent().unwrap()).unwrap();
    fs::create_dir_all(archived.parent().unwrap()).unwrap();
    let header = json!({"type":"session_meta","payload":{"id":"test"}}).to_string();
    let local = home.join("copy.jsonl");
    fs::write(&local, "local").unwrap();
    fs::write(&active, "full").unwrap();
    let info = (active.clone(), hash("full"), hash(&header));
    assert_eq!(stage(&home, "test", &info).unwrap(), "saved");
    fs::rename(&active, home.join("recycled")).unwrap();
    let retry = |state| Retry {
        state,
        note: "first note".into(),
        stamp: CloseStamp {
            record: String::new(),
            copy: hash("local"),
            native: Some(info.clone()),
        },
    };
    let never = |_: &Native| panic!("already archived");
    let missing = stage(&home, "test", &info).unwrap();
    assert_eq!(missing, "missing");
    assert_eq!(
        resume(&local, retry(missing), never, |_| panic!("keep files")).unwrap(),
        "first note"
    );
    fs::write(&archived, format!("{header}\nother data")).unwrap();
    assert!(stage(&home, "test", &info).is_err());
    fs::write(&archived, &header).unwrap();
    assert!(stage(&home, "other", &info).is_err());
    let done = stage(&home, "test", &info).unwrap();
    assert_eq!(done, "finish");
    assert!(resume(&local, retry(done), never, |_| Err("busy".into())).is_err());
    let note = resume(&local, retry(done), never, |path| {
        assert_eq!(path, local);
        fs::rename(path, home.join("second")).unwrap();
        Ok(())
    })
    .unwrap();
    assert_eq!(note, "first note");
    assert_eq!(fs::read_to_string(archived).unwrap(), header);
    assert!(resume(&local, retry(done), never, |_| panic!("already recycled")).is_ok());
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

#[cfg(windows)]
#[test]
fn both_windows_forms_of_a_path_are_the_same_transcript() {
    let base = std::env::temp_dir().join(format!("forms-{:x}", getrandom::u64().unwrap()));
    let day = base.join("sessions").join("2026").join("01").join("02");
    fs::create_dir_all(&day).unwrap();
    let file = day.join("rollout-fixture-test.jsonl");
    fs::write(&file, "full").unwrap();
    let long = |p: &Path| PathBuf::from(format!(r"\\?\{}", p.display()));
    for home in [base.clone(), long(&base)] {
        for path in [file.clone(), long(&file)] {
            let metadata = json!({"id":"test","status":{"type":"idle"},"path":path});
            // Always the plain form, so two reads and a saved note compare equal.
            assert_eq!(matching_file(&home, "test", &metadata).unwrap(), file);
            let note = (path, hash("full"), String::new());
            assert_eq!(stage(&home, "test", &note).unwrap(), "saved");
            assert!(stage(&home, "other", &note).is_err());
            assert!(stage(&home.join("elsewhere"), "test", &note).is_err());
        }
    }
    // A file outside the account's sessions stays refused in both forms.
    let stray = base.join("rollout-fixture-test.jsonl");
    fs::write(&stray, "full").unwrap();
    for path in [stray.clone(), long(&stray)] {
        let metadata = json!({"id":"test","status":{"type":"idle"},"path":path});
        assert!(matching_file(&base, "test", &metadata).is_err());
    }
}

#[cfg(windows)]
#[test]
fn only_a_plain_drive_path_loses_its_prefix() {
    assert_eq!(plain(Path::new(r"\\?\C:\a\b.txt")), Path::new(r"C:\a\b.txt"));
    for kept in [
        r"C:\a\b.txt",
        r"\\?\UNC\server\share\b.txt",
        r"\\.\C:\a\b.txt",
        r"\\?\Volume{00000000-0000-0000-0000-000000000000}\b.txt",
        r"\\?\C:\a\..\b.txt",
        r"\\?\C:\a/b.txt",
        r"\\?\C:\a\\b.txt",
        r"\\?\C:\a\b.txt.",
        r"\\?\C:\a\b.txt:stream",
        r"\\?\C:\",
        r"\\?\C:",
    ] {
        assert_eq!(plain(Path::new(kept)).as_os_str(), kept);
    }
}

/// A made-up chat through the real Codex program: read, check again, archive, recycle. Ignored because
/// it needs Codex installed and uses the Recycle Bin. Run it alone with APPDATA and LOCALAPPDATA set to
/// an empty folder that has "close-test" in its name, in either Windows form. No account is needed.
#[cfg(windows)]
#[test]
#[ignore]
fn closes_a_made_up_codex_chat_in_either_path_form() {
    let home = crate::accounts::codex_home(1).unwrap();
    assert!(home.to_string_lossy().contains("close-test"), "set LOCALAPPDATA to a test folder first");
    let thread = "00000000-0000-7000-8000-000000000001";
    let day = home.join("sessions").join("2026").join("01").join("02");
    fs::create_dir_all(&day).unwrap();
    let name = format!("rollout-2026-01-02T00-00-00-{thread}.jsonl");
    let at = "2026-01-02T00:00:00.000Z";
    let lines = [
        json!({"timestamp":at,"type":"session_meta","payload":{"id":thread,"timestamp":at,"cwd":"C:\\","originator":"test","cli_version":"0.0.0","source":"cli","model_provider":"openai"}}),
        json!({"timestamp":at,"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"example"}]}}),
        json!({"timestamp":at,"type":"event_msg","payload":{"type":"user_message","message":"example","images":[]}}),
    ];
    fs::write(day.join(&name), lines.map(|l| format!("{l}\n")).concat()).unwrap();
    let chat = Record { effort: String::new(), id: format!("codex:1-{thread}"), cwd: String::new(), name: "Made-up chat".into(), thread: Some(thread.into()), updated: 1, archived: false, stopped: false, failed: false, partner: None };
    let (path, body, header) = native(&chat, None).unwrap().unwrap();
    assert!(!path.to_string_lossy().starts_with(r"\\?\"));
    // As an older note could have saved it.
    let note = (PathBuf::from(format!(r"\\?\{}", path.display())), body, header);
    assert_eq!(stage(&home, thread, &note).unwrap(), "saved");
    native(&chat, Some(&note)).unwrap();
    assert!(!path.exists());
    assert_eq!(stage(&home, thread, &note).unwrap(), "finish");
}
