//! Learning a hotkey by pressing it: the pure parts, kept apart from the hook so they can be
//! unit tested without touching the keyboard.
//!
//! - [`Learner`]: the chord state machine for Settings > Voice hotkey > Learn. It is fed every
//!   key down/up the low-level hook sees (ptt.rs) and decides when the combo is done: all keys
//!   released, or the combo held steady for [`HOLD_MS`]. Left and right modifiers count as one.
//! - [`SinglePick`]: the same idea for the push-to-talk "Set button" (ONE button). A plain key
//!   or mouse button is caught the moment it goes down; a modifier waits a moment in case it is
//!   the start of a combo.
//! - [`canonical`] / [`check`]: the text form ("Ctrl+Alt+Space", "Win+Alt+K") that voice.json
//!   stores and the rules a combo must pass before Hangar takes it.

use crate::ptt::{Button, MouseBtn};

pub const CTRL: u8 = 1;
pub const ALT: u8 = 2;
pub const SHIFT: u8 = 4;
pub const WIN: u8 = 8;

/// A combo held this long without changing is taken, even before the keys are let go.
pub const HOLD_MS: u64 = 600;
const ESC: u32 = 0x1B;

/// The modifier a virtual key is, if any. Left, right and generic codes all map to one bit.
pub fn mod_bit(vk: u32) -> Option<u8> {
    match vk {
        0x11 | 0xA2 | 0xA3 => Some(CTRL),
        0x12 | 0xA4 | 0xA5 => Some(ALT),
        0x10 | 0xA0 | 0xA1 => Some(SHIFT),
        0x5B | 0x5C => Some(WIN),
        _ => None,
    }
}

/// Key names the shortcut parser (global-hotkey) understands, by virtual-key code.
const KEYS: &[(u32, &str)] = &[
    (0x08, "Backspace"), (0x09, "Tab"), (0x0D, "Enter"), (0x13, "Pause"), (0x14, "CapsLock"), (0x1B, "Escape"),
    (0x20, "Space"), (0x21, "PageUp"), (0x22, "PageDown"), (0x23, "End"), (0x24, "Home"),
    (0x25, "Left"), (0x26, "Up"), (0x27, "Right"), (0x28, "Down"), (0x2C, "PrintScreen"),
    (0x2D, "Insert"), (0x2E, "Delete"),
    (0x60, "Numpad0"), (0x61, "Numpad1"), (0x62, "Numpad2"), (0x63, "Numpad3"), (0x64, "Numpad4"),
    (0x65, "Numpad5"), (0x66, "Numpad6"), (0x67, "Numpad7"), (0x68, "Numpad8"), (0x69, "Numpad9"),
    (0x6A, "NumpadMultiply"), (0x6B, "NumpadAdd"), (0x6D, "NumpadSubtract"), (0x6E, "NumpadDecimal"),
    (0x6F, "NumpadDivide"), (0x90, "NumLock"), (0x91, "ScrollLock"),
    (0xBA, "Semicolon"), (0xBB, "Equal"), (0xBC, "Comma"), (0xBD, "Minus"), (0xBE, "Period"),
    (0xBF, "Slash"), (0xC0, "Backquote"), (0xDB, "BracketLeft"), (0xDC, "Backslash"),
    (0xDD, "BracketRight"), (0xDE, "Quote"),
    (0xAD, "VolumeMute"), (0xAE, "VolumeDown"), (0xAF, "VolumeUp"),
    (0xB0, "MediaTrackNext"), (0xB1, "MediaTrackPrevious"), (0xB2, "MediaStop"), (0xB3, "MediaPlayPause"),
];

/// The shortcut name of a (non-modifier) key, or None if Hangar can't register it.
pub fn key_name(vk: u32) -> Option<String> {
    if let Some((_, n)) = KEYS.iter().find(|(v, _)| *v == vk) {
        return Some(n.to_string());
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).map(String::from),
        0x70..=0x87 => Some(format!("F{}", vk - 0x6F)),
        _ => None,
    }
}

