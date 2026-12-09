//! The helper's mouse and keys, from the viewer to the sharer's PC.
//!
//! - The viewer sends [`InputEvent`]s: positions as fractions (0 to 1) of the shared screen, keys
//!   as the browser's physical key names (`KeyA`, `ArrowLeft`, ...).
//! - The sharer turns them into [`OsInput`]: absolute positions on its whole desktop and keyboard
//!   scan codes, so the sharer's own keyboard layout decides which letter comes out.
//! - [`Gate`] makes local input win: while the sharer is using their own mouse or keyboard, remote
//!   input is dropped, and keys or buttons the helper was holding are let go.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Most events taken in one batch.
pub const MAX_BATCH: usize = 200;

/// One input event from the helper's viewer.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum InputEvent {
    /// The pointer moved to `x`, `y` (fractions of the shared screen).
    Move { x: f64, y: f64 },
    /// A mouse button went down at `x`, `y`. `b`: 0 left, 1 middle, 2 right (the browser's numbers).
    Down { x: f64, y: f64, b: u8 },
    Up { x: f64, y: f64, b: u8 },
    /// The wheel turned: 120 per notch, positive = away from the user (up) or right.
    Wheel { x: f64, y: f64, dx: i32, dy: i32 },
    /// A key by its physical name (`KeyboardEvent.code`).
    KeyDown { code: String },
    KeyUp { code: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// Input as the operating system takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsInput {
    /// Absolute position over the whole desktop, 0 to 65535 on each axis (Windows' scale).
    Move { x: i32, y: i32 },
    Button { b: Button, down: bool },
    Wheel { dx: i32, dy: i32 },
    /// A key by its set-1 scan code; `ext` = the extended (E0) form.
    Key { scan: u16, ext: bool, down: bool },
}

/// A rectangle in physical desktop pixels.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// A fraction of the shared screen to a desktop position on Windows' 0..65535 scale.
pub fn map_point(x: f64, y: f64, screen: Rect, desktop: Rect) -> Option<(i32, i32)> {
    if !x.is_finite() || !y.is_finite() || screen.w <= 0 || screen.h <= 0 || desktop.w <= 1 || desktop.h <= 1 {
        return None;
    }
    let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
    // Pixel on the desktop (the last pixel at most).
    let px = screen.x as f64 + (x * screen.w as f64).min(screen.w as f64 - 1.0);
    let py = screen.y as f64 + (y * screen.h as f64).min(screen.h as f64 - 1.0);
    let nx = ((px - desktop.x as f64) * 65535.0 / (desktop.w as f64 - 1.0)).round();
    let ny = ((py - desktop.y as f64) * 65535.0 / (desktop.h as f64 - 1.0)).round();
    Some((nx.clamp(0.0, 65535.0) as i32, ny.clamp(0.0, 65535.0) as i32))
}

fn button(b: u8) -> Option<Button> {
    match b {
        0 => Some(Button::Left),
        1 => Some(Button::Middle),
        2 => Some(Button::Right),
        _ => None,
    }
}

