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
//! not the left or right click) becomes its name, caught as it goes down (holding it is fine).
//! A modifier waits a moment in case another key follows (combo.rs `SinglePick`).
//!
//! "Learn" on the main hotkey arms a chord capture the same way: every key goes to
//! combo.rs `Learner` until the combo is let go or held steady. While either capture runs the
//! hook eats the keys, so Hangar's own hotkey, another app's hotkey, the Start menu and the
//! webview never see them. A key whose press was eaten also has its release eaten, even after
//! the capture ended, so nothing gets a stray release (a lone Win or Alt up, or a mouse
//! back-button up that would navigate the webview).
//!
//! Hook callbacks must return within the LowLevelHooksTimeout or Windows drops the hook, so
//! they only compare numbers and hand events to a worker thread over a channel.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::combo::{self, Learned, Learner, Pick, SinglePick, Step};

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
    /// A press or release grabbed during a capture.
    Grab(Button, bool),
}

/// What a waiting capture receives.
enum GrabMsg {
    Press(Button, bool),
    Cancel,
}

const MODE_OFF: u8 = 0;
/// "Set button": one key or mouse button.
const MODE_SINGLE: u8 = 1;
/// "Learn": a keyboard chord (mouse buttons pass through).
const MODE_CHORD: u8 = 2;

static APP: OnceLock<AppHandle> = OnceLock::new();
static TX: OnceLock<Mutex<Sender<Ev>>> = OnceLock::new();
/// Bound button, encoded: 0 = none, 1..=255 = virtual key, 0x1000 + n = mouse button n.
static BOUND: AtomicU32 = AtomicU32::new(0);
static MODE: AtomicU8 = AtomicU8::new(MODE_OFF);
/// Buttons whose press the hook ate during a capture: their release is eaten too.
static EATEN: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
/// Down seen for the bound button (so an Up without a Down, e.g. bound while held, is ignored).
static DOWN: AtomicBool = AtomicBool::new(false);
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
static GRAB_WAIT: Mutex<Option<Sender<GrabMsg>>> = Mutex::new(None);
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

fn eaten_mark(b: Button, on: bool) {
    let i = combo::bit_of(b);
    let m = 1u64 << (i % 64);
    if on {
        EATEN[i / 64].fetch_or(m, Ordering::SeqCst);
    } else {
        EATEN[i / 64].fetch_and(!m, Ordering::SeqCst);
    }
}

fn eaten_is(b: Button) -> bool {
    let i = combo::bit_of(b);
    EATEN[i / 64].load(Ordering::SeqCst) & (1u64 << (i % 64)) != 0
}

/// Clears the mark and says whether it was set.
fn eaten_take(b: Button) -> bool {
    let i = combo::bit_of(b);
    let m = 1u64 << (i % 64);
    EATEN[i / 64].fetch_and(!m, Ordering::SeqCst) & m != 0
}

fn eaten_any() -> bool {
    EATEN.iter().any(|w| w.load(Ordering::SeqCst) != 0)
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
    } else {
        stop_when_idle();
    }
}

/// Stops the hooks once nothing needs them: no button bound, no capture running, and every
/// eaten press has had its release eaten (or 10 s passed), so no stray release leaks out.
fn stop_when_idle() {
    let idle = || BOUND.load(Ordering::SeqCst) == 0 && MODE.load(Ordering::SeqCst) == MODE_OFF;
    if !idle() {
        return;
    }
    if !eaten_any() {
        stop();
        return;
    }
    std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(10);
        while eaten_any() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        if idle() {
            for w in &EATEN {
                w.store(0, Ordering::SeqCst);
            }
            stop();
        }
    });
}

/// How a capture ended without an answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    Cancelled,
    TimedOut,
    /// Another capture is already running.
    Busy,
    NoHook,
}

/// Runs one capture: the hook grabs input (per `mode`) and `step` sees every press, release
/// and tick (None) with the ms since the start, until it answers, Esc/cancel, or the timeout.
async fn grab<T: Send + 'static>(
    app: &AppHandle,
    mode: u8,
    timeout: Duration,
    mut step: impl FnMut(Option<(Button, bool)>, u64) -> Option<Result<T, Ended>> + Send + 'static,
) -> Result<T, Ended> {
    let _ = APP.set(app.clone());
    if MODE.compare_exchange(MODE_OFF, mode, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return Err(Ended::Busy);
    }
    let (tx, rx) = channel();
    *GRAB_WAIT.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    ensure_running();
    let res = if hooked() {
        tauri::async_runtime::spawn_blocking(move || {
            let t0 = Instant::now();
            loop {
                let now = t0.elapsed();
                if now >= timeout {
                    return Err(Ended::TimedOut);
                }
                let got = match rx.recv_timeout(Duration::from_millis(25)) {
                    Ok(GrabMsg::Cancel) | Err(RecvTimeoutError::Disconnected) => return Err(Ended::Cancelled),
                    Ok(GrabMsg::Press(b, down)) => step(Some((b, down)), t0.elapsed().as_millis() as u64),
                    Err(RecvTimeoutError::Timeout) => step(None, now.as_millis() as u64),
                };
                if let Some(r) = got {
                    return r;
                }
            }
        })
        .await
        .unwrap_or(Err(Ended::Cancelled))
    } else {
        Err(Ended::NoHook)
    };
    *GRAB_WAIT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    MODE.store(MODE_OFF, Ordering::SeqCst);
    stop_when_idle();
    res
}

