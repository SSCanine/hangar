//! Sound on this PC, for the phone page's Sound card: what is playing (Windows media sessions, the
//! same ones the keyboard's media keys and the volume flyout see: browser tabs, music players), and
//! the mute switch of each output.
//!
//! - Levels and mute switches are kept apart. Nothing in this file changes a level: "Mute everything"
//!   and "Bring sound back" are switches only. The sliders are in levels.rs. Some outputs sit at a level
//!   set with care (an amplifier, a mixer), and guessing it back later would be worse than the
//!   noise, so levels.rs writes an output's level down before it changes it for the first time.
//! - "Mute everything" writes down which outputs it switched off (`sound-quiet.json`), so "Bring
//!   sound back" unmutes exactly those and leaves alone the ones that were muted on purpose before.
//!   An output it can't bring back yet (it is unplugged, Windows refused) stays on the note.
//! - Another app may mute an output for a while and switch it on again (pcsound.rs). Such an output was
//!   on, so "Mute everything" notes it and "Bring sound back" switches it on, whether or not that app is
//!   done. Every switch the person moves here is told to that app first, so that it stays that way.
//!
//! No keystrokes are sent and no window takes focus: media sessions are driven through
//! Windows.Media.Control, outputs through the Core Audio endpoint API.

use crate::{fsx, levels, pcsound, programs};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// One thing Windows knows is playing or paused.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Media {
    /// `<position>|<app id>`: enough to find the session again a moment later.
    pub id: String,
    pub app: String,
    pub title: String,
    pub artist: String,
    /// playing, paused, stopped, changing, opened or closed.
    pub status: String,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_prev: bool,
}

/// One sound output (speakers, a headset, a monitor's speakers, a mixer channel).
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub muted: bool,
    /// Its level, 0-100 (levels.rs changes it).
    pub volume: u8,
    /// Its usual level, once Hangar has changed it (levels.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual: Option<u8>,
    /// It stands as near to its usual level as its own steps allow.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub at_usual: bool,
    /// Windows wouldn't say its level, so `volume` means nothing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_level: bool,
    /// Windows' default output, where most apps play.
    pub default: bool,
    /// Sound is going to this output right now.
    pub active: bool,
    /// Windows wouldn't say whether it is muted, so `muted` is a guess: it is neither on nor off.
    #[serde(skip)]
    pub unknown: bool,
}

impl Output {
    fn is_on(&self) -> bool {
        !self.unknown && !self.muted
    }
    fn is_off(&self) -> bool {
        !self.unknown && self.muted
    }
}

/// What "Mute everything" switched off, kept so it can be undone exactly.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Quiet {
    /// When, seconds since 1970.
    pub at: i64,
    /// Output ids Hangar muted that were on before.
    pub ids: Vec<String>,
    /// Their names at the time, for people reading the file.
    #[serde(default)]
    pub names: Vec<String>,
    /// When "Bring sound back" was last pressed (seconds since 1970, 0 = not since they were muted).
    /// Outputs that weren't there to unmute (unplugged) come on when they are back, but only
    /// for a while (`pressed_lately`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pressed: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct State {
    pub media: Vec<Media>,
    pub outputs: Vec<Output>,
    /// Programs with sound sessions (programs.rs). None: not asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub programs: Option<Vec<programs::Program>>,
    /// Why that list is empty when Windows refused to give it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub programs_error: String,
    /// Set while outputs muted by "Mute everything" are still waiting to be brought back.
    pub quiet: Option<Quiet>,
    /// Why the media list is empty when Windows refused to give it (outputs still work).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub media_error: String,
}

pub const GONE: &str = "That output isn't there anymore.";

fn quiet_path(dir: &Path) -> PathBuf {
    dir.join("sound-quiet.json")
}

fn quiet_read(dir: &Path) -> Result<Option<Quiet>, String> {
    Ok(fsx::read_json::<Quiet>(&quiet_path(dir))?.filter(|q| !q.ids.is_empty()))
}

fn quiet_write(dir: &Path, q: &Quiet) -> Result<(), String> {
    let path = quiet_path(dir);
    if q.ids.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Couldn't clear the mute note: {e}")),
        };
    }
    let bytes = serde_json::to_vec_pretty(q).map_err(|e| e.to_string())?;
    fsx::write_atomic(&path, &bytes).map_err(|e| format!("Couldn't save the mute note: {e}"))
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

// ---------- Pure rules (tested below) ----------

/// The outputs "Mute everything" has to switch off: all that aren't known to be off.
fn to_mute(outputs: &[Output]) -> Vec<&Output> {
    outputs.iter().filter(|o| !o.is_off()).collect()
}

/// The note after a "Mute everything": what an earlier one still holds plus what this one switched off.
fn quiet_after_mute(old: Option<Quiet>, newly: &[&Output], at: i64) -> Quiet {
    let mut q = old.unwrap_or_default();
    // An older note written without names: keep the two lists the same length.
    q.names.resize(q.ids.len(), String::new());
    for o in newly {
        if !q.ids.contains(&o.id) {
            q.ids.push(o.id.clone());
            q.names.push(o.name.clone());
        }
    }
    q.at = at;
    q.pressed = 0;
    q
}

/// The note without outputs that are there and on again. Ones that are gone for now stay: Windows
/// remembers their mute switch, so they come back muted. So do ones that can't be read.
fn quiet_still_off(mut q: Quiet, outputs: &[Output]) -> Quiet {
    for o in outputs.iter().filter(|o| o.is_on()) {
        q = quiet_without(q, &o.id);
    }
    q
}

/// How long a "Bring sound back" waits for an output that wasn't there.
const PRESS_LASTS: i64 = 10 * 60;

