//! The consent rules of one remote help session on the sharer's PC, as plain state with the clock
//! passed in, so every rule can be tested without a network or a screen.
//!
//! - A session starts as a question ("wants to see your screen"). Only the sharer's Allow makes
//!   it live; no answer within the time limit is a no. Nothing is ever approved ahead of time.
//! - Control and more time are separate questions, asked inside a live session, each needing its
//!   own Allow.
//! - A live session ends on its own when its time is up.

use serde::{Deserialize, Serialize};

/// What the helper asks for.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// To see the screen. Starts a session.
    View,
    /// To use the mouse and keyboard, in a live session.
    Control,
    /// More time, in a live session.
    More,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    View,
    Control,
}

/// The time limits, in ms. Tests shorten them.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// How long a question waits for an answer.
    pub ask_ms: i64,
    /// How long a session lasts, and what "more time" adds.
    pub session_ms: i64,
    /// Remote input waits this long after the sharer's own last input.
    pub pause_ms: i64,
    /// After a no (or no answer), the same person can't ask again for this long.
    pub retry_ms: i64,
    /// A live session nobody watches within this long ends.
    pub watch_ms: i64,
    /// Time between screen captures (about 8 a second).
    pub frame_ms: u64,
    /// Longest gap between messages on the screen stream, so both sides notice changes.
    pub beat_ms: i64,
}

impl Default for Times {
    fn default() -> Self {
        Times { ask_ms: 60_000, session_ms: 15 * 60_000, pause_ms: 1000, retry_ms: 20_000, watch_ms: 20_000, frame_ms: 125, beat_ms: 1000 }
    }
}

/// A question waiting for the sharer.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// Matches the answer to the helper's waiting request.
    pub serial: u64,
    pub kind: Kind,
    pub reason: String,
    pub expires: i64,
}

/// One session, as the sharer's PC keeps it.
#[derive(Clone, Debug)]
pub struct Share {
    /// Made by the helper's app, so the helper can cancel before an answer.
    pub id: String,
    /// The helper's key and name.
    pub peer: String,
    pub name: String,
    /// The sharer said yes to seeing the screen.
    pub live: bool,
    pub mode: Mode,
    pub started: i64,
    /// When a live session stops on its own.
    pub ends: i64,
    pub ask: Option<Ask>,
    /// The screen shown (an index into the screen list).
    pub screen: usize,
    /// Screen streams open now (one at most), and whether one ever was.
    pub watchers: u32,
    pub watched: bool,
    /// Control was allowed at some point (for the log).
    pub control_used: bool,
    /// The global stop key is registered.
    pub hotkey: bool,
}

/// What a clock tick found.
#[derive(Debug, PartialEq)]
pub enum Tick {
    Nothing,
    /// A question inside a live session ran out: tell the helper "no answer".
    AskExpired(u64),
    /// The session is over, with why.
    End(Ending),
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Ending {
    /// The first question got no answer.
    NoAnswer,
    TimeUp,
    /// Allowed, but the helper never started watching.
    NeverWatched,
}

pub fn clean_reason(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

impl Share {
    /// A new session: the question "may I see your screen", not live yet.
    pub fn new(id: &str, peer: &str, name: &str, reason: &str, serial: u64, now: i64, t: &Times) -> Share {
        Share {
            id: id.into(),
            peer: peer.into(),
            name: name.into(),
            live: false,
            mode: Mode::View,
            started: 0,
            ends: 0,
            ask: Some(Ask { serial, kind: Kind::View, reason: clean_reason(reason), expires: now + t.ask_ms }),
            screen: 0,
            watchers: 0,
            watched: false,
            control_used: false,
            hotkey: false,
        }
    }

    /// The sharer answered the waiting question. Returns the question answered.
    pub fn answer(&mut self, allow: bool, now: i64, t: &Times) -> Result<Ask, &'static str> {
        let ask = self.ask.clone().ok_or("There's no question waiting")?;
        if now >= ask.expires {
            return Err("That question has run out of time");
        }
        self.ask = None;
        if allow {
            match ask.kind {
                Kind::View => {
                    self.live = true;
                    self.started = now;
                    self.ends = now + t.session_ms;
                }
                Kind::Control => {
                    self.mode = Mode::Control;
                    self.control_used = true;
                }
                Kind::More => self.ends = now + t.session_ms,
            }
        }
        Ok(ask)
    }

    /// The helper asks for control or more time in a live session.
    pub fn ask_more(&mut self, kind: Kind, serial: u64, now: i64, t: &Times) -> Result<(), &'static str> {
        if !self.live || kind == Kind::View {
            return Err("That remote help session isn't running");
        }
        if self.ask.is_some() {
            return Err("They haven't answered your last question yet");
        }
        self.ask = Some(Ask { serial, kind, reason: String::new(), expires: now + t.ask_ms });
        Ok(())
    }

    /// Back to view only. Returns whether it was in control.
    pub fn view_only(&mut self) -> bool {
        let was = self.mode == Mode::Control;
        self.mode = Mode::View;
        if self.ask.as_ref().is_some_and(|a| a.kind == Kind::Control) {
            self.ask = None;
        }
        was
    }

