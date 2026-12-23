//! Remote help: one paired person sees (and, if allowed, controls) the other's screen for a short,
//! watched session, like Quick Assist. It is never unattended access:
//!
//! - **Off until switched on.** Requests reach this PC only when its user turned on "Let paired
//!   people ask to see my screen". Requests from anyone not paired and confirmed never get here.
//! - **Every step is a question** the sharer answers with Allow: seeing the screen, then control,
//!   then more time. Unanswered questions run out after 60 seconds. Nothing can be pre-approved.
//! - **Always visible and easy to stop.** While a session runs the app shows a bar and a colored
//!   border (see [`AssistStatus::sharing`]), a global stop key works, local mouse and keyboard
//!   always win over remote input, and the session ends by itself after 15 minutes.
//! - **Nothing is recorded.** Frames live in memory only; each side keeps a log line (who, when,
//!   how long, view or control).
//!
//! The screen travels as JPEG frames on one QUIC stream the helper opens ([`Request::AssistWatch`]),
//! sent only when the picture changed. Input comes back in small batches ([`Request::AssistInput`]).

pub mod input;
pub mod state;
#[cfg(windows)]
mod win;
pub mod window;

use crate::store::now_ms;
use crate::wire::{self, Request};
use crate::{code, Change, Crew};
use anyhow::{anyhow, bail, Result};
use input::{Gate, InputEvent, OsInput, Rect};
use serde::Serialize;
use serde_json::{json, Value};
use state::{Ending, Kind, Mode, Share, Tick, Times};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{oneshot, Notify};

/// Frames are scaled down to at most this wide.
pub const MAX_WIDTH: u32 = 1600;
const JPEG_QUALITY: u8 = 60;
/// The global stop key, as shown to the sharer.
pub const STOP_KEY: &str = "Ctrl+Alt+End";
const LOG_FILE: &str = "assist-log.json";
const LOG_KEEP: usize = 200;

/// One screen of the sharer's PC.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    /// Physical pixels on the whole desktop.
    pub rect: Rect,
    pub primary: bool,
}

/// A captured picture: `w` x `h`, 4 bytes a pixel (blue, green, red, unused), top row first.
pub struct Grab {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

/// The sharer's desktop: screens, capture, input and the stop key. Windows has a real one;
/// tests use a fake.
pub trait Desk: Send + Sync + 'static {
    /// The screens, primary first.
    fn screens(&self) -> Vec<Screen>;
    /// The whole desktop (all screens).
    fn desktop(&self) -> Rect;
    /// Captures `area`, scaled to at most `max_w` wide, with the pointer drawn in.
    fn grab(&self, area: Rect, max_w: u32) -> Result<Grab>;
    /// A secure screen (a UAC prompt, Ctrl+Alt+Del, the lock screen) is up: it can't be seen or
    /// clicked remotely.
    fn secure(&self) -> bool {
        false
    }
    fn send(&self, input: &[OsInput]) -> Result<()>;
    /// Starts watching for the sharer's own input and the stop key, which calls `on_stop`.
    /// Returns whether the stop key could be registered.
    fn guard(&self, on_stop: Arc<dyn Fn() + Send + Sync>) -> bool;
    fn unguard(&self);
    /// When the sharer last used their own mouse or keyboard (ms since 1970; 0 = not seen).
    fn last_local(&self) -> i64;
}

/// This computer's desktop, where remote help can share it.
pub fn system_desk() -> Option<Arc<dyn Desk>> {
    #[cfg(windows)]
    {
        Some(Arc::new(win::WinDesk::default()))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Why this computer can't share its screen, for the settings and for a helper who asks.
pub fn unsupported_text() -> &'static str {
    if cfg!(target_os = "macos") {
        "Remote help from a Mac isn't supported yet"
    } else {
        "Remote help from this kind of computer isn't supported yet"
    }
}

/// The frame size for a screen `w` x `h` scaled to at most `max_w` wide.
pub fn out_size(w: i32, h: i32, max_w: u32) -> (i32, i32) {
    if w <= 0 || h <= 0 {
        return (1, 1);
    }
    let ow = (w as u32).min(max_w.max(1)) as i32;
    let oh = ((h as f64) * (ow as f64) / (w as f64)).round().max(1.0) as i32;
    (ow, oh)
}

pub fn encode_jpeg(g: &Grab, quality: u8) -> Result<Vec<u8>> {
    if g.w == 0 || g.h == 0 || g.w > u16::MAX as u32 || g.h > u16::MAX as u32 || g.bgra.len() < (g.w * g.h * 4) as usize {
        bail!("bad frame");
    }
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, quality).encode(&g.bgra, g.w as u16, g.h as u16, jpeg_encoder::ColorType::Bgra).map_err(|e| anyhow!("couldn't encode a frame: {e}"))?;
    Ok(out)
}

