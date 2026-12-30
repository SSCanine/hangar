//! Sessions panel: a global key (off until you pick one in Settings) opens a small window over
//! whatever you are doing, listing your recent Claude Code sessions. 1-9 or the arrows pick
//! one, type to reply, R reads its last answer aloud, Esc hands focus straight back to the app
//! you were in. It takes focus while open because it needs the keyboard; it closes itself when
//! you click away or after a message is sent.

use crate::recent::{self, Candidate};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

pub const PANEL: &str = "sessions-panel";
const W: f64 = 760.0;
const H: f64 = 560.0;
/// How many sessions the panel shows: one per digit key.
const ROWS: usize = 9;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PanelSettings {
    /// Accelerator text, e.g. "Ctrl+Alt+S". Empty = the panel is off.
    pub hotkey: String,
}

#[derive(Default)]
struct Inner {
    settings: PanelSettings,
    /// The settings file was in use at the start and hasn't been read yet: nothing is saved over it.
    unread: bool,
    /// The key Windows gave us, so a change can hand exactly that one back.
    registered: Option<Shortcut>,
    /// Last registration problem, shown in Settings.
    error: Option<String>,
    /// The window that had focus before the panel opened, as a raw HWND. Some = the panel is open.
    prev: Option<isize>,
}

#[derive(Default)]
pub struct PanelState(Mutex<Inner>);

fn with<T>(app: &AppHandle, f: impl FnOnce(&mut Inner) -> T) -> T {
    let s = app.state::<PanelState>();
    let mut g = s.0.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g)
}

// ------------------------------------------------------------------ settings

fn settings_path(app: &AppHandle) -> PathBuf {
    app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("hangar")).join("sessions-panel.json")
}

const IN_USE: &str = "Hangar couldn't read the saved Sessions panel settings yet, because another program is using the file. It keeps trying: open this page again in a moment.";

/// The saved settings, or the defaults when there are none. An error when the file is in use: that
/// says nothing about what is in it.
fn load_settings(path: &std::path::Path) -> Result<PanelSettings, String> {
    Ok(crate::fsx::read_json(path)?.unwrap_or_default())
}

/// Trims the key and checks it is one the shortcut plugin understands. Empty stays empty (off).
pub fn clean_hotkey(text: &str) -> Result<String, String> {
    let key = text.trim().to_string();
    if key.is_empty() {
        return Ok(key);
    }
    key.parse::<Shortcut>().map_err(|e| format!("Hangar can't use \"{key}\" as a key: {e}"))?;
    // A bare letter or digit would be taken away from every other app.
    if !key.contains('+') && !is_function_key(&key) {
        return Err(format!("\"{key}\" needs Ctrl, Alt or Shift with it (or use a function key)"));
    }
    Ok(key)
}

fn is_function_key(key: &str) -> bool {
    let k = key.trim().to_ascii_uppercase();
    k.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)))
}

#[derive(Serialize)]
pub struct PanelStatus {
    settings: PanelSettings,
    error: Option<String>,
}

#[tauri::command]
pub fn panel_settings_get(app: AppHandle) -> PanelStatus {
    with(&app, |i| PanelStatus { settings: i.settings.clone(), error: i.error.clone() })
}

/// Async on purpose: it may make the panel's window, which must not happen inside a plain
/// (main-thread) command on Windows.
#[tauri::command]
pub async fn panel_settings_set(app: AppHandle, settings: PanelSettings) -> Result<PanelStatus, String> {
    let s = PanelSettings { hotkey: clean_hotkey(&settings.hotkey)? };
    let path = settings_path(&app);
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if with(&app, |i| i.unread) {
        return Err(IN_USE.into());
    }
    crate::fsx::write_atomic(&path, serde_json::to_string_pretty(&s).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())?;
    let on = !s.hotkey.is_empty();
    with(&app, |i| i.settings = s);
    if on {
        ensure_window(&app);
    }
    apply_hotkey(&app);
    Ok(panel_settings_get(app))
}

/// (Re)registers the panel key from the settings. Only this module's own key is touched.
fn apply_hotkey(app: &AppHandle) {
    let gs = app.global_shortcut();
    let (key, old) = with(app, |i| (i.settings.hotkey.clone(), i.registered.take()));
    if let Some(old) = old {
        let _ = gs.unregister(old);
    }
    let mut registered = None;
    let error = if key.is_empty() {
        None
    } else {
        match key.parse::<Shortcut>() {
            Err(e) => Some(format!("\"{key}\" isn't a key Hangar understands: {e}")),
            Ok(sc) => match gs.register(sc) {
                Ok(()) => {
                    registered = Some(sc);
                    None
                }
                Err(e) => Some(format!("Couldn't take {key}: another app may already use it ({e})")),
            },
        }
    };
    if let Some(e) = &error {
        eprintln!("sessions panel: {e}");
    }
    with(app, |i| {
        i.registered = registered;
        i.error = error;
    });
}