/// Whether "Bring sound back" still stands: pressed in this run of Hangar and minutes ago at most. Days
/// later, or after switches were changed while Hangar was closed, nothing may start to play by itself;
/// the outputs stay on the note, so the button is there again.
fn pressed_lately(q: &Quiet, now: i64, hangar_started: i64) -> bool {
    q.pressed > 0 && q.pressed >= hangar_started && (0..=PRESS_LASTS).contains(&(now - q.pressed))
}

/// The noted outputs to switch on without being asked again: all that are there now, right after "Bring
/// sound back" (`pressed`). A headset that was out of reach then comes on when it is back.
fn due_back(q: &Quiet, outputs: &[Output], pressed: bool) -> Vec<String> {
    outputs.iter().filter(|o| pressed && o.is_off() && q.ids.contains(&o.id)).map(|o| o.id.clone()).collect()
}

/// The note after one output was switched by hand: it is no longer Hangar's to bring back.
fn quiet_without(mut q: Quiet, id: &str) -> Quiet {
    q.names.resize(q.ids.len(), String::new());
    if let Some(i) = q.ids.iter().position(|x| x == id) {
        q.ids.remove(i);
        q.names.remove(i);
    }
    q
}

/// The note as the page should see it: outputs that are gone (unplugged) or already back on drop out.
fn quiet_live(q: Quiet, outputs: &[Output]) -> Quiet {
    let mut out = Quiet { at: q.at, pressed: q.pressed, ..Default::default() };
    for (i, id) in q.ids.iter().enumerate() {
        if let Some(o) = outputs.iter().find(|o| &o.id == id && !o.is_on()) {
            out.ids.push(id.clone());
            out.names.push(q.names.get(i).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| o.name.clone()));
        }
    }
    out
}

/// A readable name for a media session's app id ("Chrome", "Spotify.exe", a package family name).
fn app_label(id: &str) -> String {
    let low = id.to_ascii_lowercase();
    let known: &[(&str, &str)] = &[
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("firefox", "Firefox"),
        ("308046b0af4a39cb", "Firefox"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("vivaldi", "Vivaldi"),
        ("spotify", "Spotify"),
        ("zunemusic", "Media Player"),
        ("zunevideo", "Movies & TV"),
        ("vlc", "VLC"),
        ("foobar2000", "foobar2000"),
        ("itunes", "iTunes"),
        ("applemusic", "Apple Music"),
        ("tidal", "TIDAL"),
        ("discord", "Discord"),
    ];
    if let Some((_, name)) = known.iter().find(|(k, _)| low.contains(k)) {
        return (*name).to_string();
    }
    // "Vendor.App_abc123!App" -> "App"; "thing.exe" -> "thing".
    let base = id.split('!').next().unwrap_or(id).split('_').next().unwrap_or(id);
    let base = base.rsplit('.').find(|p| !p.eq_ignore_ascii_case("exe") && !p.is_empty()).unwrap_or(base);
    if base.is_empty() {
        "An app".to_string()
    } else {
        base.to_string()
    }
}

fn status_name(code: i32) -> &'static str {
    match code {
        4 => "playing",
        5 => "paused",
        3 => "stopped",
        2 => "changing",
        1 => "opened",
        _ => "closed",
    }
}

/// Which session a page's id means: the same position if that app is still there, else the app's first.
fn pick_session(id: &str, apps: &[String]) -> Option<usize> {
    let (pos, app) = id.split_once('|')?;
    if let Some(i) = pos.parse::<usize>().ok().filter(|&i| apps.get(i).map(String::as_str) == Some(app)) {
        return Some(i);
    }
    apps.iter().position(|a| a == app)
}

/// What the phone may ask a media session to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaAction {
    Play,
    Pause,
    Toggle,
    Next,
    Prev,
}

impl MediaAction {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "play" => Self::Play,
            "pause" => Self::Pause,
            "toggle" => Self::Toggle,
            "next" => Self::Next,
            "prev" => Self::Prev,
            _ => return None,
        })
    }
}

// ---------- The calls the phone server makes (blocking: run them off the async threads) ----------

/// Everything the Sound card shows. The programs only while the page has them open: finding out which
/// sounds belong together takes a look at the processes.
pub fn state_blocking(dir: &Path, with_programs: bool) -> Result<State, String> {
    let mut outputs = os::outputs()?;
    // A note that can't be read right now only leaves "Usual" off the page for a moment.
    let usual = levels::notes_read(dir).unwrap_or_default();
    let holds = pcsound::holds(dir);
    for o in &mut outputs {
        o.usual = levels::output_usual(&usual, &holds, &o.id, f32::from(o.volume) / 100.0);
        o.at_usual = levels::output_at_usual(&usual, &o.id, f32::from(o.volume) / 100.0);
    }
    let (media, media_error) = match os::media() {
        Ok(m) => (m, String::new()),
        Err(e) => (Vec::new(), e),
    };
    let quiet = quiet_read(dir).unwrap_or_default().map(|q| quiet_live(q, &outputs)).filter(|q| !q.ids.is_empty());
    let (programs, programs_error) = match with_programs.then(|| programs::list_blocking(dir)) {
        None => (None, String::new()),
        Some(Ok(p)) => (Some(p), String::new()),
        Some(Err(e)) => (Some(Vec::new()), e),
    };
    Ok(State { media, outputs, programs, programs_error, quiet, media_error })
}

/// Play, pause or skip one media session.
pub fn media_blocking(id: &str, action: MediaAction) -> Result<(), String> {
    os::media_act(id, action)
}

/// Pause everything that is playing. Returns how many were told to pause.
pub fn pause_all_blocking() -> Result<usize, String> {
    os::pause_all()
}

/// Where the mute switches are: this PC's outputs, or made-up ones in the tests.
trait Switches {
    fn outputs(&self) -> Result<Vec<Output>, String>;
    /// Switches every one of `ids` that is there; an error when any of them refused or none is there.
    fn set_mute(&self, ids: &[String], muted: bool) -> Result<(), String>;
}

