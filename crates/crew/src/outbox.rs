//! How a Claude chat sends its partner Claude a message: it runs the app's own program with
//! `crew say --link <id> "<text>"`. That command doesn't connect anywhere itself. It leaves the
//! message in `outbox/` in Crew's folder, the running app sends it, and the command prints the
//! app's answer (written next to it) for the Claude that ran it.

use crate::store::now_ms;
use crate::Crew;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long the command waits for the app to answer.
const WAIT: Duration = Duration::from_secs(30);

pub const USAGE: &str = "Usage: crew say --link <link id> \"<message>\"\n\
Sends a message to the Claude this chat is linked with through Crew. Use - as the message to read it from standard input.";

#[derive(Serialize, Deserialize)]
struct Ask {
    link: String,
    text: String,
    at: i64,
}

#[derive(Serialize, Deserialize)]
struct Answer {
    ok: bool,
    text: String,
}

fn dir(crew_dir: &Path) -> PathBuf {
    crew_dir.join("outbox")
}

/// A Codex chat's own way out, one folder per link. Its sandbox lets it write there and nowhere
/// else in Crew's folder, so it can't put a message on another chat's link.
fn codex_dir(crew_dir: &Path, link: &str) -> PathBuf {
    crew_dir.join("codex-out").join(link)
}

/// Folders given to a sandbox, each with a file held open in it. Windows only turns an empty
/// folder into a link to another place, and that file can't be deleted while it is open.
static PINNED: std::sync::Mutex<Vec<(PathBuf, std::fs::File)>> = std::sync::Mutex::new(Vec::new());

fn pin(dir: &Path) -> std::io::Result<()> {
    let mut all = PINNED.lock().unwrap_or_else(|e| e.into_inner());
    if all.iter().any(|(d, _)| d == dir) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(false);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut o, 1 | 2);
    let keep = o.open(dir.join("keep"))?;
    let m = std::fs::symlink_metadata(dir)?;
    #[cfg(windows)]
    let link = std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x400 != 0;
    #[cfg(not(windows))]
    let link = m.file_type().is_symlink();
    if link {
        return Err(std::io::Error::other("Crew's folder is a link to another place"));
    }
    all.push((dir.to_path_buf(), keep));
    Ok(())
}

fn safe_name(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

/// `crew ...` from the command line (the words after `crew`). Returns the text to print and the exit code.
pub fn cli(crew_dir: &Path, args: &[String]) -> (String, i32) {
    let mut link = None;
    let mut words: Vec<String> = Vec::new();
    let mut it = args.iter();
    match it.next().map(String::as_str) {
        Some("say") => {}
        Some("help") | Some("--help") | Some("-h") | None => return (USAGE.into(), 0),
        Some(other) => return (format!("Unknown crew command \"{other}\".\n\n{USAGE}"), 2),
    }
    while let Some(a) = it.next() {
        match a.as_str() {
            "--link" | "-l" => link = it.next().cloned(),
            _ => words.push(a.clone()),
        }
    }
    let Some(link) = link.filter(|l| safe_name(l)) else {
        return (format!("Give the link id with --link (16 letters and digits, from your instructions).\n\n{USAGE}"), 2);
    };
    let mut text = words.join(" ");
    if text.trim() == "-" {
        text.clear();
        let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text);
    }
    if text.trim().is_empty() {
        return (format!("Nothing to send.\n\n{USAGE}"), 2);
    }
    say(crew_dir, &link, &text, WAIT)
}

