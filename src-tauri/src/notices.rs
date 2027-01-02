//! The PC's side of the Notifications page (src/lib/notices.ts): tells the page that a Codex turn
//! ended, and shows a Windows notification when the page decided on one. Claude Code's replies and
//! waits don't come through here: hooks/hangar_notify.py announces those, also while Hangar is closed.

use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg_attr(test, allow(dead_code))]
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

pub fn start(app: tauri::AppHandle) {
    let _ = APP.set(app);
}

#[derive(Serialize, Clone)]
pub struct CodexDone {
    pub id: String,
    pub name: String,
    pub cwd: String,
    pub failed: bool,
    /// The start of its last message.
    pub text: String,
}

/// What a phone can get an alert for (remote.rs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PhoneKind {
    ClaudeDone,
    ClaudeWaiting,
    #[cfg_attr(test, allow(dead_code))]
    CodexDone,
    #[cfg_attr(test, allow(dead_code))]
    CodexWaiting,
}

impl PhoneKind {
    /// The kind's name on the Notifications page (src/lib/noticesCore.ts).
    fn id(self) -> &'static str {
        match self {
            PhoneKind::ClaudeDone => "claude-done",
            PhoneKind::ClaudeWaiting => "claude-waiting",
            PhoneKind::CodexDone => "codex-done",
            PhoneKind::CodexWaiting => "codex-waiting",
        }
    }
    pub fn waiting(self) -> bool {
        matches!(self, PhoneKind::ClaudeWaiting | PhoneKind::CodexWaiting)
    }
    pub fn codex(self) -> bool {
        matches!(self, PhoneKind::CodexDone | PhoneKind::CodexWaiting)
    }
}

/// Whether phones get this kind now, by what the Notifications page left in notify.json: the kind's
/// Phone switch, and quiet hours. Nothing set means yes: each phone has its own switch too.
pub fn phone_wants(dir: &Path, kind: PhoneKind) -> bool {
    let set: Value = std::fs::read(dir.join("notify.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    set["phone"][kind.id()].as_bool() != Some(false) && !is_quiet(&set["quiet"], now, minute_of_day())
}

/// The same rule as isQuiet in noticesCore.ts and the hook (tests/notices-cases.json checks all three).
fn is_quiet(q: &Value, now: i64, minute: u32) -> bool {
    const HOUR: i64 = 3_600_000;
    let until = q["until"].as_f64().map_or(0, |n| n as i64);
    if until > now && until - now <= HOUR {
        return true;
    }
    let at = |k: &str| {
        let (h, m) = q[k].as_str()?.split_once(':')?;
        Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?)
    };
    let (Some(true), Some(from), Some(to)) = (q["on"].as_bool(), at("from"), at("to")) else { return false };
    if from <= to { minute >= from && minute < to } else { minute >= from || minute < to }
}

#[cfg(windows)]
fn minute_of_day() -> u32 {
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    t.wHour as u32 * 60 + t.wMinute as u32
}

#[cfg(not(windows))]
fn minute_of_day() -> u32 {
    0
}

/// Codex asks something in this chat (codex_ask.rs).
#[cfg_attr(test, allow(unused_variables))]
pub fn codex_waiting(chat: &str, name: &str) {
    #[cfg(not(test))]
    if let Some(app) = APP.get() {
        crate::remote::alert(app, crate::remote::Alert { kind: PhoneKind::CodexWaiting, chat: chat.into(), name: name.into() });
    }
}

/// A Codex turn ended by itself.
#[cfg_attr(test, allow(unused_variables))]
pub fn codex_done(done: CodexDone) {
    #[cfg(not(test))]
    if let Some(app) = APP.get() {
        crate::remote::alert(app, crate::remote::Alert { kind: PhoneKind::CodexDone, chat: done.id.clone(), name: done.name.clone() });
        let _ = tauri::Emitter::emit(app, "hangar://codex-done", done);
    }
}

/// Text for XML: escaped, on one line, without what XML or a reader can't show, and not too long.
fn plain(s: &str, max: usize) -> String {
    let clean: String = s.chars().map(|c| if c.is_control() || crew::hidden(c) || matches!(c, '\u{fffe}' | '\u{ffff}') { ' ' } else { c }).collect();
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = if line.chars().count() > max { line.chars().take(max - 1).chain(['…']).collect() } else { line };
    short.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Silent: the page plays the sound. A click opens hangar://notice/<id>.
fn toast_xml(id: &str, title: &str, text: &str, source: &str) -> String {
    format!(
        "<toast activationType=\"protocol\" launch=\"hangar://notice/{id}\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text><text placement=\"attribution\">{}</text></binding></visual><audio silent=\"true\"/></toast>",
        plain(title, 90),
        plain(text, 180),
        plain(source, 60),
    )
}

fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[tauri::command]
pub async fn notice_popup(id: String, title: String, text: String, source: String) -> Result<(), String> {
    if !valid(&id) {
        return Err("Not a notification.".into());
    }
    let xml = toast_xml(&id, &title, &text, &source);
    tauri::async_runtime::spawn_blocking(move || show(&id, &xml)).await.map_err(|e| e.to_string())?
}

#[cfg(windows)]
fn show(id: &str, xml: &str) -> Result<(), String> {
    use windows::{
        core::HSTRING,
        Data::Xml::Dom::XmlDocument,
        UI::Notifications::{ToastNotification, ToastNotificationManager},
    };
    (|| -> windows::core::Result<()> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        toast.SetTag(&HSTRING::from(id))?;
        toast.SetGroup(&HSTRING::from("hangar"))?;
        // The name the hook's notifications use too (sessions::register_protocol).
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("Hangar.App"))?.Show(&toast)
    })()
    .map_err(|e| format!("Windows didn't show the notification: {e}"))
}