struct Pc;

impl Switches for Pc {
    fn outputs(&self) -> Result<Vec<Output>, String> {
        os::outputs()
    }
    fn set_mute(&self, ids: &[String], muted: bool) -> Result<(), String> {
        os::set_mute(ids, muted)
    }
}

/// One change of the switches and the note at a time: the watcher must not see half a "Mute everything".
static BUSY: Mutex<()> = Mutex::new(());

fn busy() -> MutexGuard<'static, ()> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Switch one output's mute. An output switched by hand leaves Hangar's "bring back" note.
pub fn mute_one_blocking(dir: &Path, id: &str, muted: bool) -> Result<(), String> {
    let _one = busy();
    mute_one(&Pc, dir, id, muted)
}

/// "Mute everything": switch off every output that is on, and note which ones. Returns how many.
pub fn mute_all_blocking(dir: &Path) -> Result<usize, String> {
    let _one = busy();
    mute_all(&Pc, dir)
}

/// "Bring sound back": unmute exactly what "Mute everything" switched off. Returns how many.
pub fn restore_blocking(dir: &Path) -> Result<usize, String> {
    let _one = busy();
    restore(&Pc, dir)
}

/// When this run of Hangar began (set as the watcher starts).
fn hangar_started() -> i64 {
    static AT: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *AT.get_or_init(now)
}

/// How often the watcher looks while something is still on the note.
const WATCH: Duration = Duration::from_secs(5);

/// Brings back the noted outputs that are due (`due_back`). Without a note it only checks for the file.
pub fn start_watch(dir: PathBuf) {
    hangar_started();
    std::thread::spawn(move || loop {
        std::thread::sleep(WATCH);
        if quiet_path(&dir).exists() {
            let _one = busy();
            // Windows sound not answering is normal for a moment (a device being plugged in): try again next time.
            let _ = bring_due(&Pc, &dir);
        }
    });
}

/// The person switches these now (pcsound.rs), also the ones that are that way already.
fn touch(dir: &Path, ids: impl IntoIterator<Item = String>, muted: bool) -> pcsound::Touched {
    pcsound::touch(dir, ids.into_iter().filter_map(|id| pcsound::key(&id, "")), Some(muted))
}

/// Not every switch moved: what was said about the ones that didn't is taken back.
fn take_back(pc: &impl Switches, dir: &Path, t: &pcsound::Touched, muted: bool) {
    let now = pc.outputs().unwrap_or_default();
    let is = |o: &&Output| if muted { o.is_off() } else { o.is_on() };
    let moved: Vec<String> = now.iter().filter(is).filter_map(|o| pcsound::key(&o.id, "")).collect();
    pcsound::untouch(dir, t, |k| !moved.iter().any(|m| m == k));
}

fn mute_one(pc: &impl Switches, dir: &Path, id: &str, muted: bool) -> Result<(), String> {
    // Before anything is switched: a note that can't be read now can't be kept right either.
    let note = quiet_read(dir)?;
    let touched = touch(dir, [id.to_string()], muted);
    pc.set_mute(&[id.to_string()], muted).inspect_err(|_| take_back(pc, dir, &touched, muted))?;
    if let Some(q) = note {
        quiet_write(dir, &quiet_without(q, id))?;
    }
    Ok(())
}

fn mute_all(pc: &impl Switches, dir: &Path) -> Result<usize, String> {
    let outputs = pc.outputs()?;
    let newly = to_mute(&outputs);
    // Muted by another app for a while, and on before that.
    let holds = pcsound::holds(dir);
    let held = |o: &Output| pcsound::key(&o.id, "").and_then(|k| holds.get(&k)).is_some_and(|h| h.only_muted_here());
    let was_on: Vec<&Output> = outputs.iter().filter(|o| !o.is_off() || held(o)).collect();
    // The note first: if Hangar dies between the two steps, the outputs it meant to mute are still
    // on the list, and bringing sound back only unmutes, which is harmless for one already on.
    let old = quiet_read(dir)?.map(|q| quiet_still_off(q, &outputs));
    quiet_write(dir, &quiet_after_mute(old, &was_on, now()))?;
    let touched = touch(dir, outputs.iter().map(|o| o.id.clone()), true);
    let ids: Vec<String> = newly.iter().map(|o| o.id.clone()).collect();
    pc.set_mute(&ids, true).inspect_err(|_| take_back(pc, dir, &touched, true))?;
    Ok(ids.len())
}

/// Unmutes `ids`, then reads the switches again: the note keeps whatever is still off, and an
/// output that is there but didn't switch is an error that names it.
fn unmute_noted(pc: &impl Switches, dir: &Path, q: Quiet, ids: &[String]) -> Result<usize, String> {
    if ids.is_empty() {
        return Ok(0);
    }
    let tried = pc.set_mute(ids, false);
    let after = pc.outputs()?;
    let stuck: Vec<&str> = after.iter().filter(|o| !o.is_on() && ids.contains(&o.id)).map(|o| o.name.as_str()).collect();
    quiet_write(dir, &quiet_still_off(q, &after))?;
    if stuck.is_empty() {
        return Ok(ids.len());
    }
    let why = tried.err().map(|e| format!(" ({e})")).unwrap_or_default();
    Err(format!("Still muted: {}. Try again, or switch it on below.{why}", stuck.join(", ")))
}

fn restore(pc: &impl Switches, dir: &Path) -> Result<usize, String> {
    let Some(mut q) = quiet_read(dir)? else {
        return Err("Hangar has no note of outputs it muted. Switch them on one by one below.".into());
    };
    let started = hangar_started();
    q.pressed = now().max(started);
    let outputs = pc.outputs()?;
    let live = quiet_live(q.clone(), &outputs).ids;
    quiet_write(dir, &quiet_still_off(q.clone(), &outputs))?;
    let touched = touch(dir, q.ids.iter().cloned(), false);
    unmute_noted(pc, dir, q, &live).inspect_err(|_| take_back(pc, dir, &touched, false))
}

