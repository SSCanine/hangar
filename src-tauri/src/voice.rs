//! Voice hotkey: hold (or tap) a global key anywhere, talk, and the words go to a Claude chat.
//! Off until you turn it on in Settings > Voice hotkey.
//!
//! - Key: tauri-plugin-global-shortcut (RegisterHotKey), or one push-to-talk button (ptt.rs).
//!   Hangar owns the key while it runs, so no other app sees it. Hold = push to talk (let go
//!   to send). A quick tap = hands-free: it listens until you stop talking or tap again.
//! - Speech: Hangar's CPU speech server (stt/stt_server.py, /listen/*) records the mic and
//!   streams live text; the final pass is the more accurate model. Another server with the
//!   same /listen endpoints can be set in Settings.
//! - Where it goes: the chat you were last in (recent.rs). "Never mind" cancels.
//! - After a short countdown it is sent. Pressing the key again during the countdown cancels.
//! - A small always-on-top HUD ("voice-hud" window: never takes focus, clicks pass through)
//!   shows the live words, then where they are going, with the countdown.

use crate::recent::{self, Candidate};
use crate::{chats, tools};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

/// The speech server Hangar ships (the `hangar-stt` tool).
pub const DEFAULT_SERVER: &str = "http://127.0.0.1:3621";
const STT_TOOL: &str = "hangar-stt";
pub const HUD: &str = "voice-hud";
/// A press shorter than this is a tap (hands-free); longer is hold-to-talk.
const TAP_MS: u128 = 350;
/// Hold-to-talk keeps the mic open this long after the key comes up (the last word).
const RELEASE_TAIL_MS: u64 = 300;
/// Hands-free gives up if nothing was said in this long.
const NOTHING_SAID: Duration = Duration::from_secs(8);
const MAX_LISTEN: Duration = Duration::from_secs(120);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct VoiceSettings {
    pub enabled: bool,
    /// Accelerator text, e.g. "Ctrl+Alt+Space".
    pub hotkey: String,
    /// One key or mouse button that works like the hotkey, whatever else is held ("Mouse4",
    /// "F13", "Pause"; ptt.rs). Empty = none.
    pub ptt_button: String,
    /// The speech server's address. Hangar starts its own when this is the default.
    pub server: String,
    /// Part of the mic's name. Empty = the Windows default mic.
    pub mic: String,
    /// How long the countdown shows where the message is going before it is sent.
    pub send_delay_ms: u64,
    /// Hands-free mode stops after this much quiet once you have spoken.
    pub auto_stop_ms: u64,
    /// Read the reply aloud (brief) when a chat you spoke to answers.
    pub read_back: bool,
    pub sounds: bool,
    /// Your own words for the recognizer: names it should spell right, and
    /// "heard => meant" fixes applied to the text.
    pub vocabulary: Vec<String>,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            hotkey: "Ctrl+Alt+Space".into(),
            ptt_button: String::new(),
            server: DEFAULT_SERVER.into(),
            mic: String::new(),
            send_delay_ms: 2500,
            auto_stop_ms: 1600,
            read_back: true,
            sounds: true,
            vocabulary: Vec::new(),
        }
    }
}

// ------------------------------------------------------------------ the key's state machine

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Idle,
    Listening,
    Finishing,
    Countdown,
    Sending,
}

#[derive(Debug, PartialEq)]
pub enum Do {
    Nothing,
    Listen(u64),
    Finish(u64),
    Cancel(u64),
    HandsFree(u64),
}

/// Where a recording is. Kept apart from the app so the key logic can be tested.
#[derive(Debug)]
pub struct Machine {
    pub phase: Phase,
    /// Bumped on every new recording and every cancel; stale tasks check it and stop.
    pub gen: u64,
    held: bool,
    pressed_at: Instant,
    pub hands_free: bool,
    /// The generation whose /listen/start has answered.
    pub started: u64,
}

impl Default for Machine {
    fn default() -> Self {
        Machine { phase: Phase::Idle, gen: 0, held: false, pressed_at: Instant::now(), hands_free: false, started: 0 }
    }
}

impl Machine {
    /// One press or release of the talk key. Key repeat while held is ignored.
    pub fn step(&mut self, state: ShortcutState, now: Instant) -> Do {
        match state {
            ShortcutState::Pressed => {
                if self.held {
                    return Do::Nothing;
                }
                self.held = true;
                match self.phase {
                    Phase::Idle => {
                        self.gen += 1;
                        self.phase = Phase::Listening;
                        self.hands_free = false;
                        self.pressed_at = now;
                        Do::Listen(self.gen)
                    }
                    Phase::Listening if self.hands_free => {
                        self.phase = Phase::Finishing;
                        Do::Finish(self.gen)
                    }
                    Phase::Finishing | Phase::Countdown => {
                        self.gen += 1;
                        self.phase = Phase::Idle;
                        Do::Cancel(self.gen)
                    }
                    _ => Do::Nothing,
                }
            }
            ShortcutState::Released => {
                if !self.held {
                    return Do::Nothing;
                }
                self.held = false;
                if self.phase != Phase::Listening || self.hands_free {
                    return Do::Nothing;
                }
                if now.duration_since(self.pressed_at).as_millis() < TAP_MS {
                    self.hands_free = true;
                    Do::HandsFree(self.gen)
                } else {
                    self.phase = Phase::Finishing;
                    Do::Finish(self.gen)
                }
            }
        }
    }
}

