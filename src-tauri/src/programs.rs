//! The programs in Windows' volume mixer, for the phone page's Sound card: one line per running
//! program, whatever number of processes and outputs its sound is spread over. Moving a level goes
//! through levels.rs, with the same rules as the outputs.
//!
//! What is one program: a process and the processes of the same file it was started by (a browser plays
//! from a child of itself), and the web view of an app. Two copies started on their own are two lines,
//! also when they run on the same file, as Python tools do. Where the process tree can't tell copies
//! apart the line says how many processes it covers.
//!
//! Only names of programs leave this file, never window or video titles.

use crate::levels::{self, Answer, Dial, Dials, Entry, Turn, Want};
use crate::{pcsound, procs};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// One program with sound sessions.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Program {
    /// Stands for this run of the program; its path stays on the PC.
    pub id: String,
    pub name: String,
    /// The mixer level of its loudest session, 0-100.
    pub volume: u8,
    /// What that was before Hangar changed it (levels.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual: Option<u8>,
    /// It can't be heard: every session that plays is muted, or every one when none plays.
    pub muted: bool,
    /// Some of its sessions are muted and some aren't.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub partly: bool,
    /// Sound comes from it right now.
    pub active: bool,
    /// A browser: one level for all its tabs.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tabs: bool,
    /// How many processes with sound this line covers, when it is more than one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub covers: Option<usize>,
    /// When it was started (seconds since 1970), when another line has the same name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started: Option<i64>,
}

/// One entry of the mixer, as Windows lists it.
struct Session<D> {
    pid: u32,
    /// Its process's own file, which for a web view isn't the app's; empty until it was asked for.
    file: String,
    /// The output's device id.
    output: String,
    /// Windows' name for this program on this output: the same in every run, and this run's own.
    app: String,
    run: String,
    level: f32,
    muted: bool,
    /// Something is being played, heard or not.
    plays: bool,
    active: bool,
    /// When its process began, and whether no other copy of the program plays on this output.
    started: u64,
    alone: bool,
    dial: D,
}

const GONE: &str = "That program isn't playing sound anymore.";

/// Helpers that play the sound of the app that started them.
const HELPERS: &[&str] = &["msedgewebview2.exe"];
const BROWSERS: &[&str] = &["chrome", "chromium", "msedge", "firefox", "brave", "opera", "vivaldi"];

