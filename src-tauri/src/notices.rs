//! The PC's side of the Notifications page (src/lib/notices.ts): tells the page that a Codex turn
//! ended, and shows a Windows notification when the page decided on one. Claude Code's replies and
//! waits don't come through here: hooks/hangar_notify.py announces those, also while Hangar is closed.

use serde::Serialize;
use std::sync::OnceLock;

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

/// A Codex turn ended by itself.
#[cfg_attr(test, allow(unused_variables))]
pub fn codex_done(done: CodexDone) {
    #[cfg(not(test))]
    if let Some(app) = APP.get() {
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