#[derive(Default)]
struct Inner {
    m: Machine,
    settings: VoiceSettings,
    /// The settings file was in use at the start and hasn't been read yet: nothing is saved over it.
    unread: bool,
    /// The key Windows gave us, so a change can hand exactly that one back.
    registered: Option<Shortcut>,
    /// Last registration problem, shown in Settings.
    error: Option<String>,
}

#[derive(Default)]
pub struct VoiceState(Mutex<Inner>);

fn with<T>(app: &AppHandle, f: impl FnOnce(&mut Inner) -> T) -> T {
    let s = app.state::<VoiceState>();
    let mut g = s.0.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g)
}

fn current(app: &AppHandle, gen: u64) -> bool {
    with(app, |i| i.m.gen == gen)
}

fn set_idle(app: &AppHandle, gen: u64) {
    with(app, |i| {
        if i.m.gen == gen {
            i.m.phase = Phase::Idle;
        }
    });
}

// ------------------------------------------------------------------ settings

fn settings_path(app: &AppHandle) -> PathBuf {
    app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("hangar")).join("voice.json")
}

const IN_USE: &str = "Hangar couldn't read the saved voice settings yet, because another program is using the file. It keeps trying: open this page again in a moment.";

/// The saved settings, or the defaults when there are none. An error when the file is in use: that
/// says nothing about what is in it.
fn load_settings(path: &std::path::Path) -> Result<VoiceSettings, String> {
    Ok(crate::fsx::read_json(path)?.unwrap_or_default())
}

/// Checks and tidies settings before they are saved.
pub fn clean(mut s: VoiceSettings) -> Result<VoiceSettings, String> {
    s.hotkey = s.hotkey.trim().to_string();
    if !s.hotkey.is_empty() {
        s.hotkey.parse::<Shortcut>().map_err(|e| format!("Hangar can't use \"{}\" as a key: {e}", s.hotkey))?;
        if !s.hotkey.contains('+') && !is_function_key(&s.hotkey) {
            return Err(format!("\"{}\" needs Ctrl, Alt or Shift with it (or use a function key)", s.hotkey));
        }
    }
    s.ptt_button = s.ptt_button.trim().to_string();
    if !s.ptt_button.is_empty() {
        let b = crate::ptt::parse(&s.ptt_button).ok_or_else(|| format!("Hangar doesn't know the button \"{}\"", s.ptt_button))?;
        s.ptt_button = crate::ptt::name_of(b);
    }
    s.server = s.server.trim().trim_end_matches('/').to_string();
    if s.server.is_empty() {
        s.server = DEFAULT_SERVER.into();
    }
    if !(s.server.starts_with("http://") || s.server.starts_with("https://")) {
        return Err("The speech server address starts with http:// (for example http://127.0.0.1:3621)".into());
    }
    s.mic = s.mic.trim().to_string();
    s.send_delay_ms = s.send_delay_ms.min(10_000);
    s.auto_stop_ms = s.auto_stop_ms.clamp(600, 5_000);
    s.vocabulary = s.vocabulary.iter().map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect();
    Ok(s)
}

fn is_function_key(key: &str) -> bool {
    let k = key.trim().to_ascii_uppercase();
    k.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)))
}

/// Hangar's own speech server, which it may start and restart. Another address is the user's.
fn is_own_server(url: &str) -> bool {
    let u = url.trim_end_matches('/');
    u == DEFAULT_SERVER || u == "http://localhost:3621"
}

#[derive(Serialize)]
pub struct VoiceStatus {
    settings: VoiceSettings,
    error: Option<String>,
}

#[tauri::command]
pub fn voice_settings_get(app: AppHandle) -> VoiceStatus {
    with(&app, |i| VoiceStatus { settings: i.settings.clone(), error: i.error.clone() })
}

#[tauri::command]
pub async fn voice_settings_set(app: AppHandle, settings: VoiceSettings) -> Result<VoiceStatus, String> {
    let s = clean(settings)?;
    let path = settings_path(&app);
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if with(&app, |i| i.unread) {
        return Err(IN_USE.into());
    }
    crate::fsx::write_atomic(&path, serde_json::to_string_pretty(&s).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())?;
    let on = s.enabled;
    with(&app, |i| i.settings = s);
    if on {
        ensure_hud(&app);
    }
    apply_hotkey(&app);
    if on {
        tauri::async_runtime::spawn(warm(app.clone()));
    }
    Ok(voice_settings_get(app))
}

