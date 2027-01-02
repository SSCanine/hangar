//! Voice hotkey: hold (or tap) a global key anywhere, talk, and the words go to a Claude chat.
//! Off until you turn it on in Settings > Voice hotkey.
//!
//! - Key: tauri-plugin-global-shortcut (RegisterHotKey), or one push-to-talk button (ptt.rs).
//!   Hangar owns the key while it runs, so no other app sees it. Hold = push to talk (let go
//!   to send). A quick tap = hands-free: it listens until you stop talking or tap again.
//! - Speech: Hangar's CPU speech server (stt/stt_server.py, /listen/*) records the mic and
//!   streams live text; the final pass is the more accurate model. Another server with the
//!   same /listen endpoints can be set in Settings.
//! - Where it goes: the chat you name ("tell garden planner to ...", voice_address.rs), else the chat that is open in Hangar when you start to talk. With "New chat" open
//!   the words land in its message box. With no chat open: the one you had open last, else the
//!   one you were last in (recent.rs). "Never mind" cancels.
//! - After a short countdown it is sent. Pressing the key again during the countdown cancels.
//! - The stop key ends a recording or a voice call in a chat. Hangar only takes it meanwhile.
//! - What you said is kept (voice_keep.rs), so a stopped or failed message can still be sent.
//! - A small always-on-top HUD ("voice-hud" window: never takes focus, clicks pass through)
//!   shows the live words, then where they are going, with the countdown.

use crate::recent::{self, Candidate};
use crate::{chats, combo, tools, voice_address as address, voice_keep as keep};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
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
/// The shortest countdown for a chat that was named, also when Settings says "Right away".
const NAMED_DELAY_MS: u64 = 1500;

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
    /// "Tell garden planner to ..." goes to the chat with that name.
    pub by_name: bool,
    /// Hands-free mode stops after this much quiet once you have spoken.
    pub auto_stop_ms: u64,
    /// Read the reply aloud (brief) when a chat you spoke to answers.
    pub read_back: bool,
    pub sounds: bool,
    /// Your own words for the recognizer: names it should spell right, and
    /// "heard => meant" fixes applied to the text.
    pub vocabulary: Vec<String>,
    /// Ends a recording or a voice call without sending. Empty = none.
    pub stop_hotkey: String,
    /// How many days spoken messages are kept. 0 = not at all, -1 = until you delete them.
    pub keep_days: i64,
    /// Where they are kept. Empty = Hangar's own data folder.
    pub keep_dir: String,
    /// Old messages free their space at once instead of going to the Recycle Bin.
    pub keep_skip_bin: bool,
    /// The folder before, while messages still have to come over from it.
    pub keep_from: String,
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
            by_name: true,
            auto_stop_ms: 1600,
            read_back: true,
            sounds: true,
            vocabulary: Vec::new(),
            stop_hotkey: "F9".into(),
            keep_days: 3,
            keep_dir: String::new(),
            keep_skip_bin: false,
            keep_from: String::new(),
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

impl Machine {
    /// The stop key: ends whatever isn't sent yet. Answers whether there was anything.
    pub fn stop(&mut self) -> bool {
        let on = matches!(self.phase, Phase::Listening | Phase::Finishing | Phase::Countdown);
        if on {
            self.gen += 1;
            self.phase = Phase::Idle;
        }
        on
    }
}

/// What Hangar's window shows, as the Chats page reports it.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OnScreen {
    /// Another page, or no chat picked.
    #[default]
    Elsewhere,
    Chat {
        id: String,
        session_id: String,
        cwd: String,
        name: String,
    },
    NewChat,
    /// A chat that can't take a spoken message, and why.
    Closed { why: String },
}

impl OnScreen {
    fn chat(&self) -> Option<Candidate> {
        let OnScreen::Chat { id, session_id, cwd, name } = self else { return None };
        (!id.is_empty()).then(|| Candidate {
            id: id.clone(),
            session_id: session_id.clone(),
            project: recent::folder_name(cwd),
            cwd: cwd.clone(),
            title: name.clone(),
            ..Default::default()
        })
    }

    /// For the HUD, while you talk.
    fn label(&self) -> String {
        match self {
            OnScreen::Chat { .. } => self.chat().map(|c| recent::label_for(&c)).unwrap_or_default(),
            OnScreen::NewChat => "New chat".into(),
            _ => String::new(),
        }
    }
}

/// Chats by name; None = it can't take a message (chats::links::current_by_name).
type ByName = Vec<(String, Option<Candidate>)>;

#[derive(Default)]
struct Inner {
    m: Machine,
    on_screen: OnScreen,
    /// The chat that was open last, for when another page shows.
    last_open: Option<Candidate>,
    /// What was on screen when this recording began: it goes there, whatever is open by the end.
    aim: OnScreen,
    /// This recording's name among the kept ones; empty = it isn't kept.
    take: String,
    /// The live words so far.
    rough: String,
    /// The current chats by name, looked up as this recording began.
    by_name: ByName,
    /// A voice call in a chat is on (packages/core/VoiceLink.tsx).
    call_on: bool,
    /// The stop key, while Hangar holds it.
    stop_key: Option<Shortcut>,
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
    let mut s: VoiceSettings = crate::fsx::read_json(path)?.unwrap_or_default();
    // Written by hand or by an older Hangar ("f9"): in the form everything is compared in.
    for k in [&mut s.hotkey, &mut s.stop_hotkey] {
        *k = combo::canonical(k).unwrap_or_else(|_| k.trim().to_string());
    }
    // Saved before there was a stop key, with that same key to talk: the talk key stays.
    if s.stop_hotkey == s.hotkey || s.stop_hotkey == s.ptt_button {
        s.stop_hotkey.clear();
    }
    Ok(s)
}