/// Switches on the noted outputs that are due back. Returns how many.
fn bring_due(pc: &impl Switches, dir: &Path) -> Result<usize, String> {
    let started = hangar_started();
    bring_due_at(pc, dir, now(), started)
}

fn bring_due_at(pc: &impl Switches, dir: &Path, now: i64, hangar_started: i64) -> Result<usize, String> {
    let Some(q) = quiet_read(dir)? else { return Ok(0) };
    let outputs = pc.outputs()?;
    // What is on again leaves the note first, due or not: muting it later is the person's choice.
    let still = quiet_still_off(q.clone(), &outputs);
    if still != q {
        quiet_write(dir, &still)?;
    }
    let due = due_back(&still, &outputs, pressed_lately(&still, now, hangar_started));
    unmute_noted(pc, dir, still, &due)
}

// ---------- Windows ----------

#[cfg(windows)]
pub(crate) mod os {
    use super::{app_label, pick_session, status_name, Media, MediaAction, Output, GONE};
    use crate::levels::{Dial, Fault};
    use windows::core::{GUID, HSTRING, PWSTR};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
    use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_E_DEVICE_INVALIDATED, DEVICE_STATE_ACTIVE};
    use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};
    use windows::Win32::System::Variant::VT_LPWSTR;

    /// Below this peak an output counts as silent (the meter idles a hair above zero on some drivers).
    const SILENT: f32 = 0.0005;

    pub(crate) fn err(what: &str, e: windows::core::Error) -> String {
        format!("{what}: {}", e.message())
    }

    /// COM for this thread. The server's blocking threads are reused, so this is never undone;
    /// a second call on the same thread just says "already done".
    pub(crate) fn com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }

    pub(crate) unsafe fn take_pwstr(p: PWSTR) -> String {
        if p.is_null() {
            return String::new();
        }
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.as_ptr() as *const _));
        s
    }

    unsafe fn device_name(dev: &IMMDevice) -> String {
        let Ok(store) = dev.OpenPropertyStore(STGM_READ) else { return String::new() };
        let Ok(mut pv) = store.GetValue(&PKEY_Device_FriendlyName) else { return String::new() };
        let name = if pv.Anonymous.Anonymous.vt == VT_LPWSTR {
            let p = pv.Anonymous.Anonymous.Anonymous.pwszVal;
            if p.is_null() {
                String::new()
            } else {
                p.to_string().unwrap_or_default()
            }
        } else {
            String::new()
        };
        let _ = PropVariantClear(&mut pv);
        name
    }

    pub(crate) fn devices() -> Result<(Vec<IMMDevice>, String), String> {
        com();
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| err("Windows sound isn't answering", e))?;
            let list = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).map_err(|e| err("Couldn't list the outputs", e))?;
            let n = list.GetCount().map_err(|e| err("Couldn't list the outputs", e))?;
            let mut out = Vec::with_capacity(n as usize);
            for i in 0..n {
                if let Ok(d) = list.Item(i) {
                    out.push(d);
                }
            }
            // No default output at all (nothing plugged in) is not an error.
            let default = match en.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                Ok(d) => d.GetId().map(|p| take_pwstr(p)).unwrap_or_default(),
                Err(_) => String::new(),
            };
            Ok((out, default))
        }
    }

    pub fn outputs() -> Result<Vec<Output>, String> {
        let (devs, default) = devices()?;
        let mut out = Vec::with_capacity(devs.len());
        for dev in &devs {
            unsafe {
                let Ok(id) = dev.GetId().map(|p| take_pwstr(p)) else { continue };
                let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else { continue };
                let mute = vol.GetMute().map(|b| b.as_bool());
                let level = vol.GetMasterVolumeLevelScalar();
                let peak = dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None).and_then(|m| m.GetPeakValue()).unwrap_or(0.0);
                let name = device_name(dev);
                out.push(Output {
                    default: !default.is_empty() && id == default,
                    name: if name.is_empty() { "Output".into() } else { name },
                    id,
                    unknown: mute.is_err(),
                    muted: mute.unwrap_or(false),
                    volume: level.as_ref().map(|l| crate::levels::percent(*l)).unwrap_or(0),
                    no_level: level.is_err(),
                    usual: None,
                    at_usual: false,
                    active: peak > SILENT,
                });
            }
        }
        // The default output first, then by name, so the list doesn't shuffle between reads.
        out.sort_by(|a, b| b.default.cmp(&a.default).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        Ok(out)
    }

    pub fn set_mute(ids: &[String], muted: bool) -> Result<(), String> {
        if ids.is_empty() {
            return Ok(());
        }
        let (devs, _) = devices()?;
        let mut done = 0usize;
        let mut last = String::new();
        for dev in &devs {
            unsafe {
                let Ok(id) = dev.GetId().map(|p| take_pwstr(p)) else { continue };
                if !ids.contains(&id) {
                    continue;
                }
                match dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).and_then(|v| v.SetMute(muted, &GUID::zeroed())) {
                    Ok(()) => done += 1,
                    Err(e) => last = e.message(),
                }
            }
        }
        if !last.is_empty() {
            return Err(format!("Windows refused the mute switch: {last}"));
        }
        if done == 0 {
            return Err(GONE.into());
        }
        Ok(())
    }

    /// One output's level, held open while a slider moves it.
    struct OutputDial(IAudioEndpointVolume);

    impl Dial for OutputDial {
        fn get(&self) -> Result<f32, Fault> {
            unsafe { self.0.GetMasterVolumeLevelScalar() }.map_err(|e| fault("Windows didn't say the level", e))
        }
        fn set(&self, level: f32) -> Result<(), Fault> {
            unsafe { self.0.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), &GUID::zeroed()) }.map_err(|e| fault("Windows refused the level", e))
        }
    }

    pub(crate) fn fault(what: &str, e: windows::core::Error) -> Fault {
        if e.code() == AUDCLNT_E_DEVICE_INVALIDATED { Fault::Gone } else { Fault::Refused(err(what, e)) }
    }

    /// One output by its device id, while it is plugged in and on.
    pub(crate) fn output_device(id: &str) -> Result<IMMDevice, String> {
        com();
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| err("Windows sound isn't answering", e))?;
            en.GetDevice(&HSTRING::from(id)).ok().filter(|d| d.GetState().is_ok_and(|s| s == DEVICE_STATE_ACTIVE)).ok_or_else(|| GONE.into())
        }
    }

    #[cfg_attr(test, allow(dead_code))] // test builds move made-up outputs
    pub fn open_output(id: &str) -> Result<Box<dyn Dial>, String> {
        let vol = unsafe { output_device(id)?.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }.map_err(|e| err("Windows didn't open that output", e))?;
        Ok(Box::new(OutputDial(vol)))
    }

    fn sessions() -> Result<Vec<Session>, String> {
        com();
        let mgr = Manager::RequestAsync().and_then(|op| op.join()).map_err(|e| err("Windows media controls aren't answering", e))?;
        let list = mgr.GetSessions().map_err(|e| err("Couldn't list what is playing", e))?;
        Ok(list.into_iter().collect())
    }

    fn app_id(s: &Session) -> String {
        s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default()
    }

    pub fn media() -> Result<Vec<Media>, String> {
        let list = sessions()?;
        let mut out = Vec::with_capacity(list.len());
        for (i, s) in list.iter().enumerate() {
            let app = app_id(s);
            let mut m = Media { id: format!("{i}|{app}"), app: app_label(&app), status: "closed".into(), ..Default::default() };
            if let Ok(info) = s.GetPlaybackInfo() {
                m.status = status_name(info.PlaybackStatus().unwrap_or(Status::Closed).0).into();
                if let Ok(c) = info.Controls() {
                    m.can_play = c.IsPlayEnabled().unwrap_or(false);
                    m.can_pause = c.IsPauseEnabled().unwrap_or(false);
                    m.can_next = c.IsNextEnabled().unwrap_or(false);
                    m.can_prev = c.IsPreviousEnabled().unwrap_or(false);
                }
            }
            if let Ok(p) = s.TryGetMediaPropertiesAsync().and_then(|op| op.join()) {
                m.title = p.Title().map(|h| h.to_string()).unwrap_or_default();
                m.artist = p.Artist().map(|h| h.to_string()).unwrap_or_default();
            }
            out.push(m);
        }
        Ok(out)
    }

    pub fn media_act(id: &str, action: MediaAction) -> Result<(), String> {
        let list = sessions()?;
        let apps: Vec<String> = list.iter().map(app_id).collect();
        let Some(i) = pick_session(id, &apps) else {
            return Err("That isn't playing anymore.".into());
        };
        let s = &list[i];
        let op = match action {
            MediaAction::Play => s.TryPlayAsync(),
            MediaAction::Pause => s.TryPauseAsync(),
            MediaAction::Toggle => s.TryTogglePlayPauseAsync(),
            MediaAction::Next => s.TrySkipNextAsync(),
            MediaAction::Prev => s.TrySkipPreviousAsync(),
        };
        match op.and_then(|op| op.join()) {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!("{} didn't take that.", app_label(&apps[i]))),
            Err(e) => Err(err("Windows media controls refused", e)),
        }
    }

    pub fn pause_all() -> Result<usize, String> {
        let mut n = 0;
        for s in sessions()? {
            let playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).map(|st| st == Status::Playing).unwrap_or(false);
            if playing && s.TryPauseAsync().and_then(|op| op.join()).unwrap_or(false) {
                n += 1;
            }
        }
        Ok(n)
    }

    /// The live Windows calls, read-only: lists what is playing and the outputs. Changes nothing.
    #[cfg(test)]
    mod live {
        #[test]
        #[ignore = "reads this PC's real sound state"]
        fn live_sound_state() {
            let outs = super::outputs().expect("outputs");
            println!("{} outputs", outs.len());
            for o in &outs {
                println!("  {:<52} muted={} vol={} default={} active={}", o.name, o.muted, o.volume, o.default, o.active);
            }
            assert!(outs.iter().all(|o| !o.id.is_empty()));
            let media = super::media().expect("media");
            println!("{} media sessions", media.len());
            for m in &media {
                println!("  [{}] {} | {} chars of title | play={} pause={} next={} prev={}", m.app, m.status, m.title.chars().count(), m.can_play, m.can_pause, m.can_next, m.can_prev);
            }
        }
    }
}