/// Called from lib.rs setup: loads the settings and, only when a key is set, makes the hidden
/// window and takes the key. (`PanelState` itself is managed on the builder, so a command that
/// arrives before setup has finished still finds it.)
pub fn init(app: &AppHandle) {
    let path = settings_path(app);
    match load_settings(&path) {
        Ok(s) => start(app, s),
        Err(e) => {
            eprintln!("panel settings: {e}");
            with(app, |i| (i.unread, i.error) = (true, Some(IN_USE.into())));
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    if let Ok(s) = load_settings(&path) {
                        with(&app, |i| (i.unread, i.error) = (false, None));
                        return start(&app, s);
                    }
                }
            });
        }
    }
}

fn start(app: &AppHandle, settings: PanelSettings) {
    let on = !settings.hotkey.is_empty();
    with(app, |i| i.settings = settings);
    if on {
        ensure_window(app);
        apply_hotkey(app);
    }
}

/// The shortcut plugin's handler. Returns true when the key was the panel's.
pub fn on_shortcut(app: &AppHandle, shortcut: &Shortcut, state: ShortcutState) -> bool {
    let ours = with(app, |i| i.registered.is_some_and(|r| r.id() == shortcut.id()));
    if ours && state == ShortcutState::Pressed {
        toggle(app);
    }
    ours
}

// ------------------------------------------------------------------ the window

/// Makes the panel's hidden window if it isn't there yet. Only called once a key is set, so
/// nothing extra runs while the panel is off. Call it from setup or an async command, never
/// from the key's handler: making a window inside a main-thread handler can hang on Windows.
fn ensure_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(w) = app.get_webview_window(PANEL) {
        return Some(w);
    }
    let w = tauri::WebviewWindowBuilder::new(app, PANEL, tauri::WebviewUrl::App("index.html".into()))
        .title("Hangar sessions")
        .inner_size(W, H)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .visible(false)
        .focused(false)
        .build()
        .map_err(|e| eprintln!("sessions panel: window: {e}"))
        .ok()?;
    let app2 = app.clone();
    w.on_window_event(move |e| {
        // Clicked back into the other app (or anywhere else): get out of the way.
        if let tauri::WindowEvent::Focused(false) = e {
            if is_open(&app2) {
                hide(&app2, false);
            }
        }
    });
    Some(w)
}

fn is_open(app: &AppHandle) -> bool {
    with(app, |i| i.prev.is_some())
}

pub fn toggle(app: &AppHandle) {
    if is_open(app) {
        close(app);
    } else {
        open(app);
    }
}

fn open(app: &AppHandle) {
    let Some(w) = app.get_webview_window(PANEL) else { return };
    #[cfg(windows)]
    {
        let prev = win::foreground();
        with(app, |i| i.prev = Some(prev));
        // Middle of the screen the focused app is on.
        if let Some((x, y)) = win::center_of(prev) {
            if let Ok(Some(m)) = app.monitor_from_point(x, y) {
                let s = m.scale_factor();
                let (ww, wh) = (W * s, H * s);
                let px = m.position().x as f64 + (m.size().width as f64 - ww) / 2.0;
                let py = m.position().y as f64 + (m.size().height as f64 - wh) / 2.0;
                let _ = w.set_size(tauri::PhysicalSize::new(ww as u32, wh as u32));
                let _ = w.set_position(tauri::PhysicalPosition::new(px as i32, py as i32));
            }
        }
    }
    #[cfg(not(windows))]
    with(app, |i| i.prev = Some(0));
    let _ = w.show();
    let _ = w.set_focus();
    let _ = app.emit_to(PANEL, "panel://open", json!({}));
}

/// Hides the panel and gives focus back to the app you were in.
pub fn close(app: &AppHandle) {
    hide(app, true);
}

fn hide(app: &AppHandle, give_back: bool) {
    let prev = with(app, |i| i.prev.take());
    if let Some(w) = app.get_webview_window(PANEL) {
        let _ = w.hide();
    }
    #[cfg(windows)]
    if give_back {
        if let Some(h) = prev.filter(|h| *h != 0) {
            win::focus(h);
        }
    }
    let _ = (give_back, prev);
}

// ------------------------------------------------------------------ commands

#[tauri::command]
pub async fn panel_sessions(app: AppHandle) -> Vec<Candidate> {
    let mut c = recent::gather(&app, 14).await;
    c.truncate(ROWS);
    c
}