/// A frame on the helper's side.
pub struct Frame {
    pub seq: u64,
    pub w: u32,
    pub h: u32,
    pub jpeg: Vec<u8>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ScreenView {
    pub name: String,
    pub primary: bool,
    pub w: i32,
    pub h: i32,
}

fn screen_views(s: &[Screen]) -> Vec<ScreenView> {
    s.iter().map(|s| ScreenView { name: s.name.clone(), primary: s.primary, w: s.rect.w, h: s.rect.h }).collect()
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HelpPhase {
    /// Waiting for them to answer.
    Waiting,
    Live,
    Ended,
}

/// The helper's side of a session.
#[derive(Clone, Debug)]
struct Help {
    id: String,
    peer: String,
    name: String,
    phase: HelpPhase,
    mode: Mode,
    /// Time left as last heard, and when it was heard.
    left_ms: i64,
    left_at: i64,
    asking: Option<Kind>,
    paused: bool,
    secure: bool,
    screens: Vec<ScreenView>,
    screen: usize,
    note: String,
    started: i64,
    control_used: bool,
}

/// A question waiting for this PC's user.
#[derive(Serialize, Clone, Debug)]
pub struct IncomingView {
    pub id: String,
    pub peer: String,
    pub name: String,
    pub kind: Kind,
    pub reason: String,
    pub left_ms: i64,
    pub total_ms: i64,
}

/// This PC's screen is being shared.
#[derive(Serialize, Clone, Debug)]
pub struct SharingView {
    pub id: String,
    pub peer: String,
    pub name: String,
    pub mode: Mode,
    pub left_ms: i64,
    /// Remote input is held back because the sharer is using their own mouse or keyboard.
    pub paused: bool,
    pub screen: usize,
    pub screens: Vec<ScreenView>,
    /// The shared screen in physical desktop pixels, for the border and the bar.
    pub rect: Rect,
    /// The global stop key works.
    pub hotkey: bool,
    pub stop_key: String,
}

/// This PC's user is helping someone.
#[derive(Serialize, Clone, Debug)]
pub struct HelpingView {
    pub id: String,
    pub peer: String,
    pub name: String,
    pub phase: HelpPhase,
    pub mode: Mode,
    pub left_ms: i64,
    /// A question of mine waiting for their answer.
    pub asking: Option<Kind>,
    pub paused: bool,
    pub secure: bool,
    pub screens: Vec<ScreenView>,
    pub screen: usize,
    /// Why it ended, or the answer to the last question.
    pub note: String,
    pub seq: u64,
    /// Their screen was shown at some point (false when they said no or didn't answer).
    pub was_live: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct AssistStatus {
    /// This PC can share its screen.
    pub supported: bool,
    pub unsupported: String,
    /// "Let paired people ask to see my screen" is on.
    pub allowed: bool,
    pub incoming: Option<IncomingView>,
    pub sharing: Option<SharingView>,
    pub helping: Option<HelpingView>,
}

#[derive(Serialize, serde::Deserialize, Clone, Debug)]
pub struct LogEntry {
    pub start: i64,
    pub end: i64,
    pub name: String,
    /// "shared" (they saw my screen) or "helped" (I saw theirs).
    pub role: String,
    pub control: bool,
    /// How it ended.
    pub how: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Answer {
    Allow,
    No,
    NoAnswer,
    Ended,
}

pub(crate) struct Hub {
    desk: Option<Arc<dyn Desk>>,
    times: Mutex<Times>,
    share: Mutex<Option<Share>>,
    help: Mutex<Option<Help>>,
    waiters: Mutex<HashMap<u64, oneshot::Sender<Answer>>>,
    serial: AtomicU64,
    /// Wakes the screen stream when the session changes or ends.
    share_note: Notify,
    gate: Mutex<Gate>,
    /// Peer -> when they may ask again.
    retry: Mutex<HashMap<String, i64>>,
    /// The last session that ended here as a sharer, and why (told to its screen stream).
    last_end: Mutex<Option<(String, String)>>,
    frame: Mutex<Option<Arc<Frame>>>,
    frame_note: Notify,
    help_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    log: Mutex<()>,
}

impl Hub {
    pub(crate) fn new(desk: Option<Arc<dyn Desk>>) -> Hub {
        Hub {
            desk,
            times: Mutex::new(Times::default()),
            share: Mutex::new(None),
            help: Mutex::new(None),
            waiters: Mutex::new(HashMap::new()),
            serial: AtomicU64::new(1),
            share_note: Notify::new(),
            gate: Mutex::new(Gate::default()),
            retry: Mutex::new(HashMap::new()),
            last_end: Mutex::new(None),
            frame: Mutex::new(None),
            frame_note: Notify::new(),
            help_task: Mutex::new(None),
            log: Mutex::new(()),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn safe_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|c| c.is_ascii_alphanumeric())
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::View => "view",
        Kind::Control => "control",
        Kind::More => "more",
    }
}

/// An error from the other app, in words for the helper.
fn friendly(name: &str, e: &anyhow::Error) -> String {
    let m = e.to_string();
    if m.contains("unreadable message") || m.contains("unknown variant") {
        format!("{name}'s app needs an update for remote help")
    } else {
        m
    }
}

impl Crew {
    fn hub(&self) -> &Hub {
        &self.inner.assist
    }

    fn times(&self) -> Times {
        *lock(&self.hub().times)
    }

    #[cfg(test)]
    pub(crate) fn set_assist_times(&self, t: Times) {
        *lock(&self.hub().times) = t;
    }

    fn assist_changed(&self) {
        self.inner.host.changed(Change::Assist);
    }

    fn answer_waiter(&self, serial: u64, a: Answer) {
        if let Some(tx) = lock(&self.hub().waiters).remove(&serial) {
            let _ = tx.send(a);
        }
    }

    // ---------------------------------------------------------------- settings and status

    /// "Let paired people ask to see my screen". Turning it off ends a session that is sharing.
    pub fn set_assist_allowed(&self, on: bool) -> Result<()> {
        if on && self.hub().desk.is_none() {
            bail!("{}", unsupported_text());
        }
        self.update(|st| {
            st.assist_allowed = on;
            Ok(())
        })?;
        if !on {
            self.end_share("You turned off remote help", false);
        }
        self.assist_changed();
        Ok(())
    }

    pub fn assist_status(&self) -> AssistStatus {
        let now = now_ms();
        let t = self.times();
        let allowed = self.lock().assist_allowed;
        let desk = self.hub().desk.clone();
        let (incoming, sharing) = match lock(&self.hub().share).clone() {
            None => (None, None),
            Some(s) => {
                let incoming = s.ask.as_ref().map(|a| IncomingView {
                    id: s.id.clone(),
                    peer: s.peer.clone(),
                    name: s.name.clone(),
                    kind: a.kind,
                    reason: a.reason.clone(),
                    left_ms: (a.expires - now).max(0),
                    total_ms: t.ask_ms,
                });
                let sharing = (s.live).then(|| {
                    let screens = desk.as_ref().map(|d| d.screens()).unwrap_or_default();
                    let i = s.screen.min(screens.len().saturating_sub(1));
                    let paused = s.mode == Mode::Control && desk.as_ref().is_some_and(|d| Gate::local_active(now, d.last_local(), t.pause_ms));
                    SharingView {
                        id: s.id.clone(),
                        peer: s.peer.clone(),
                        name: s.name.clone(),
                        mode: s.mode,
                        left_ms: s.left_ms(now),
                        paused,
                        screen: i,
                        rect: screens.get(i).map(|x| x.rect).unwrap_or_default(),
                        screens: screen_views(&screens),
                        hotkey: s.hotkey,
                        stop_key: STOP_KEY.into(),
                    }
                });
                (incoming, sharing)
            }
        };
        let seq = lock(&self.hub().frame).as_ref().map(|f| f.seq).unwrap_or(0);
        let helping = lock(&self.hub().help).clone().map(|h| HelpingView {
            id: h.id,
            peer: h.peer,
            name: h.name,
            phase: h.phase,
            mode: h.mode,
            left_ms: if h.phase == HelpPhase::Live { (h.left_ms - (now - h.left_at)).max(0) } else { 0 },
            asking: h.asking,
            paused: h.paused,
            secure: h.secure,
            screens: h.screens,
            screen: h.screen,
            note: h.note,
            seq,
            was_live: h.started > 0,
        });
        AssistStatus { supported: desk.is_some(), unsupported: if desk.is_some() { String::new() } else { unsupported_text().into() }, allowed, incoming, sharing, helping }
    }

    /// Past sessions, newest first.
    pub fn assist_log(&self) -> Vec<LogEntry> {
        let mut v: Vec<LogEntry> = std::fs::read_to_string(self.inner.dir.join(LOG_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        v.reverse();
        v
    }

    fn log_session(&self, e: LogEntry) {
        let _g = lock(&self.hub().log);
        let f = self.inner.dir.join(LOG_FILE);
        let mut v: Vec<LogEntry> = std::fs::read_to_string(&f).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        v.push(e);
        if v.len() > LOG_KEEP {
            v.drain(..v.len() - LOG_KEEP);
        }
        let _ = std::fs::create_dir_all(&self.inner.dir);
        let _ = std::fs::write(f, serde_json::to_vec_pretty(&v).unwrap_or_default());
    }

    // ---------------------------------------------------------------- the sharer, on this PC

    /// The sharer's answer to the waiting question (`id` is the session's).
    pub fn assist_answer(&self, id: &str, allow: bool) -> Result<()> {
        let now = now_ms();
        let t = self.times();
        let (ask, became_live) = {
            let mut sh = lock(&self.hub().share);
            let s = sh.as_mut().filter(|s| s.id == id).ok_or_else(|| anyhow!("That request is gone"))?;
            let was_live = s.live;
            let ask = s.answer(allow, now, &t).map_err(|e| anyhow!(e))?;
            (ask, !was_live && s.live)
        };
        self.answer_waiter(ask.serial, if allow { Answer::Allow } else { Answer::No });
        if ask.kind == Kind::View && !allow {
            self.end_share("You said no", true);
        }
        if became_live {
            self.guard_on();
        }
        self.hub().share_note.notify_waiters();
        self.assist_changed();
        Ok(())
    }

    fn guard_on(&self) {
        let Some(desk) = self.hub().desk.clone() else { return };
        let weak = Arc::downgrade(&self.inner);
        let on_stop: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if let Some(inner) = weak.upgrade() {
                let c = Crew { inner };
                // Off the key-watching thread: ending the session stops that thread.
                std::thread::spawn(move || c.end_share(&format!("You pressed {STOP_KEY}"), false));
            }
        });
        let ok = desk.guard(on_stop);
        if let Some(s) = lock(&self.hub().share).as_mut() {
            s.hotkey = ok;
        }
    }

    /// Back to view only: the helper's mouse and keys stop at once.
    pub fn assist_view_only(&self) -> Result<()> {
        let was = {
            let mut sh = lock(&self.hub().share);
            let s = sh.as_mut().filter(|s| s.live).ok_or_else(|| anyhow!("Nobody is seeing your screen"))?;
            let ask = s.ask.clone();
            let was = s.view_only();
            if let Some(a) = ask.filter(|a| a.kind == Kind::Control) {
                self.answer_waiter(a.serial, Answer::No);
            }
            was
        };
        if was {
            self.release_held();
        }
        self.hub().share_note.notify_waiters();
        self.assist_changed();
        Ok(())
    }

    fn release_held(&self) {
        let up = lock(&self.hub().gate).release_all();
        if let (false, Some(d)) = (up.is_empty(), self.hub().desk.as_ref()) {
            let _ = d.send(&up);
        }
    }

    /// Ends the session this PC shares, if any. `retry` = they wait a little before asking again.
    pub(crate) fn end_share(&self, why: &str, retry: bool) {
        // The reason and the log line are written before the session is gone: whoever sees it gone
        // (the sharer's window, the helper's screen stream) asks for them right away.
        let s = {
            let mut share = lock(&self.hub().share);
            let Some(s) = share.as_ref() else { return };
            *lock(&self.hub().last_end) = Some((s.id.clone(), why.to_string()));
            if s.live {
                self.log_session(LogEntry { start: s.started, end: now_ms(), name: s.name.clone(), role: "shared".into(), control: s.control_used, how: why.into() });
            }
            let Some(s) = share.take() else { return };
            s
        };
        if let Some(a) = &s.ask {
            self.answer_waiter(a.serial, Answer::Ended);
        }
        if retry {
            lock(&self.hub().retry).insert(s.peer.clone(), now_ms() + self.times().retry_ms);
        }
        if s.live {
            if let Some(d) = &self.hub().desk {
                d.unguard();
            }
            self.release_held();
        }
        self.hub().share_note.notify_waiters();
        self.assist_changed();
    }

    /// Stops a session by its id: one this PC shares, or one where this PC's user helps.
    pub fn assist_stop(&self, id: &str) {
        let mine = lock(&self.hub().share).as_ref().is_some_and(|s| s.id == id);
        if mine {
            let asking = lock(&self.hub().share).as_ref().is_some_and(|s| !s.live);
            self.end_share(if asking { "You said no" } else { "You stopped it" }, asking);
        }
        let help = lock(&self.hub().help).clone().filter(|h| h.id == id && h.phase != HelpPhase::Ended);
        if let Some(h) = help {
            self.end_help(id, if h.phase == HelpPhase::Waiting { "You cancelled the request" } else { "You stopped it" });
            let c = self.clone();
            tokio::spawn(async move {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(10), c.call(&h.peer, &Request::AssistStop { id: h.id.clone() }, &[])).await;
            });
        }
    }

    /// Ends everything (Crew turned off, the app closing).
    pub(crate) fn assist_end_all(&self, why: &str) {
        self.end_share(why, false);
        let id = lock(&self.hub().help).as_ref().filter(|h| h.phase != HelpPhase::Ended).map(|h| h.id.clone());
        if let Some(id) = id {
            self.end_help(&id, why);
        }
    }

    /// Ends sessions with someone who was unpaired.
    pub(crate) fn assist_forget(&self, peer: &str) {
        if lock(&self.hub().share).as_ref().is_some_and(|s| s.peer == peer) {
            self.end_share("You unpaired them", false);
        }
        let id = lock(&self.hub().help).as_ref().filter(|h| h.peer == peer && h.phase != HelpPhase::Ended).map(|h| h.id.clone());
        if let Some(id) = id {
            self.end_help(&id, "You unpaired them");
        }
    }

    /// Runs out questions and sessions on time. Called about 4 times a second.
    pub(crate) fn assist_tick(&self) {
        let now = now_ms();
        let t = self.times();
        let tick = match lock(&self.hub().share).as_mut() {
            Some(s) => s.tick(now, &t),
            None => return,
        };
        match tick {
            Tick::Nothing => {}
            Tick::AskExpired(serial) => {
                self.answer_waiter(serial, Answer::NoAnswer);
                self.hub().share_note.notify_waiters();
                self.assist_changed();
            }
            Tick::End(e) => match e {
                Ending::NoAnswer => {
                    let serial = lock(&self.hub().share).as_ref().and_then(|s| s.ask.as_ref().map(|a| a.serial));
                    if let Some(serial) = serial {
                        self.answer_waiter(serial, Answer::NoAnswer);
                    }
                    self.end_share("You didn't answer", true)
                }
                Ending::TimeUp => self.end_share("Time was up", false),
                Ending::NeverWatched => self.end_share("The helper's app didn't connect", false),
            },
        }
    }

    // ---------------------------------------------------------------- answering the helper

    pub(crate) async fn serve_assist_ask(&self, remote: &str, id: &str, kind: Kind, reason: &str) -> Result<Value> {
        if !safe_id(id) {
            bail!("bad session id");
        }
        let me = self.lock().name.clone();
        if self.hub().desk.is_none() {
            bail!("{}", unsupported_text());
        }
        let name = self.peer(remote).map(|p| p.name).unwrap_or_else(|| "Someone".into());
        let now = now_ms();
        let t = self.times();
        let serial = self.hub().serial.fetch_add(1, Ordering::SeqCst);
        {
            let mut sh = lock(&self.hub().share);
            match kind {
                Kind::View => {
                    if !self.lock().assist_allowed {
                        bail!("{me} hasn't turned on remote help. They can turn it on in Crew.");
                    }
                    if let Some(s) = sh.as_ref() {
                        if s.peer == remote && s.id == id {
                            bail!("You already asked");
                        }
                        bail!("{me} is already in a remote help session. Try again later.");
                    }
                    if lock(&self.hub().retry).get(remote).is_some_and(|until| *until > now) {
                        bail!("Wait a little before asking {me} again");
                    }
                    *sh = Some(Share::new(id, remote, &name, reason, serial, now, &t));
                }
                Kind::Control | Kind::More => {
                    let s = sh.as_mut().filter(|s| s.id == id && s.peer == remote).ok_or_else(|| anyhow!("That remote help session has ended"))?;
                    if kind == Kind::Control && s.mode == Mode::Control {
                        return Ok(json!({"ok": true, "answer": "allow"}));
                    }
                    s.ask_more(kind, serial, now, &t).map_err(|e| anyhow!(e))?;
                }
            }
        }
        let (tx, rx) = oneshot::channel();
        lock(&self.hub().waiters).insert(serial, tx);
        self.assist_changed();
        let wait = std::time::Duration::from_millis((t.ask_ms + 5_000) as u64);
        let answer = match tokio::time::timeout(wait, rx).await {
            Ok(Ok(a)) => a,
            _ => Answer::NoAnswer,
        };
        lock(&self.hub().waiters).remove(&serial);
        match answer {
            Answer::Allow => Ok(json!({"ok": true, "answer": "allow"})),
            Answer::No => bail!("{me} said no"),
            Answer::NoAnswer => bail!("{me} didn't answer"),
            Answer::Ended => bail!("{me} stopped remote help"),
        }
    }

    fn live_share(&self, remote: &str, id: &str) -> Result<Share> {
        lock(&self.hub().share).clone().filter(|s| s.id == id && s.peer == remote && s.live).ok_or_else(|| anyhow!("That remote help session has ended"))
    }

    pub(crate) fn serve_assist_input(&self, remote: &str, id: &str, events: &[InputEvent]) -> Result<Value> {
        let s = self.live_share(remote, id)?;
        if s.mode != Mode::Control {
            bail!("Control is off");
        }
        let desk = self.hub().desk.clone().ok_or_else(|| anyhow!("{}", unsupported_text()))?;
        let screens = desk.screens();
        let screen = screens.get(s.screen).or(screens.first()).ok_or_else(|| anyhow!("No screen to control"))?;
        let os = input::to_os(events, screen.rect, desk.desktop());
        let t = self.times();
        let (out, paused) = lock(&self.hub().gate).pass(os, now_ms(), desk.last_local(), t.pause_ms);
        if !out.is_empty() {
            desk.send(&out)?;
        }
        Ok(json!({"ok": true, "paused": paused}))
    }

    pub(crate) fn serve_assist_screen(&self, remote: &str, id: &str, screen: usize) -> Result<Value> {
        self.live_share(remote, id)?;
        let n = self.hub().desk.as_ref().map(|d| d.screens().len()).unwrap_or(0);
        if screen >= n {
            bail!("No such screen");
        }
        if let Some(s) = lock(&self.hub().share).as_mut() {
            s.screen = screen;
        }
        self.release_held();
        self.hub().share_note.notify_waiters();
        self.assist_changed();
        Ok(json!({"ok": true}))
    }

    pub(crate) fn serve_assist_stop(&self, remote: &str, id: &str) -> Result<Value> {
        let name = self.peer(remote).map(|p| p.name).unwrap_or_else(|| "They".into());
        if lock(&self.hub().share).as_ref().is_some_and(|s| s.id == id && s.peer == remote) {
            let asking = lock(&self.hub().share).as_ref().is_some_and(|s| !s.live);
            self.end_share(&if asking { format!("{name} cancelled the request") } else { format!("{name} stopped it") }, false);
        }
        if lock(&self.hub().help).as_ref().is_some_and(|h| h.id == id && h.peer == remote && h.phase != HelpPhase::Ended) {
            self.end_help(id, &format!("{name} stopped it"));
        }
        Ok(json!({"ok": true}))
    }

    /// The screen stream: frames while the session is live, then why it ended.
    pub(crate) async fn serve_assist_watch(&self, remote: &str, id: &str, mut send: iroh::endpoint::SendStream) {
        let start = {
            let mut sh = lock(&self.hub().share);
            match sh.as_mut().filter(|s| s.id == id && s.peer == remote && s.live) {
                None => Err("That remote help session has ended"),
                Some(s) if s.watchers > 0 => Err("Their screen is already open in another window"),
                Some(s) => {
                    s.watchers += 1;
                    s.watched = true;
                    Ok(())
                }
            }
        };
        if let Err(e) = start {
            let _ = wire::write_frame(&mut send, &json!({"ok": false, "error": e}), &[]).await;
            return;
        }
        let desk = self.hub().desk.clone().expect("a live session has a desk");
        let t = self.times();
        let mut prev: Vec<u8> = Vec::new();
        let mut last_screen = usize::MAX;
        let mut last_write = 0i64;
        let mut seq = 0u64;
        let why = loop {
            let wake = self.hub().share_note.notified();
            tokio::pin!(wake);
            wake.as_mut().enable();
            let Some(s) = lock(&self.hub().share).clone().filter(|s| s.id == id) else {
                let why = lock(&self.hub().last_end).clone().filter(|(i, _)| i == id).map(|(_, w)| w).unwrap_or_else(|| "Remote help ended".into());
                break why;
            };
            let now = now_ms();
            let screens = desk.screens();
            let i = s.screen.min(screens.len().saturating_sub(1));
            let secure = desk.secure();
            let mut head = json!({
                "ok": true,
                "mode": s.mode,
                "left_ms": s.left_ms(now),
                "paused": s.mode == Mode::Control && Gate::local_active(now, desk.last_local(), t.pause_ms),
                "secure": secure,
                "screen": i,
                "screens": screen_views(&screens),
                "asking": s.ask.as_ref().map(|a| kind_name(a.kind)),
            });
            let mut blob = Vec::new();
            if let (false, Some(area)) = (secure, screens.get(i).map(|x| x.rect)) {
                let d = desk.clone();
                let force = i != last_screen;
                let old = std::mem::take(&mut prev);
                let got = tokio::task::spawn_blocking(move || -> (Vec<u8>, Result<Option<(u32, u32, Vec<u8>)>>) {
                    match d.grab(area, MAX_WIDTH) {
                        Err(e) => (old, Err(e)),
                        Ok(g) if !force && g.bgra == old => (old, Ok(None)),
                        Ok(g) => {
                            let j = encode_jpeg(&g, JPEG_QUALITY).map(|j| Some((g.w, g.h, j)));
                            (g.bgra, j)
                        }
                    }
                })
                .await;
                match got {
                    Ok((p, Ok(Some((w, h, jpeg))))) => {
                        prev = p;
                        seq += 1;
                        last_screen = i;
                        head["seq"] = json!(seq);
                        head["w"] = json!(w);
                        head["h"] = json!(h);
                        blob = jpeg;
                    }
                    Ok((p, Ok(None))) => prev = p,
                    Ok((p, Err(_))) => {
                        prev = p;
                        head["note"] = json!("capture");
                    }
                    Err(_) => {}
                }
            }
            if !blob.is_empty() || now - last_write >= t.beat_ms {
                if wire::write_part(&mut send, &head, &blob).await.is_err() {
                    break format!("The connection to {} was lost", s.name);
                }
                last_write = now;
            }
            let _ = tokio::time::timeout(std::time::Duration::from_millis(t.frame_ms), wake).await;
        };
        let _ = wire::write_part(&mut send, &json!({"ok": true, "end": why}), &[]).await;
        let _ = send.finish();
        let still = {
            let mut sh = lock(&self.hub().share);
            match sh.as_mut().filter(|s| s.id == id) {
                Some(s) => {
                    s.watchers = s.watchers.saturating_sub(1);
                    true
                }
                None => false,
            }
        };
        if still {
            self.end_share(&why, false);
        }
    }

    // ---------------------------------------------------------------- the helper, on this PC

    /// Asks `peer` to see their screen. Returns at once with the session id; the answer shows up
    /// in [`Crew::assist_status`].
    pub fn assist_request(&self, peer: &str, reason: &str) -> Result<String> {
        let p = self.peer(peer).ok_or_else(|| anyhow!("Not paired with them"))?;
        if !p.confirmed {
            bail!("Check the security code with {} first", p.name);
        }
        let id = code::random_hex(8);
        {
            let mut h = lock(&self.hub().help);
            if h.as_ref().is_some_and(|h| h.phase != HelpPhase::Ended) {
                bail!("Finish the remote help session you're in first");
            }
            *h = Some(Help {
                id: id.clone(),
                peer: peer.into(),
                name: p.name.clone(),
                phase: HelpPhase::Waiting,
                mode: Mode::View,
                left_ms: 0,
                left_at: 0,
                asking: Some(Kind::View),
                paused: false,
                secure: false,
                screens: vec![],
                screen: 0,
                note: String::new(),
                started: 0,
                control_used: false,
            });
        }
        *lock(&self.hub().frame) = None;
        self.assist_changed();
        let c = self.clone();
        let (peer, reason, sid) = (peer.to_string(), state::clean_reason(reason), id.clone());
        tokio::spawn(async move {
            let r = c.call(&peer, &Request::AssistAsk { id: sid.clone(), kind: Kind::View, reason }, &[]).await;
            let waiting = lock(&c.hub().help).as_ref().is_some_and(|h| h.id == sid && h.phase == HelpPhase::Waiting);
            if !waiting {
                return;
            }
            match r {
                Ok(_) => {
                    if let Some(h) = lock(&c.hub().help).as_mut() {
                        h.phase = HelpPhase::Live;
                        h.asking = None;
                        h.started = now_ms();
                    }
                    c.assist_changed();
                    let w = c.clone();
                    let task = tokio::spawn(async move { w.help_watch(&peer, &sid).await });
                    *lock(&c.hub().help_task) = Some(task);
                }
                Err(e) => {
                    let name = lock(&c.hub().help).as_ref().map(|h| h.name.clone()).unwrap_or_default();
                    c.end_help(&sid, &friendly(&name, &e));
                }
            }
        });
        Ok(id)
    }

    /// Asks for control, or for more time, in the session I'm helping in.
    pub fn assist_ask(&self, kind: Kind) -> Result<()> {
        if kind == Kind::View {
            bail!("Use assist_request to start");
        }
        let (peer, id) = {
            let mut g = lock(&self.hub().help);
            let h = g.as_mut().filter(|h| h.phase == HelpPhase::Live).ok_or_else(|| anyhow!("You're not helping anyone right now"))?;
            if h.asking.is_some() {
                bail!("{} hasn't answered yet", h.name);
            }
            h.asking = Some(kind);
            h.note.clear();
            (h.peer.clone(), h.id.clone())
        };
        self.assist_changed();
        let c = self.clone();
        tokio::spawn(async move {
            let r = c.call(&peer, &Request::AssistAsk { id: id.clone(), kind, reason: String::new() }, &[]).await;
            if let Some(h) = lock(&c.hub().help).as_mut().filter(|h| h.id == id) {
                h.asking = None;
                match r {
                    Ok(_) => {
                        if kind == Kind::Control {
                            h.mode = Mode::Control;
                            h.control_used = true;
                        }
                        if kind == Kind::More {
                            h.left_ms = c.times().session_ms;
                            h.left_at = now_ms();
                        }
                    }
                    Err(e) => h.note = friendly(&h.name, &e),
                }
            }
            c.assist_changed();
        });
        Ok(())
    }

    /// My mouse and keys, for the screen I'm helping with. Returns whether they're paused
    /// because the other person is using their own mouse or keyboard.
    pub async fn assist_input(&self, events: Vec<InputEvent>) -> Result<bool> {
        let (peer, id) = lock(&self.hub().help)
            .as_ref()
            .filter(|h| h.phase == HelpPhase::Live && h.mode == Mode::Control)
            .map(|h| (h.peer.clone(), h.id.clone()))
            .ok_or_else(|| anyhow!("You don't have control"))?;
        let events: Vec<InputEvent> = events.into_iter().take(input::MAX_BATCH).collect();
        let (v, _) = self.call(&peer, &Request::AssistInput { id, events }, &[]).await?;
        let paused = v["paused"].as_bool().unwrap_or(false);
        if let Some(h) = lock(&self.hub().help).as_mut() {
            h.paused = paused;
        }
        Ok(paused)
    }

    /// Switches to another of their screens.
    pub async fn assist_screen(&self, screen: usize) -> Result<()> {
        let (peer, id) = lock(&self.hub().help).as_ref().filter(|h| h.phase == HelpPhase::Live).map(|h| (h.peer.clone(), h.id.clone())).ok_or_else(|| anyhow!("You're not helping anyone right now"))?;
        self.call(&peer, &Request::AssistScreen { id, screen }, &[]).await?;
        Ok(())
    }

    /// The newest frame after `after`, waiting up to `wait_ms` for one.
    pub async fn assist_frame(&self, after: u64, wait_ms: u64) -> Option<Arc<Frame>> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(wait_ms);
        loop {
            let note = self.hub().frame_note.notified();
            tokio::pin!(note);
            note.as_mut().enable();
            if let Some(f) = lock(&self.hub().frame).clone().filter(|f| f.seq > after) {
                return Some(f);
            }
            if tokio::time::timeout_at(deadline, note).await.is_err() {
                return None;
            }
        }
    }

    /// Clears a session that ended from the helper's view.
    pub fn assist_dismiss(&self) {
        let mut h = lock(&self.hub().help);
        if h.as_ref().is_some_and(|h| h.phase == HelpPhase::Ended) {
            *h = None;
        }
        drop(h);
        self.assist_changed();
    }

    fn end_help(&self, id: &str, why: &str) {
        let ended = {
            let mut g = lock(&self.hub().help);
            match g.as_mut().filter(|h| h.id == id && h.phase != HelpPhase::Ended) {
                None => return,
                Some(h) => {
                    let was = h.clone();
                    h.phase = HelpPhase::Ended;
                    h.asking = None;
                    h.paused = false;
                    h.note = why.to_string();
                    was
                }
            }
        };
        if let Some(t) = lock(&self.hub().help_task).take() {
            t.abort();
        }
        // Nothing of their screen is kept.
        *lock(&self.hub().frame) = None;
        self.hub().frame_note.notify_waiters();
        if ended.phase == HelpPhase::Live {
            self.log_session(LogEntry { start: ended.started, end: now_ms(), name: ended.name.clone(), role: "helped".into(), control: ended.control_used, how: why.into() });
        }
        self.assist_changed();
    }

    async fn help_watch(&self, peer: &str, id: &str) {
        let r: Result<String> = async {
            let p = self.peer(peer).ok_or_else(|| anyhow!("Not paired with them"))?;
            let conn = self.connection(&p).await?;
            let (mut send, mut recv) = conn.open_bi().await.map_err(|e| anyhow!("connection lost: {e}"))?;
            wire::write_frame(&mut send, &Request::AssistWatch { id: id.to_string() }, &[]).await?;
            loop {
                let (head, n) = wire::read_head::<Value>(&mut recv).await?;
                if n > 8 << 20 {
                    bail!("frame too large");
                }
                let blob = wire::read_blob(&mut recv, n).await?;
                if head["ok"].as_bool() != Some(true) {
                    bail!("{}", head["error"].as_str().unwrap_or("the other side refused"));
                }
                if let Some(end) = head["end"].as_str() {
                    return Ok(end.to_string());
                }
                let mut changed = false;
                {
                    let mut g = lock(&self.hub().help);
                    let Some(h) = g.as_mut().filter(|h| h.id == id && h.phase == HelpPhase::Live) else { return Ok("Remote help ended".into()) };
                    let mode = if head["mode"] == "control" { Mode::Control } else { Mode::View };
                    let paused = head["paused"].as_bool().unwrap_or(false);
                    let secure = head["secure"].as_bool().unwrap_or(false);
                    let screens: Vec<ScreenView> = head["screens"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .take(16)
                                .map(|s| ScreenView {
                                    name: s["name"].as_str().unwrap_or("Screen").chars().take(40).collect(),
                                    primary: s["primary"].as_bool().unwrap_or(false),
                                    w: s["w"].as_i64().unwrap_or(0) as i32,
                                    h: s["h"].as_i64().unwrap_or(0) as i32,
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let screen = head["screen"].as_u64().unwrap_or(0) as usize;
                    if mode != h.mode || paused != h.paused || secure != h.secure || screens != h.screens || screen != h.screen {
                        changed = true;
                    }
                    if mode == Mode::Control {
                        h.control_used = true;
                    }
                    h.mode = mode;
                    h.paused = paused;
                    h.secure = secure;
                    h.screens = screens;
                    h.screen = screen;
                    h.left_ms = head["left_ms"].as_i64().unwrap_or(0);
                    h.left_at = now_ms();
                }
                if !blob.is_empty() {
                    let f = Frame {
                        seq: head["seq"].as_u64().unwrap_or(0),
                        w: head["w"].as_u64().unwrap_or(0) as u32,
                        h: head["h"].as_u64().unwrap_or(0) as u32,
                        jpeg: blob,
                    };
                    *lock(&self.hub().frame) = Some(Arc::new(f));
                    self.hub().frame_note.notify_waiters();
                }
                if changed {
                    self.assist_changed();
                }
            }
        }
        .await;
        let name = self.peer(peer).map(|p| p.name).unwrap_or_else(|| "They".into());
        let why = match r {
            Ok(w) => w,
            Err(e) => {
                let m = friendly(&name, &e);
                if m.contains("connection lost") || m.contains("reading a message") || m.contains("isn't reachable") {
                    format!("The connection to {name} was lost")
                } else {
                    m
                }
            }
        };
        // Clear the task handle first so end_help doesn't abort this very task mid-way.
        lock(&self.hub().help_task).take();
        self.end_help(id, &why);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_keep_the_screen_shape_and_never_grow() {
        assert_eq!(out_size(2560, 1440, 1600), (1600, 900));
        assert_eq!(out_size(1280, 720, 1600), (1280, 720));
        assert_eq!(out_size(3840, 1600, 1600), (1600, 667));
        assert_eq!(out_size(0, 100, 1600), (1, 1));
    }

    #[test]
    fn a_frame_encodes_as_jpeg() {
        let (w, h) = (64u32, 36u32);
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for (i, px) in bgra.chunks_mut(4).enumerate() {
            px[0] = (i % 255) as u8;
            px[1] = 128;
            px[2] = 40;
        }
        let j = encode_jpeg(&Grab { w, h, bgra }, 60).unwrap();
        assert!(j.starts_with(&[0xFF, 0xD8, 0xFF]));
        assert!(encode_jpeg(&Grab { w: 10, h: 10, bgra: vec![0; 4] }, 60).is_err());
    }

    #[test]
    fn reasons_are_one_short_line() {
        assert_eq!(state::clean_reason("a\u{7}b\n\nc"), "a b c");
        assert_eq!(state::clean_reason(&"x".repeat(500)).len(), 200);
    }
}