fn mod_names(mods: u8) -> Vec<&'static str> {
    [(WIN, "Win"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")].into_iter().filter(|(b, _)| mods & b != 0).map(|(_, n)| n).collect()
}

/// The stored form: modifiers in the order Windows writes them (Win, Ctrl, Alt, Shift), then the key.
pub fn combo_text(mods: u8, key: &str) -> String {
    let mut parts = mod_names(mods);
    parts.push(key);
    parts.join("+")
}

/// What Settings shows while keys are held: "Ctrl + Alt + ..." until a key joins them.
pub fn live_label(mods: u8, vk: Option<u32>) -> String {
    let mut parts: Vec<String> = mod_names(mods).into_iter().map(String::from).collect();
    match vk {
        Some(v) => parts.push(key_name(v).unwrap_or_else(|| format!("Key{v}"))),
        None => parts.push("...".into()),
    }
    parts.join(" + ")
}

// ------------------------------------------------------------------ chord learner

/// How a Learn ended.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Learned {
    /// Modifiers plus one key (the last key pressed while they were held).
    Combo { mods: u8, vk: u32 },
    /// Only modifiers were pressed (never valid; Settings says what to add).
    ModsOnly(u8),
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Step {
    Nothing,
    /// Something changed: the new live label.
    Live(String),
    Done(Learned),
    /// Esc.
    Cancel,
}

/// The chord state machine. Times are milliseconds from any fixed start.
#[derive(Default, Debug)]
pub struct Learner {
    /// Keys down right now (real codes, so letting go of Left Ctrl while Right Ctrl is still
    /// held keeps Ctrl).
    held: Vec<u32>,
    /// The non-modifier key held now, if any.
    key: Option<u32>,
    /// The combo so far: modifiers held when the last key went down, and that key.
    best: Option<(u8, u32)>,
    /// Every modifier seen, for the "modifiers only" answer.
    peak: u8,
    /// When the held set last changed.
    since: u64,
}

impl Learner {
    pub fn new() -> Self {
        Self::default()
    }

    fn mods(&self) -> u8 {
        self.held.iter().filter_map(|v| mod_bit(*v)).fold(0, |a, b| a | b)
    }

    fn label(&self) -> String {
        live_label(self.mods(), self.key)
    }

    pub fn key(&mut self, vk: u32, down: bool, now: u64) -> Step {
        if down {
            if vk == ESC {
                return Step::Cancel;
            }
            if self.held.contains(&vk) {
                return Step::Nothing; // key repeat while held
            }
            self.held.push(vk);
            self.since = now;
            match mod_bit(vk) {
                Some(b) => self.peak |= b,
                None => {
                    self.key = Some(vk);
                    self.best = Some((self.mods(), vk));
                }
            }
            return Step::Live(self.label());
        }
        // An up for a key pressed before Learn started is none of our business.
        let Some(i) = self.held.iter().position(|v| *v == vk) else { return Step::Nothing };
        self.held.remove(i);
        self.since = now;
        if self.key == Some(vk) {
            self.key = None;
        }
        if self.held.is_empty() {
            return Step::Done(match self.best {
                Some((mods, vk)) => Learned::Combo { mods, vk },
                None => Learned::ModsOnly(self.peak),
            });
        }
        Step::Live(self.label())
    }

    /// Called every few ms: a combo with a key in it, unchanged for HOLD_MS, is done.
    pub fn tick(&mut self, now: u64) -> Step {
        match (self.key, self.best) {
            (Some(_), Some((mods, vk))) if now.saturating_sub(self.since) >= HOLD_MS => Step::Done(Learned::Combo { mods, vk }),
            _ => Step::Nothing,
        }
    }
}

/// The finished Learn as stored text, or why it can't be used.
pub fn learned_text(l: &Learned) -> Result<String, String> {
    match *l {
        Learned::ModsOnly(m) if m == 0 => Err("No keys came through. Try again.".into()),
        Learned::ModsOnly(m) => Err(format!(
            "{} on its own isn't a shortcut. Hold it and press one more key, like Space or K.",
            mod_names(m).join(" + ")
        )),
        Learned::Combo { mods, vk } => match key_name(vk) {
            Some(k) => Ok(combo_text(mods, &k)),
            None => Err(format!("Hangar can't use that key (code {vk}) in a shortcut. Try another one.")),
        },
    }
}

// ------------------------------------------------------------------ push-to-talk pick

/// "Set button" for push-to-talk: one button.
#[derive(Default, Debug)]
pub struct SinglePick {
    /// A modifier went down first: maybe the start of a combo.
    pending: Option<(u32, u64)>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Pick {
    Wait,
    /// The button, and whether a modifier was held with it (someone trying a combo here).
    Got(Button, bool),
}

impl SinglePick {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn press(&mut self, b: Button, down: bool, now: u64) -> Pick {
        let modifier = |b: Button| matches!(b, Button::Key(vk) if mod_bit(vk).is_some());
        match (down, b) {
            // A plain key or a mouse button is caught as it goes down: no need to let go.
            (true, _) if !modifier(b) => Pick::Got(b, self.pending.is_some()),
            (true, Button::Key(vk)) => {
                self.pending.get_or_insert((vk, now));
                Pick::Wait
            }
            // A modifier tapped on its own (Right Ctrl as the talk button).
            (false, Button::Key(vk)) if self.pending.map(|p| p.0) == Some(vk) => Pick::Got(b, false),
            _ => Pick::Wait,
        }
    }

    /// A modifier held on its own for HOLD_MS is the pick.
    pub fn tick(&mut self, now: u64) -> Pick {
        match self.pending {
            Some((vk, at)) if now.saturating_sub(at) >= HOLD_MS => Pick::Got(Button::Key(vk), false),
            _ => Pick::Wait,
        }
    }
}

/// Bit index for the hook's "eaten" set: keys 0..=255, mouse buttons after.
pub fn bit_of(b: Button) -> usize {
    match b {
        Button::Key(vk) => (vk & 0xFF) as usize,
        Button::Mouse(MouseBtn::Middle) => 256,
        Button::Mouse(MouseBtn::X1) => 257,
        Button::Mouse(MouseBtn::X2) => 258,
    }
}

// ------------------------------------------------------------------ text form and rules

/// Tidies typed or stored text into the stored form: "ctrl + alt+k" -> "Ctrl+Alt+K",
/// "Super+Alt+K" -> "Win+Alt+K". Modifiers come first: Win, Ctrl, Alt, Shift.
pub fn canonical(text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("The hotkey is empty.".into());
    }
    let mut mods = 0u8;
    let mut key: Option<String> = None;
    for raw in t.split('+') {
        let tok = raw.trim();
        if tok.is_empty() {
            return Err(format!("\"{t}\" has an empty part. Write it like Ctrl+Alt+Space."));
        }
        let bit = match tok.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "lctrl" | "rctrl" | "leftctrl" | "rightctrl" => Some(CTRL),
            "alt" | "option" | "lalt" | "ralt" | "leftalt" | "rightalt" => Some(ALT),
            "shift" | "lshift" | "rshift" | "leftshift" | "rightshift" => Some(SHIFT),
            "win" | "windows" | "super" | "meta" | "cmd" | "command" | "lwin" | "rwin" | "leftwin" | "rightwin" => Some(WIN),
            _ => None,
        };
        match bit {
            Some(b) => mods |= b,
            None if key.is_some() => return Err(format!("\"{t}\" has two main keys. A hotkey is modifiers plus one key.")),
            None => key = Some(key_token(tok)),
        }
    }
    match key {
        Some(k) => Ok(combo_text(mods, &k)),
        None => Err(format!("{} on its own isn't a shortcut. Add one more key, like Space or K.", mod_names(mods).join(" + "))),
    }
}

