//! Push-to-talk button: ONE key or mouse button (a mouse thumb button, F13 from a G-key,
//! Pause, Right Ctrl...) that works like the talk hotkey, held or tapped.
//!
//! Chords like Ctrl+Alt+Space go through RegisterHotKey (voice.rs). A single button can't:
//! RegisterHotKey only sees the keyboard, and a bare key there stops working while Shift or
//! Ctrl is down (holding Shift to run in a game). So this module installs Windows low-level
//! keyboard and mouse hooks on their own thread, but ONLY while a button is set. The hook
//! eats that one button (no other app sees it) and turns its down/up into
//! `voice::on_hotkey` Pressed/Released, whatever modifiers are held. Key repeat while held is
//! ignored by on_hotkey (`held`).
//!
//! "Set button" in Settings arms a capture: the next key or mouse button pressed (not Esc,
//! not the left or right click) becomes its name, and is eaten so it doesn't fire in Hangar.
//!
//! Hook callbacks must return within the LowLevelHooksTimeout or Windows drops the hook, so
//! they only compare numbers and hand events to a worker thread over a channel.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tauri::AppHandle;
#[cfg(not(test))]
use tauri_plugin_global_shortcut::ShortcutState;

/// A button as the hook sees it: keyboard virtual-key code or a mouse button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Key(u32),
    Mouse(MouseBtn),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MouseBtn {
    Middle,
    X1,
    X2,
}

/// Names shown in Settings and stored in voice.json, by virtual-key code.
const KEY_NAMES: &[(u32, &str)] = &[
    (0x08, "Backspace"), (0x09, "Tab"), (0x0D, "Enter"), (0x13, "Pause"), (0x14, "CapsLock"),
    (0x20, "Space"), (0x21, "PageUp"), (0x22, "PageDown"), (0x23, "End"), (0x24, "Home"),
    (0x25, "Left"), (0x26, "Up"), (0x27, "Right"), (0x28, "Down"), (0x2C, "PrintScreen"),
    (0x2D, "Insert"), (0x2E, "Delete"),
    (0x60, "Numpad0"), (0x61, "Numpad1"), (0x62, "Numpad2"), (0x63, "Numpad3"), (0x64, "Numpad4"),
    (0x65, "Numpad5"), (0x66, "Numpad6"), (0x67, "Numpad7"), (0x68, "Numpad8"), (0x69, "Numpad9"),
    (0x6A, "NumpadMultiply"), (0x6B, "NumpadAdd"), (0x6D, "NumpadSubtract"), (0x6E, "NumpadDecimal"),
    (0x6F, "NumpadDivide"), (0x90, "NumLock"), (0x91, "ScrollLock"),
    (0xA0, "LeftShift"), (0xA1, "RightShift"), (0xA2, "LeftCtrl"), (0xA3, "RightCtrl"),
    (0xA4, "LeftAlt"), (0xA5, "RightAlt"), (0x5B, "LeftWin"), (0x5C, "RightWin"), (0x5D, "Menu"),
    (0xBA, "Semicolon"), (0xBB, "Equal"), (0xBC, "Comma"), (0xBD, "Minus"), (0xBE, "Period"),
    (0xBF, "Slash"), (0xC0, "Backquote"), (0xDB, "BracketLeft"), (0xDC, "Backslash"),
    (0xDD, "BracketRight"), (0xDE, "Quote"),
    (0xAD, "VolumeMute"), (0xB3, "MediaPlayPause"), (0xB2, "MediaStop"), (0xB0, "MediaNext"), (0xB1, "MediaPrev"),
];

const MOUSE_NAMES: &[(MouseBtn, &str)] = &[(MouseBtn::Middle, "MouseMiddle"), (MouseBtn::X1, "Mouse4"), (MouseBtn::X2, "Mouse5")];

pub fn name_of(b: Button) -> String {
    match b {
        Button::Mouse(m) => MOUSE_NAMES.iter().find(|(x, _)| *x == m).map(|(_, n)| n.to_string()).unwrap_or_default(),
        Button::Key(vk) => {
            if let Some((_, n)) = KEY_NAMES.iter().find(|(v, _)| *v == vk) {
                return n.to_string();
            }
            match vk {
                0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).map(String::from).unwrap_or_default(),
                0x70..=0x87 => format!("F{}", vk - 0x6F), // F1..F24
                _ => format!("Key{vk}"),
            }
        }
    }
}