/// Checks and tidies settings before they are saved.
pub fn clean(mut s: VoiceSettings) -> Result<VoiceSettings, String> {
    s.hotkey = usable(&s.hotkey)?;
    s.ptt_button = s.ptt_button.trim().to_string();
    if !s.ptt_button.is_empty() {
        let b = crate::ptt::parse(&s.ptt_button).ok_or_else(|| format!("Hangar doesn't know the button \"{}\"", s.ptt_button))?;
        s.ptt_button = crate::ptt::name_of(b);
    }
    s.stop_hotkey = usable(&s.stop_hotkey)?;
    if !s.stop_hotkey.is_empty() && (s.stop_hotkey == s.hotkey || s.stop_hotkey == s.ptt_button) {
        return Err(format!("{} can't be both your talk key and your stop key. Pick another one.", s.stop_hotkey));
    }
    s.keep_days = s.keep_days.clamp(-1, 365);
    s.keep_dir = s.keep_dir.trim().to_string();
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

/// A key as it is stored ("Ctrl+Alt+Space"), when Hangar can use it. Nothing stays nothing.
fn usable(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok(String::new());
    }
    let c = combo::canonical(text)?;
    if let Some(e) = combo::check(&c).error {
        return Err(e);
    }
    shortcut_of(&c).map_err(|e| format!("Hangar can't use \"{c}\" as a key: {e}"))?;
    Ok(c)
}

/// The shortcut plugin's form (it calls the Windows key Super).
fn shortcut_of(text: &str) -> Result<Shortcut, String> {
    combo::plugin_text(text).parse::<Shortcut>().map_err(|e| e.to_string())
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
    /// The folder spoken messages are in right now.
    folder: String,
}

#[tauri::command]
pub fn voice_settings_get(app: AppHandle) -> VoiceStatus {
    let folder = keep_dir(&app).display().to_string();
    with(&app, |i| VoiceStatus { settings: i.settings.clone(), error: i.error.clone(), folder })
}

fn dir_for(app: &AppHandle, s: &VoiceSettings) -> PathBuf {
    if s.keep_dir.is_empty() {
        app.path().app_local_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("hangar")).join("voice-messages")
    } else {
        PathBuf::from(&s.keep_dir)
    }
}

fn keep_dir(app: &AppHandle) -> PathBuf {
    let s = with(app, |i| i.settings.clone());
    dir_for(app, &s)
}

