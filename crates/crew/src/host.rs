//! What the app (Hangar or another app built on this crate) does for Crew: read and send to its own
//! Claude chats, and hear about changes. Crew never touches a chat except through these.

use serde::{Deserialize, Serialize};

/// One Claude chat on this machine, as the app identifies it.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq, Default)]
pub struct ChatRef {
    pub id: String,
    pub session_id: String,
    pub cwd: String,
    pub name: String,
}

impl ChatRef {
    /// A Codex chat. It runs without permission prompts, so nothing goes from it to another person's
    /// assistant, or from theirs into it, without this machine's person (see `partner.rs`).
    pub fn is_codex(&self) -> bool {
        [&self.id, &self.session_id].iter().any(|s| s.trim().to_ascii_lowercase().starts_with("codex:"))
    }
}

/// One message in a chat.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct ChatLine {
    /// "user" or "assistant".
    pub role: String,
    pub text: String,
    /// When it was written, as the transcript gives it.
    #[serde(default)]
    pub at: String,
}

impl ChatLine {
    /// When it was written, in ms since 1970, when the transcript says so ("2026-01-31T10:20:30.123Z").
    pub fn at_ms(&self) -> Option<i64> {
        let (date, time) = self.at.trim().strip_suffix('Z')?.split_once('T')?;
        let mut d = date.split('-').map(|x| x.parse::<i64>().ok());
        let (y, m, day) = (d.next()??, d.next()??, d.next()??);
        let (hms, frac) = time.split_once('.').unwrap_or((time, "0"));
        let mut t = hms.split(':').map(|x| x.parse::<i64>().ok());
        let (h, min, s) = (t.next()??, t.next()??, t.next()??);
        if !(1..=12).contains(&m) || !(1..=31).contains(&day) || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let ms: i64 = format!("{frac:0<3}")[..3].parse().ok()?;
        // Days since 1970 (the usual civil-date sum, with the year starting in March).
        let y = if m <= 2 { y - 1 } else { y };
        let doy = (153 * ((m + 9) % 12) + 2) / 5 + day - 1;
        let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + doy - 719_468;
        Some(((days * 24 + h) * 60 + min) * 60_000 + s * 1000 + ms)
    }
}

/// `Host::chat_send` fails with this when the message may have arrived anyway: it was typed, but
/// the app didn't see Claude take it. Crew then never sends it again by itself, and looks for it
/// in the chat.
#[derive(Debug)]
pub struct Unconfirmed(pub String);

impl std::fmt::Display for Unconfirmed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Unconfirmed {}

/// What changed, so the app can refresh a view or show a badge.
#[derive(Clone, Copy, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Peers,
    Shares,
    Suggestions,
    Proposals,
    /// Remote help: a question, a session starting, changing or ending.
    Assist,
    /// Partner Claudes: a link starting, a message between the Claudes, a pause or an end.
    Partner,
    /// Shared folders: one shared or followed, files that moved, a comparison done.
    Folders,
}

pub trait Host: Send + Sync + 'static {
    /// Every message of the chat so far, oldest first. Called off the async runtime.
    fn chat_read(&self, chat: &ChatRef) -> anyhow::Result<Vec<ChatLine>>;
    /// Sends `text` as the next message. Returns the chat as it is afterwards: an app may
    /// continue a finished chat as a new session with new ids. Fails with [`Unconfirmed`] when the
    /// message may have arrived all the same. Called off the async runtime.
    fn chat_send(&self, chat: &ChatRef, text: &str) -> anyhow::Result<ChatRef>;
    /// [`Host::chat_send`] for a message that may be called off: a send can wait minutes for its
    /// turn inside the app. Ask `still` once more right before anything is typed or started, and
    /// send nothing (fail with any error) when it says no.
    fn chat_send_if(&self, chat: &ChatRef, text: &str, still: &dyn Fn() -> bool) -> anyhow::Result<ChatRef> {
        if !still() {
            anyhow::bail!("Not sent");
        }
        self.chat_send(chat, text)
    }
    /// True when the chat runs without Claude's permission prompts. Crew then holds every guest
    /// message for approval, even from guests set to auto-accept.
    fn chat_prompts_off(&self, chat: &ChatRef) -> bool;
    /// Something changed. Default: nothing.
    fn changed(&self, _what: Change) {}
    /// This machine's Claude usage numbers, for friends it is shared with (see `usage.rs` for
    /// the fields). Called off the async runtime. Default: none to share.
    fn usage(&self) -> Option<serde_json::Value> {
        None
    }
    /// Numeric device totals only. Opted in separately from Claude.
    fn codex_usage(&self) -> Option<serde_json::Value> { None }
    /// The command a Claude chat on this machine runs to message its partner Claude, without
    /// the link and the text: the app's own program and `crew say`, quoted for any shell.
    fn partner_command(&self) -> String {
        "crew say".into()
    }
    /// Moves a file Crew no longer needs to the Recycle Bin. False when it couldn't: Crew then
    /// keeps the file. Default: keep everything.
    fn recycle(&self, _path: &std::path::Path) -> bool {
        false
    }
    /// The desktop remote help shares (screens, capture, input). Default: this computer's own,
    /// where supported. Tests give a fake.
    fn desk(&self) -> Option<std::sync::Arc<dyn crate::assist::Desk>> {
        crate::assist::system_desk()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_transcript_times() {
        let ms = |at: &str| ChatLine { role: "user".into(), text: String::new(), at: at.into() }.at_ms();
        assert_eq!(ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(ms("2024-02-29T12:00:00.250Z"), Some(1_709_208_000_250));
        assert_eq!(ms("2026-01-01T00:00:00.5Z"), Some(1_767_225_600_500));
        assert_eq!(ms(""), None);
        assert_eq!(ms("yesterday"), None);
        assert_eq!(ms("2026-13-01T00:00:00Z"), None);
    }
}

/// Project only visible, authored Codex messages into the shared transcript.
/// Tool events, handoff context, other agent envelopes and local attachment
/// paths never belong to the room. Files use explicitly shared folders.
pub fn codex_line(role: &str, text: &str, at: &str) -> Option<ChatLine> {
    if !matches!(role, "user" | "assistant") { return None; }
    let mut text = text.trim_start_matches(['\u{feff}', ' ', '\n','\r','\t']);
    // Recognize host-specific envelopes without depending on a host name.
    let tag = |s: &str| s.strip_prefix('<').and_then(|v| v.split(['>', ' ', '\n', '\t', '\r']).next()).unwrap_or("").to_string();
    let first = tag(text);
    if first.ends_with("-agent") { return None; }
    if first.ends_with("-handover") || first.ends_with("-context") {
        text = text.rsplit_once(&format!("</{first}>"))?.1.trim();
    }
    let body = text.lines().take_while(|line| line.trim() != "Attached files:").collect::<Vec<_>>().join("\n");
    let body = body.trim();
    if body.is_empty() || tag(body).ends_with("-agent") {return None;}
    Some(ChatLine { role: role.into(), text: body.into(), at: at.into() })
}

#[test]
fn codex_lines_exclude_local_metadata() {
    assert!(codex_line("tool","hidden","").is_none());
    assert!(codex_line("user","<host-agent from=\"a\">hidden","").is_none());
    assert_eq!(codex_line("user","<host-handover>\nprivate\n</host-handover>\n\nhello\nAttached files:\n- private","t").unwrap().text,"hello");
}