pub fn parse(name: &str) -> Option<Button> {
    let n = name.trim();
    if n.is_empty() {
        return None;
    }
    let lower = n.to_ascii_lowercase();
    if let Some((m, _)) = MOUSE_NAMES.iter().find(|(_, s)| s.eq_ignore_ascii_case(n)) {
        return Some(Button::Mouse(*m));
    }
    if let Some((vk, _)) = KEY_NAMES.iter().find(|(_, s)| s.eq_ignore_ascii_case(n)) {
        return Some(Button::Key(*vk));
    }
    if let Some(num) = lower.strip_prefix('f').and_then(|d| d.parse::<u32>().ok()) {
        return (1..=24).contains(&num).then_some(Button::Key(0x6F + num));
    }
    if let Some(vk) = lower.strip_prefix("key").and_then(|d| d.parse::<u32>().ok()) {
        return (1..=0xFE).contains(&vk).then_some(Button::Key(vk));
    }
    let mut ch = n.chars();
    match (ch.next(), ch.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(Button::Key(c.to_ascii_uppercase() as u32)),
        _ => None,
    }
}

/// A button that is a poor push-to-talk because other apps or typing need it.
pub fn warning_for(b: Button) -> Option<&'static str> {
    match b {
        Button::Key(0x30..=0x39 | 0x41..=0x5A | 0x20 | 0x0D | 0x09 | 0x08) => {
            Some("Hangar eats this key while it's the talk button, so you can't type it anywhere. A mouse thumb button, F13-F24 or Pause works better.")
        }
        Button::Key(0xA0..=0xA5 | 0x5B | 0x5C) => Some("Hangar eats this key while it's the talk button, so it stops working as a modifier."),
        _ => None,
    }
}

// ------------------------------------------------------------------ hook state

enum Ev {
    Down,
    Up,
    Captured(Button),
}

static APP: OnceLock<AppHandle> = OnceLock::new();
static TX: OnceLock<Mutex<Sender<Ev>>> = OnceLock::new();
/// Bound button, encoded: 0 = none, 1..=255 = virtual key, 0x1000 + n = mouse button n.
static BOUND: AtomicU32 = AtomicU32::new(0);
static CAPTURING: AtomicBool = AtomicBool::new(false);
/// Down seen for the bound button (so an Up without a Down, e.g. bound while held, is ignored).
static DOWN: AtomicBool = AtomicBool::new(false);
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
static CAPTURE_WAIT: Mutex<Option<Sender<Button>>> = Mutex::new(None);
/// Tests: receives each press (true) and release (false) instead of the voice code.
#[cfg(test)]
static OBSERVER: Mutex<Option<Sender<bool>>> = Mutex::new(None);

fn encode(b: Option<Button>) -> u32 {
    match b {
        None => 0,
        Some(Button::Key(vk)) => vk & 0xFF,
        Some(Button::Mouse(MouseBtn::Middle)) => 0x1001,
        Some(Button::Mouse(MouseBtn::X1)) => 0x1002,
        Some(Button::Mouse(MouseBtn::X2)) => 0x1003,
    }
}

fn send(ev: Ev) {
    if let Some(tx) = TX.get() {
        let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(ev);
    }
}

/// Sets (or clears) the push-to-talk button and starts or stops the hooks to match.
pub fn set(app: &AppHandle, button: Option<Button>) {
    let _ = APP.set(app.clone());
    BOUND.store(encode(button), Ordering::SeqCst);
    DOWN.store(false, Ordering::SeqCst);
    if button.is_some() {
        ensure_running();
    } else if !CAPTURING.load(Ordering::SeqCst) {
        stop();
    }
}

/// Waits for the next key or mouse button (Esc or the timeout = None).
pub async fn capture(app: &AppHandle, timeout: Duration) -> Option<Button> {
    let _ = APP.set(app.clone());
    let (tx, rx) = channel();
    *CAPTURE_WAIT.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    CAPTURING.store(true, Ordering::SeqCst);
    ensure_running();
    let got = tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(timeout).ok()).await.ok().flatten();
    CAPTURING.store(false, Ordering::SeqCst);
    *CAPTURE_WAIT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if BOUND.load(Ordering::SeqCst) == 0 {
        stop();
    }
    got.filter(|b| *b != Button::Key(0x1B))
}