fn file_of(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

fn stem_of(path: &str) -> &str {
    let file = file_of(path);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

/// Whether a process running `child` is a part of the program `parent` that started it (both lower
/// case paths): the same file, or a web view. Nothing else a program started, wherever it lies: a game
/// in its launcher's folder is a program of its own.
fn belongs(child: &str, parent: &str) -> bool {
    if parent.is_empty() || child.is_empty() {
        return false;
    }
    child == parent || (HELPERS.contains(&file_of(child)) && !parent.contains("\\windows\\"))
}

/// The running programs, asked only about the processes concerned.
trait Tree {
    fn parent(&self, pid: u32) -> Option<u32>;
    /// When it began; 0 when Windows won't say.
    fn started(&self, pid: u32) -> u64;
    /// Its file, lower case; empty when it ended or Windows won't say.
    fn file(&self, pid: u32) -> String;
    /// Its bare name, for one that keeps its path to itself. Slow: it looks through all of them.
    fn name(&self, pid: u32) -> String;
}

struct PcTree;

impl Tree for PcTree {
    fn parent(&self, pid: u32) -> Option<u32> {
        procs::parent(pid)
    }
    fn started(&self, pid: u32) -> u64 {
        procs::started(pid)
    }
    fn file(&self, pid: u32) -> String {
        procs::path_of(pid).unwrap_or_default().to_lowercase()
    }
    fn name(&self, pid: u32) -> String {
        procs::list().into_iter().find(|p| p.pid == pid).map(|p| p.name.to_lowercase()).unwrap_or_default()
    }
}

/// The process the sound of `pid` belongs to: up through its parents while they are the same program.
fn root(pid: u32, tree: &dyn Tree) -> u32 {
    let mut at = pid;
    for _ in 0..16 {
        let Some(up) = tree.parent(at).filter(|&p| p != at) else { break };
        // A process number can be handed out again, so a parent younger than its child is none.
        if !belongs(&tree.file(at), &tree.file(up)) || tree.started(up) > tree.started(at) {
            break;
        }
        at = up;
    }
    at
}

/// One line: a run of a program.
struct Line<D> {
    id: String,
    file: String,
    started: u64,
    sessions: Vec<Session<D>>,
}

fn short(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn lines<D>(mut sessions: Vec<Session<D>>, tree: &dyn Tree) -> Vec<Line<D>> {
    mark_alone(&mut sessions);
    let mut out: BTreeMap<u32, Line<D>> = BTreeMap::new();
    let mut roots: HashMap<u32, u32> = HashMap::new();
    for mut s in sessions {
        s.file = tree.file(s.pid);
        s.started = tree.started(s.pid);
        let top = *roots.entry(s.pid).or_insert_with(|| root(s.pid, tree));
        let line = out.entry(top).or_insert_with(|| {
            let (path, started) = (tree.file(top), tree.started(top));
            let file = if path.is_empty() { tree.name(top) } else { path };
            Line { id: short(&format!("{file}|{top}|{started}")), file, started, sessions: Vec::new() }
        });
        line.sessions.push(s);
    }
    // Neither a path nor a name: it ended while it was looked at.
    out.into_values().filter(|l| !l.file.is_empty()).collect()
}

/// Which sessions are the only copy of their program on their output.
fn mark_alone<D>(all: &mut [Session<D>]) {
    let mut copies: HashMap<String, Vec<u32>> = HashMap::new();
    for s in all.iter() {
        copies.entry(s.app.clone()).or_default().push(s.pid);
    }
    for s in all {
        s.alone = copies[&s.app].iter().all(|p| *p == s.pid);
    }
}

fn handle<D>(s: &Session<D>) -> String {
    format!("{}\n{}", s.output, s.run)
}

/// Windows' name for a run ends in the process number, which is handed out again: the start time tells
/// two such runs apart.
fn entry<D: Dial + 'static>(s: Session<D>) -> Entry {
    Entry { key: format!("p:{}", short(&format!("{}|{}", s.run, s.started))), alone: s.alone, app: short(&s.app), handle: handle(&s), output: s.output, program: s.file, dial: Box::new(s.dial) }
}

fn program<D: Dial + 'static>(line: Line<D>, notes: &levels::Notes, holds: &pcsound::Holds, name: &dyn Fn(&str) -> Option<String>) -> Program {
    let name = name(&line.file).map(|n| n.trim().chars().take(60).collect::<String>()).filter(|n| !n.is_empty());
    let s = &line.sessions;
    // Copies are processes of the same file; an app with its web view is one.
    let mut pids: Vec<u32> = s.iter().filter(|s| s.file == line.file).map(|s| s.pid).collect();
    pids.sort_unstable();
    pids.dedup();
    let mut p = Program {
        id: line.id,
        name: name.unwrap_or_else(|| stem_of(&line.file).to_string()),
        volume: levels::percent(s.iter().map(|s| s.level).fold(0.0, f32::max)),
        usual: None,
        muted: {
            let playing = s.iter().any(|s| s.plays);
            s.iter().filter(|s| s.plays || !playing).all(|s| s.muted)
        },
        partly: s.iter().any(|s| s.muted) && s.iter().any(|s| !s.muted),
        active: s.iter().any(|s| s.active && !s.muted),
        tabs: BROWSERS.contains(&stem_of(&line.file)),
        covers: Some(pids.len()).filter(|&n| n > 1),
        started: Some(line.started as i64),
    };
    let entries: Vec<(Entry, f32)> = line.sessions.into_iter().map(|s| (s.level, s)).map(|(l, s)| (entry(s), l)).collect();
    p.usual = levels::usual_of(&entries.iter().map(|(e, l)| (e, *l)).collect::<Vec<_>>(), notes, holds);
    p
}

/// By name, then by age, so the list doesn't shuffle between reads. The start time stays only where
/// it is needed to tell two lines apart.
fn in_order(mut all: Vec<Program>) -> Vec<Program> {
    all.sort_by_key(|p| (p.name.to_lowercase(), p.started));
    let names: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
    for p in &mut all {
        if names.iter().filter(|n| **n == p.name).count() < 2 || p.started == Some(0) {
            p.started = None;
        }
    }
    all
}

/// The programs with sound sessions now. `dir`: the folder with the usual levels.
pub fn list_blocking(dir: &Path) -> Result<Vec<Program>, String> {
    // A note that can't be read right now only leaves "Usual" off the page for a moment.
    let notes = levels::notes_read(dir).unwrap_or_default();
    let holds = pcsound::holds(dir);
    let all = lines(os::sessions(None)?, &PcTree);
    Ok(in_order(all.into_iter().map(|l| program(l, &notes, &holds, &os::description)).collect()))
}

/// This PC's programs.
#[cfg_attr(test, allow(dead_code))] // test builds move made-up ones
struct Pc;

impl Dials for Pc {
    fn open(&self, id: &str) -> Result<Vec<Entry>, String> {
        let line = lines(os::sessions(None)?, &PcTree).into_iter().find(|l| l.id == id).ok_or(GONE)?;
        Ok(line.sessions.into_iter().map(entry).collect())
    }
    /// Asks only the outputs concerned, and nothing about processes.
    fn reopen(&self, _: &str, handles: &[String]) -> Result<Vec<Entry>, String> {
        let mut outputs: Vec<String> = handles.iter().filter_map(|h| h.split('\n').next()).map(String::from).collect();
        outputs.sort();
        outputs.dedup();
        let mut found = os::sessions(Some(&outputs))?;
        mark_alone(&mut found);
        found.retain(|s| handles.contains(&handle(s)));
        for s in &mut found {
            s.file = procs::path_of(s.pid).unwrap_or_default().to_lowercase();
            s.started = procs::started(s.pid);
        }
        let found: Vec<Entry> = found.into_iter().map(entry).collect();
        if found.is_empty() { Err(GONE.into()) } else { Ok(found) }
    }
    fn gone(&self) -> &'static str {
        GONE
    }
}

