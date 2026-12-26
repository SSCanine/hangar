//! "Lock PC" on the phone page's PC tab: Windows' own lock, nothing else (no unlock, no sleep, no
//! shutdown). Whether the PC is locked is read from Windows, so a lock at the PC shows too.
//!
//! A locked PC can't show its screen, so while a streaming, recording or DJ program runs the phone is
//! asked once first. Sound, chats and downloads go on.
//!
//! The calls to Windows are behind `Pc`. Test builds have a stand-in that counts (`pc`), so no test
//! can lock this PC.

use std::time::Duration;

/// Common streaming, recording, stage and DJ programs: how the file name begins (lower case), and the
/// program's name.
/// Not listed: programs that sit in the tray all day (ShareX, Zoom) and FFmpeg, which other tools use.
pub const SHOW_PROGRAMS: &[(&str, &str)] = &[
    // Streaming and recording
    ("obs64.exe", "OBS"),
    ("obs32.exe", "OBS"),
    ("obs.exe", "OBS"),
    ("streamlabs", "Streamlabs"),
    ("xsplit", "XSplit"),
    ("twitchstudio", "Twitch Studio"),
    ("twitch studio", "Twitch Studio"),
    ("prismlivestudio", "PRISM Live Studio"),
    ("meldstudio", "Meld Studio"),
    ("tiktok live studio", "TikTok LIVE Studio"),
    ("vmix", "vMix"),
    ("wirecast", "Wirecast"),
    ("camtasia", "Camtasia"),
    ("bandicam", "Bandicam"),
    ("bdcam", "Bandicam"),
    ("action.exe", "Action!"),
    ("dxtory", "Dxtory"),
    ("fraps", "Fraps"),
    // Stage
    ("touchdesigner", "TouchDesigner"),
    ("madmapper", "MadMapper"),
    ("qlab", "QLab"),
    // DJ and live music
    ("serato", "Serato"),
    ("rekordbox", "rekordbox"),
    ("virtualdj", "VirtualDJ"),
    ("djay", "djay"),
    ("mixxx", "Mixxx"),
    ("engine dj", "Engine DJ"),
    ("djuced", "DJUCED"),
    ("ableton live", "Ableton Live"),
    ("bitwig studio", "Bitwig Studio"),
];

pub trait Pc: Sync {
    /// None when Windows doesn't say.
    fn locked(&self) -> Option<bool>;
    fn lock(&self) -> Result<(), String>;
    /// File names of the running programs.
    fn running(&self) -> Vec<String>;
}

#[cfg(all(windows, not(test)))]
struct Windows;

#[cfg(all(windows, not(test)))]
impl Pc for Windows {
    fn locked(&self) -> Option<bool> {
        use windows_sys::Win32::System::RemoteDesktop::*;
        unsafe {
            let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
            if WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut p, &mut len) == 0 || p.is_null() {
                return None;
            }
            let info = (len as usize >= std::mem::size_of::<WTSINFOEXW>()).then(|| p.cast::<WTSINFOEXW>().read_unaligned());
            WTSFreeMemory(p.cast());
            match info.filter(|i| i.Level == 1)?.Data.WTSInfoExLevel1.SessionFlags as u32 {
                WTS_SESSIONSTATE_LOCK => Some(true),
                WTS_SESSIONSTATE_UNLOCK => Some(false),
                _ => None,
            }
        }
    }
    fn lock(&self) -> Result<(), String> {
        if unsafe { windows_sys::Win32::System::Shutdown::LockWorkStation() } == 0 {
            return Err(format!("Windows refused to lock: {}", std::io::Error::last_os_error()));
        }
        Ok(())
    }
    fn running(&self) -> Vec<String> {
        crate::procs::list().into_iter().map(|p| p.name).collect()
    }
}

#[cfg(all(not(windows), not(test)))]
struct Windows;

#[cfg(all(not(windows), not(test)))]
impl Pc for Windows {
    fn locked(&self) -> Option<bool> {
        None
    }
    fn lock(&self) -> Result<(), String> {
        Err("Locking only works on Windows.".into())
    }
    fn running(&self) -> Vec<String> {
        Vec::new()
    }
}

/// This PC.
#[cfg(not(test))]
pub fn pc() -> &'static dyn Pc {
    &Windows
}

#[cfg(test)]
pub fn pc() -> &'static dyn Pc {
    &tests::SHARED
}