/// One key as the stored form names it ("k" -> "K", "space" -> "Space", "`" -> "Backquote").
fn key_token(tok: &str) -> String {
    let symbols = [("`", "Backquote"), ("-", "Minus"), ("=", "Equal"), (",", "Comma"), (".", "Period"), ("/", "Slash"), (";", "Semicolon"), ("'", "Quote"), ("[", "BracketLeft"), ("]", "BracketRight"), ("\\", "Backslash")];
    if let Some((_, n)) = symbols.iter().find(|(s, _)| *s == tok) {
        return n.to_string();
    }
    let lower = tok.to_ascii_lowercase();
    let alias = match lower.as_str() {
        "esc" => Some("Escape"),
        "return" => Some("Enter"),
        "del" => Some("Delete"),
        "ins" => Some("Insert"),
        "pgup" => Some("PageUp"),
        "pgdn" => Some("PageDown"),
        "arrowup" => Some("Up"),
        "arrowdown" => Some("Down"),
        "arrowleft" => Some("Left"),
        "arrowright" => Some("Right"),
        "grave" | "tilde" => Some("Backquote"),
        _ => None,
    };
    if let Some(a) = alias {
        return a.into();
    }
    if let Some(d) = lower.strip_prefix("key").filter(|d| d.len() == 1) {
        return d.to_ascii_uppercase(); // KeyK -> K
    }
    if let Some(d) = lower.strip_prefix("digit").filter(|d| d.len() == 1) {
        return d.into();
    }
    if tok.len() == 1 {
        return tok.to_ascii_uppercase();
    }
    if let Some(n) = KEYS.iter().map(|(_, n)| *n).find(|n| n.eq_ignore_ascii_case(tok)) {
        return n.into();
    }
    if lower.starts_with('f') && lower[1..].parse::<u32>().is_ok() {
        return lower.to_ascii_uppercase();
    }
    tok.to_string()
}