#[cfg(not(windows))]
fn show(_: &str, _: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_friend_writes_stays_text() {
        let xml = toast_xml("a1-b2", "Sam\"><action/>", "</text>\u{0}\u{202e}a\n\nb & c", "Crew messages");
        assert!(xml.contains("<text>Sam&quot;&gt;&lt;action/&gt;</text><text>&lt;/text&gt; a b &amp; c</text>"), "{xml}");
        assert!(xml.contains("launch=\"hangar://notice/a1-b2\""));
        assert!(xml.contains("<audio silent=\"true\"/>"), "the page plays the sound, Windows doesn't");
    }

    #[test]
    fn phones_are_quiet_when_the_pc_is() {
        let file: Value = serde_json::from_str(include_str!("../../tests/notices-cases.json")).unwrap();
        let now = 1_900_000_000_000;
        let mut quiet = 0;
        for c in file["cases"].as_array().unwrap() {
            let (h, m) = c["clock"].as_str().unwrap_or("12:00").split_once(':').unwrap();
            let mut q = c["quiet"].clone();
            if let Some(rest) = c["rest"].as_i64() {
                q["until"] = (now + rest).into();
            }
            let got = is_quiet(&q, now, h.parse::<u32>().unwrap() * 60 + m.parse::<u32>().unwrap());
            // In these cases the Windows notification only goes missing when it was switched off or it is quiet.
            assert_eq!(got, c["popup"] == false && c["set"]["popup"] != false, "{}", c["name"]);
            quiet += u32::from(got);
        }
        assert!(quiet >= 4);
    }

    #[test]
    fn long_text_is_cut_before_it_is_escaped() {
        assert_eq!(plain(&"&".repeat(200), 3), "&amp;&amp;…");
        assert_eq!(plain("short", 90), "short");
    }

    #[test]
    fn only_ids_hangar_made() {
        assert!(valid("0b6f6f1e-1111-4222-8333-444455556666"));
        for bad in ["", "a\"b", "../x", "a b"] {
            assert!(!valid(bad), "{bad:?}");
        }
    }

    /// Windows itself reads the XML; nothing is shown.
    #[cfg(windows)]
    #[test]
    fn windows_can_read_it() {
        let doc = windows::Data::Xml::Dom::XmlDocument::new().unwrap();
        doc.LoadXml(&windows::core::HSTRING::from(toast_xml("a", "<Notes>", "done ✓ & \u{1}", "Codex finished"))).unwrap();
    }
}