/// Locks, and waits until Windows says it is locked (LockWorkStation only starts it).
pub fn lock_blocking(pc: &dyn Pc) -> Result<Option<bool>, String> {
    if pc.locked() == Some(true) {
        return Ok(Some(true));
    }
    pc.lock()?;
    for _ in 0..40 {
        match pc.locked() {
            Some(false) => std::thread::sleep(Duration::from_millis(100)),
            said => return Ok(said),
        }
    }
    Err("Windows took the lock, but the PC isn't locked yet. Look again in a moment.".into())
}

/// The programs of `list` (how a file name begins, the program's name) that run, each once.
pub fn shows_running(running: &[String], list: &[(&str, &str)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (start, name) in list {
        if running.iter().any(|r| r.to_lowercase().starts_with(start)) && !out.iter().any(|n| n == name) {
            out.push((*name).to_string());
        }
    }
    out
}

/// What would suffer, as short sentences without a period: "OBS is open".
pub fn suffers(pc: &dyn Pc) -> Vec<String> {
    shows_running(&pc.running(), SHOW_PROGRAMS).into_iter().map(|n| format!("{n} is open")).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A made-up PC: counts the locks, and can refuse or take its time.
    pub struct Made(pub Mutex<State>);

    pub struct State {
        pub locked: Option<bool>,
        pub locks: usize,
        pub refuses: bool,
        /// How often it still says "not locked" after a lock.
        pub slow: usize,
        pub running: Vec<String>,
    }

    impl Made {
        const fn new() -> Made {
            Made(Mutex::new(State { locked: Some(false), locks: 0, refuses: false, slow: 0, running: Vec::new() }))
        }
    }

    pub static SHARED: Made = Made::new();

    impl Pc for Made {
        fn locked(&self) -> Option<bool> {
            let mut s = self.0.lock().unwrap();
            if s.locks > 0 && s.slow > 0 {
                s.slow -= 1;
                return Some(false);
            }
            s.locked
        }
        fn lock(&self) -> Result<(), String> {
            let mut s = self.0.lock().unwrap();
            if s.refuses {
                return Err("Windows refused to lock: access denied".into());
            }
            s.locks += 1;
            s.locked = s.locked.map(|_| true);
            Ok(())
        }
        fn running(&self) -> Vec<String> {
            self.0.lock().unwrap().running.clone()
        }
    }

    #[test]
    fn it_locks_once_and_waits_for_the_true_state() {
        let pc = Made::new();
        pc.0.lock().unwrap().slow = 2;
        assert_eq!(lock_blocking(&pc), Ok(Some(true)));
        assert_eq!(lock_blocking(&pc), Ok(Some(true)));
        assert_eq!(pc.0.lock().unwrap().locks, 1, "already locked: nothing to do");
    }

    #[test]
    fn a_refusal_is_said_and_an_unknown_state_is_not_called_locked() {
        let pc = Made::new();
        pc.0.lock().unwrap().refuses = true;
        assert!(lock_blocking(&pc).unwrap_err().contains("refused"));
        let pc = Made::new();
        pc.0.lock().unwrap().locked = None;
        assert_eq!(lock_blocking(&pc), Ok(None));
    }

    #[test]
    fn only_listed_programs_are_asked_about_each_once() {
        let list = [("mixer", "Mixer"), ("rec64.exe", "Recorder"), ("rec32.exe", "Recorder")];
        let run = |r: &[&str]| shows_running(&r.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &list);
        assert_eq!(run(&["Mixer Pro 4.exe", "rec64.exe", "REC32.exe", "notes.exe"]), ["Mixer", "Recorder"]);
        assert!(run(&["notes.exe", "remixer.exe"]).is_empty());
    }

    #[test]
    fn the_common_list_is_in_the_form_it_is_compared_in() {
        assert!(SHOW_PROGRAMS.iter().all(|(file, name)| *file == file.to_lowercase() && file.len() > 3 && !name.is_empty()));
        let run = |r: &str| shows_running(&[r.to_string()], SHOW_PROGRAMS);
        for (file, name) in [("obs64.exe", "OBS"), ("Serato DJ Pro.exe", "Serato"), ("vMix64.exe", "vMix"), ("XSplit.Core.exe", "XSplit"), ("rekordbox.exe", "rekordbox")] {
            assert_eq!(run(file), [name]);
        }
        assert!(run("obsidian.exe").is_empty() && run("explorer.exe").is_empty());
    }

    #[test]
    fn it_says_what_is_open() {
        let pc = Made::new();
        assert!(suffers(&pc).is_empty());
        pc.0.lock().unwrap().running = ["notes.exe", "obs64.exe", "Streamlabs OBS.exe"].map(String::from).into();
        assert_eq!(suffers(&pc), ["OBS is open", "Streamlabs is open"]);
    }
}