/// Mic names the speech server can open (starts Hangar's server if needed).
#[tauri::command]
pub async fn voice_mics(app: AppHandle) -> Result<Vec<String>, String> {
    let server = with(&app, |i| i.settings.server.clone());
    ensure_stt(&app, None).await?;
    let v: Value = http()?.get(format!("{server}/listen/devices")).send().await.map_err(|e| e.to_string())?.json().await.map_err(|e| e.to_string())?;
    Ok(v["devices"].as_array().into_iter().flatten().filter_map(|d| d["name"].as_str().map(String::from)).collect())
}

#[derive(Serialize)]
pub struct CapturedButton {
    name: String,
    warning: Option<String>,
}

/// "Set button" in Settings: the next key or mouse button pressed (Esc or 10 s = none).
#[tauri::command]
pub async fn voice_capture_button(app: AppHandle) -> Option<CapturedButton> {
    let b = crate::ptt::capture(&app, Duration::from_secs(10)).await?;
    Some(CapturedButton { name: crate::ptt::name_of(b), warning: crate::ptt::warning_for(b).map(String::from) })
}

/// (Re)registers the talk key and the push-to-talk button from the settings. Only this
/// module's own key is touched (the Sessions panel has its own).
fn apply_hotkey(app: &AppHandle) {
    let gs = app.global_shortcut();
    let (s, old) = with(app, |i| (i.settings.clone(), i.registered.take()));
    if let Some(old) = old {
        let _ = gs.unregister(old);
    }
    let mut registered = None;
    let error = if !s.enabled || s.hotkey.is_empty() {
        None
    } else {
        match s.hotkey.parse::<Shortcut>() {
            Err(e) => Some(format!("\"{}\" isn't a key Hangar understands: {e}", s.hotkey)),
            Ok(sc) => match gs.register(sc) {
                Ok(()) => {
                    registered = Some(sc);
                    None
                }
                Err(e) => Some(format!("Couldn't take {}: another app (or the Sessions panel) may already use it ({e})", s.hotkey)),
            },
        }
    };
    if let Some(e) = &error {
        eprintln!("voice: {e}");
    }
    with(app, |i| {
        i.registered = registered;
        i.error = error;
    });
    crate::ptt::set(app, if s.enabled { crate::ptt::parse(&s.ptt_button) } else { None });
}

/// Called from lib.rs setup: loads the settings and, only when the voice hotkey is on, takes
/// the key and wakes the speech server. (`VoiceState` is managed on the builder.)
pub fn init(app: &AppHandle) {
    let path = settings_path(app);
    match load_settings(&path) {
        Ok(s) => start(app, s),
        Err(e) => {
            eprintln!("voice settings: {e}");
            with(app, |i| (i.unread, i.error) = (true, Some(IN_USE.into())));
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    if let Ok(s) = load_settings(&path) {
                        with(&app, |i| (i.unread, i.error) = (false, None));
                        return start(&app, s);
                    }
                }
            });
        }
    }
}

fn start(app: &AppHandle, settings: VoiceSettings) {
    let on = settings.enabled;
    with(app, |i| i.settings = settings);
    if on {
        ensure_hud(app);
        apply_hotkey(app);
        tauri::async_runtime::spawn(warm(app.clone()));
    }
}

async fn warm(app: AppHandle) {
    if let Err(e) = ensure_stt(&app, None).await {
        eprintln!("voice: speech server not ready: {e}");
    }
}

// ------------------------------------------------------------------ the key

/// The shortcut plugin's handler. Returns true when the key was the voice hotkey.
pub fn on_shortcut(app: &AppHandle, shortcut: &Shortcut, state: ShortcutState) -> bool {
    let ours = with(app, |i| i.registered.is_some_and(|r| r.id() == shortcut.id()));
    if ours {
        on_hotkey(app, state);
    }
    ours
}

/// Every press and release of the talk key or the push-to-talk button.
pub fn on_hotkey(app: &AppHandle, state: ShortcutState) {
    let act = with(app, |i| i.m.step(state, Instant::now()));
    let app = app.clone();
    match act {
        Do::Nothing => {}
        Do::Listen(g) => {
            tauri::async_runtime::spawn(listen(app, g));
        }
        Do::Finish(g) => {
            tauri::async_runtime::spawn(finish(app, g));
        }
        Do::HandsFree(g) => hud(&app, json!({"phase": "listening", "hands_free": true, "gen": g})),
        Do::Cancel(_) => {
            sound(&app, "cancel");
            tauri::async_runtime::spawn(async move {
                // Close the mic too, in case it was still open (cancelled while finishing).
                if let Ok(c) = http() {
                    let server = with(&app, |i| i.settings.server.clone());
                    let _ = c.post(format!("{server}/listen/cancel")).send().await;
                }
                hud(&app, json!({"phase": "cancelled"}));
            });
        }
    }
}

// ------------------------------------------------------------------ listening

fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(90))
        .no_proxy()
        .build()
        .map_err(|e| e.to_string())
}