#[cfg(not(windows))]
pub(crate) mod os {
    use super::{Media, MediaAction, Output};
    const NO: &str = "Sound controls only work on Windows.";
    pub fn outputs() -> Result<Vec<Output>, String> {
        Err(NO.into())
    }
    pub fn media() -> Result<Vec<Media>, String> {
        Err(NO.into())
    }
    pub fn set_mute(_: &[String], _: bool) -> Result<(), String> {
        Err(NO.into())
    }
    #[cfg_attr(test, allow(dead_code))]
    pub fn open_output(_: &str) -> Result<Box<dyn crate::levels::Dial>, String> {
        Err(NO.into())
    }
    pub fn media_act(_: &str, _: MediaAction) -> Result<(), String> {
        Err(NO.into())
    }
    pub fn pause_all() -> Result<usize, String> {
        Err(NO.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(id: &str, muted: bool) -> Output {
        Output { id: id.into(), name: format!("{id} name"), muted, volume: 100, ..Default::default() }
    }

    #[test]
    fn mute_everything_only_takes_outputs_that_are_on() {
        let outs = [out("a", false), out("b", true), out("c", false)];
        let ids: Vec<&str> = to_mute(&outs).iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["a", "c"]);
    }

    #[test]
    fn the_note_holds_only_what_hangar_muted() {
        let outs = [out("a", false), out("b", true)];
        let q = quiet_after_mute(None, &to_mute(&outs), 7);
        assert_eq!(q.ids, ["a"]);
        assert_eq!(q.names, ["a name"]);
        assert_eq!(q.at, 7);
    }

    #[test]
    fn a_second_mute_everything_keeps_the_first_note() {
        // After the first one "a" is muted, so a second press finds nothing new but must not forget "a".
        let first = quiet_after_mute(None, &[&out("a", false)], 1);
        let outs = [out("a", true), out("c", false)];
        let q = quiet_after_mute(Some(first), &to_mute(&outs), 2);
        assert_eq!(q.ids, ["a", "c"]);
        assert_eq!(q.names.len(), 2);
        assert_eq!(q.at, 2);
    }

    #[test]
    fn an_old_note_without_names_still_lines_up() {
        let old = Quiet { at: 1, ids: vec!["a".into(), "b".into()], names: vec![], ..Default::default() };
        let q = quiet_after_mute(Some(old.clone()), &[&out("c", false)], 2);
        assert_eq!(q.ids, ["a", "b", "c"]);
        assert_eq!(q.names, ["", "", "c name"]);
        let q = quiet_without(old, "a");
        assert_eq!(q.ids, ["b"]);
        assert_eq!(q.names, [""]);
    }

    #[test]
    fn switching_one_by_hand_takes_it_off_the_note() {
        let q = Quiet { at: 1, ids: vec!["a".into(), "b".into()], names: vec!["A".into(), "B".into()], ..Default::default() };
        let q = quiet_without(q, "a");
        assert_eq!(q.ids, ["b"]);
        assert_eq!(q.names, ["B"]);
        // Not on the note: nothing changes.
        assert_eq!(quiet_without(q.clone(), "zzz"), q);
    }

    #[test]
    fn the_page_only_sees_noted_outputs_that_are_still_muted() {
        let q = Quiet { at: 5, ids: vec!["a".into(), "b".into(), "gone".into()], names: vec!["A".into(), String::new(), "Gone".into()], ..Default::default() };
        // "a" is still muted, "b" was switched back on in Windows, "gone" was unplugged.
        let live = quiet_live(q, &[out("a", true), out("b", false)]);
        assert_eq!(live.ids, ["a"]);
        assert_eq!(live.names, ["A"]);
        assert_eq!(live.at, 5);
        // A missing name falls back to the output's current one.
        let q = Quiet { at: 5, ids: vec!["b".into()], names: vec![], ..Default::default() };
        assert_eq!(quiet_live(q, &[out("b", true)]).names, ["b name"]);
    }

    #[test]
    fn note_round_trip_and_clear() {
        let dir = std::env::temp_dir().join(format!("hangar-sound-test-{}-{}", std::process::id(), now()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(quiet_read(&dir).unwrap().is_none());
        let q = Quiet { at: 3, ids: vec!["a".into()], names: vec!["A".into()], ..Default::default() };
        quiet_write(&dir, &q).unwrap();
        assert_eq!(quiet_read(&dir).unwrap(), Some(q));
        // An empty note removes the file, and doing it twice is fine.
        quiet_write(&dir, &Quiet::default()).unwrap();
        quiet_write(&dir, &Quiet::default()).unwrap();
        assert!(!quiet_path(&dir).exists());
        let _ = std::fs::remove_dir(&dir);
    }

    /// Made-up outputs: `refuse` never switches, and says so.
    struct Fake {
        outs: std::cell::RefCell<Vec<Output>>,
        refuse: std::cell::RefCell<Vec<String>>,
    }

    impl Switches for Fake {
        fn outputs(&self) -> Result<Vec<Output>, String> {
            Ok(self.outs.borrow().clone())
        }
        fn set_mute(&self, ids: &[String], muted: bool) -> Result<(), String> {
            let mut refused = false;
            for o in self.outs.borrow_mut().iter_mut().filter(|o| ids.contains(&o.id)) {
                if self.refuse.borrow().contains(&o.id) {
                    refused = true;
                } else {
                    o.muted = muted;
                }
            }
            if refused { Err("refused".into()) } else { Ok(()) }
        }
    }

    impl Fake {
        /// A dock with two outputs, a headset, and a screen whose speakers are muted on purpose.
        fn new() -> Self {
            let o = |id: &str, name: &str, muted| Output { name: name.into(), ..out(id, muted) };
            let outs = vec![
                o("speakers", "Speakers (Example Dock)", false),
                o("phones", "Headphones (Example Dock)", false),
                o("headset", "Headset (Example Buds)", false),
                o("screen", "Screen (Example HDMI)", true),
            ];
            Fake { outs: std::cell::RefCell::new(outs), refuse: Default::default() }
        }
        fn set(&self, id: &str, muted: bool) {
            self.outs.borrow_mut().iter_mut().find(|o| o.id == id).unwrap().muted = muted;
        }
        fn muted(&self) -> Vec<String> {
            self.outs.borrow().iter().filter(|o| o.muted).map(|o| o.id.clone()).collect()
        }
        /// Takes the outputs whose name has `part` away, as unplugging does.
        fn unplug(&self, part: &str) -> Vec<Output> {
            let (gone, kept) = self.outs.take().into_iter().partition(|o| o.name.contains(part));
            self.outs.replace(kept);
            gone
        }
    }

    struct Dir(PathBuf);

    impl Dir {
        fn new(tag: &str) -> Self {
            let d = std::env::temp_dir().join(format!("hangar-sound-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn noted(&self) -> Vec<String> {
            quiet_read(&self.0).unwrap().map(|q| q.ids).unwrap_or_default()
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn mute_everything_and_back_leaves_only_what_was_muted_before() {
        let (pc, d) = (Fake::new(), Dir::new("round"));
        assert_eq!(mute_all(&pc, &d.0), Ok(3));
        assert_eq!(pc.muted(), ["speakers", "phones", "headset", "screen"]);
        assert_eq!(bring_due(&pc, &d.0), Ok(0), "all quiet stays quiet");
        assert_eq!(restore(&pc, &d.0), Ok(3));
        assert_eq!(pc.muted(), ["screen"]);
        assert!(!quiet_path(&d.0).exists());
    }

    /// The other app had muted the headset, which was on before it. The screen was muted before.
    #[test]
    fn an_output_another_app_muted_was_on_and_comes_back_with_the_rest() {
        use crate::pcsound::tests::{other_holds, touched, touched_mute};
        for is_over in [false, true] {
            let (pc, d) = (Fake::new(), Dir::new("other"));
            other_holds(&d.0, &[("output:headset", (0.8, 0.8), (false, true)), ("output:screen", (0.8, 0.8), (true, true))]);
            pc.set("headset", true);
            assert_eq!(mute_all(&pc, &d.0), Ok(2));
            assert_eq!(d.noted(), ["speakers", "phones", "headset"]);
            // The person wants all of it quiet, so the other app must not switch the headset on at its end.
            assert!(touched(&d.0).is_empty(), "the level stays the other app's to put back");
            assert!(touched_mute(&d.0).len() == 4 && touched_mute(&d.0).iter().all(|m| m.1));
            assert_eq!(bring_due(&pc, &d.0), Ok(0), "nothing comes back by itself");
            if is_over {
                other_holds(&d.0, &[]);
            }
            assert_eq!(restore(&pc, &d.0), Ok(3));
            assert_eq!(pc.muted(), ["screen"]);
            let on: Vec<String> = touched_mute(&d.0).into_iter().filter(|m| !m.1).map(|m| m.0).collect();
            assert!(on.len() == 3 && !on.contains(&"output:screen".to_string()));
        }
    }

    #[test]
    fn a_switch_that_refused_is_not_said_to_be_touched() {
        use crate::pcsound::tests::touched_mute;
        let (pc, d) = (Fake::new(), Dir::new("note"));
        pc.refuse.replace(vec!["phones".into()]);
        assert!(mute_one(&pc, &d.0, "phones", true).is_err());
        assert!(touched_mute(&d.0).is_empty());
        assert!(mute_all(&pc, &d.0).is_err());
        let mut told: Vec<String> = touched_mute(&d.0).into_iter().map(|m| m.0).collect();
        told.sort();
        assert_eq!(told, ["output:headset", "output:screen", "output:speakers"]);
    }

    /// Another program has the note open: saving a new one would forget what was muted before.
    #[cfg(windows)]
    #[test]
    fn a_note_that_cant_be_read_stops_the_switch_and_is_kept() {
        use std::os::windows::fs::OpenOptionsExt;
        let (pc, d) = (Fake::new(), Dir::new("held"));
        mute_all(&pc, &d.0).unwrap();
        pc.set("headset", false);
        let held = std::fs::OpenOptions::new().read(true).share_mode(4).open(quiet_path(&d.0)).unwrap();
        assert!(mute_all(&pc, &d.0).is_err());
        assert!(mute_one(&pc, &d.0, "headset", true).is_err());
        assert!(restore(&pc, &d.0).is_err() && bring_due(&pc, &d.0).is_err());
        assert_eq!(pc.muted(), ["speakers", "phones", "screen"], "nothing was switched");
        drop(held);
        assert_eq!(d.noted(), ["speakers", "phones", "headset"]);
    }

    #[test]
    fn one_muted_again_after_coming_back_in_windows_stays_muted() {
        let (pc, d) = (Fake::new(), Dir::new("again-off"));
        mute_all(&pc, &d.0).unwrap();
        pc.set("speakers", false);
        pc.set("phones", false);
        assert_eq!(bring_due(&pc, &d.0), Ok(0));
        assert_eq!(d.noted(), ["headset"], "both are back, so neither is Hangar's anymore");
        pc.set("phones", true);
        assert_eq!(bring_due(&pc, &d.0), Ok(0));
        assert_eq!(pc.muted(), ["phones", "headset", "screen"]);
    }

    #[test]
    fn an_output_windows_cannot_read_triggers_and_drops_nothing() {
        let (pc, d) = (Fake::new(), Dir::new("unknown"));
        mute_all(&pc, &d.0).unwrap();
        let unreadable = |id: &str, on: bool| {
            let mut outs = pc.outs.borrow_mut();
            let o = outs.iter_mut().find(|o| o.id == id).unwrap();
            // What a failed read looks like: a guess of "not muted", marked as one.
            (o.unknown, o.muted) = (on, !on);
        };
        unreadable("speakers", true);
        assert_eq!(bring_due(&pc, &d.0), Ok(0), "it isn't known to be on");
        assert_eq!(d.noted(), ["speakers", "phones", "headset"]);
        unreadable("speakers", false);
        assert_eq!(restore(&pc, &d.0), Ok(3));
        // Muted by "Mute everything" while unreadable: the button brings it back, nothing else does.
        unreadable("phones", true);
        mute_all(&pc, &d.0).unwrap();
        unreadable("phones", false);
        pc.set("speakers", false);
        assert_eq!(bring_due(&pc, &d.0), Ok(0));
        assert_eq!(restore(&pc, &d.0), Ok(2));
        assert_eq!(pc.muted(), ["screen"]);
    }

    #[test]
    fn an_output_that_refuses_is_named_and_stays_on_the_note() {
        let (pc, d) = (Fake::new(), Dir::new("refuse"));
        mute_all(&pc, &d.0).unwrap();
        pc.refuse.replace(vec!["phones".into()]);
        let e = restore(&pc, &d.0).unwrap_err();
        assert!(e.contains("Headphones (Example Dock)"), "{e}");
        assert_eq!(d.noted(), ["phones"]);
        pc.refuse.take();
        assert_eq!(bring_due(&pc, &d.0), Ok(1), "tried again without another press");
        assert_eq!(pc.muted(), ["screen"]);
        assert!(d.noted().is_empty());
    }

    #[test]
    fn an_unplugged_dock_comes_back_when_it_is_plugged_in_soon_after() {
        let (pc, d) = (Fake::new(), Dir::new("unplug"));
        mute_all(&pc, &d.0).unwrap();
        let dock = pc.unplug("Dock");
        assert_eq!(restore(&pc, &d.0), Ok(1));
        assert_eq!(d.noted(), ["speakers", "phones"]);
        pc.outs.borrow_mut().extend(dock);
        assert_eq!(bring_due(&pc, &d.0), Ok(2));
        assert_eq!(pc.muted(), ["screen"]);
        assert!(d.noted().is_empty());
    }

    /// "Bring sound back" with the dock unplugged, which is plugged in again afterwards.
    fn pressed_without_the_dock(tag: &str) -> (Fake, Dir, i64) {
        let (pc, d) = (Fake::new(), Dir::new(tag));
        mute_all(&pc, &d.0).unwrap();
        let dock = pc.unplug("Dock");
        restore(&pc, &d.0).unwrap();
        pc.outs.borrow_mut().extend(dock);
        let pressed = quiet_read(&d.0).unwrap().unwrap().pressed;
        (pc, d, pressed)
    }

    /// Nothing came on by itself, and the button is there again and works.
    fn waits_for_the_button(pc: &Fake, d: &Dir) {
        assert_eq!(pc.muted(), ["screen", "speakers", "phones"]);
        assert_eq!(quiet_live(quiet_read(&d.0).unwrap().unwrap(), &pc.outputs().unwrap()).ids, ["speakers", "phones"]);
        assert_eq!(restore(pc, &d.0), Ok(2));
        assert_eq!(pc.muted(), ["screen"]);
    }

    #[test]
    fn an_old_press_does_not_put_a_replugged_dock_live() {
        let (pc, d, pressed) = pressed_without_the_dock("expired");
        assert_eq!(bring_due_at(&pc, &d.0, pressed + PRESS_LASTS + 1, pressed), Ok(0));
        waits_for_the_button(&pc, &d);
        let (pc, d, pressed) = pressed_without_the_dock("not-expired");
        assert_eq!(bring_due_at(&pc, &d.0, pressed + PRESS_LASTS, pressed), Ok(2));
    }

    #[test]
    fn a_press_does_not_outlive_a_restart_of_hangar() {
        let (pc, d, pressed) = pressed_without_the_dock("restart");
        assert_eq!(bring_due_at(&pc, &d.0, pressed + 60, pressed + 30), Ok(0));
        waits_for_the_button(&pc, &d);
    }

    #[test]
    fn muting_everything_again_keeps_an_unplugged_output_and_the_quiet() {
        let (pc, d) = (Fake::new(), Dir::new("again"));
        mute_all(&pc, &d.0).unwrap();
        let dock = pc.unplug("Dock");
        restore(&pc, &d.0).unwrap();
        mute_all(&pc, &d.0).unwrap();
        pc.outs.borrow_mut().extend(dock);
        assert_eq!(bring_due(&pc, &d.0), Ok(0), "the new press for quiet wins over the older one for sound");
        assert_eq!(d.noted(), ["speakers", "phones", "headset"]);
    }

    #[test]
    fn app_names_read_well() {
        assert_eq!(app_label("Chrome"), "Chrome");
        assert_eq!(app_label("MSEdge"), "Edge");
        assert_eq!(app_label("Spotify.exe"), "Spotify");
        assert_eq!(app_label("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(app_label("308046B0AF4A39CB"), "Firefox");
        assert_eq!(app_label("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), "Media Player");
        assert_eq!(app_label("mpv.exe"), "mpv");
        assert_eq!(app_label("Vendor.CoolPlayer_abc123!App"), "CoolPlayer");
        assert_eq!(app_label(""), "An app");
    }

    #[test]
    fn statuses_have_names() {
        assert_eq!(status_name(4), "playing");
        assert_eq!(status_name(5), "paused");
        assert_eq!(status_name(3), "stopped");
        assert_eq!(status_name(0), "closed");
        assert_eq!(status_name(99), "closed");
    }

    #[test]
    fn a_session_is_found_again_by_place_then_by_app() {
        let apps = vec!["Chrome".to_string(), "Spotify.exe".to_string(), "Chrome".to_string()];
        assert_eq!(pick_session("2|Chrome", &apps), Some(2));
        assert_eq!(pick_session("1|Spotify.exe", &apps), Some(1));
        // The list shifted: Spotify is no longer at 0, so the app's first session is used.
        assert_eq!(pick_session("0|Spotify.exe", &apps), Some(1));
        assert_eq!(pick_session("9|Chrome", &apps), Some(0));
        assert_eq!(pick_session("0|Gone", &apps), None);
        assert_eq!(pick_session("nonsense", &apps), None);
    }

    #[test]
    fn only_known_actions_parse() {
        assert_eq!(MediaAction::parse("pause"), Some(MediaAction::Pause));
        assert_eq!(MediaAction::parse("play"), Some(MediaAction::Play));
        assert_eq!(MediaAction::parse("toggle"), Some(MediaAction::Toggle));
        assert_eq!(MediaAction::parse("next"), Some(MediaAction::Next));
        assert_eq!(MediaAction::parse("prev"), Some(MediaAction::Prev));
        assert_eq!(MediaAction::parse("stop"), None);
        assert_eq!(MediaAction::parse(""), None);
    }
}