#[cfg(not(test))]
fn programs() -> impl Dials {
    Pc
}

/// Test builds never reach the real mixer.
#[cfg(test)]
fn programs() -> impl Dials {
    levels::tests::shared()
}

/// One change of a program's level or mute, or taking hold of its slider (blocking).
pub fn change_blocking(dir: &Path, id: &str, turn: Turn, want: Want) -> Result<Answer, String> {
    levels::mixer().act(&programs(), dir, id, turn, want)
}

// ---------- Windows ----------

#[cfg(windows)]
mod os {
    use super::Session;
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use crate::levels::{Dial, Fault};
    use crate::sound::os::{com, devices, err, fault, output_device, take_pwstr};
    use windows::core::{Interface, GUID};
    use windows::Win32::Foundation::S_OK;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDevice, ISimpleAudioVolume};
    use windows::Win32::System::Com::CLSCTX_ALL;

    /// Below this peak a session counts as silent.
    const SILENT: f32 = 0.0005;

    pub struct SessionDial(ISimpleAudioVolume, IAudioSessionControl2);

    impl SessionDial {
        /// A session of a program that has ended still takes a level, which nobody hears.
        fn there(&self) -> Result<(), Fault> {
            if unsafe { self.1.GetState() }.is_ok_and(|s| s == AudioSessionStateExpired) { Err(Fault::Gone) } else { Ok(()) }
        }
    }

    impl Dial for SessionDial {
        fn get(&self) -> Result<f32, Fault> {
            self.there()?;
            unsafe { self.0.GetMasterVolume() }.map_err(|e| fault("Windows didn't say the level", e))
        }
        fn set(&self, level: f32) -> Result<(), Fault> {
            unsafe { self.0.SetMasterVolume(level.clamp(0.0, 1.0), &GUID::zeroed()) }.map_err(|e| fault("Windows refused the level", e))
        }
        fn muted(&self) -> Result<bool, Fault> {
            self.there()?;
            unsafe { self.0.GetMute() }.map(|b| b.as_bool()).map_err(|e| fault("Windows didn't say whether it is muted", e))
        }
        fn set_mute(&self, muted: bool) -> Result<(), Fault> {
            unsafe { self.0.SetMute(muted, &GUID::zeroed()) }.map_err(|e| fault("Windows refused the mute switch", e))
        }
    }

    /// Every program's entries in the mixers of `only` these outputs, or of all. Windows' own system
    /// sounds are no program.
    pub fn sessions(only: Option<&[String]>) -> Result<Vec<Session<SessionDial>>, String> {
        com();
        let devs = match only {
            // One that was unplugged has no sounds anymore.
            Some(ids) => ids.iter().filter_map(|id| output_device(id).ok()).collect(),
            None => devices()?.0,
        };
        let mut out = Vec::new();
        for dev in &devs {
            // An output that doesn't answer hides only its own sounds.
            let _ = on_output(dev, &mut out);
        }
        Ok(out)
    }

    fn on_output(dev: &IMMDevice, out: &mut Vec<Session<SessionDial>>) -> Result<(), String> {
        unsafe {
            let output = take_pwstr(dev.GetId().map_err(|e| err("output", e))?);
            let list = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).and_then(|m| m.GetSessionEnumerator()).map_err(|e| err("mixer", e))?;
            for i in 0..list.GetCount().unwrap_or(0) {
                // One that ends while it is looked at is left out.
                let Ok(s) = list.GetSession(i).and_then(|c| c.cast::<IAudioSessionControl2>()) else { continue };
                if s.IsSystemSoundsSession() == S_OK || s.GetState().is_ok_and(|x| x == AudioSessionStateExpired) {
                    continue;
                }
                let Some(pid) = s.GetProcessId().ok().filter(|&p| p != 0) else { continue };
                let (Ok(app), Ok(run)) = (s.GetSessionIdentifier(), s.GetSessionInstanceIdentifier()) else { continue };
                let (app, run) = (take_pwstr(app), take_pwstr(run));
                let Ok(vol) = s.cast::<ISimpleAudioVolume>() else { continue };
                let Ok(level) = vol.GetMasterVolume() else { continue };
                let peak = s.cast::<IAudioMeterInformation>().and_then(|m| m.GetPeakValue()).unwrap_or(0.0);
                let muted = vol.GetMute().is_ok_and(|b| b.as_bool());
                let plays = s.GetState().is_ok_and(|x| x == AudioSessionStateActive);
                out.push(Session { pid, file: String::new(), started: 0, alone: false, plays, output: output.clone(), app, run, level, muted, active: peak > SILENT, dial: SessionDial(vol, s) });
            }
        }
        Ok(())
    }

    /// What a program's file calls itself ("Google Chrome"). Read once per file: Windows takes its time.
    pub fn description(file: &str) -> Option<String> {
        static KNOWN: Mutex<BTreeMap<String, Option<String>>> = Mutex::new(BTreeMap::new());
        let known = |m: &Mutex<BTreeMap<String, Option<String>>>| m.lock().unwrap_or_else(|e| e.into_inner()).get(file).cloned();
        known(&KNOWN).unwrap_or_else(|| {
            let name = read_description(file);
            KNOWN.lock().unwrap_or_else(|e| e.into_inner()).insert(file.to_string(), name.clone());
            name
        })
    }

    fn read_description(file: &str) -> Option<String> {
        use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let path = wide(file);
        unsafe {
            let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
            if size == 0 {
                return None;
            }
            let mut data = vec![0u8; size as usize];
            if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
                return None;
            }
            let ask = |what: &str| {
                let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
                (VerQueryValueW(data.as_ptr().cast(), wide(what).as_ptr(), &mut p, &mut len) != 0 && !p.is_null() && len > 0).then_some((p, len))
            };
            // Its first language; the length of a text is in characters, with the closing zero.
            let (lang, len) = ask("\\VarFileInfo\\Translation")?;
            if len < 4 {
                return None;
            }
            let (l, page) = (lang.cast::<u16>().read_unaligned(), lang.cast::<u16>().add(1).read_unaligned());
            let (text, len) = ask(&format!("\\StringFileInfo\\{l:04x}{page:04x}\\FileDescription"))?;
            let text = std::slice::from_raw_parts(text.cast::<u16>(), len as usize);
            Some(String::from_utf16_lossy(text).trim_end_matches('\0').to_string())
        }
    }

    /// Reads this PC's mixer; changes nothing. Says what a look costs, and one step of a drag.
    #[test]
    #[ignore = "reads this PC's real volume mixer"]
    fn live_programs() {
        use crate::levels::Dials;
        let dir = std::env::temp_dir().join("hangar-no-such-folder");
        let time = |what: &str, f: &dyn Fn()| {
            f();
            let t = std::time::Instant::now();
            for _ in 0..20 {
                f();
            }
            println!("  {what}: {:.1} ms", t.elapsed().as_secs_f64() * 50.0);
        };
        let all = super::list_blocking(&dir).expect("programs");
        for p in &all {
            println!("  {:<40} level={} muted={} active={} tabs={} covers={:?} started={:?}", p.name, p.volume, p.muted, p.active, p.tabs, p.covers, p.started);
        }
        time("the sessions", &|| drop(super::os::sessions(None)));
        time("the names", &|| all.iter().for_each(|_| drop(read_description(r"c:\\windows\\explorer.exe"))));
        time("the whole list", &|| drop(super::list_blocking(&dir)));
        if let Some(p) = all.first() {
            let handles: Vec<String> = super::Pc.open(&p.id).expect("open").into_iter().map(|e| e.handle).collect();
            assert_eq!(super::Pc.reopen(&p.id, &handles).expect("reopen").len(), handles.len());
            time("one step of a drag", &|| drop(super::Pc.reopen(&p.id, &handles)));
        }
    }
}