/// Starts Hangar's speech server if it is off (or an old build without the live mic) and
/// waits until its live models are loaded. A server at another address is only waited for.
async fn ensure_stt(app: &AppHandle, gen: Option<u64>) -> Result<(), String> {
    let server = with(app, |i| i.settings.server.clone());
    let own = is_own_server(&server);
    let c = http()?;
    let health = |c: reqwest::Client, server: String| async move {
        let r = c.get(format!("{server}/health")).timeout(Duration::from_secs(3)).send().await.ok()?;
        r.json::<Value>().await.ok()
    };
    let mut started = false;
    let mut warmed = false;
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        match health(c.clone(), server.clone()).await {
            Some(h) if h["live"]["ready"].as_bool() == Some(true) => return Ok(()),
            Some(h) if h["live"]["vocab"].as_bool() == Some(true) => {
                if !warmed {
                    let _ = c.post(format!("{server}/listen/warm")).send().await;
                    warmed = true;
                }
            }
            Some(h) if own && !started => {
                // An older speech server (no live mic) is running: restart it on the new code.
                // Never while it is recording.
                if h["live"]["listening"].as_bool() == Some(true) {
                    return Ok(());
                }
                let _ = tools::tool_stop(STT_TOOL.into(), Some(true)).await;
                tokio::time::sleep(Duration::from_millis(800)).await;
                tools::start_by_id(&tools::log_dir(app), STT_TOOL).await?;
                started = true;
            }
            Some(_) => return Err(format!("The speech server at {server} has no live mic (/listen). Use Hangar's own, stt/stt_server.py.")),
            None if own && !started => {
                tools::start_by_id(&tools::log_dir(app), STT_TOOL).await?;
                started = true;
            }
            None if !own => return Err(format!("The speech server at {server} isn't answering.")),
            None => {}
        }
        if gen.is_some_and(|g| !current(app, g)) {
            return Err("cancelled".into());
        }
        if Instant::now() > deadline {
            return Err("Speech-to-text didn't get ready in time. Check the Hangar speech-to-text tool's log.".into());
        }
        if let Some(g) = gen {
            hud(app, json!({"phase": "starting", "gen": g}));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

async fn fail(app: &AppHandle, gen: u64, e: String) {
    if current(app, gen) {
        set_idle(app, gen);
        sound(app, "cancel");
        hud(app, json!({"phase": "error", "error": e}));
    }
}

async fn listen(app: AppHandle, gen: u64) {
    show_hud(&app);
    sound(&app, "start");
    hud(&app, json!({"phase": "listening", "gen": gen, "text": "", "hands_free": false}));
    let s = with(&app, |i| i.settings.clone());
    if let Err(e) = ensure_stt(&app, Some(gen)).await {
        if e != "cancelled" {
            fail(&app, gen, e).await;
        }
        return;
    }
    let (vocab, fixes) = vocabulary(&s.vocabulary);
    let hot = hotwords(&vocab, &recent::gather(&app, 8).await);
    let c = match http() {
        Ok(c) => c,
        Err(e) => return fail(&app, gen, e).await,
    };
    if !current(&app, gen) {
        return;
    }
    let body = json!({"mic": s.mic, "hotwords": hot, "vocab": vocab, "fixes": fixes});
    let res = c.post(format!("{}/listen/start", s.server)).json(&body).send().await;
    if !current(&app, gen) {
        // Cancelled while the mic was opening: close it again.
        let _ = c.post(format!("{}/listen/cancel", s.server)).send().await;
        return;
    }
    match res {
        Ok(r) if r.status().is_success() => {}
        Ok(r) => {
            let t = r.text().await.unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&t).ok().and_then(|v| v["detail"].as_str().map(String::from)).unwrap_or(t);
            return fail(&app, gen, msg).await;
        }
        Err(e) => return fail(&app, gen, format!("The speech server isn't answering: {e}")).await,
    }
    with(&app, |i| {
        if i.m.gen == gen {
            i.m.started = gen;
        }
    });
    let t0 = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let (phase, hands_free, g) = with(&app, |i| (i.m.phase, i.m.hands_free, i.m.gen));
        if g != gen || phase != Phase::Listening {
            return;
        }
        let st: Value = match c.get(format!("{}/listen/state", s.server)).send().await {
            Ok(r) => r.json().await.unwrap_or(Value::Null),
            Err(_) => continue,
        };
        // The key may have come up while that request was out: don't paint "listening" over
        // "transcribing".
        if with(&app, |i| i.m.gen != gen || i.m.phase != Phase::Listening) {
            return;
        }
        hud(&app, json!({
            "phase": "listening", "gen": gen, "hands_free": hands_free,
            "text": st["text"], "level": st["level"], "seconds": st["seconds"], "device": st["device"],
        }));
        let heard = st["heard"].as_bool().unwrap_or(false);
        let quiet = st["silence_ms"].as_u64().unwrap_or(0);
        let stop = (hands_free && heard && quiet >= s.auto_stop_ms) || t0.elapsed() > MAX_LISTEN;
        let gave_up = hands_free && !heard && t0.elapsed() > NOTHING_SAID;
        if stop || gave_up {
            let go = with(&app, |i| {
                if i.m.gen == gen && i.m.phase == Phase::Listening {
                    if gave_up {
                        i.m.gen += 1;
                        i.m.phase = Phase::Idle;
                    } else {
                        i.m.phase = Phase::Finishing;
                    }
                    true
                } else {
                    false
                }
            });
            if go && gave_up {
                let _ = c.post(format!("{}/listen/cancel", s.server)).send().await;
                sound(&app, "cancel");
                hud(&app, json!({"phase": "nothing"}));
            } else if go {
                tauri::async_runtime::spawn(finish(app, gen));
            }
            return;
        }
    }
}