/// The set-1 scan code of a key by its `KeyboardEvent.code`, and whether it is an extended key.
pub fn scan_code(code: &str) -> Option<(u16, bool)> {
    let letters = "QWERTYUIOP";
    let home = "ASDFGHJKL";
    let bottom = "ZXCVBNM";
    if let Some(c) = code.strip_prefix("Key").filter(|c| c.len() == 1) {
        let c = c.chars().next()?;
        if let Some(i) = letters.find(c) {
            return Some((0x10 + i as u16, false));
        }
        if let Some(i) = home.find(c) {
            return Some((0x1E + i as u16, false));
        }
        if let Some(i) = bottom.find(c) {
            return Some((0x2C + i as u16, false));
        }
        return None;
    }
    if let Some(d) = code.strip_prefix("Digit").and_then(|d| d.parse::<u16>().ok()).filter(|d| *d <= 9) {
        return Some((if d == 0 { 0x0B } else { 0x01 + d }, false));
    }
    if let Some(n) = code.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()) {
        return match n {
            1..=10 => Some((0x3A + n, false)),
            11 => Some((0x57, false)),
            12 => Some((0x58, false)),
            _ => None,
        };
    }
    let k = match code {
        "Escape" => (0x01, false),
        "Minus" => (0x0C, false),
        "Equal" => (0x0D, false),
        "Backspace" => (0x0E, false),
        "Tab" => (0x0F, false),
        "BracketLeft" => (0x1A, false),
        "BracketRight" => (0x1B, false),
        "Enter" => (0x1C, false),
        "ControlLeft" => (0x1D, false),
        "Semicolon" => (0x27, false),
        "Quote" => (0x28, false),
        "Backquote" => (0x29, false),
        "ShiftLeft" => (0x2A, false),
        "Backslash" => (0x2B, false),
        "Comma" => (0x33, false),
        "Period" => (0x34, false),
        "Slash" => (0x35, false),
        "ShiftRight" => (0x36, false),
        "NumpadMultiply" => (0x37, false),
        "AltLeft" => (0x38, false),
        "Space" => (0x39, false),
        "CapsLock" => (0x3A, false),
        "NumLock" => (0x45, false),
        "ScrollLock" => (0x46, false),
        "Numpad7" => (0x47, false),
        "Numpad8" => (0x48, false),
        "Numpad9" => (0x49, false),
        "NumpadSubtract" => (0x4A, false),
        "Numpad4" => (0x4B, false),
        "Numpad5" => (0x4C, false),
        "Numpad6" => (0x4D, false),
        "NumpadAdd" => (0x4E, false),
        "Numpad1" => (0x4F, false),
        "Numpad2" => (0x50, false),
        "Numpad3" => (0x51, false),
        "Numpad0" => (0x52, false),
        "NumpadDecimal" => (0x53, false),
        "IntlBackslash" => (0x56, false),
        "NumpadEnter" => (0x1C, true),
        "ControlRight" => (0x1D, true),
        "NumpadDivide" => (0x35, true),
        "PrintScreen" => (0x37, true),
        "AltRight" => (0x38, true),
        "Home" => (0x47, true),
        "ArrowUp" => (0x48, true),
        "PageUp" => (0x49, true),
        "ArrowLeft" => (0x4B, true),
        "ArrowRight" => (0x4D, true),
        "End" => (0x4F, true),
        "ArrowDown" => (0x50, true),
        "PageDown" => (0x51, true),
        "Insert" => (0x52, true),
        "Delete" => (0x53, true),
        "MetaLeft" | "OSLeft" => (0x5B, true),
        "MetaRight" | "OSRight" => (0x5C, true),
        "ContextMenu" => (0x5D, true),
        _ => return None,
    };
    Some(k)
}

/// The helper's events as OS input on the sharer's PC. Unknown keys and bad positions are dropped.
pub fn to_os(events: &[InputEvent], screen: Rect, desktop: Rect) -> Vec<OsInput> {
    let mut out = Vec::new();
    for ev in events.iter().take(MAX_BATCH) {
        let mv = |x: f64, y: f64, out: &mut Vec<OsInput>| -> bool {
            match map_point(x, y, screen, desktop) {
                Some((x, y)) => {
                    out.push(OsInput::Move { x, y });
                    true
                }
                None => false,
            }
        };
        match ev {
            InputEvent::Move { x, y } => {
                mv(*x, *y, &mut out);
            }
            InputEvent::Down { x, y, b } | InputEvent::Up { x, y, b } => {
                let down = matches!(ev, InputEvent::Down { .. });
                if let Some(b) = button(*b) {
                    if mv(*x, *y, &mut out) {
                        out.push(OsInput::Button { b, down });
                    }
                }
            }
            InputEvent::Wheel { x, y, dx, dy } => {
                if mv(*x, *y, &mut out) {
                    out.push(OsInput::Wheel { dx: (*dx).clamp(-1200, 1200), dy: (*dy).clamp(-1200, 1200) });
                }
            }
            InputEvent::KeyDown { code } | InputEvent::KeyUp { code } => {
                let down = matches!(ev, InputEvent::KeyDown { .. });
                if let Some((scan, ext)) = scan_code(code) {
                    out.push(OsInput::Key { scan, ext, down });
                }
            }
        }
    }
    out
}

/// Local input wins. Remote input passes only when the sharer hasn't touched their own mouse or
/// keyboard for `pause_ms`. Keys and buttons the helper holds down are tracked, so they can all be
/// let go when control pauses or ends, and a stray "up" for something never pressed is dropped.
#[derive(Default, Debug)]
pub struct Gate {
    keys: BTreeSet<(u16, bool)>,
    buttons: BTreeSet<Button>,
}

impl Gate {
    /// Whether the sharer used their own input within `pause_ms` of `now` (all in ms).
    pub fn local_active(now: i64, last_local: i64, pause_ms: i64) -> bool {
        last_local > 0 && now - last_local < pause_ms
    }