#[cfg(not(windows))]
mod os {
    use super::Session;
    use crate::levels::{Dial, Fault};
    const NO: &str = "Sound controls only work on Windows.";
    pub struct NoDial;
    impl Dial for NoDial {
        fn get(&self) -> Result<f32, Fault> {
            Err(Fault::Refused(NO.into()))
        }
        fn set(&self, _: f32) -> Result<(), Fault> {
            Err(Fault::Refused(NO.into()))
        }
    }
    pub fn sessions(_: Option<&[String]>) -> Result<Vec<Session<NoDial>>, String> {
        Err(NO.into())
    }
    pub fn description(_: &str) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::levels::Fault;

    const EXPLORER: &str = r"c:\windows\explorer.exe";
    const BROWSER: &str = r"c:\program files\browser\application\chrome.exe";
    const PYTHON: &str = r"c:\tools\python\python.exe";
    const VIEW: &str = r"c:\program files (x86)\microsoft\edgewebview\application\140\msedgewebview2.exe";

    /// pid, parent, started, file
    struct Procs(Vec<(u32, u32, u64, &'static str)>);

    impl Procs {
        fn get(&self, pid: u32) -> Option<&(u32, u32, u64, &'static str)> {
            self.0.iter().find(|p| p.0 == pid)
        }
    }

    impl Tree for Procs {
        fn parent(&self, pid: u32) -> Option<u32> {
            self.get(pid).map(|p| p.1).filter(|&p| self.get(p).is_some())
        }
        fn started(&self, pid: u32) -> u64 {
            self.get(pid).map_or(0, |p| p.2)
        }
        fn file(&self, pid: u32) -> String {
            self.get(pid).filter(|p| p.3.contains('\\')).map_or(String::new(), |p| p.3.into())
        }
        fn name(&self, pid: u32) -> String {
            self.get(pid).map_or(String::new(), |p| file_of(p.3).into())
        }
    }

    struct Still;

    impl Dial for Still {
        fn get(&self) -> Result<f32, Fault> {
            Err(Fault::Gone)
        }
        fn set(&self, _: f32) -> Result<(), Fault> {
            Err(Fault::Gone)
        }
    }

    fn session(pid: u32, level: f32, muted: bool) -> Session<Still> {
        Session { pid, file: String::new(), output: "out".into(), app: format!("app of {pid}"), run: format!("run {pid}"), started: 0, alone: false, level, muted, plays: true, active: true, dial: Still }
    }

    fn list(tree: &Procs, sessions: Vec<Session<Still>>) -> Vec<Program> {
        in_order(lines(sessions, tree).into_iter().map(|l| program(l, &Default::default(), &Default::default(), &|_| None)).collect())
    }

    #[test]
    fn a_browser_is_one_line_over_all_its_processes_and_outputs() {
        let tree = Procs(vec![(1, 0, 1, EXPLORER), (10, 1, 5, BROWSER), (11, 10, 6, BROWSER), (12, 11, 7, BROWSER)]);
        let got = list(&tree, vec![session(11, 0.4, true), session(12, 0.8, false)]);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].name.as_str(), got[0].volume, got[0].muted, got[0].tabs, got[0].covers), ("chrome", 80, false, true, Some(2)));
        assert!(list(&tree, vec![session(11, 0.4, true), session(12, 0.8, true)])[0].muted, "muted once all of it is");
    }

    #[test]
    fn the_line_says_what_is_true_for_the_sounds_that_play() {
        let tree = Procs(vec![(1, 0, 1, EXPLORER), (10, 1, 5, BROWSER), (11, 10, 6, BROWSER)]);
        let look = |a: (bool, bool), b: (bool, bool)| {
            let s = |pid, (muted, plays)| Session { plays, ..session(pid, 1.0, muted) };
            let p = list(&tree, vec![s(10, a), s(11, b)]).remove(0);
            (p.muted, p.partly)
        };
        // (muted, plays) of each
        assert_eq!(look((true, true), (false, false)), (true, true), "the one that plays is muted");
        assert_eq!(look((false, true), (true, false)), (false, true));
        assert_eq!(look((true, false), (false, false)), (false, true), "none plays: one of them would be heard");
        assert_eq!(look((true, false), (true, false)), (true, false));
    }

    #[test]
    fn a_process_number_handed_out_again_is_another_run() {
        let key = |started: u64| entry(Session { started, ..session(10, 1.0, false) }).key;
        assert_eq!(key(5), key(5));
        assert_ne!(key(5), key(900));
        // Two copies on one output, and one on another.
        let mut all = vec![session(10, 1.0, false), session(20, 1.0, false), session(30, 1.0, false)];
        (all[0].app, all[1].app) = ("same".into(), "same".into());
        mark_alone(&mut all);
        assert_eq!(all.iter().map(|s| s.alone).collect::<Vec<_>>(), [false, false, true]);
    }

    #[test]
    fn two_tools_on_one_python_are_two_lines_where_the_tree_tells_them_apart() {
        let tree = Procs(vec![(1, 0, 1, EXPLORER), (10, 1, 5, PYTHON), (20, 1, 8, PYTHON), (30, 1, 9, BROWSER)]);
        let got = list(&tree, vec![session(20, 0.2, false), session(10, 1.0, false), session(30, 1.0, false)]);
        let seen: Vec<_> = got.iter().map(|p| (p.name.as_str(), p.volume, p.started, p.covers)).collect();
        assert_eq!(seen, [("chrome", 100, None, None), ("python", 100, Some(5), None), ("python", 20, Some(8), None)]);
        assert_ne!(got[1].id, got[2].id);
        // Both started by a third python: one line, and it says that it covers two.
        let tree = Procs(vec![(5, 1, 4, PYTHON), (10, 5, 5, PYTHON), (20, 5, 8, PYTHON)]);
        let got = list(&tree, vec![session(20, 0.2, false), session(10, 1.0, false)]);
        assert_eq!((got.len(), got[0].covers), (1, Some(2)));
    }

    #[test]
    fn a_web_view_belongs_to_its_app_and_started_programs_do_not() {
        let tree = Procs(vec![
            (1, 0, 1, EXPLORER),
            (10, 1, 5, r"d:\apps\launcher\launcher.exe"),
            (12, 10, 6, VIEW),
            (13, 12, 6, VIEW),
            // Installed inside the launcher's own folder.
            (14, 10, 9, r"d:\apps\launcher\games\quest\quest.exe"),
            (16, 1, 9, VIEW),
            // Its parent's number was handed out again to a younger process.
            (18, 17, 3, r"d:\apps\other\other.exe"),
            (17, 1, 9, r"d:\apps\other\other.exe"),
        ]);
        let got = list(&tree, [10, 13, 14, 16, 17, 18].map(|p| session(p, 1.0, false)).into());
        let seen: Vec<_> = got.iter().map(|p| (p.name.as_str(), p.covers)).collect();
        assert_eq!(seen, [("launcher", None), ("msedgewebview2", None), ("other", None), ("other", None), ("quest", None)]);
    }

    #[test]
    fn the_page_gets_a_name_and_no_path_and_an_ended_one_is_left_out() {
        // 11 keeps its path to itself: it goes by its name. 99 is gone.
        let tree = Procs(vec![(10, 1, 5, BROWSER), (11, 1, 5, "guarded.exe")]);
        assert_eq!(list(&tree, vec![session(10, 1.0, false), session(11, 1.0, false), session(99, 1.0, false)]).iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["chrome", "guarded"]);
        let mut all = lines(vec![session(10, 1.0, false)], &tree);
        let p = program(all.remove(0), &Default::default(), &Default::default(), &|_| Some("Example Browser".into()));
        let sent = serde_json::to_string(&p).unwrap();
        assert!(sent.contains("Example Browser") && !sent.to_lowercase().contains("program files"), "{sent}");
    }
}