#[cfg(windows)]
fn ensure_running() {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, MSG, WH_KEYBOARD_LL, WH_MOUSE_LL,
    };

    if HOOK_THREAD.load(Ordering::SeqCst) != 0 {
        return;
    }
    TX.get_or_init(|| {
        let (tx, rx) = channel::<Ev>();
        // Worker: everything slow (locks, spawning, the HUD) happens here, off the hook.
        std::thread::Builder::new()
            .name("ptt-worker".into())
            .spawn(move || {
                for ev in rx {
                    match ev {
                        Ev::Down | Ev::Up => {
                            // Tests get the events instead: linking the voice code into the
                            // test exe pulls in a dialog import it can't load.
                            #[cfg(test)]
                            if let Some(o) = OBSERVER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                                let _ = o.send(matches!(ev, Ev::Down));
                            }
                            #[cfg(not(test))]
                            if let Some(app) = APP.get() {
                                let st = if matches!(ev, Ev::Down) { ShortcutState::Pressed } else { ShortcutState::Released };
                                crate::voice::on_hotkey(app, st);
                            }
                        }
                        Ev::Captured(b) => {
                            if let Some(tx) = CAPTURE_WAIT.lock().unwrap_or_else(|e| e.into_inner()).take() {
                                let _ = tx.send(b);
                            }
                        }
                    }
                }
            })
            .ok();
        Mutex::new(tx)
    });
    let (ready_tx, ready_rx) = channel::<u32>();
    let spawned = std::thread::Builder::new().name("ptt-hook".into()).spawn(move || unsafe {
        let hmod = GetModuleHandleW(std::ptr::null());
        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), hmod, 0);
        let ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hmod, 0);
        if kb.is_null() || ms.is_null() {
            eprintln!("ptt: couldn't install the input hooks");
            if !kb.is_null() {
                UnhookWindowsHookEx(kb);
            }
            if !ms.is_null() {
                UnhookWindowsHookEx(ms);
            }
            let _ = ready_tx.send(0);
            return;
        }
        let tid = GetCurrentThreadId();
        HOOK_THREAD.store(tid, Ordering::SeqCst);
        let _ = ready_tx.send(tid);
        let mut msg: MSG = std::mem::zeroed();
        // WM_QUIT (from stop()) ends the loop; hooks are called while this thread pumps.
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        UnhookWindowsHookEx(kb);
        UnhookWindowsHookEx(ms);
        let _ = HOOK_THREAD.compare_exchange(tid, 0, Ordering::SeqCst, Ordering::SeqCst);
    });
    if spawned.is_ok() {
        let _ = ready_rx.recv_timeout(Duration::from_secs(2));
    }
}

#[cfg(windows)]
fn stop() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
    let tid = HOOK_THREAD.swap(0, Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            PostThreadMessageW(tid, WM_QUIT, 0, 0);
        }
    }
}

#[cfg(not(windows))]
fn ensure_running() {}
#[cfg(not(windows))]
fn stop() {}

/// What the hook does with one event: true = eat it.
fn handle(b: Button, down: bool) -> bool {
    if CAPTURING.load(Ordering::SeqCst) {
        if down {
            send(Ev::Captured(b));
            CAPTURING.store(false, Ordering::SeqCst);
        }
        return true; // its up arrives after capture ended; see the DOWN check below
    }
    if encode(Some(b)) != BOUND.load(Ordering::SeqCst) {
        return false;
    }
    if down {
        DOWN.store(true, Ordering::SeqCst);
        send(Ev::Down);
    } else if DOWN.swap(false, Ordering::SeqCst) {
        send(Ev::Up);
    }
    true
}