    /// What to send for `input`, and whether remote input is paused right now.
    pub fn pass(&mut self, input: Vec<OsInput>, now: i64, last_local: i64, pause_ms: i64) -> (Vec<OsInput>, bool) {
        if Gate::local_active(now, last_local, pause_ms) {
            return (self.release_all(), true);
        }
        let mut out = Vec::with_capacity(input.len());
        for i in input {
            match i {
                OsInput::Key { scan, ext, down } => {
                    if down {
                        // At most 12 keys held at once: a flood of downs is ignored.
                        if self.keys.contains(&(scan, ext)) || self.keys.len() < 12 {
                            self.keys.insert((scan, ext));
                            out.push(i);
                        }
                    } else if self.keys.remove(&(scan, ext)) {
                        out.push(i);
                    }
                }
                OsInput::Button { b, down } => {
                    if down {
                        if self.buttons.insert(b) {
                            out.push(i);
                        }
                    } else if self.buttons.remove(&b) {
                        out.push(i);
                    }
                }
                _ => out.push(i),
            }
        }
        (out, false)
    }

    /// "Up" for every key and button the helper still holds.
    pub fn release_all(&mut self) -> Vec<OsInput> {
        let mut out: Vec<OsInput> = self.buttons.iter().map(|b| OsInput::Button { b: *b, down: false }).collect();
        out.extend(self.keys.iter().map(|(scan, ext)| OsInput::Key { scan: *scan, ext: *ext, down: false }));
        self.keys.clear();
        self.buttons.clear();
        out
    }

    pub fn holding(&self) -> bool {
        !self.keys.is_empty() || !self.buttons.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };

    #[test]
    fn events_read_from_the_viewer_json() {
        let j = r#"[{"t":"move","x":0.5,"y":0.25},{"t":"down","x":0.5,"y":0.25,"b":0},{"t":"key_down","code":"KeyA"},{"t":"wheel","x":0,"y":0,"dx":0,"dy":-120}]"#;
        let v: Vec<InputEvent> = serde_json::from_str(j).unwrap();
        assert_eq!(v[0], InputEvent::Move { x: 0.5, y: 0.25 });
        assert_eq!(v[2], InputEvent::KeyDown { code: "KeyA".into() });
        assert!(serde_json::from_str::<InputEvent>(r#"{"t":"run","cmd":"x"}"#).is_err());
    }

    #[test]
    fn corners_and_center_of_a_single_screen() {
        assert_eq!(map_point(0.0, 0.0, ONE, ONE), Some((0, 0)));
        assert_eq!(map_point(1.0, 1.0, ONE, ONE), Some((65535, 65535)));
        let (x, y) = map_point(0.5, 0.5, ONE, ONE).unwrap();
        assert!((x - 32785).abs() <= 20 && (y - 32798).abs() <= 40, "{x} {y}");
    }

    #[test]
    fn a_second_screen_maps_into_its_part_of_the_desktop() {
        // Primary 1920x1080 at 0,0; a 2560x1440 screen to its left.
        let left = Rect { x: -2560, y: 0, w: 2560, h: 1440 };
        let desk = Rect { x: -2560, y: 0, w: 4480, h: 1440 };
        let (x0, _) = map_point(0.0, 0.0, left, desk).unwrap();
        assert_eq!(x0, 0);
        let (x1, _) = map_point(1.0, 0.0, left, desk).unwrap();
        // The last pixel of the left screen sits just before the primary screen starts.
        let primary_start = ((2560.0f64) * 65535.0 / 4479.0).round() as i32;
        assert!(x1 < primary_start && primary_start - x1 < 30, "{x1} vs {primary_start}");
        let (px, _) = map_point(0.0, 0.0, ONE, desk).unwrap();
        assert_eq!(px, primary_start);
    }

    #[test]
    fn bad_positions_are_dropped_and_out_of_range_is_clamped() {
        assert_eq!(map_point(f64::NAN, 0.5, ONE, ONE), None);
        assert_eq!(map_point(0.5, f64::INFINITY, ONE, ONE), None);
        assert_eq!(map_point(-3.0, 9.0, ONE, ONE), Some((0, 65535)));
        assert_eq!(map_point(0.5, 0.5, Rect::default(), ONE), None);
    }

    #[test]
    fn keys_map_to_scan_codes() {
        assert_eq!(scan_code("KeyQ"), Some((0x10, false)));
        assert_eq!(scan_code("KeyA"), Some((0x1E, false)));
        assert_eq!(scan_code("KeyZ"), Some((0x2C, false)));
        assert_eq!(scan_code("KeyM"), Some((0x32, false)));
        assert_eq!(scan_code("Digit1"), Some((0x02, false)));
        assert_eq!(scan_code("Digit0"), Some((0x0B, false)));
        assert_eq!(scan_code("F1"), Some((0x3B, false)));
        assert_eq!(scan_code("F10"), Some((0x44, false)));
        assert_eq!(scan_code("F12"), Some((0x58, false)));
        assert_eq!(scan_code("ArrowLeft"), Some((0x4B, true)));
        assert_eq!(scan_code("Numpad4"), Some((0x4B, false)));
        assert_eq!(scan_code("ControlRight"), Some((0x1D, true)));
        assert_eq!(scan_code("Enter"), Some((0x1C, false)));
        assert_eq!(scan_code("NumpadEnter"), Some((0x1C, true)));
        assert_eq!(scan_code("KeyÄ"), None);
        assert_eq!(scan_code("F13"), None);
        assert_eq!(scan_code("Fn"), None);
        assert_eq!(scan_code(""), None);
    }

    #[test]
    fn a_click_is_a_move_then_the_button() {
        let ev = vec![InputEvent::Down { x: 0.0, y: 0.0, b: 2 }, InputEvent::Up { x: 0.0, y: 0.0, b: 2 }, InputEvent::Down { x: 0.0, y: 0.0, b: 7 }];
        let os = to_os(&ev, ONE, ONE);
        assert_eq!(
            os,
            vec![
                OsInput::Move { x: 0, y: 0 },
                OsInput::Button { b: Button::Right, down: true },
                OsInput::Move { x: 0, y: 0 },
                OsInput::Button { b: Button::Right, down: false },
            ]
        );
    }

    #[test]
    fn wheel_is_clamped_and_unknown_keys_dropped() {
        let ev = vec![InputEvent::Wheel { x: 0.0, y: 0.0, dx: 0, dy: -99999 }, InputEvent::KeyDown { code: "LaunchMail".into() }];
        let os = to_os(&ev, ONE, ONE);
        assert_eq!(os, vec![OsInput::Move { x: 0, y: 0 }, OsInput::Wheel { dx: 0, dy: -1200 }]);
    }

    #[test]
    fn local_input_wins_and_lets_go_of_held_keys() {
        let mut g = Gate::default();
        let a_down = OsInput::Key { scan: 0x1E, ext: false, down: true };
        let a_up = OsInput::Key { scan: 0x1E, ext: false, down: false };
        let click = OsInput::Button { b: Button::Left, down: true };
        // Nobody touched the sharer's PC: input passes and is remembered as held.
        let (out, paused) = g.pass(vec![a_down, click], 10_000, 0, 1000);
        assert_eq!(out, vec![a_down, click]);
        assert!(!paused && g.holding());
        // The sharer moved their mouse 200 ms ago: everything is dropped and held input let go.
        let (out, paused) = g.pass(vec![OsInput::Move { x: 5, y: 5 }], 10_200, 10_000, 1000);
        assert!(paused);
        assert_eq!(out, vec![OsInput::Button { b: Button::Left, down: false }, a_up]);
        assert!(!g.holding());
        // Still within the second: paused, nothing to let go.
        let (out, paused) = g.pass(vec![a_down], 10_900, 10_000, 1000);
        assert!(paused && out.is_empty());
        // A second after their last touch, the helper has control again. A stray "up" is dropped.
        let (out, paused) = g.pass(vec![a_up, OsInput::Move { x: 1, y: 1 }], 11_001, 10_000, 1000);
        assert!(!paused);
        assert_eq!(out, vec![OsInput::Move { x: 1, y: 1 }]);
    }

    #[test]
    fn key_repeat_passes_and_a_flood_of_keys_is_capped() {
        let mut g = Gate::default();
        let k = |scan| OsInput::Key { scan, ext: false, down: true };
        let (out, _) = g.pass(vec![k(0x1E), k(0x1E), k(0x1E)], 1, 0, 1000);
        assert_eq!(out.len(), 3, "auto-repeat of a held key goes through");
        let flood: Vec<OsInput> = (0x02..0x30).map(k).collect();
        let (out, _) = g.pass(flood, 2, 0, 1000);
        // A (already held) repeats, and 11 more fit: 12 keys held at most.
        assert_eq!(out.len(), 12);
        assert_eq!(g.release_all().len(), 12);
    }
}