/// One change to the settings at a time: a move to another folder can take a while.
static SAVING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn write_settings(path: &std::path::Path, s: &VoiceSettings) -> Result<(), String> {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    crate::fsx::write_atomic(path, serde_json::to_string_pretty(s).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn voice_settings_set(app: AppHandle, settings: VoiceSettings) -> Result<VoiceStatus, String> {
    let mut s = clean(settings)?;
    let _one = SAVING.lock().await;
    if with(&app, |i| i.unread) {
        return Err(IN_USE.into());
    }
    // The page may show the folder from before a change: that has a command of its own.
    (s.keep_dir, s.keep_from) = with(&app, |i| (i.settings.keep_dir.clone(), i.settings.keep_from.clone()));
    write_settings(&settings_path(&app), &s)?;
    let on = s.enabled;
    with(&app, |i| i.settings = s);
    if on {
        ensure_hud(&app);
    }
    apply_hotkey(&app);
    if on {
        tauri::async_runtime::spawn(warm(app.clone()));
    }
    kept_changed(&app);
    Ok(voice_settings_get(app))
}

/// Keeps spoken messages in `folder` from now on ("" = Hangar's own) and takes the others along.
#[tauri::command]
pub async fn voice_keep_folder(app: AppHandle, folder: String) -> Result<VoiceStatus, String> {
    let _one = SAVING.lock().await;
    if with(&app, |i| i.unread) {
        return Err(IN_USE.into());
    }
    let old = keep_dir(&app);
    let folder = folder.trim().to_string();
    let new = dir_for(&app, &VoiceSettings { keep_dir: folder.clone(), ..Default::default() });
    if old == new {
        return Ok(voice_settings_get(app));
    }
    if with(&app, |i| i.m.phase != Phase::Idle) || SENDING.load(Ordering::SeqCst) > 0 {
        return Err("A voice message is still on its way. Change the folder when it is done.".into());
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    // In line with the notes: what was being written is there before it moves, and what comes after
    // goes to the new folder. The change is saved first and remembers the old folder, so a move that
    // is cut short goes on later (`bring_over`).
    let app2 = app.clone();
    in_order(move || {
        let _ = tx.send((|| {
            let new = keep::check_dir(&new.display().to_string())?;
            let mut s = with(&app2, |i| i.settings.clone());
            if !s.keep_from.is_empty() {
                keep::move_all(std::path::Path::new(&s.keep_from), &old)?;
            }
            (s.keep_dir, s.keep_from) = (folder, old.display().to_string());
            write_settings(&settings_path(&app2), &s)?;
            with(&app2, |i| (i.settings.keep_dir, i.settings.keep_from) = (s.keep_dir.clone(), s.keep_from.clone()));
            keep::move_all(&old, &new)?;
            s.keep_from.clear();
            with(&app2, |i| i.settings.keep_from.clear());
            write_settings(&settings_path(&app2), &s)
        })());
    });
    let moved = rx.await.map_err(|e| e.to_string())?;
    kept_changed(&app);
    moved?;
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

/// "Set button" in Settings: the next key or mouse button pressed (Esc, a click elsewhere or 10 s =
/// none). The hook eats it, so it does nothing else meanwhile.
#[tauri::command]
pub async fn voice_capture_button(app: AppHandle) -> Option<CapturedButton> {
    let (b, with_modifier) = crate::ptt::capture(&app, Duration::from_secs(10)).await?;
    let name = crate::ptt::name_of(b);
    let warning = if with_modifier {
        Some(format!("This is for one button, so Hangar took {name}. For a combination like Ctrl+Alt+Space, use Learn on the key above."))
    } else {
        crate::ptt::warning_for(b).map(String::from)
    };
    Some(CapturedButton { name, warning })
}

/// What Learn came to.
#[derive(Serialize, Default)]
pub struct HotkeyCheck {
    /// As it is stored ("Ctrl+Alt+Space"); None when nothing usable was pressed.
    combo: Option<String>,
    cancelled: bool,
    /// Can't be used.
    error: Option<String>,
    /// Works, but ask first.
    warning: Option<String>,
}

/// "Learn" in Settings: the next key or combination held or pressed. The keys so far go out as
/// `hangar://voice-learn`.
#[tauri::command]
pub async fn voice_learn_hotkey(app: AppHandle) -> HotkeyCheck {
    let to = app.clone();
    let got = crate::ptt::learn(&app, Duration::from_secs(20), move |label| {
        let _ = to.emit_to("main", "hangar://voice-learn", label);
    })
    .await;
    let failed = |e: String| HotkeyCheck { error: Some(e), ..Default::default() };
    match got.map(|l| combo::learned_text(&l).and_then(|c| usable(&c))) {
        Ok(Ok(c)) => HotkeyCheck { warning: combo::check(&c).warning, combo: Some(c), ..Default::default() },
        Ok(Err(e)) => failed(e),
        Err(crate::ptt::Ended::Busy) => failed("Hangar is already listening for a key. Finish that first.".into()),
        Err(crate::ptt::Ended::NoHook) => failed("Hangar couldn't watch the keyboard. Type the key in the box instead.".into()),
        Err(_) => HotkeyCheck { cancelled: true, ..Default::default() },
    }
}

/// Ends a running Learn or Set button with no answer.
#[tauri::command]
pub fn voice_learn_cancel() {
    crate::ptt::cancel();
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
        match shortcut_of(&s.hotkey) {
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

/// Messages a folder change left behind (Hangar closed half way, or a file was in use) come over now.
fn bring_over(app: &AppHandle) {
    let app = app.clone();
    in_order(move || {
        let from = with(&app, |i| i.settings.keep_from.clone());
        if from.is_empty() || keep::move_all(std::path::Path::new(&from), &keep_dir(&app)).is_err() {
            return;
        }
        let s = with(&app, |i| {
            i.settings.keep_from.clear();
            i.settings.clone()
        });
        if let Err(e) = write_settings(&settings_path(&app), &s) {
            eprintln!("voice: {e}");
        }
        kept_changed(&app);
    });
}

/// When this Hangar began: older messages that are still open were cut off with the last one.
static STARTED: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn start(app: &AppHandle, settings: VoiceSettings) {
    let on = settings.enabled;
    with(app, |i| i.settings = settings);
    let tidy = app.clone();
    std::thread::spawn(move || {
        keep::recover(&keep_dir(&tidy), STARTED.get_or_init(keep::new_id));
        kept_changed(&tidy);
        loop {
            // "Not at all" leaves what is there: it was kept on purpose before.
            bring_over(&tidy);
            let (days, skip_bin) = with(&tidy, |i| (i.settings.keep_days, i.settings.keep_skip_bin));
            if days != 0 {
                keep::clean_up(&keep_dir(&tidy), days, skip_bin);
                kept_changed(&tidy);
            }
            std::thread::sleep(Duration::from_secs(20 * 60));
        }
    });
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
    if with(app, |i| i.stop_key.is_some_and(|r| r.id() == shortcut.id())) {
        if state == ShortcutState::Pressed {
            stop_now(app);
        }
        return true;
    }
    let ours = with(app, |i| i.registered.is_some_and(|r| r.id() == shortcut.id()));
    if ours {
        on_hotkey(app, state);
    }
    ours
}

static STOP_KEY: Mutex<()> = Mutex::new(());

/// Takes the stop key for as long as a recording or a voice call is on, then gives it back, so
/// other apps keep it the rest of the time. Never called from a key's own handler.
fn arm_stop(app: &AppHandle) {
    let _g = STOP_KEY.lock().unwrap_or_else(|e| e.into_inner());
    let Some(sc) = with(app, |i| if i.stop_key.is_none() { shortcut_of(&i.settings.stop_hotkey).ok() } else { None }) else { return };
    if app.global_shortcut().register(sc).is_err() {
        return; // another app holds it: the talk key and the buttons still work
    }
    with(app, |i| i.stop_key = Some(sc));
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _g = STOP_KEY.lock().unwrap_or_else(|e| e.into_inner());
            if with(&app, |i| matches!(i.m.phase, Phase::Idle | Phase::Sending) && !i.call_on) {
                let _ = app.global_shortcut().unregister(sc);
                with(&app, |i| i.stop_key = None);
                return;
            }
        }
    });
}

/// The stop key: a recording that isn't sent yet comes first, then a voice call in a chat.
fn stop_now(app: &AppHandle) {
    let (stopped, gen, take, rough, call) = with(app, |i| {
        let stopped = i.m.stop();
        (stopped, i.m.gen, if stopped { std::mem::take(&mut i.take) } else { String::new() }, i.rough.clone(), i.call_on)
    });
    if stopped {
        sound(app, "cancel");
        tauri::async_runtime::spawn(close_unsent(app.clone(), gen, take, rough));
    } else if call {
        let _ = app.emit_to("main", "hangar://voice-stop-call", ());
    }
}

const STOPPED: &str = "You stopped it before it was sent";

/// The Chats page says what is on screen.
#[tauri::command]
pub fn voice_on_screen(app: AppHandle, view: OnScreen) {
    with(&app, |i| {
        i.last_open = view.chat().or(i.last_open.take());
        i.on_screen = view;
    });
}

/// A voice call in a chat began or ended. Not async, so two of these can't overtake each other.
#[tauri::command]
pub fn voice_call_on(app: AppHandle, on: bool) {
    with(&app, |i| i.call_on = on);
    if on {
        tauri::async_runtime::spawn(async move { arm_stop(&app) });
    }
}

/// A chat was closed or archived: nothing you say later brings it back.
#[tauri::command]
pub fn voice_forget_chat(app: AppHandle, id: String) {
    with(&app, |i| {
        if i.last_open.as_ref().is_some_and(|l| l.id == id) {
            i.last_open = None;
        }
    });
}

/// Kept messages being sent from their card right now.
static SENDING: AtomicUsize = AtomicUsize::new(0);

struct SendingNow;

impl SendingNow {
    fn begin() -> Self {
        SENDING.fetch_add(1, Ordering::SeqCst);
        SendingNow
    }
}

impl Drop for SendingNow {
    fn drop(&mut self) {
        SENDING.fetch_sub(1, Ordering::SeqCst);
    }
}

// ------------------------------------------------------------------ kept messages

fn kept_changed(app: &AppHandle) {
    let _ = app.emit_to("main", "hangar://voice-kept", ());
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// What is written down about spoken messages, one after another in the order it happened, on a
/// thread of its own. A slow or sleeping drive holds up neither the mic nor the message.
fn in_order(work: impl FnOnce() + Send + 'static) {
    type Work = Box<dyn FnOnce() + Send>;
    static QUEUE: std::sync::OnceLock<Mutex<std::sync::mpsc::Sender<Work>>> = std::sync::OnceLock::new();
    let tx = QUEUE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Work>();
        std::thread::spawn(move || rx.into_iter().for_each(|w| w()));
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(Box::new(work));
}

/// Writes down what became of a message. It is in line at once; awaiting the answer (did it work?)
/// is up to the caller. A problem is logged: the message itself goes on.
fn jot(app: &AppHandle, take: &str, f: impl FnOnce(&std::path::Path, &str) -> Result<(), String> + Send + 'static) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if !take.is_empty() {
        let (app, id) = (app.clone(), take.to_string());
        in_order(move || {
            let done = f(&keep_dir(&app), &id);
            if let Err(e) = &done {
                eprintln!("voice: couldn't keep a message: {e}");
            }
            kept_changed(&app);
            let _ = tx.send(done.is_ok());
        });
    }
    rx
}

/// The sound of recording `take`, from Hangar's own speech server. Another one may not have it.
async fn fetch_sound(app: &AppHandle, take: &str) {
    if take.is_empty() {
        return;
    }
    let server = with(app, |i| i.settings.server.clone());
    let Ok(c) = http() else { return };
    let Ok(r) = c.get(format!("{server}/listen/audio?take={take}")).send().await else { return };
    if !r.status().is_success() {
        return;
    }
    if let Ok(wav) = r.bytes().await {
        jot(app, take, move |d, id| keep::put_sound(d, id, &wav));
    }
}

/// A recording that ends without being sent: the mic closes, the words and the sound stay.
async fn close_unsent(app: AppHandle, gen: u64, take: String, rough: String) {
    hud(&app, json!({"phase": "cancelled"}));
    let kept = jot(&app, &take, move |d, id| keep::change(d, id, |k| keep::unsent(k, STOPPED, &rough)));
    // The mic first. Only this recording's: you may be talking into the next one already.
    if current(&app, gen) {
        if let Ok(c) = http() {
            let server = with(&app, |i| i.settings.server.clone());
            let _ = c.post(format!("{server}/listen/cancel")).send().await;
        }
    }
    fetch_sound(&app, &take).await;
    // It says "kept" only when something is.
    let has = jot(&app, &take, |d, id| keep::drop_empty(d, id).and_then(|there| there.then_some(()).ok_or_else(|| "nothing was said".into())));
    if kept.await.unwrap_or(false) && has.await.unwrap_or(false) && current(&app, gen) {
        hud(&app, json!({"phase": "cancelled", "kept": true}));
    }
}

/// Nothing was said: there is nothing to keep.
fn forget(app: &AppHandle, take: &str) {
    jot(app, take, |d, id| {
        keep::change(d, id, |k| keep::unsent(k, "", ""))?;
        keep::delete(d, id)
    });
}

/// How much room the kept messages take.
#[tauri::command]
pub async fn voice_kept_bytes(app: AppHandle) -> Result<u64, String> {
    let d = keep_dir(&app);
    blocking(move || Ok(keep::bytes(&d))).await
}

/// The kept messages, newest first.
#[tauri::command]
pub async fn voice_kept(app: AppHandle) -> Result<Vec<keep::Kept>, String> {
    let d = keep_dir(&app);
    blocking(move || Ok(keep::all(&d))).await
}

#[tauri::command]
pub async fn voice_kept_sound(app: AppHandle, id: String) -> Result<tauri::ipc::Response, String> {
    let d = keep_dir(&app);
    blocking(move || keep::sound(&d, &id).map(tauri::ipc::Response::new)).await
}

#[tauri::command]
pub async fn voice_kept_delete(app: AppHandle, id: String) -> Result<(), String> {
    let d = keep_dir(&app);
    let done = blocking(move || keep::delete(&d, &id)).await;
    kept_changed(&app);
    done
}

/// Closes its card; it stays in Settings. `taken`: its words went into a message box.
#[tauri::command]
pub async fn voice_kept_seen(app: AppHandle, id: String, taken: bool) -> Result<(), String> {
    let d = keep_dir(&app);
    blocking(move || {
        keep::change(&d, &id, |k| {
            k.seen = true;
            if taken {
                k.reason = "You put it in a message box".into();
            }
        })
    })
    .await?;
    kept_changed(&app);
    Ok(())
}

/// Sends a kept message to `view`'s chat, or to the one it was for.
#[tauri::command]
pub async fn voice_kept_send(app: AppHandle, id: String, view: Option<OnScreen>) -> Result<String, String> {
    let _busy = SendingNow::begin();
    let d = keep_dir(&app);
    let (d2, id2) = (d.clone(), id.clone());
    let (to, text) = blocking(move || {
        keep::change(&d2, &id2, |k| {
            let to = view.and_then(|v| v.chat()).or(k.to.clone()).ok_or("Open the chat it should go to first")?;
            keep::claim(k, &to).map(|text| (to, text))
        })?
    })
    .await?;
    kept_changed(&app);
    let result = send(&app, &to, &text).await;
    let r2 = result.clone();
    let _ = blocking(move || keep::change(&d, &id, |k| keep::ended(k, &r2))).await;
    kept_changed(&app);
    result
}

/// Words from a voice call in a chat that didn't reach it.
#[tauri::command]
pub async fn voice_keep_text(app: AppHandle, text: String, view: OnScreen, reason: String) -> Result<(), String> {
    if text.trim().is_empty() || with(&app, |i| i.settings.keep_days == 0) {
        return Ok(());
    }
    let d = keep_dir(&app);
    let k = keep::Kept { id: keep::new_id(), state: "unsent".into(), reason, text: text.trim().into(), to: view.chat(), ..Default::default() };
    blocking(move || keep::put(&d, &k)).await?;
    kept_changed(&app);
    Ok(())
}

// ------------------------------------------------------------------ the talk key

/// Every press and release of the talk key or the push-to-talk button.
pub fn on_hotkey(app: &AppHandle, state: ShortcutState) {
    let (act, dropped, rough) = with(app, |i| {
        let act = i.m.step(state, Instant::now());
        let mut dropped = String::new();
        match act {
            Do::Listen(_) => {
                i.aim = i.on_screen.clone();
                i.rough.clear();
                i.by_name.clear();
                i.take = if i.settings.keep_days == 0 { String::new() } else { keep::new_id() };
            }
            Do::Cancel(_) => dropped = std::mem::take(&mut i.take),
            _ => {}
        }
        (act, dropped, i.rough.clone())
    });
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
        Do::Cancel(g) => {
            sound(&app, "cancel");
            tauri::async_runtime::spawn(close_unsent(app, g, dropped, rough));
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
    // Hangar's own from before it could hand over the sound is restarted, once.
    let new_enough = |h: &Value, started: bool| !own || started || h["live"]["audio"].as_bool() == Some(true);
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        match health(c.clone(), server.clone()).await {
            Some(h) if h["live"]["ready"].as_bool() == Some(true) && new_enough(&h, started) => return Ok(()),
            Some(h) if h["live"]["vocab"].as_bool() == Some(true) && new_enough(&h, started) => {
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
        let (take, rough) = with(app, |i| (i.take.clone(), i.rough.clone()));
        hud(app, json!({"phase": "error", "error": e}));
        jot(app, &take, move |d, id| keep::change(d, id, |k| keep::unsent(k, &e, &rough)));
        fetch_sound(app, &take).await;
        // Neither words nor sound: nothing to come back to.
        jot(app, &take, |d, id| keep::drop_empty(d, id).map(|_| ()));
    }
}

async fn listen(app: AppHandle, gen: u64) {
    show_hud(&app);
    sound(&app, "start");
    let (aim, take, last) = with(&app, |i| (i.aim.clone(), i.take.clone(), i.last_open.clone()));
    let to = aim.chat().or(if aim == OnScreen::Elsewhere { last } else { None });
    let label = to.as_ref().map(recent::label_for).unwrap_or_else(|| aim.label());
    hud(&app, json!({"phase": "listening", "gen": gen, "text": "", "hands_free": false, "label": label}));
    jot(&app, &take, move |d, id| keep::put(d, &keep::Kept { id: id.into(), state: "recording".into(), to, ..Default::default() }));
    arm_stop(&app);
    let s = with(&app, |i| i.settings.clone());
    if let Err(e) = ensure_stt(&app, Some(gen)).await {
        if e != "cancelled" {
            fail(&app, gen, e).await;
        }
        return;
    }
    let (vocab, fixes) = vocabulary(&s.vocabulary);
    let (recent, by_name) = tokio::join!(recent::gather(&app, 8), chats_by_name(&app, s.by_name));
    let hot = hotwords(&vocab, &by_name, &recent);
    with(&app, |i| {
        if i.m.gen == gen {
            i.by_name = by_name.clone();
        }
    });
    let c = match http() {
        Ok(c) => c,
        Err(e) => return fail(&app, gen, e).await,
    };
    if !current(&app, gen) {
        return;
    }
    let body = json!({"mic": s.mic, "hotwords": hot, "vocab": vocab, "fixes": fixes, "take": take});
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
    let mut saved = (Instant::now(), 0);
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
        let words = st["text"].as_str().unwrap_or("").to_string();
        let named = addressed(&words, &by_name).map(|(c, _)| recent::label_for(&c));
        hud(&app, json!({
            "phase": "listening", "gen": gen, "hands_free": hands_free,
            "text": words, "level": st["level"], "seconds": st["seconds"], "device": st["device"], "label": named.as_ref().unwrap_or(&label),
        }));
        if !words.is_empty() {
            with(&app, |i| {
                if i.m.gen == gen {
                    i.rough = words.clone();
                }
            });
            // Every few seconds on disk too: a crash or a power cut costs a few words at most.
            if words.len() != saved.1 && saved.0.elapsed() > Duration::from_secs(3) {
                saved = (Instant::now(), words.len());
                let secs = st["seconds"].as_f64().unwrap_or(0.0);
                jot(&app, &take, move |d, id| keep::change(d, id, |k| keep::so_far(k, &words, secs)));
            }
        }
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
                forget(&app, &take);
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
    let c = match http() {
        Ok(c) => c,
        Err(e) => return fail(&app, gen, e).await,
    };
    let (server, hands_free, take, aim) = with(&app, |i| (i.settings.server.clone(), i.m.hands_free, i.take.clone(), i.aim.clone()));
    // Held key: keep the mic open a moment after it comes up, for the word still being said.
    let tail_ms = if hands_free { 0 } else { RELEASE_TAIL_MS };
    let stopped: Value = match c.post(format!("{server}/listen/stop")).json(&json!({"tail_ms": tail_ms})).send().await {
        Ok(r) => r.json().await.unwrap_or(Value::Null),
        Err(e) => return fail(&app, gen, format!("The speech server stopped answering: {e}")).await,
    };
    let text = stopped["text"].as_str().unwrap_or("").trim().to_string();
    if !text.is_empty() {
        // Written down before anything else happens to it, also when it was stopped meanwhile.
        let (words, secs) = (text.clone(), stopped["seconds"].as_f64().unwrap_or(0.0));
        jot(&app, &take, move |d, id| keep::change(d, id, |k| keep::words(k, &words, secs)));
        let (app, take) = (app.clone(), take.clone());
        tauri::async_runtime::spawn(async move { fetch_sound(&app, &take).await });
    }
    if !current(&app, gen) {
        return;
    }
    if text.is_empty() {
        set_idle(&app, gen);
        hud(&app, json!({"phase": "nothing"}));
        forget(&app, &take);
        return;
    }
    let (last, by_name) = with(&app, |i| (i.last_open.clone(), i.by_name.clone()));
    let named = addressed(&text, &by_name);
    // Only looked up when nothing else says where it goes.
    let cands = if named.is_none() && aim == OnScreen::Elsewhere && last.is_none() { recent::gather(&app, 12).await } else { Vec::new() };
    if !current(&app, gen) {
        return;
    }
    let by_its_name = named.is_some();
    let (way, text) = match named {
        Some((c, message)) => (if called_off(&text, &message) { Route::Cancel } else { Route::Reply(c) }, message),
        None => (route(&text, &aim, last.as_ref(), &cands), text),
    };
    let target = match way {
        Route::Cancel => {
            set_idle(&app, gen);
            sound(&app, "cancel");
            hud(&app, json!({"phase": "cancelled", "text": text}));
            jot(&app, &take, |d, id| keep::change(d, id, |k| keep::put_aside(k, "You said never mind")));
            return;
        }
        Route::Draft => {
            set_idle(&app, gen);
            let _ = app.emit_to("main", "hangar://voice-draft", &text);
            sound(&app, "sent");
            hud(&app, json!({"phase": "sent", "label": "New chat", "note": "in the message box", "text": text}));
            jot(&app, &take, |d, id| keep::change(d, id, |k| keep::put_aside(k, "It went into the New chat box")));
            return;
        }
        Route::Keep(why) => return fail(&app, gen, why).await,
        Route::NoChat => return fail(&app, gen, "There's no recent chat to send it to. Start one in Chats first.".into()).await,
        Route::Reply(c) => c,
    };
    let label = format!("Reply \u{2192} {}", recent::label_for(&target));
    // Checked and set in one step: the stop key may have been pressed this very moment.
    let Some(delay) = with(&app, |i| {
        (i.m.gen == gen).then(|| {
            i.m.phase = Phase::Countdown;
            // A chat you didn't pick on the screen is always named before it gets anything.
            if by_its_name { i.settings.send_delay_ms.max(NAMED_DELAY_MS) } else { i.settings.send_delay_ms }
        })
    }) else {
        return;
    };
    if by_its_name {
        // Stopped now, it is still a message for that chat.
        let (to, words) = (target.clone(), text.clone());
        jot(&app, &take, move |d, id| keep::change(d, id, |k| (k.to, k.text, k.named) = (Some(to), words, true)));
    }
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
    let to = target.clone();
    jot(&app, &take, move |d, id| keep::change(d, id, |k| (k.state, k.to) = ("sending".into(), Some(to))));
    // The names were read when you began to talk. Shared or finished since then, it gets nothing.
    let result = if by_its_name && !still_takes(&chats_by_name(&app, true).await, &target) {
        Err("That chat can't take a message right now, so it wasn't sent.".into())
    } else {
        send(&app, &target, &text).await
    };
    set_idle(&app, gen);
    let r2 = result.clone();
    jot(&app, &take, move |d, id| keep::change(d, id, |k| keep::ended(k, &r2)));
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
    /// Into the New chat page's message box.
    Draft,
    /// Nowhere, and why.
    Keep(String),
    NoChat,
}

fn is_cancel(text: &str) -> bool {
    let t: String = text.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    matches!(t.as_str(), "cancel" | "cancel that" | "never mind" | "nevermind" | "ignore that" | "scratch that" | "stop" | "forget it")
}

/// "Never mind" cancels. Anything else goes where you were looking when you began to talk: the open
/// chat, or the New chat box. An open chat that can't take it never passes it on to another one.
/// Only with no chat open: the one you had open last, else the one you were last in (`cands` is
/// sorted that way by recent.rs).
pub fn route(text: &str, aim: &OnScreen, last: Option<&Candidate>, cands: &[Candidate]) -> Route {
    if is_cancel(text) {
        return Route::Cancel;
    }
    match aim {
        OnScreen::NewChat => Route::Draft,
        OnScreen::Closed { why } => Route::Keep(why.clone()),
        OnScreen::Chat { .. } => aim.chat().map_or(Route::NoChat, Route::Reply),
        OnScreen::Elsewhere => last.or(cands.first()).cloned().map_or(Route::NoChat, Route::Reply),
    }
}

/// The current chats by name; none when that is off.
async fn chats_by_name(app: &AppHandle, on: bool) -> ByName {
    if !on {
        return Vec::new();
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || chats::links::current_by_name(&app)).await.unwrap_or_default()
}

fn still_takes(chats: &ByName, c: &Candidate) -> bool {
    chats.iter().any(|(_, to)| to.as_ref().is_some_and(|t| t.id == c.id && t.session_id == c.session_id))
}

/// The chat a message names, and the message without the name. None: it goes where it always went, with
/// every word.
fn addressed(text: &str, chats: &ByName) -> Option<(Candidate, String)> {
    if chats.is_empty() || !address::starts(text) {
        return None;
    }
    let names: Vec<String> = chats.iter().map(|(n, _)| n.clone()).collect();
    let hit = address::find(text, &names)?;
    Some((chats[hit.index].1.clone()?, hit.message))
}

/// "Tell garden planner, never mind" ends it. "Tell garden planner to stop" is for the chat.
fn called_off(text: &str, message: &str) -> bool {
    is_cancel(message) && !text.to_lowercase().ends_with(&format!(" to {}", message.to_lowercase()))
}

async fn send(app: &AppHandle, c: &Candidate, text: &str) -> Result<String, String> {
    let id = if c.id.is_empty() { c.session_id.clone() } else { c.id.clone() };
    let name = if c.title.is_empty() { c.project.clone() } else { c.title.clone() };
    let (sid, cwd, text) = (c.session_id.clone(), c.cwd.clone(), text.to_string());
    // Its older replies that wait to be read aloud are old news now (lib/speechCore.ts).
    let _ = app.emit_to("main", "hangar://wrote-to", json!({"id": id, "session_id": sid}));
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let said = text.clone();
    let sent = tauri::async_runtime::spawn_blocking(move || chats::send_any(&id, &sid, &cwd, &name, &text))
        .await
        .map_err(|e| e.to_string())??;
    if !c.id.is_empty() && sent.id != c.id {
        // Claude Code carried the chat on as a new session: the page and the next message follow.
        with(app, |i| {
            if let Some(l) = i.last_open.as_mut().filter(|l| l.id == c.id) {
                (l.id, l.session_id) = (sent.id.clone(), sent.session_id.clone());
            }
        });
        let _ = app.emit_to("main", "hangar://voice-moved", json!({"from": c.id, "id": sent.id, "session_id": sent.session_id}));
    }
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

/// The hint list for the recognizer: the vocabulary, the chats you can name (long names are the start of
/// a first message, which nobody says), then recent chats' project names.
fn hotwords(vocab: &[String], by_name: &ByName, cands: &[Candidate]) -> String {
    let mut words: Vec<String> = vocab.to_vec();
    words.extend(by_name.iter().filter(|(n, to)| to.is_some() && n.split_whitespace().count() <= 4).map(|(n, _)| n.trim().to_string()).filter(|n| !n.is_empty()));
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
    payload["stop_key"] = json!(with(app, |i| i.stop_key.map(|_| i.settings.stop_hotkey.clone()).unwrap_or_default()));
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
        assert_eq!((s.send_delay_ms, s.by_name), (2500, true));
        assert!(!parse_settings(r#"{"by_name":false}"#).by_name);
        assert_eq!(s.stop_hotkey, "F9");
        // Someone who already talks with F9 keeps that, and can still save.
        let s = parse_settings(r#"{"enabled":true,"hotkey":"f9"}"#);
        assert_eq!((s.hotkey.as_str(), s.stop_hotkey.as_str()), ("F9", ""));
        assert!(clean(s).is_ok());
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

    fn open(id: &str) -> OnScreen {
        OnScreen::Chat { id: id.into(), session_id: format!("s-{id}"), cwd: "C:\\work\\shop".into(), name: "coupons".into() }
    }

    #[test]
    fn the_open_chat_gets_it_whatever_was_busy_last() {
        let busy = [cand("busy", "notes")];
        let last = cand("before", "site");
        match route("add a coupon box", &open("a"), Some(&last), &busy) {
            Route::Reply(c) => assert_eq!((c.id.as_str(), c.session_id.as_str(), c.project.as_str()), ("a", "s-a", "shop")),
            other => panic!("{other:?}"),
        }
        // A page that can't take it never hands it to another chat.
        assert_eq!(route("hello", &OnScreen::NewChat, Some(&last), &busy), Route::Draft);
        assert_eq!(route("hello", &OnScreen::Closed { why: "read only".into() }, Some(&last), &busy), Route::Keep("read only".into()));
        // No chat open: the one you had open, then the one you were last in.
        assert_eq!(route("hello", &OnScreen::Elsewhere, Some(&last), &busy), Route::Reply(last.clone()));
        assert_eq!(route("hello", &OnScreen::Elsewhere, None, &busy), Route::Reply(busy[0].clone()));
        assert_eq!(route("hello", &OnScreen::Elsewhere, None, &[]), Route::NoChat);
    }

    fn chat(id: &str, name: &str) -> (String, Option<Candidate>) {
        (name.into(), Some(Candidate { id: id.into(), title: name.into(), ..Default::default() }))
    }

    #[test]
    fn a_message_goes_to_the_chat_it_names() {
        let chats = vec![chat("a", "Coupons"), chat("b", "Garden planner"), ("Terminal notes".to_string(), None)];
        let (to, words) = addressed("Tell garden planner to add a watering day", &chats).unwrap();
        assert_eq!((to.id.as_str(), words.as_str()), ("b", "Add a watering day"));
        // Nobody by that name, or one that can't take it: it goes where it always went.
        assert_eq!(addressed("Tell kitchen remodel to add a shelf", &chats), None);
        assert_eq!(addressed("Tell terminal notes to add a line", &chats), None);
        assert_eq!(addressed("Add a watering day", &chats), None);
        // Turned off: no names are looked up.
        assert_eq!(addressed("Tell garden planner to add a watering day", &Vec::new()), None);
        // The same name twice, once in a window Hangar can't write in: unclear.
        let twice = vec![chat("a", "Atlas"), ("Atlas".to_string(), None)];
        assert_eq!(addressed("Tell Atlas to run the tests", &twice), None);
        // Looked at again before it goes: shared or finished since, it gets nothing.
        assert!(still_takes(&chats, &to));
        assert!(!still_takes(&vec![chat("a", "Coupons"), ("Garden planner".to_string(), None)], &to));
        assert!(!still_takes(&Vec::new(), &to));
    }

    #[test]
    fn never_mind_works_after_a_name_too() {
        assert!(called_off("Tell Atlas, never mind.", "Never mind."));
        assert!(called_off("Tell Atlas, cancel", "Cancel"));
        assert!(!called_off("Tell Atlas to stop.", "Stop."));
        assert!(!called_off("Tell Atlas to run the tests", "Run the tests"));
    }

    #[test]
    fn the_page_reports_in_words_the_app_understands() {
        let v = |j: Value| serde_json::from_value::<OnScreen>(j).unwrap();
        assert_eq!(v(json!({"kind": "elsewhere"})), OnScreen::Elsewhere);
        assert_eq!(v(json!({"kind": "new_chat"})), OnScreen::NewChat);
        assert_eq!(v(json!({"kind": "closed", "why": "x"})), OnScreen::Closed { why: "x".into() });
        assert_eq!(v(json!({"kind": "chat", "id": "a", "session_id": "s-a", "cwd": "C:\\work\\shop", "name": "coupons"})), open("a"));
    }

    #[test]
    fn cancel_words_work_everywhere() {
        for t in ["Cancel.", "never mind", "Scratch that!", "forget it"] {
            assert_eq!(route(t, &open("a"), None, &[]), Route::Cancel, "{t}");
            assert_eq!(route(t, &OnScreen::NewChat, None, &[]), Route::Cancel, "{t}");
        }
        assert!(matches!(route("don't cancel the order", &open("a"), None, &[]), Route::Reply(_)));
    }

    #[test]
    fn the_stop_key_ends_a_recording_until_it_is_on_its_way() {
        let t = Instant::now();
        for p in [Phase::Listening, Phase::Finishing, Phase::Countdown] {
            let mut m = Machine::default();
            m.step(ShortcutState::Pressed, t);
            m.phase = p;
            let gen = m.gen;
            assert!(m.stop(), "{p:?}");
            assert_eq!((m.phase, m.gen), (Phase::Idle, gen + 1));
            // Letting go of the talk key afterwards does nothing.
            assert_eq!(m.step(ShortcutState::Released, t + Duration::from_secs(2)), Do::Nothing);
        }
        for p in [Phase::Idle, Phase::Sending] {
            let mut m = Machine { phase: p, ..Default::default() };
            assert!(!m.stop(), "{p:?}");
        }
    }

    #[test]
    fn stop_key_and_keeping_are_checked() {
        let d = VoiceSettings::default();
        assert_eq!((d.stop_hotkey.as_str(), d.keep_days, d.keep_dir.as_str()), ("F9", 3, ""));
        assert_eq!(clean(VoiceSettings { stop_hotkey: " f10 ".into(), ..Default::default() }).unwrap().stop_hotkey, "F10");
        assert_eq!(clean(VoiceSettings { stop_hotkey: "".into(), ..Default::default() }).unwrap().stop_hotkey, "");
        assert!(clean(VoiceSettings { stop_hotkey: "S".into(), ..Default::default() }).is_err());
        assert!(clean(VoiceSettings { hotkey: "F9".into(), ..Default::default() }).is_err(), "the same key twice");
        assert!(clean(VoiceSettings { ptt_button: "F9".into(), ..Default::default() }).is_err(), "the same key twice");
        assert_eq!(clean(VoiceSettings { hotkey: "mediaplaypause".into(), ..Default::default() }).unwrap().hotkey, "MediaPlayPause");
        assert_eq!(clean(VoiceSettings { keep_days: 9999, ..Default::default() }).unwrap().keep_days, 365);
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
        let h = hotwords(&["Hangar".into()], &Vec::new(), &[cand("a", "shop"), cand("b", "SHOP"), cand("c", "")]);
        assert_eq!(h, "Hangar, shop");
        let many: Vec<String> = (0..200).map(|n| format!("word{n}")).collect();
        assert!(hotwords(&many, &Vec::new(), &[]).len() <= 600);
        let named = vec![chat("a", "Garden planner"), chat("b", "Please look at why the cart total is wrong"), ("Elsewhere".to_string(), None)];
        assert_eq!(hotwords(&["Hangar".into()], &named, &[cand("a", "shop")]), "Hangar, Garden planner, shop");
    }
}