#[cfg(windows)]
unsafe extern "system" fn kb_proc(code: i32, wparam: usize, lparam: isize) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP};
    if code == HC_ACTION as i32 && lparam != 0 {
        let k = &*(lparam as *const KBDLLHOOKSTRUCT);
        let down = matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let up = matches!(wparam as u32, WM_KEYUP | WM_SYSKEYUP);
        if (down || up) && handle(Button::Key(k.vkCode), down) {
            return 1;
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

#[cfg(windows)]
unsafe extern "system" fn mouse_proc(code: i32, wparam: usize, lparam: isize) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HC_ACTION, MSLLHOOKSTRUCT, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
    };
    if code == HC_ACTION as i32 && lparam != 0 {
        let m = &*(lparam as *const MSLLHOOKSTRUCT);
        let msg = wparam as u32;
        let btn = match msg {
            WM_MBUTTONDOWN | WM_MBUTTONUP => Some(MouseBtn::Middle),
            WM_XBUTTONDOWN | WM_XBUTTONUP => match (m.mouseData >> 16) & 0xFFFF {
                1 => Some(MouseBtn::X1),
                2 => Some(MouseBtn::X2),
                _ => None,
            },
            _ => None, // left/right clicks, moves and wheels are never touched
        };
        if let Some(b) = btn {
            let down = matches!(msg, WM_MBUTTONDOWN | WM_XBUTTONDOWN);
            if handle(Button::Mouse(b), down) {
                return 1;
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for n in ["Mouse4", "Mouse5", "MouseMiddle", "F13", "F24", "Pause", "ScrollLock", "RightCtrl", "Numpad0", "Backquote", "K", "7"] {
            let b = parse(n).unwrap_or_else(|| panic!("{n} didn't parse"));
            assert_eq!(name_of(b), n);
        }
        assert_eq!(parse("f13"), Some(Button::Key(0x7C)));
        assert_eq!(parse("mouse4"), Some(Button::Mouse(MouseBtn::X1)));
        assert_eq!(name_of(Button::Key(0xE9)), "Key233");
        assert_eq!(parse("Key233"), Some(Button::Key(0xE9)));
        assert_eq!(parse(""), None);
        assert_eq!(parse("Ctrl+Alt+Space"), None);
        assert_eq!(parse("F25"), None);
    }

    #[test]
    fn letters_warn_thumb_buttons_dont() {
        assert!(warning_for(parse("K").unwrap()).is_some());
        assert!(warning_for(parse("RightCtrl").unwrap()).is_some());
        assert!(warning_for(parse("Mouse4").unwrap()).is_none());
        assert!(warning_for(parse("F13").unwrap()).is_none());
    }

    /// Real hooks + injected F24 (no app uses F24, and the hook eats it anyway).
    /// `cargo test --lib ptt::tests::hook_live -- --ignored`
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn hook_live() {
        // Declared here: turning on windows-sys's KeyboardAndMouse feature breaks the test exe
        // (STATUS_ENTRYPOINT_NOT_FOUND via feature unification).
        #[repr(C)]
        struct KeyInput {
            kind: u32,
            _p0: u32, // the union inside INPUT is 8-aligned
            vk: u16,
            scan: u16,
            flags: u32,
            time: u32,
            _p1: u32,
            extra: usize,
            _pad: [u8; 8], // INPUT is the size of its largest member, MOUSEINPUT (40 bytes)
        }
        #[link(name = "user32")]
        extern "system" {
            fn SendInput(n: u32, inputs: *const KeyInput, size: i32) -> u32;
        }
        let key = |up: bool| unsafe {
            let i = KeyInput { kind: 1, _p0: 0, vk: 0x87, scan: 0, flags: if up { 2 } else { 0 }, time: 0, _p1: 0, extra: 0, _pad: [0; 8] };
            assert_eq!(SendInput(1, &i, std::mem::size_of::<KeyInput>() as i32), 1, "SendInput failed");
        };
        let (tx, rx) = channel();
        *OBSERVER.lock().unwrap() = Some(tx);
        BOUND.store(encode(parse("F24")), Ordering::SeqCst);
        ensure_running();
        assert_ne!(HOOK_THREAD.load(Ordering::SeqCst), 0, "hooks didn't install");
        key(false);
        key(false); // key repeat: a second down while held
        key(true);
        let wait = Duration::from_secs(2);
        assert_eq!(rx.recv_timeout(wait), Ok(true));
        assert_eq!(rx.recv_timeout(wait), Ok(true));
        assert_eq!(rx.recv_timeout(wait), Ok(false));
        // Another key passes through untouched.
        BOUND.store(encode(parse("F23")), Ordering::SeqCst);
        key(false);
        key(true);
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
        stop();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(HOOK_THREAD.load(Ordering::SeqCst), 0, "hook thread didn't stop");
    }

    #[test]
    fn encode_is_distinct() {
        let all = [None, Some(Button::Key(0x7C)), Some(Button::Mouse(MouseBtn::Middle)), Some(Button::Mouse(MouseBtn::X1)), Some(Button::Mouse(MouseBtn::X2))];
        let codes: std::collections::HashSet<u32> = all.iter().map(|b| encode(*b)).collect();
        assert_eq!(codes.len(), all.len());
    }
}