async fn finish(app: AppHandle, gen: u64) {
    // The key can come up before /listen/start has answered (the server was still starting).
    let deadline = Instant::now() + Duration::from_secs(100);
    while with(&app, |i| i.m.started != gen && i.m.gen == gen) {
        if Instant::now() > deadline {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if !current(&app, gen) {
        return;
    }
    sound(&app, "stop");
    hud(&app, json!({"phase": "transcribing", "gen": gen}));
    let Ok(c) = http() else { return };
    let (server, hands_free) = with(&app, |i| (i.settings.server.clone(), i.m.hands_free));
    // Held key: keep the mic open a moment after it comes up, for the word still being said.
    let tail_ms = if hands_free { 0 } else { RELEASE_TAIL_MS };
    let stopped: Value = match c.post(format!("{server}/listen/stop")).json(&json!({"tail_ms": tail_ms})).send().await {
        Ok(r) => r.json().await.unwrap_or(Value::Null),
        Err(e) => return fail(&app, gen, format!("The speech server stopped answering: {e}")).await,
    };
    if !current(&app, gen) {
        return;
    }
    let text = stopped["text"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        set_idle(&app, gen);
        hud(&app, json!({"phase": "nothing"}));
        return;
    }
    let cands = recent::gather(&app, 12).await;
    if !current(&app, gen) {
        return;
    }
    let target = match route(&text, &cands) {
        Route::Cancel => {
            set_idle(&app, gen);
            sound(&app, "cancel");
            hud(&app, json!({"phase": "cancelled", "text": text}));
            return;
        }
        Route::NoChat => return fail(&app, gen, "There's no recent Claude chat to send it to. Start one in Chats first.".into()).await,
        Route::Reply(c) => c,
    };
    let label = format!("Reply \u{2192} {}", recent::label_for(&target));
    let delay = with(&app, |i| {
        i.m.phase = Phase::Countdown;
        i.settings.send_delay_ms
    });
    hud(&app, json!({"phase": "countdown", "gen": gen, "text": text, "label": label, "ms": delay}));
    let until = Instant::now() + Duration::from_millis(delay);
    while Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if !current(&app, gen) {
            return;
        }
    }
    let go = with(&app, |i| {
        let ok = i.m.gen == gen && i.m.phase == Phase::Countdown;
        if ok {
            i.m.phase = Phase::Sending;
        }
        ok
    });
    if !go {
        return;
    }
    hud(&app, json!({"phase": "sending", "gen": gen, "label": label}));
    let result = send(&app, &target, &text).await;
    set_idle(&app, gen);
    match result {
        Ok(note) => {
            sound(&app, "sent");
            hud(&app, json!({"phase": "sent", "label": label, "note": note}));
        }
        Err(e) => {
            sound(&app, "cancel");
            hud(&app, json!({"phase": "error", "label": label, "error": e}));
        }
    }
}

// ------------------------------------------------------------------ where it goes

#[derive(Debug, PartialEq)]
pub enum Route {
    Cancel,
    Reply(Candidate),
    NoChat,
}

fn is_cancel(text: &str) -> bool {
    let t: String = text.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    matches!(t.as_str(), "cancel" | "cancel that" | "never mind" | "nevermind" | "ignore that" | "scratch that" | "stop" | "forget it")
}

/// "Never mind" cancels; anything else goes to the chat you were last in (`cands` is sorted
/// that way by recent.rs).
pub fn route(text: &str, cands: &[Candidate]) -> Route {
    if is_cancel(text) {
        return Route::Cancel;
    }
    match cands.first() {
        Some(c) => Route::Reply(c.clone()),
        None => Route::NoChat,
    }
}

async fn send(app: &AppHandle, c: &Candidate, text: &str) -> Result<String, String> {
    let id = if c.id.is_empty() { c.session_id.clone() } else { c.id.clone() };
    let name = if c.title.is_empty() { c.project.clone() } else { c.title.clone() };
    let (sid, cwd, text) = (c.session_id.clone(), c.cwd.clone(), text.to_string());
    // Its older replies that wait to be read aloud are old news now (lib/speechCore.ts).
    let _ = app.emit_to("main", "hangar://wrote-to", json!({"id": id, "session_id": sid}));
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let said = text.clone();
    let sent = tauri::async_runtime::spawn_blocking(move || chats::send_blocking(&id, &sid, &cwd, &name, &text))
        .await
        .map_err(|e| e.to_string())??;
    // The main window reads the answer aloud when it comes, if that is on.
    if with(app, |i| i.settings.read_back) {
        let _ = app.emit_to("main", "hangar://voice-sent", json!({"session_id": sent.session_id, "queued": sent.queued().then_some(said), "at": at}));
    }
    Ok(if sent.queued() { "queued: Claude was mid-task".into() } else { "sent".into() })
}

/// Words the recognizer gets wrong unhinted. The user's own list in Settings comes first.
const BUILTIN_VOCAB: &[&str] = &["Claude", "Hangar", "Claude Code", "Opus", "Sonnet", "Haiku"];

/// Splits Settings' vocabulary into names and "heard => meant" fixes: the user's names first,
/// then the built-in ones.
pub fn vocabulary(own: &[String]) -> (Vec<String>, Vec<(String, String)>) {
    let mut names = Vec::new();
    let mut fixes = Vec::new();
    for line in own {
        match line.split_once("=>") {
            Some((heard, meant)) if !heard.trim().is_empty() && !meant.trim().is_empty() => {
                fixes.push((heard.trim().to_string(), meant.trim().to_string()));
                names.push(meant.trim().to_string());
            }
            Some(_) => {} // "=> x" or "x =>": half a fix, ignored
            None => names.push(line.trim().to_string()),
        }
    }
    names.extend(BUILTIN_VOCAB.iter().map(|w| w.to_string()));
    let mut seen = std::collections::HashSet::new();
    names.retain(|w| !w.is_empty() && seen.insert(w.to_lowercase()));
    (names, fixes)
}

/// The hint list for the recognizer: the vocabulary, then recent chats' project names.
pub fn hotwords(vocab: &[String], cands: &[Candidate]) -> String {
    let mut words: Vec<String> = vocab.to_vec();
    words.extend(cands.iter().map(|c| c.project.clone()).filter(|p| !p.is_empty()));
    let mut seen = std::collections::HashSet::new();
    words.retain(|w| seen.insert(w.to_lowercase()));
    // Whisper's prompt window is small; keep the hint list short.
    let mut out = String::new();
    for w in words {
        if out.len() + w.len() > 600 {
            break;
        }
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(&w);
    }
    out
}

// ------------------------------------------------------------------ HUD and sounds

const HUD_W: f64 = 600.0;
const HUD_H: f64 = 200.0;

fn hud(app: &AppHandle, mut payload: Value) {
    // The HUD says "press <key> to cancel": name the one the user actually uses.
    payload["hotkey"] = json!(with(app, |i| if i.settings.ptt_button.is_empty() { i.settings.hotkey.clone() } else { i.settings.ptt_button.clone() }));
    let phase = payload["phase"].as_str().unwrap_or("").to_string();
    let _ = app.emit_to(HUD, "voice://hud", payload);
    // A step that ends a round: leave it up a moment, then get out of the way.
    let linger = linger_ms(&phase);
    if linger > 0 {
        let gen = with(app, |i| i.m.gen);
        tauri::async_runtime::spawn(hide_later(app.clone(), gen, linger));
    }
}

/// How long the HUD stays up after a step that ends a round (ms); 0 = the round goes on.
pub fn linger_ms(phase: &str) -> u64 {
    match phase {
        "sent" => 2500,
        "cancelled" => 1200,
        "nothing" => 1800,
        "error" => 5000,
        _ => 0,
    }
}

async fn hide_later(app: AppHandle, gen: u64, ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
    if with(&app, |i| i.m.gen == gen && i.m.phase == Phase::Idle) {
        hide_hud(&app);
    }
}

/// Makes the HUD's hidden window if it isn't there yet. Only once the hotkey is on, and only
/// from setup or an async command, never from the key's handler.
fn ensure_hud(app: &AppHandle) {
    if app.get_webview_window(HUD).is_some() {
        return;
    }
    let built = tauri::WebviewWindowBuilder::new(app, HUD, tauri::WebviewUrl::App("index.html".into()))
        .title("Hangar voice")
        .inner_size(HUD_W, HUD_H)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .focusable(false)
        .visible(false)
        .build();
    match built {
        Ok(w) => {
            let _ = w.set_ignore_cursor_events(true);
            #[cfg(windows)]
            if let Ok(h) = w.hwnd() {
                win::no_activate(h.0 as _);
            }
        }
        Err(e) => eprintln!("voice: HUD window: {e}"),
    }
}

/// Top middle of the screen the focused app is on, without taking focus.
fn show_hud(app: &AppHandle) {
    let Some(w) = app.get_webview_window(HUD) else { return };
    #[cfg(windows)]
    {
        if let Some((x, y)) = win::foreground_center() {
            if let Ok(Some(m)) = app.monitor_from_point(x, y) {
                let s = m.scale_factor();
                let (mw, mh) = (m.size().width as f64, m.size().height as f64);
                let (ww, wh) = (HUD_W * s, HUD_H * s);
                let px = m.position().x as f64 + (mw - ww) / 2.0;
                let py = m.position().y as f64 + mh * 0.05;
                let _ = w.set_size(tauri::PhysicalSize::new(ww as u32, wh as u32));
                let _ = w.set_position(tauri::PhysicalPosition::new(px as i32, py as i32));
            }
        }
        if let Ok(h) = w.hwnd() {
            win::show_no_activate(h.0 as _);
            return;
        }
    }
    let _ = w.show();
}

fn hide_hud(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(HUD) {
        // Shown with a raw ShowWindow (so it never takes focus), which Tauri doesn't track:
        // its hide() would think the window is already hidden and do nothing. Hide it the
        // same way it was shown.
        #[cfg(windows)]
        if let Ok(h) = w.hwnd() {
            win::hide(h.0 as _);
            return;
        }
        let _ = w.hide();
    }
}

/// Sound cues play in the main window (public/sounds/voice-<name>.wav).
fn sound(app: &AppHandle, name: &str) {
    if with(app, |i| i.settings.sounds) {
        let _ = app.emit_to("main", "hangar://voice-sound", name);
    }
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    pub fn no_activate(h: HWND) {
        // SAFETY: `h` is the HUD's own live window handle.
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT) as isize);
        }
    }

    pub fn hide(h: HWND) {
        // SAFETY: as above; a stale handle just makes the call fail.
        unsafe {
            ShowWindow(h, SW_HIDE);
        }
    }

    pub fn show_no_activate(h: HWND) {
        // SAFETY: as above.
        unsafe {
            ShowWindow(h, SW_SHOWNOACTIVATE);
            SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    pub fn foreground_center() -> Option<(f64, f64)> {
        // SAFETY: `r` is a valid RECT to write to; a null or stale handle makes the call fail.
        unsafe {
            let h = GetForegroundWindow();
            if h.is_null() {
                return None;
            }
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            (GetWindowRect(h, &mut r) != 0).then(|| (((r.left + r.right) / 2) as f64, ((r.top + r.bottom) / 2) as f64))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_settings(text: &str) -> VoiceSettings {
        let d = std::env::temp_dir().join(format!("hangar-voice-{}-{}", std::process::id(), text.len()));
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
        let p = std::env::temp_dir().join(format!("hangar-voice-held-{}.json", std::process::id()));
        assert_eq!(load_settings(&p).unwrap(), VoiceSettings::default(), "none saved yet");
        std::fs::write(&p, r#"{"hotkey":"Ctrl+Alt+K"}"#).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        assert!(load_settings(&p).is_err());
        drop(held);
        assert_eq!(load_settings(&p).unwrap().hotkey, "Ctrl+Alt+K");
        let _ = std::fs::remove_file(&p);
    }

    fn cand(sid: &str, project: &str) -> Candidate {
        Candidate { session_id: sid.into(), project: project.into(), ..Default::default() }
    }

    #[test]
    fn off_by_default_and_old_files_still_load() {
        let d = VoiceSettings::default();
        assert!(!d.enabled);
        assert_eq!(d.server, DEFAULT_SERVER);
        assert_eq!(d.mic, "");
        assert_eq!(d.ptt_button, "");
        assert_eq!(parse_settings(""), d);
        assert_eq!(parse_settings("not json"), d);
        let s = parse_settings(r#"{"enabled":true,"hotkey":"Ctrl+Alt+K"}"#);
        assert!(s.enabled);
        assert_eq!(s.hotkey, "Ctrl+Alt+K");
        assert_eq!(s.send_delay_ms, 2500);
    }

    #[test]
    fn settings_are_checked_before_they_are_saved() {
        let ok = clean(VoiceSettings { hotkey: " Ctrl+Alt+Space ".into(), server: " http://127.0.0.1:3621/ ".into(), ..Default::default() }).unwrap();
        assert_eq!(ok.hotkey, "Ctrl+Alt+Space");
        assert_eq!(ok.server, DEFAULT_SERVER);
        assert_eq!(clean(VoiceSettings { server: "".into(), ..Default::default() }).unwrap().server, DEFAULT_SERVER);
        assert!(clean(VoiceSettings { server: "127.0.0.1:3621".into(), ..Default::default() }).is_err());
        assert!(clean(VoiceSettings { hotkey: "S".into(), ..Default::default() }).is_err());
        assert!(clean(VoiceSettings { hotkey: "Ctrl+Alt+Nope".into(), ..Default::default() }).is_err());
        assert_eq!(clean(VoiceSettings { hotkey: "F13".into(), ..Default::default() }).unwrap().hotkey, "F13");
        assert_eq!(clean(VoiceSettings { ptt_button: "mouse4".into(), ..Default::default() }).unwrap().ptt_button, "Mouse4");
        assert!(clean(VoiceSettings { ptt_button: "Ctrl+X".into(), ..Default::default() }).is_err());
        let t = clean(VoiceSettings { send_delay_ms: 99_999, auto_stop_ms: 1, vocabulary: vec![" a ".into(), "".into()], ..Default::default() }).unwrap();
        assert_eq!((t.send_delay_ms, t.auto_stop_ms), (10_000, 600));
        assert_eq!(t.vocabulary, ["a"]);
    }

    #[test]
    fn only_the_default_server_is_started_by_hangar() {
        assert!(is_own_server("http://127.0.0.1:3621"));
        assert!(is_own_server("http://localhost:3621/"));
        assert!(!is_own_server("http://192.0.2.10:3621"));
    }

    #[test]
    fn hold_to_talk_sends_on_release() {
        let mut m = Machine::default();
        let t = Instant::now();
        assert_eq!(m.step(ShortcutState::Pressed, t), Do::Listen(1));
        // Key repeat while held does nothing.
        assert_eq!(m.step(ShortcutState::Pressed, t + Duration::from_millis(100)), Do::Nothing);
        assert_eq!(m.step(ShortcutState::Released, t + Duration::from_millis(900)), Do::Finish(1));
        assert_eq!(m.phase, Phase::Finishing);
    }

    #[test]
    fn a_tap_is_hands_free_and_a_second_tap_sends() {
        let mut m = Machine::default();
        let t = Instant::now();
        assert_eq!(m.step(ShortcutState::Pressed, t), Do::Listen(1));
        assert_eq!(m.step(ShortcutState::Released, t + Duration::from_millis(120)), Do::HandsFree(1));
        assert_eq!(m.phase, Phase::Listening);
        assert_eq!(m.step(ShortcutState::Pressed, t + Duration::from_secs(3)), Do::Finish(1));
        assert_eq!(m.step(ShortcutState::Released, t + Duration::from_secs(3)), Do::Nothing);
    }

    #[test]
    fn a_press_during_the_countdown_cancels() {
        let mut m = Machine::default();
        let t = Instant::now();
        m.step(ShortcutState::Pressed, t);
        m.step(ShortcutState::Released, t + Duration::from_secs(1));
        m.phase = Phase::Countdown;
        assert_eq!(m.step(ShortcutState::Pressed, t + Duration::from_secs(2)), Do::Cancel(2));
        assert_eq!(m.phase, Phase::Idle);
        // The release that follows doesn't start anything.
        assert_eq!(m.step(ShortcutState::Released, t + Duration::from_secs(2)), Do::Nothing);
        // Nor does a press while it is sending.
        m.phase = Phase::Sending;
        assert_eq!(m.step(ShortcutState::Pressed, t + Duration::from_secs(3)), Do::Nothing);
    }

    #[test]
    fn cancel_words_and_the_last_chat() {
        for t in ["Cancel.", "never mind", "Scratch that!", "forget it"] {
            assert_eq!(route(t, &[cand("a", "shop")]), Route::Cancel, "{t}");
        }
        let cands = [cand("a", "shop"), cand("b", "notes")];
        assert_eq!(route("add a coupon box", &cands), Route::Reply(cands[0].clone()));
        assert_eq!(route("don't cancel the order", &cands), Route::Reply(cands[0].clone()));
        assert_eq!(route("hello", &[]), Route::NoChat);
    }

    #[test]
    fn vocabulary_splits_names_and_fixes() {
        let own = vec!["Sky Garden".to_string(), "comfy you eye => ComfyUI".into(), "=> nothing".into(), "claude".into()];
        let (names, fixes) = vocabulary(&own);
        assert_eq!(fixes, [("comfy you eye".to_string(), "ComfyUI".to_string())]);
        assert_eq!(&names[..3], ["Sky Garden", "ComfyUI", "claude"]);
        // The built-in "Claude" isn't added twice.
        assert_eq!(names.iter().filter(|n| n.eq_ignore_ascii_case("claude")).count(), 1);
        assert!(names.contains(&"Hangar".to_string()));
    }

    #[test]
    fn the_hud_lingers_only_after_a_round_ends() {
        for p in ["sent", "cancelled", "nothing", "error"] {
            assert!(linger_ms(p) > 0, "{p}");
        }
        for p in ["starting", "listening", "transcribing", "countdown", "sending"] {
            assert_eq!(linger_ms(p), 0, "{p}");
        }
    }

    #[test]
    fn hotwords_add_recent_projects_and_stay_short() {
        let h = hotwords(&["Hangar".into()], &[cand("a", "shop"), cand("b", "SHOP"), cand("c", "")]);
        assert_eq!(h, "Hangar, shop");
        let many: Vec<String> = (0..200).map(|n| format!("word{n}")).collect();
        assert!(hotwords(&many, &[]).len() <= 600);
    }
}