#[tauri::command]
pub fn panel_close(app: AppHandle) {
    close(&app);
}

/// The job id to send to: Claude Code's, or the session id when it forgot the job.
fn target(session: &Candidate) -> (String, String) {
    let id = if session.id.is_empty() { session.session_id.clone() } else { session.id.clone() };
    let name = if session.title.is_empty() { session.project.clone() } else { session.title.clone() };
    (id, name)
}

/// Sends a typed reply from the panel.
#[tauri::command]
pub async fn panel_send(app: AppHandle, session: Candidate, text: String) -> Result<String, String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("Type a message first".into());
    }
    let (id, name) = target(&session);
    let (sid, cwd) = (session.session_id.clone(), session.cwd.clone());
    let _ = app.emit_to("main", "hangar://wrote-to", serde_json::json!({"id": id, "session_id": sid}));
    let sent = tauri::async_runtime::spawn_blocking(move || crate::chats::send_blocking(&id, &sid, &cwd, &name, &text))
        .await
        .map_err(|e| e.to_string())??;
    Ok(if sent.queued() { "Queued: Claude is mid-task".into() } else { "Sent".into() })
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowRect, IsWindow, SetForegroundWindow};

    pub fn foreground() -> isize {
        // SAFETY: no arguments; returns a window handle or null.
        unsafe { GetForegroundWindow() as isize }
    }

    pub fn center_of(h: isize) -> Option<(f64, f64)> {
        if h == 0 {
            return None;
        }
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: `r` is a valid RECT to write to; a stale handle just makes the call fail.
        unsafe { (GetWindowRect(h as _, &mut r) != 0).then(|| (((r.left + r.right) / 2) as f64, ((r.top + r.bottom) / 2) as f64)) }
    }

    pub fn focus(h: isize) {
        // SAFETY: the handle is checked with IsWindow first; both calls fail safely on a bad one.
        unsafe {
            if IsWindow(h as _) != 0 {
                SetForegroundWindow(h as _);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_settings(text: &str) -> PanelSettings {
        let d = std::env::temp_dir().join(format!("hangar-panel-{}-{}", std::process::id(), text.len()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("s.json"), text).unwrap();
        let s = load_settings(&d.join("s.json")).unwrap();
        let _ = std::fs::remove_dir_all(&d);
        s
    }

    #[cfg(windows)]
    #[test]
    fn a_settings_file_in_use_is_not_an_empty_one() {
        use std::os::windows::fs::OpenOptionsExt;
        let p = std::env::temp_dir().join(format!("hangar-panel-held-{}.json", std::process::id()));
        assert_eq!(load_settings(&p).unwrap(), PanelSettings::default(), "none saved yet");
        std::fs::write(&p, r#"{"hotkey":"Ctrl+Alt+K"}"#).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        assert!(load_settings(&p).is_err());
        drop(held);
        assert_eq!(load_settings(&p).unwrap().hotkey, "Ctrl+Alt+K");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn off_by_default_and_old_files_still_load() {
        assert_eq!(PanelSettings::default().hotkey, "");
        assert_eq!(parse_settings(""), PanelSettings::default());
        assert_eq!(parse_settings("not json"), PanelSettings::default());
        assert_eq!(parse_settings(r#"{"other":1}"#), PanelSettings::default());
        assert_eq!(parse_settings(r#"{"hotkey":"Ctrl+Alt+S"}"#).hotkey, "Ctrl+Alt+S");
    }

    #[test]
    fn keys_are_checked_before_they_are_saved() {
        assert_eq!(clean_hotkey("").unwrap(), "");
        assert_eq!(clean_hotkey("   ").unwrap(), "");
        assert_eq!(clean_hotkey(" Ctrl+Alt+S ").unwrap(), "Ctrl+Alt+S");
        assert_eq!(clean_hotkey("Ctrl+Shift+S").unwrap(), "Ctrl+Shift+S");
        assert_eq!(clean_hotkey("F9").unwrap(), "F9");
        assert!(clean_hotkey("Ctrl+Alt+Nope").is_err());
        // A bare letter would stop that letter from working anywhere else.
        assert!(clean_hotkey("S").is_err());
        assert!(clean_hotkey("5").is_err());
    }

    #[test]
    fn sends_to_the_job_or_falls_back_to_the_session() {
        let c = Candidate { session_id: "sid".into(), id: "job".into(), project: "shop".into(), title: "coupon flow".into(), ..Default::default() };
        assert_eq!(target(&c), ("job".to_string(), "coupon flow".to_string()));
        let c = Candidate { session_id: "sid".into(), project: "shop".into(), ..Default::default() };
        assert_eq!(target(&c), ("sid".to_string(), "shop".to_string()));
    }
}