/// Ends a running capture ("Learn" or "Set button") with no answer.
pub fn cancel() {
    if let Some(tx) = GRAB_WAIT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = tx.send(GrabMsg::Cancel);
    }
}

/// "Set button": the next key or mouse button, and whether a modifier was held with it.
/// Esc, cancel or the timeout = None.
pub async fn capture(app: &AppHandle, timeout: Duration) -> Option<(Button, bool)> {
    let mut pick = SinglePick::new();
    let got = grab(app, MODE_SINGLE, timeout, move |ev, now| {
        let p = match ev {
            Some((b, down)) => pick.press(b, down, now),
            None => pick.tick(now),
        };
        match p {
            Pick::Got(Button::Key(0x1B), _) => Some(Err(Ended::Cancelled)),
            Pick::Got(b, combo) => Some(Ok((b, combo))),
            Pick::Wait => None,
        }
    })
    .await;
    got.ok()
}

/// "Learn": the next key combo, as `combo::Learned`. `live` gets the label as keys go down
/// and up ("Ctrl + Alt + ...").
pub async fn learn(app: &AppHandle, timeout: Duration, mut live: impl FnMut(String) + Send + 'static) -> Result<Learned, Ended> {
    let mut l = Learner::new();
    grab(app, MODE_CHORD, timeout, move |ev, now| {
        let st = match ev {
            Some((Button::Key(vk), down)) => l.key(vk, down, now),
            Some(_) => Step::Nothing,
            None => l.tick(now),
        };
        match st {
            Step::Nothing => None,
            Step::Live(s) => {
                live(s);
                None
            }
            Step::Done(d) => Some(Ok(d)),
            Step::Cancel => Some(Err(Ended::Cancelled)),
        }
    })
    .await
}

fn hooked() -> bool {
    cfg!(not(windows)) || HOOK_THREAD.load(Ordering::SeqCst) != 0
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
                        Ev::Grab(b, down) => {
                            if let Some(tx) = GRAB_WAIT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                                let _ = tx.send(GrabMsg::Press(b, down));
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
    let mode = MODE.load(Ordering::SeqCst);
    if mode == MODE_SINGLE || (mode == MODE_CHORD && matches!(b, Button::Key(_))) {
        if down {
            eaten_mark(b, true);
        } else if !eaten_take(b) {
            return false; // let go of something pressed before the capture started
        }
        send(Ev::Grab(b, down));
        return true;
    }
    // A press a capture ate, still held: its repeats and its release are eaten too. (Should its
    // release ever get lost, the next press of that key is eaten and everything is normal again.)
    if down && eaten_is(b) {
        return true;
    } else if !down && eaten_take(b) {
        return true;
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

    /// The hook's eat-or-pass decisions during and after a capture (no real input involved).
    #[test]
    fn capture_eats_presses_and_their_releases() {
        let x1 = Button::Mouse(MouseBtn::X1);
        let k = Button::Key(0x4B);
        let ctrl = Button::Key(0xA2);
        BOUND.store(0, Ordering::SeqCst);
        // Set button: a held side button is grabbed on press...
        MODE.store(MODE_SINGLE, Ordering::SeqCst);
        assert!(handle(x1, true));
        // ...the capture ends while it is still held, and its release is eaten too (a stray
        // XButton1 up would make the webview go back).
        MODE.store(MODE_OFF, Ordering::SeqCst);
        assert!(handle(x1, false));
        assert!(!handle(x1, false), "only once");
        assert!(!handle(x1, true), "normal again");
        // Learn: keys are grabbed, mouse buttons pass.
        MODE.store(MODE_CHORD, Ordering::SeqCst);
        assert!(!handle(ctrl, false), "a release of a key held before Learn passes");
        assert!(handle(ctrl, true));
        assert!(handle(k, true));
        assert!(!handle(x1, true), "mouse passes during Learn");
        assert!(handle(k, false));
        MODE.store(MODE_OFF, Ordering::SeqCst);
        assert!(handle(ctrl, false), "Ctrl let go after Learn ended: eaten, no lone Ctrl up");
        // Still held after the capture: its repeats are not new presses (the talk button would start
        // a recording, a plain Space would press the focused button).
        MODE.store(MODE_CHORD, Ordering::SeqCst);
        assert!(handle(ctrl, true));
        MODE.store(MODE_OFF, Ordering::SeqCst);
        BOUND.store(encode(Some(ctrl)), Ordering::SeqCst);
        assert!(handle(ctrl, true) && handle(ctrl, true));
        assert!(!DOWN.load(Ordering::SeqCst), "no talk press");
        assert!(handle(ctrl, false));
        BOUND.store(0, Ordering::SeqCst);
        // Then it is an ordinary key again.
        assert!(!handle(ctrl, true));
        assert!(!handle(ctrl, false));
        assert!(!eaten_any());
    }

    #[test]
    fn encode_is_distinct() {
        let all = [None, Some(Button::Key(0x7C)), Some(Button::Mouse(MouseBtn::Middle)), Some(Button::Mouse(MouseBtn::X1)), Some(Button::Mouse(MouseBtn::X2))];
        let codes: std::collections::HashSet<u32> = all.iter().map(|b| encode(*b)).collect();
        assert_eq!(codes.len(), all.len());
    }
}