/// The text the shortcut plugin parses: it calls the Windows key Super.
pub fn plugin_text(canonical: &str) -> String {
    canonical.split('+').map(|t| if t.trim().eq_ignore_ascii_case("win") { "Super" } else { t.trim() }).collect::<Vec<_>>().join("+")
}

/// Is this key something you type with (so taking it, bare or with only Shift, breaks typing)?
fn typing_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    (key.len() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric()))
        || matches!(
            k.as_str(),
            "space" | "enter" | "tab" | "backspace" | "delete" | "escape" | "up" | "down" | "left" | "right" | "home" | "end" | "pageup"
                | "pagedown" | "backquote" | "minus" | "equal" | "comma" | "period" | "slash" | "semicolon" | "quote" | "bracketleft"
                | "bracketright" | "backslash" | "capslock"
        )
        || (k.starts_with("numpad") && k != "numpadenter")
}

/// The verdict on a combo in stored form.
#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Check {
    /// Can't be used; don't save.
    pub error: Option<String>,
    /// Works, but probably not what you want; ask first.
    pub warning: Option<String>,
}

/// Rules a combo must pass. `text` is the stored form (see [`canonical`]).
pub fn check(text: &str) -> Check {
    let parts: Vec<&str> = text.split('+').collect();
    let (key, mods) = parts.split_last().map(|(k, m)| (*k, m.to_vec())).unwrap_or(("", vec![]));
    let only_shift = mods.iter().all(|m| *m == "Shift");
    let err = |e: String| Check { error: Some(e), warning: None };
    let warn = |w: String| Check { error: None, warning: Some(w) };

    if key == "Escape" && mods.is_empty() {
        return err("Esc on its own would stop working everywhere. Hold Ctrl, Alt or Win with a key instead.".into());
    }
    if typing_key(key) && only_shift {
        let shown = if mods.is_empty() { key.to_string() } else { text.replace('+', " + ") };
        return err(format!(
            "{shown} would stop you typing it anywhere while Hangar runs. Hold Ctrl, Alt or Win with it, or use a spare key like F13 or Pause."
        ));
    }
    // Windows keeps these for itself: no app ever sees them.
    let blocked = [
        ("Ctrl+Alt+Delete", "Windows keeps Ctrl+Alt+Del for itself, so no app can use it."),
        ("Win+L", "Windows keeps Win+L for itself (it locks the PC), so no app can use it."),
    ];
    if let Some((_, why)) = blocked.iter().find(|(c, _)| *c == text) {
        return err(why.to_string());
    }
    let reserved = [
        ("Ctrl+Shift+Escape", "Ctrl+Shift+Esc opens Task Manager."),
        ("Ctrl+Escape", "Ctrl+Esc opens the Start menu."),
        ("Alt+Tab", "Alt+Tab switches windows."),
        ("Alt+F4", "Alt+F4 closes windows."),
        ("Alt+Escape", "Alt+Esc switches windows."),
        ("Alt+Space", "Alt+Space opens the window menu."),
        ("Ctrl+Alt+Tab", "Ctrl+Alt+Tab switches windows."),
        ("Win+Alt+K", "Windows 11 uses Win+Alt+K to mute your mic in calls."),
        ("Win+Alt+R", "Xbox Game Bar uses Win+Alt+R to start recording."),
        ("Win+Alt+G", "Xbox Game Bar uses Win+Alt+G to record the last moments."),
        ("Win+Alt+B", "Win+Alt+B turns HDR on and off."),
        ("Win+Alt+PrintScreen", "Xbox Game Bar uses Win+Alt+PrtScn for screenshots."),
        ("Win+Shift+S", "Win+Shift+S is the Snipping Tool."),
        ("Win+Period", "Win+. opens the emoji panel."),
        ("Win+Tab", "Win+Tab opens Task View."),
        ("Ctrl+C", "Ctrl+C is copy in every app."),
        ("Ctrl+V", "Ctrl+V is paste in every app."),
        ("Ctrl+X", "Ctrl+X is cut in every app."),
        ("Ctrl+Z", "Ctrl+Z is undo in every app."),
        ("Ctrl+A", "Ctrl+A is select all in every app."),
        ("Ctrl+S", "Ctrl+S is save in most apps."),
    ];
    if let Some((_, why)) = reserved.iter().find(|(c, _)| *c == text) {
        return warn(format!("{why} Hangar would take it away while it runs."));
    }
    let is_letter = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric());
    if mods == ["Win"] {
        return warn(format!("Windows uses a lot of Win+key shortcuts, and {} may be one of them. Adding Alt or Shift is safer.", text));
    }
    if is_letter && (mods == ["Ctrl"] || mods == ["Alt"] || mods == ["Ctrl", "Shift"]) {
        return warn(format!("Apps often use {text} for their own shortcuts. Hangar would take it from all of them while it runs."));
    }
    if mods.is_empty() && matches!(key, "F1" | "F2" | "F3" | "F4" | "F5" | "F6" | "F7" | "F8" | "F9" | "F10" | "F11" | "F12") {
        return warn(format!("Games and apps often use {key}. Hangar would take it from all of them. F13 to F24 are free if your keyboard or mouse can send them."));
    }
    Check::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LCTRL: u32 = 0xA2;
    const RCTRL: u32 = 0xA3;
    const LALT: u32 = 0xA4;
    const LSHIFT: u32 = 0xA0;
    const LWIN: u32 = 0x5B;
    const SPACE: u32 = 0x20;
    const K: u32 = 0x4B;
    const F9: u32 = 0x78;

    fn text(step: Step) -> String {
        match step {
            Step::Done(l) => learned_text(&l).unwrap_or_else(|e| format!("ERR {e}")),
            other => panic!("not done: {other:?}"),
        }
    }

    #[test]
    fn left_and_right_modifiers_are_one() {
        assert_eq!(mod_bit(LCTRL), mod_bit(RCTRL));
        assert_eq!(mod_bit(0x11), Some(CTRL));
        assert_eq!(mod_bit(0xA5), Some(ALT));
        assert_eq!(mod_bit(0x5C), Some(WIN));
        assert_eq!(mod_bit(K), None);
        // Let go of Left Ctrl while Right Ctrl is still down: Ctrl is still held.
        let mut l = Learner::new();
        l.key(LCTRL, true, 0);
        l.key(RCTRL, true, 10);
        assert_eq!(l.key(LCTRL, false, 20), Step::Live("Ctrl + ...".into()));
        l.key(SPACE, true, 30);
        l.key(SPACE, false, 40);
        assert_eq!(text(l.key(RCTRL, false, 50)), "Ctrl+Space");
    }

    #[test]
    fn done_when_everything_is_released() {
        let mut l = Learner::new();
        assert_eq!(l.key(LCTRL, true, 0), Step::Live("Ctrl + ...".into()));
        assert_eq!(l.key(LALT, true, 50), Step::Live("Ctrl + Alt + ...".into()));
        assert_eq!(l.key(SPACE, true, 100), Step::Live("Ctrl + Alt + Space".into()));
        // Key repeat while held changes nothing.
        assert_eq!(l.key(SPACE, true, 130), Step::Nothing);
        // Let go of the key first, then the modifiers: the combo stays.
        assert_eq!(l.key(SPACE, false, 200), Step::Live("Ctrl + Alt + ...".into()));
        assert_eq!(l.key(LALT, false, 220), Step::Live("Ctrl + ...".into()));
        assert_eq!(text(l.key(LCTRL, false, 240)), "Ctrl+Alt+Space");
    }

    #[test]
    fn done_when_held_steady() {
        let mut l = Learner::new();
        l.key(LCTRL, true, 0);
        l.key(LSHIFT, true, 40);
        l.key(F9, true, 80);
        assert_eq!(l.tick(80 + HOLD_MS - 1), Step::Nothing);
        l.key(F9, true, 300); // repeat does not restart the clock
        assert_eq!(text(l.tick(80 + HOLD_MS)), "Ctrl+Shift+F9");
    }

    #[test]
    fn modifiers_held_alone_wait_for_a_key() {
        let mut l = Learner::new();
        l.key(LWIN, true, 0);
        l.key(LALT, true, 10);
        assert_eq!(l.tick(5_000), Step::Nothing);
        assert_eq!(l.key(K, true, 5_100), Step::Live("Win + Alt + K".into()));
        assert_eq!(text(l.tick(5_100 + HOLD_MS)), "Win+Alt+K");
    }

    #[test]
    fn modifiers_only_and_esc() {
        let mut l = Learner::new();
        l.key(LCTRL, true, 0);
        l.key(LALT, true, 10);
        l.key(LALT, false, 20);
        let got = text(l.key(LCTRL, false, 30));
        assert!(got.starts_with("ERR Ctrl + Alt on its own"), "{got}");
        let mut l = Learner::new();
        l.key(LCTRL, true, 0);
        assert_eq!(l.key(0x1B, true, 10), Step::Cancel);
        // An up for a key pressed before Learn started is ignored.
        let mut l = Learner::new();
        assert_eq!(l.key(LCTRL, false, 0), Step::Nothing);
    }

    #[test]
    fn last_key_wins_and_releases_restart_the_hold() {
        let mut l = Learner::new();
        l.key(LCTRL, true, 0);
        l.key(K, true, 10);
        l.key(K, false, 20);
        assert_eq!(l.tick(10_000), Step::Nothing, "no key held, keep waiting");
        l.key(0x4A, true, 10_000); // J
        assert_eq!(text(l.tick(10_000 + HOLD_MS)), "Ctrl+J");
    }

    #[test]
    fn unknown_key_is_a_clear_error() {
        let mut l = Learner::new();
        l.key(LCTRL, true, 0);
        l.key(0xE9, true, 10);
        let got = text(l.tick(10 + HOLD_MS));
        assert!(got.contains("can't use that key"), "{got}");
    }

    #[test]
    fn canonical_form() {
        assert_eq!(canonical("ctrl + alt+space").unwrap(), "Ctrl+Alt+Space");
        assert_eq!(canonical("Alt+Ctrl+k").unwrap(), "Ctrl+Alt+K");
        assert_eq!(canonical("Super+Alt+K").unwrap(), "Win+Alt+K");
        assert_eq!(canonical("Alt+Win+K").unwrap(), "Win+Alt+K");
        assert_eq!(canonical("Alt+`").unwrap(), "Alt+Backquote");
        assert_eq!(canonical("Ctrl+Shift+f9").unwrap(), "Ctrl+Shift+F9");
        assert_eq!(canonical("Ctrl+KeyK").unwrap(), "Ctrl+K");
        assert_eq!(canonical("f13").unwrap(), "F13");
        assert_eq!(canonical("pause").unwrap(), "Pause");
        assert!(canonical("Ctrl+Alt").is_err());
        assert!(canonical("Ctrl++K").is_err());
        assert!(canonical("Ctrl+K+J").is_err());
        assert_eq!(plugin_text("Win+Alt+K"), "Super+Alt+K");
        // Every preset and every learned key name is something the plugin parses.
        use tauri_plugin_global_shortcut::Shortcut;
        for p in ["Ctrl+Alt+Space", "Ctrl+Shift+Space", "Alt+Backquote", "F13", "Ctrl+Alt+V", "Win+Alt+K", "Ctrl+Shift+F9"] {
            assert!(plugin_text(&canonical(p).unwrap()).parse::<Shortcut>().is_ok(), "{p}");
        }
        for vk in 0..=0xFFu32 {
            if let Some(n) = key_name(vk) {
                assert!(plugin_text(&combo_text(CTRL | ALT, &n)).parse::<Shortcut>().is_ok(), "{n}");
            }
        }
    }

    #[test]
    fn validation() {
        assert_eq!(check("Ctrl+Alt+Space"), Check::default());
        assert_eq!(check("Ctrl+Shift+F9"), Check::default());
        assert_eq!(check("F13"), Check::default());
        assert_eq!(check("Pause"), Check::default());
        assert_eq!(check("Alt+Backquote"), Check::default());
        // Breaks typing.
        assert!(check("K").error.is_some());
        assert!(check("Shift+K").error.is_some());
        assert!(check("Space").error.is_some());
        assert!(check("7").error.is_some());
        assert!(check("Escape").error.is_some());
        // Windows keeps these.
        assert!(check("Win+L").error.as_deref().unwrap().contains("locks"));
        assert!(check("Ctrl+Alt+Delete").error.is_some());
        // Works, but ask first.
        assert!(check("Win+Alt+K").error.is_none());
        assert!(check("Ctrl+C").warning.is_some());
        assert!(check("Alt+Tab").warning.is_some());
        assert!(check("Ctrl+Shift+Escape").warning.is_some());
        assert!(check("Win+E").warning.is_some());
        assert!(check("F5").warning.is_some());
    }

    #[test]
    fn win_alt_k_warns_about_mic_mute() {
        let c = check(&canonical("Win+Alt+K").unwrap());
        assert!(c.error.is_none());
        assert!(c.warning.unwrap().contains("mute"), "Win+Alt+K is the Windows 11 mic mute");
    }

    #[test]
    fn single_pick_catches_on_press() {
        let x1 = Button::Mouse(MouseBtn::X1);
        let x2 = Button::Mouse(MouseBtn::X2);
        let mut p = SinglePick::new();
        assert_eq!(p.press(x1, true, 0), Pick::Got(x1, false), "mouse side button caught on press");
        let mut p = SinglePick::new();
        assert_eq!(p.press(x2, true, 0), Pick::Got(x2, false));
        let mut p = SinglePick::new();
        assert_eq!(p.press(Button::Key(0x7C), true, 0), Pick::Got(Button::Key(0x7C), false), "F13 held: caught at once");
        // A modifier held alone becomes the pick after a moment, without letting go.
        let mut p = SinglePick::new();
        assert_eq!(p.press(Button::Key(RCTRL), true, 0), Pick::Wait);
        assert_eq!(p.tick(HOLD_MS - 1), Pick::Wait);
        assert_eq!(p.tick(HOLD_MS), Pick::Got(Button::Key(RCTRL), false));
        // Tapped alone.
        let mut p = SinglePick::new();
        p.press(Button::Key(RCTRL), true, 0);
        assert_eq!(p.press(Button::Key(RCTRL), false, 100), Pick::Got(Button::Key(RCTRL), false));
        // Someone holding a combo here: the key is picked and flagged.
        let mut p = SinglePick::new();
        p.press(Button::Key(LCTRL), true, 0);
        p.press(Button::Key(LALT), true, 20);
        assert_eq!(p.press(Button::Key(SPACE), true, 40), Pick::Got(Button::Key(SPACE), true));
    }

    #[test]
    fn eaten_bits_are_distinct() {
        let all = [Button::Key(0), Button::Key(0xFF), Button::Mouse(MouseBtn::Middle), Button::Mouse(MouseBtn::X1), Button::Mouse(MouseBtn::X2)];
        let bits: std::collections::HashSet<usize> = all.iter().map(|b| bit_of(*b)).collect();
        assert_eq!(bits.len(), all.len());
        assert!(bits.iter().all(|b| *b < 320));
    }
}