    pub fn left_ms(&self, now: i64) -> i64 {
        if self.live {
            (self.ends - now).max(0)
        } else {
            0
        }
    }

    pub fn tick(&mut self, now: i64, t: &Times) -> Tick {
        if !self.live {
            return match &self.ask {
                Some(a) if now >= a.expires => Tick::End(Ending::NoAnswer),
                _ => Tick::Nothing,
            };
        }
        if now >= self.ends {
            return Tick::End(Ending::TimeUp);
        }
        if !self.watched && now - self.started >= t.watch_ms {
            return Tick::End(Ending::NeverWatched);
        }
        if let Some(a) = &self.ask {
            if now >= a.expires {
                let s = a.serial;
                self.ask = None;
                return Tick::AskExpired(s);
            }
        }
        Tick::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> Times {
        Times::default()
    }

    #[test]
    fn a_session_starts_as_a_question_and_only_allow_makes_it_live() {
        let mut s = Share::new("id", "p", "Riley", "  sign in\nhelp  ", 1, 1000, &t());
        assert!(!s.live);
        assert_eq!(s.ask.as_ref().unwrap().reason, "sign in help");
        assert_eq!(s.tick(30_000, &t()), Tick::Nothing);
        let a = s.answer(true, 30_000, &t()).unwrap();
        assert_eq!(a.kind, Kind::View);
        assert!(s.live);
        assert_eq!(s.mode, Mode::View, "seeing never includes control");
        assert_eq!(s.ends, 30_000 + 15 * 60_000);
    }

    #[test]
    fn no_answer_in_60_seconds_is_a_no() {
        let mut s = Share::new("id", "p", "Riley", "", 1, 0, &t());
        assert_eq!(s.tick(59_999, &t()), Tick::Nothing);
        assert_eq!(s.tick(60_000, &t()), Tick::End(Ending::NoAnswer));
        assert!(s.answer(true, 60_000, &t()).is_err(), "a late Allow does nothing");
        assert!(!s.live);
    }

    #[test]
    fn saying_no_leaves_it_not_live() {
        let mut s = Share::new("id", "p", "Riley", "", 1, 0, &t());
        s.answer(false, 10, &t()).unwrap();
        assert!(!s.live);
        assert!(s.answer(true, 20, &t()).is_err(), "the question is gone once answered");
    }

    #[test]
    fn control_is_a_second_question() {
        let mut s = Share::new("id", "p", "Riley", "", 1, 0, &t());
        assert!(s.ask_more(Kind::Control, 2, 0, &t()).is_err(), "not before the session is live");
        s.answer(true, 0, &t()).unwrap();
        s.watched = true;
        s.ask_more(Kind::Control, 2, 100, &t()).unwrap();
        assert!(s.ask_more(Kind::More, 3, 100, &t()).is_err(), "one question at a time");
        assert_eq!(s.mode, Mode::View);
        s.answer(true, 200, &t()).unwrap();
        assert_eq!(s.mode, Mode::Control);
        assert!(s.view_only());
        assert_eq!(s.mode, Mode::View);
        // Asking again needs a new Allow.
        s.ask_more(Kind::Control, 4, 300, &t()).unwrap();
        s.answer(false, 400, &t()).unwrap();
        assert_eq!(s.mode, Mode::View);
    }

    #[test]
    fn an_unanswered_control_question_expires_but_the_session_goes_on() {
        let mut s = Share::new("id", "p", "Riley", "", 1, 0, &t());
        s.answer(true, 0, &t()).unwrap();
        s.watched = true;
        s.ask_more(Kind::Control, 7, 1000, &t()).unwrap();
        assert_eq!(s.tick(61_000, &t()), Tick::AskExpired(7));
        assert!(s.live && s.ask.is_none() && s.mode == Mode::View);
    }

    #[test]
    fn time_is_up_after_15_minutes_unless_more_is_allowed() {
        let mut s = Share::new("id", "p", "Riley", "", 1, 0, &t());
        s.answer(true, 0, &t()).unwrap();
        s.watched = true;
        assert_eq!(s.left_ms(60_000), 14 * 60_000);
        s.ask_more(Kind::More, 2, 14 * 60_000, &t()).unwrap();
        s.answer(true, 14 * 60_000, &t()).unwrap();
        assert_eq!(s.tick(15 * 60_000, &t()), Tick::Nothing);
        assert_eq!(s.tick(29 * 60_000, &t()), Tick::End(Ending::TimeUp));
    }

    #[test]
    fn a_session_nobody_watches_ends() {
        let mut s = Share::new("id", "p", "Riley", "", 1, 0, &t());
        s.answer(true, 0, &t()).unwrap();
        assert_eq!(s.tick(20_000, &t()), Tick::End(Ending::NeverWatched));
    }

    #[test]
    fn view_only_drops_a_waiting_control_question() {
        let mut s = Share::new("id", "p", "Riley", "", 1, 0, &t());
        s.answer(true, 0, &t()).unwrap();
        s.ask_more(Kind::Control, 2, 0, &t()).unwrap();
        assert!(!s.view_only());
        assert!(s.ask.is_none());
    }
}