/// Leaves the message for the app and waits for its answer.
pub fn say(crew_dir: &Path, link: &str, text: &str, wait: Duration) -> (String, i32) {
    let own = codex_dir(crew_dir, link);
    let out = if own.is_dir() { own } else { dir(crew_dir) };
    if std::fs::create_dir_all(&out).is_err() {
        return ("Couldn't reach the app's Crew folder. Nothing was sent.".into(), 1);
    }
    let name = crate::code::random_hex(8);
    let ask = out.join(format!("{name}.json"));
    let answer = out.join(format!("{name}.answer"));
    let tmp = out.join(format!("{name}.tmp"));
    let body = serde_json::to_vec(&Ask { link: link.into(), text: text.into(), at: now_ms() }).unwrap_or_default();
    // Written whole, then renamed, so the app never reads half a message.
    if std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, &ask)).is_err() {
        return ("Couldn't leave the message for the app. Nothing was sent.".into(), 1);
    }
    let end = Instant::now() + wait;
    while Instant::now() < end {
        if let Ok(t) = std::fs::read_to_string(&answer) {
            if let Ok(a) = serde_json::from_str::<Answer>(&t) {
                let _ = std::fs::remove_file(&answer);
                return (a.text, if a.ok { 0 } else { 1 });
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    // Not picked up: take it back so it isn't sent later by surprise. If the app took it in the
    // meantime, its answer still comes, so look once more.
    if std::fs::remove_file(&ask).is_ok() {
        return ("The app didn't pick up the message: it isn't running, or Crew is off. Nothing was sent. Tell your person.".into(), 1);
    }
    std::thread::sleep(Duration::from_secs(5));
    match std::fs::read_to_string(&answer).ok().and_then(|t| serde_json::from_str::<Answer>(&t).ok()) {
        Some(a) => {
            let _ = std::fs::remove_file(&answer);
            (a.text, if a.ok { 0 } else { 1 })
        }
        None => ("The app is still sending the message. Don't send it again; check with your person.".into(), 1),
    }
}

impl Crew {
    /// Sends what chats on this machine left in the outbox and answers each. Run often.
    pub(crate) async fn outbox_tick(&self) {
        self.take_from(dir(&self.inner.dir), None);
        // Only links still going, and only folders that are still where they were made.
        for e in std::fs::read_dir(self.inner.dir.join("codex-out")).into_iter().flatten().flatten() {
            let Some(link) = e.file_name().to_str().filter(|l| safe_name(l)).map(String::from) else { continue };
            if self.partner_going(&link) && pin(&e.path()).is_ok() {
                self.take_from(e.path(), Some(link));
            }
        }
    }

    /// The folder a Codex chat on this link sends through, for its sandbox to allow.
    pub fn partner_out(&self, link: &str) -> anyhow::Result<PathBuf> {
        anyhow::ensure!(safe_name(link), "That isn't a link");
        let d = codex_dir(&self.inner.dir, link);
        pin(&d)?;
        Ok(d)
    }

    /// `only`: the one link messages in this folder can be for, whatever they say.
    fn take_from(&self, out: PathBuf, only: Option<String>) {
        let Ok(rd) = std::fs::read_dir(&out) else { return };
        let now = std::time::SystemTime::now();
        for e in rd.flatten() {
            let p = e.path();
            let Some(name) = p.file_stem().and_then(|s| s.to_str()).map(String::from) else { continue };
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
            let age = e.metadata().and_then(|m| m.modified()).ok().and_then(|m| now.duration_since(m).ok()).unwrap_or_default();
            if ext != "json" || !safe_name(&name) {
                // Answers nobody collected, and anything else left behind, go after a while.
                if age > Duration::from_secs(600) {
                    let _ = std::fs::remove_file(&p);
                }
                continue;
            }
            // Claim it: a rename only one taker wins.
            let work = out.join(format!("{name}.work"));
            if std::fs::rename(&p, &work).is_err() {
                continue;
            }
            let small = std::fs::symlink_metadata(&work).is_ok_and(|m| m.is_file() && m.len() < 200_000);
            let mut ask = small.then(|| std::fs::read_to_string(&work).ok()).flatten().and_then(|t| serde_json::from_str::<Ask>(&t).ok());
            if let (Some(a), Some(link)) = (ask.as_mut(), &only) {
                a.link.clone_from(link);
            }
            let _ = std::fs::remove_file(&work);
            // Too old: whoever asked has stopped waiting.
            if ask.as_ref().is_some_and(|a| now_ms() - a.at > 120_000) {
                continue;
            }
            // On its own: a chat that takes a minute to answer must not leave the messages on other
            // links lying here until their senders give up.
            let c = self.clone();
            let out = out.clone();
            tokio::spawn(async move {
                let answer = match ask {
                    Some(a) => {
                        let _turn = c.queue_for(&format!("say {}", a.link)).await;
                        match c.partner_say(&a.link, &a.text).await {
                            Ok(t) => Answer { ok: true, text: t },
                            Err(e) if e.is::<crate::Lost>() => Answer { ok: false, text: format!("Not confirmed ({e}). It may have arrived: ask your person to check before you send it again.") },
                            Err(e) => Answer { ok: false, text: format!("Not sent: {e}") },
                        }
                    }
                    None => Answer { ok: false, text: "Not sent: the message couldn't be read".into() },
                };
                // A new file under a name nobody could prepare.
                let tmp = out.join(format!("{}.atmp", crate::code::random_hex(8)));
                let new = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp);
                if new.and_then(|mut f| std::io::Write::write_all(&mut f, &serde_json::to_vec(&answer).unwrap_or_default())).is_ok() {
                    let _ = std::fs::rename(&tmp, out.join(format!("{name}.answer")));
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_command_needs_a_link_and_a_message() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(cli(d.path(), &args(&["say", "hi"])).1, 2);
        assert_eq!(cli(d.path(), &args(&["say", "--link", "../x", "hi"])).1, 2);
        assert_eq!(cli(d.path(), &args(&["say", "--link", "0123456789abcdef"])).1, 2);
        assert_eq!(cli(d.path(), &args(&["dance"])).1, 2);
        assert_eq!(cli(d.path(), &args(&["help"])).1, 0);
    }

    #[test]
    fn with_no_app_running_nothing_is_left_behind() {
        let d = tempfile::tempdir().unwrap();
        let (t, code) = say(d.path(), "0123456789abcdef", "hello", Duration::from_millis(300));
        assert_eq!(code, 1);
        assert!(t.contains("Nothing was sent"), "{t}");
        assert_eq!(std::fs::read_dir(d.path().join("outbox")).unwrap().count(), 0);
    }
}
