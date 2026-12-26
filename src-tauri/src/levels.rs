//! Volume sliders for the phone page's Sound card: one output's level, or one program's level in
//! Windows' volume mixer (programs.rs). A program can have several entries there, one per output and
//! process; an output is one entry.
//!
//! - **The usual level.** Some levels were set with care. Before Hangar changes an entry for the first
//!   time, its level goes into `sound-usual.json`, and nothing is changed if that can't be saved.
//!   Moving the slider never changes that note; only "Make this the usual level" does. The file has a
//!   copy, for the day one of them is damaged. Who set a level and what it was before is asked in one
//!   place, `before`.
//! - **The newest wins.** To move a slider a phone first takes hold of it and gets a ticket and the
//!   true level; every change carries the ticket and a number that counts up. A change with an older
//!   ticket (another phone took hold since) or an older number does nothing, however late it arrives.
//! - **Only from where it stood.** A change is made only while every entry still has the level the
//!   ticket or Hangar's own last step left. If somebody else moved it, nothing changes and the phone
//!   shows the true level. So a drag down can never raise a level, nor a drag up lower one.
//! - **In proportion.** A program's entries move together, each by the same factor, so a quiet one
//!   stays quiet.
//! - **No sudden loudness.** Down is applied at once, up in small steps, each checked again.
//! - **Not later than asked.** Every change has a time limit that is checked right before the write.
//! - **Not alone.** Another app may hold a level for a while and put it back (pcsound.rs). Hangar notes the
//!   level from before that, and says when the person changed something, so that it stays.
//!
//! Everything that writes to Windows goes through `Dial::set` and `Dial::set_mute`. Test builds have
//! made-up outputs in place of the real ones (`outputs`), so no test can change this PC's sound.

use crate::fsx;
use crate::pcsound::{self, Holds};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// How much louder one step is (of 1.0), and the pause between two: all the way up takes about 1.3 s.
const STEP: f32 = 0.02;
const STEP_PAUSE: Duration = Duration::from_millis(25);
/// Hardware with coarse steps lands a little beside what was asked.
const NEAR: f32 = 0.065;
/// Two readings of a level nobody touched are closer than this.
const SAME: f32 = 0.006;
/// An output may round what it is given to steps of its own, and show that a moment later: up to this
/// far from what was asked. Bluetooth headphones often have 16 steps, so one is 6.25%.
const DEVICE_STEP: f32 = 0.065;
/// Notes about programs are dropped when they weren't used for this long, in seconds.
const PROGRAM_DAYS: i64 = 30 * 24 * 3600;
/// How long a change may take from when it was asked. Shorter than the phone server's own patience.
pub const LIMIT: Duration = Duration::from_secs(6);
/// How long after a change Hangar writes down where it left a program (`Usual::left`).
const SETTLE: Duration = Duration::from_millis(700);
/// Programs come and go; the oldest notes beyond this many are dropped.
const MOST_PROGRAMS: usize = 300;

/// Why Windows didn't do something.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Unplugged, or the program ended.
    Gone,
    Refused(String),
}

/// One level in Windows, 0.0 to 1.0.
pub trait Dial {
    fn get(&self) -> Result<f32, Fault>;
    fn set(&self, level: f32) -> Result<(), Fault>;
    /// Programs only: outputs are muted by the Sound card's own switches (sound.rs).
    fn muted(&self) -> Result<bool, Fault> {
        Err(Fault::Refused("That can't be muted here.".into()))
    }
    fn set_mute(&self, _muted: bool) -> Result<(), Fault> {
        Err(Fault::Refused("That can't be muted here.".into()))
    }
}

/// One of the levels behind a slider.
pub struct Entry {
    /// What its usual level is noted under.
    pub key: String,
    /// The same for every run of a program on this output (Windows gives a new run the level the last
    /// one had). For an output: the key.
    pub app: String,
    /// What `Dials::reopen` finds it by. Stays in memory.
    pub handle: String,
    /// The output it plays on (device id), and the program's file, empty for an output itself.
    pub output: String,
    pub program: String,
    /// No other copy of the program plays on this output now.
    pub alone: bool,
    pub dial: Box<dyn Dial>,
}

/// Where the levels are.
pub trait Dials {
    /// Everything behind one slider. An error when it isn't there anymore; never an empty list.
    fn open(&self, id: &str) -> Result<Vec<Entry>, String>;
    /// Only the entries with these handles, without looking through everything again.
    fn reopen(&self, id: &str, handles: &[String]) -> Result<Vec<Entry>, String>;
    /// What to say when nothing of it is there anymore.
    fn gone(&self) -> &'static str;
}

/// What a phone asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    /// Take hold of the slider. Changes nothing.
    Take,
    /// 0 to 100.
    Level(u8),
    /// Back to the noted levels, exactly. The number is the one the button named.
    Usual(u8),
    /// The level it has now becomes the usual one, if it still is the number the question named.
    MakeUsual(u8),
    /// Programs only.
    Mute(bool),
}

/// One change: the ticket the phone holds, its number, and until when it may be made.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    pub ticket: u64,
    pub n: u64,
    pub until: Instant,
    /// How long after the phone got its ticket it sent this, by the phone's own clock.
    pub sent: Option<Duration>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Answer {
    /// The true level, read back from Windows, 0-100.
    pub volume: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ticket: Option<u64>,
    /// A newer change came in, so this one did nothing or stopped on the way.
    pub superseded: bool,
    /// Somebody else moved it, so this did nothing or stopped on the way. The ticket is used up.
    pub changed: bool,
    /// It was set to its usual level and stands as near to it as the output's own steps allow.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub at_usual: bool,
}

pub fn percent(level: f32) -> u8 {
    (level * 100.0).round().clamp(0.0, 100.0) as u8
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- The usual levels ----------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Usual {
    /// As Windows gave it, 0.0 to 1.0, so going back is exact.
    pub level: f32,
    /// The usual level before "Make this the usual level", for people reading the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<f32>,
    /// When it was noted, or a program's last used, seconds since 1970.
    #[serde(default)]
    pub at: i64,
    /// Programs: `Entry::app`, and the level Hangar last left it at. A new run of the program that
    /// starts there has it from Hangar, so this note is about it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<f32>,
}

pub type Notes = BTreeMap<String, Usual>;

/// Held while the usual levels are read and written.
static NOTES: Mutex<()> = Mutex::new(());

fn note_paths(dir: &Path) -> [PathBuf; 2] {
    [dir.join("sound-usual.json"), dir.join("sound-usual.copy.json")]
}

/// Every usual level, and whether the two files have to be written again. Each file is checked by
/// itself, entry by entry, and the newer good entry counts.
fn notes_load(dir: &Path) -> Result<(Notes, bool), String> {
    let mut files = Vec::new();
    for path in note_paths(dir) {
        let raw = fsx::read_json::<BTreeMap<String, Value>>(&path)?.unwrap_or_default();
        files.push(raw.into_iter().filter_map(|(k, v)| Some((k, serde_json::from_value::<Usual>(v).ok()?))).collect::<Notes>());
    }
    let (copy, mut notes) = (files.pop().unwrap_or_default(), files.pop().unwrap_or_default());
    let differ = copy != notes;
    let old = now() - PROGRAM_DAYS;
    for (k, u) in copy {
        if notes.get(&k).is_none_or(|main| u.at > main.at) {
            notes.insert(k, u);
        }
    }
    notes.retain(|_, u| u.app.is_none() || u.at > old);
    Ok((notes, differ))
}

pub fn notes_read(dir: &Path) -> Result<Notes, String> {
    let _one = lock(&NOTES);
    notes_load(dir).map(|n| n.0)
}

fn notes_write(dir: &Path, notes: &mut Notes) -> Result<(), String> {
    let mut programs: Vec<(i64, String)> = notes.iter().filter(|(_, u)| u.app.is_some()).map(|(k, u)| (u.at, k.clone())).collect();
    programs.sort();
    for (_, k) in programs.iter().take(programs.len().saturating_sub(MOST_PROGRAMS)) {
        notes.remove(k);
    }
    let bytes = serde_json::to_vec_pretty(notes).map_err(|e| e.to_string())?;
    for path in note_paths(dir) {
        fsx::write_atomic(&path, &bytes).map_err(|e| format!("The usual level couldn't be saved, so nothing was changed: {e}"))?;
    }
    Ok(())
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Who set the level an entry has now, and what it was before. None: nobody Hangar knows of, so the
/// level it has is its own. The only place that decides this. `holds`: what other apps changed for now.
fn before(e: &Entry, level: f32, notes: &Notes, holds: &Holds) -> Option<f32> {
    if let Some(u) = notes.get(&e.key) {
        return Some(u.level);
    }
    let held = held(e, holds).and_then(|h| h.level_before(level));
    let level = held.unwrap_or(level);
    // A new run of a program, at the level Hangar left the last one. While another copy runs that says
    // nothing: this one may stand there for its own reasons.
    let from_hangar = |u: &&Usual| e.alone && u.app.as_deref() == Some(&e.app) && u.left.is_some_and(|l| (l - level).abs() <= SAME);
    let earlier = notes.values().filter(from_hangar);
    earlier.max_by_key(|u| u.at).map(|u| u.level).or(held)
}

fn held<'a>(e: &Entry, holds: &'a Holds) -> Option<&'a pcsound::Held> {
    holds.get(&pcsound::key(&e.output, &e.program)?)
}

/// The usual level a slider shows: the loudest of its entries', once one of them has a note.
pub fn usual_of(entries: &[(&Entry, f32)], notes: &Notes, holds: &Holds) -> Option<u8> {
    let known: Vec<(Option<f32>, f32)> = entries.iter().map(|(e, l)| (before(e, *l, notes, holds), *l)).collect();
    known.iter().any(|k| k.0.is_some()).then(|| percent(known.iter().map(|k| k.0.unwrap_or(k.1)).fold(0.0, f32::max)))
}

// ---------- The rules ----------

/// One entry while a phone holds the slider.
#[derive(Clone, Debug)]
struct Part {
    key: String,
    handle: String,
    /// Its level when the slider was taken.
    start: f32,
    /// Its level now, as far as Hangar knows: read at the start and again after each own step.
    left: f32,
    /// What Hangar wrote last, until the level is known to have settled beside it (`settled`).
    asked: Option<f32>,
    /// Where the finger last wanted it, to tell up from down.
    aim: f32,
}

impl Part {
    /// Whether nobody but Hangar moved it, now that it stands at `level`. The rounding of the hardware
    /// may show only now; from then on that is where it stands.
    fn settled(&mut self, level: f32) -> bool {
        if (level - self.left).abs() <= SAME {
            return true;
        }
        let rounded = self.asked.take().is_some_and(|a| (level - a).abs() <= DEVICE_STEP);
        if rounded {
            self.left = level;
        }
        rounded
    }
}

/// Who holds one slider now, and the number of their newest change.
struct Hold {
    ticket: u64,
    n: u64,
    taken: Instant,
    parts: Vec<Part>,
}

impl Hold {
    fn is(&self, t: Turn) -> bool {
        t.ticket != 0 && self.ticket == t.ticket && self.n == t.n
    }
}

/// How a change ended.
#[derive(Debug, PartialEq)]
enum Done {
    Yes,
    Superseded,
    /// Somebody else moved it.
    Changed,
}

#[derive(Default)]
pub struct Mixer {
    holds: Mutex<HashMap<String, Arc<Mutex<Hold>>>>,
    /// The last ticket handed out.
    ticket: Mutex<u64>,
    /// Program slider -> the entries that were muted already when its Mute was used, so Unmute leaves
    /// those alone and switches on all others, also ones that opened (muted) since.
    muted: Mutex<HashMap<String, HashSet<String>>>,
}

const LATE: &str = "That took too long, so it was stopped. Look at the level and try again.";

/// The next level of an entry on its way from `from` to `goal`, at most `rise` above where it began.
fn next(from: f32, goal: f32, rise: f32) -> f32 {
    if goal <= from { goal } else { (from + rise).min(goal) }.clamp(0.0, 1.0)
}

/// Where each entry goes when the slider goes to `goal`: all by the same factor, from where they
/// stood when it was taken. From 0 the usual levels say how they stood to each other.
fn targets(start: &[f32], usual: &[f32], goal: f32) -> Vec<f32> {
    let top_of = |l: &[f32]| l.iter().copied().fold(0.0, f32::max);
    let top = top_of(start);
    let shape = if percent(top) > 0 { start } else { usual };
    let most = top_of(shape);
    let to = |i: usize| if most > 0.0 { (shape[i] / most * goal).min(1.0) } else { goal };
    // Down never raises one, up never lowers one, whatever the shape says.
    (0..start.len()).map(|i| if goal < top { to(i).min(start[i]) } else { to(i).max(start[i]) }).collect()
}

/// Does one thing to every entry. Ended ones don't matter while one is left; a refusal is reported,
/// after the others were done.
fn each(open: &[Entry], gone: &str, mut f: impl FnMut(usize, &Entry) -> Result<(), Fault>) -> Result<(), String> {
    let (mut done, mut refused, mut n) = (false, None, 0);
    for (i, e) in open.iter().enumerate() {
        match f(i, e) {
            Ok(()) => done = true,
            Err(Fault::Gone) => {}
            Err(Fault::Refused(why)) => {
                n += 1;
                refused = Some(why);
            }
        }
    }
    match refused {
        Some(why) if open.len() > 1 => Err(format!("{n} of its {} sounds refused: {why}", open.len())),
        Some(why) => Err(why),
        None if !done => Err(gone.into()),
        None => Ok(()),
    }
}

/// The level a slider shows: the loudest of its entries.
fn loudest(open: &[Entry], gone: &str) -> Result<f32, String> {
    let mut top = 0f32;
    each(open, gone, |_, e| e.dial.get().map(|l| top = top.max(l)))?;
    Ok(top)
}

impl Mixer {
    fn hold(&self, id: &str) -> Arc<Mutex<Hold>> {
        let none = || Arc::new(Mutex::new(Hold { ticket: 0, n: 0, taken: Instant::now(), parts: Vec::new() }));
        lock(&self.holds).entry(id.to_string()).or_insert_with(none).clone()
    }

    fn answer(&self, id: &str, open: &[Entry], gone: &str, dir: &Path) -> Result<Answer, String> {
        let volume = percent(loudest(open, gone)?);
        let levels: Vec<(&Entry, f32)> = open.iter().filter_map(|e| Some((e, e.dial.get().ok()?))).collect();
        let notes = notes_read(dir).unwrap_or_default();
        let usual = usual_of(&levels, &notes, &pcsound::holds(dir));
        let at_usual = levels.iter().all(|(e, level)| notes.get(&e.key).is_some_and(|u| self.at_usual(id, &e.key, u.level, *level)));
        Ok(Answer { volume, usual, at_usual, ..Default::default() })
    }

    /// Whether an entry that stands at `level` was last sent to its usual one and only its own steps
    /// keep it from being exactly there.
    fn at_usual(&self, id: &str, key: &str, usual: f32, level: f32) -> bool {
        let hold = self.hold(id);
        let h = lock(&hold);
        h.parts.iter().any(|p| p.key == key && (p.aim - usual).abs() <= SAME && (level - usual).abs() <= DEVICE_STEP && ((level - p.left).abs() <= SAME || p.asked.is_some()))
    }

    fn take(&self, dials: &dyn Dials, dir: &Path, id: &str) -> Result<Answer, String> {
        let open = dials.open(id)?;
        let ticket = {
            let mut last = lock(&self.ticket);
            // From the clock, so a ticket from before Hangar was restarted is an old one.
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
            *last = ms.max(*last + 1);
            *last
        };
        let hold = self.hold(id);
        {
            // Read under the lock, so an older change can't move it after it was read.
            let mut h = lock(&hold);
            if ticket > h.ticket {
                let mut parts = Vec::new();
                each(&open, dials.gone(), |_, e| {
                    let level = e.dial.get()?;
                    // The end of the last drag may still be settling.
                    let asked = h.parts.iter().find(|p| p.key == e.key).and_then(|p| p.asked).filter(|a| (level - a).abs() <= DEVICE_STEP);
                    parts.push(Part { key: e.key.clone(), handle: e.handle.clone(), start: level, left: level, asked, aim: level });
                    Ok(())
                })?;
                *h = Hold { ticket, n: 0, taken: Instant::now(), parts };
            }
        }
        Ok(Answer { ticket: Some(ticket), ..self.answer(id, &open, dials.gone(), dir)? })
    }

    /// `dir`: the folder the usual levels are kept in.
    pub fn act(&self, dials: &dyn Dials, dir: &Path, id: &str, turn: Turn, want: Want) -> Result<Answer, String> {
        if want == Want::Take {
            return self.take(dials, dir, id);
        }
        let hold = self.hold(id);
        let (newest, parts) = {
            let mut h = lock(&hold);
            let newest = turn.ticket != 0 && h.ticket == turn.ticket && turn.n > h.n;
            if newest {
                if turn.sent.is_some_and(|s| h.taken.elapsed() > s + LIMIT) {
                    return Err(LATE.into());
                }
                h.n = turn.n;
            }
            (newest, h.parts.clone())
        };
        if !newest {
            let open = dials.open(id)?;
            return Ok(Answer { superseded: true, ..self.answer(id, &open, dials.gone(), dir)? });
        }
        let handles: Vec<String> = parts.iter().map(|p| p.handle.clone()).collect();
        // One that isn't there anymore drops out; the rest line up with their parts by the key.
        let open = dials.reopen(id, &handles)?;
        let parts: Vec<Part> = open.iter().filter_map(|e| parts.iter().find(|p| p.key == e.key).cloned()).collect();
        if parts.len() != open.len() {
            return Err(dials.gone().into());
        }
        let done = self.change(&open, &parts, dials.gone(), &hold, dir, id, turn, want)?;
        if done == Done::Yes && matches!(want, Want::Level(_) | Want::Usual(_)) && open.iter().any(|e| e.key != e.app) {
            let (hold, dir) = (hold.clone(), dir.to_path_buf());
            std::thread::spawn(move || {
                std::thread::sleep(SETTLE);
                remember_left(&dir, &hold, turn);
            });
        }
        let a = self.answer(id, &open, dials.gone(), dir)?;
        Ok(Answer { superseded: done == Done::Superseded, changed: done == Done::Changed, ..a })
    }

    #[allow(clippy::too_many_arguments)]
    fn change(&self, open: &[Entry], parts: &[Part], gone: &str, hold: &Mutex<Hold>, dir: &Path, id: &str, turn: Turn, want: Want) -> Result<Done, String> {
        // Before anything is noted or moved: is it still mine, in time, and where I left it?
        {
            let mut h = lock(hold);
            if let Some(no) = may_not(&mut h, turn, open)? {
                return Ok(no);
            }
            match want {
                Want::Mute(muted) => {
                    let holds = pcsound::holds(dir);
                    let touched = pcsound::touch(dir, keys_of(open), Some(muted));
                    let r = self.mute(open, gone, id, muted, &holds);
                    if r.is_err() {
                        let as_wanted: Vec<String> = keys_of(open.iter().filter(|e| e.dial.muted() == Ok(muted)));
                        pcsound::untouch(dir, &touched, |k| !as_wanted.iter().any(|w| w == k));
                    }
                    return r.map(|()| Done::Yes);
                }
                Want::MakeUsual(named) => {
                    let level = loudest(open, gone)?;
                    if percent(level) != named {
                        h.ticket = 0;
                        return Ok(Done::Changed);
                    }
                    return make_usual(dir, open, gone).map(|()| Done::Yes);
                }
                _ => {}
            }
        }
        // The level from before goes on the note while the other app still holds it; only then is it
        // told that the person takes over.
        let usual = note_first(dir, open)?;
        let start: Vec<f32> = parts.iter().map(|p| p.start).collect();
        let top = |l: &[f32]| percent(l.iter().copied().fold(0.0, f32::max));
        let goals = match want {
            Want::Usual(named) if top(&usual) != named => return Ok(Done::Changed),
            Want::Usual(_) => usual,
            // Back where the finger began: exactly there.
            Want::Level(v) if v == top(&start) => start,
            Want::Level(v) => targets(&start, &usual, f32::from(v.min(100)) / 100.0),
            _ => return Ok(Done::Yes),
        };
        // Also when the value stays the same: the person wants it so.
        let touched = pcsound::touch(dir, keys_of(open), None);
        let mut wrote = false;
        let r = glide(open, gone, hold, turn, &goals, &mut wrote);
        if !wrote && r != Ok(Done::Yes) {
            pcsound::untouch(dir, &touched, |_| true);
        }
        r
    }

    /// Mutes every entry that is on. Unmuting switches on all but those that were muted before, or all
    /// when that would leave nothing on or Hangar didn't mute. One that another app muted for a while was on.
    fn mute(&self, open: &[Entry], gone: &str, id: &str, muted: bool, holds: &Holds) -> Result<(), String> {
        let mut all = lock(&self.muted);
        if muted {
            let first = !all.contains_key(id);
            let before = all.entry(id.to_string()).or_default();
            return each(open, gone, |_, e| {
                if !e.dial.muted()? {
                    before.remove(&e.key);
                    return e.dial.set_mute(true);
                }
                if first && !held(e, holds).is_some_and(|h| h.only_muted_here()) {
                    before.insert(e.key.clone());
                }
                Ok(())
            });
        }
        let before = all.remove(id).unwrap_or_default();
        let rest = open.iter().any(|e| !before.contains(&e.key));
        each(open, gone, |_, e| if rest && before.contains(&e.key) { Ok(()) } else { e.dial.set_mute(false) })
    }
}

/// What the sound apps call these (pcsound.rs).
fn keys_of<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Vec<String> {
    entries.into_iter().filter_map(|e| pcsound::key(&e.output, &e.program)).collect()
}

/// Whether the change `turn` may write now, asked with the hold locked. None: yes.
fn may_not(h: &mut Hold, turn: Turn, open: &[Entry]) -> Result<Option<Done>, String> {
    if !h.is(turn) {
        return Ok(Some(Done::Superseded));
    }
    for e in open {
        let Some(p) = h.parts.iter_mut().find(|p| p.key == e.key) else { continue };
        // One that has ended or can't be read is dealt with where it is written.
        if e.dial.get().is_ok_and(|level| !p.settled(level)) {
            h.ticket = 0;
            return Ok(Some(Done::Changed));
        }
    }
    // Last, right before the write: reading may have taken long.
    if Instant::now() > turn.until {
        return Err(LATE.into());
    }
    Ok(None)
}

/// Takes every entry to its goal: down at once, up in steps. `wrote`: whether anything was changed.
fn glide(open: &[Entry], gone: &str, hold: &Mutex<Hold>, turn: Turn, goals: &[f32], wrote: &mut bool) -> Result<Done, String> {
    let mut from: Vec<f32> = Vec::new();
    // Whether the finger went up (1), down (-1) or stayed since its last wish, per entry.
    let mut way: Vec<i8> = Vec::new();
    let mut refused: Vec<Option<Fault>> = vec![None; open.len()];
    for step in 1u32.. {
        let mut going = false;
        {
            // Asked and written under one lock: an older change can't write after a newer one has.
            let mut h = lock(hold);
            if let Some(no) = may_not(&mut h, turn, open)? {
                return Ok(no);
            }
            if step == 1 {
                for (i, e) in open.iter().enumerate() {
                    let p = h.parts.iter_mut().find(|p| p.key == e.key);
                    from.push(p.as_ref().map_or(0.0, |p| p.left));
                    let goal = goals.get(i).copied().unwrap_or(0.0);
                    way.push(p.as_ref().map_or(0, |p| (goal - p.aim).partial_cmp(&0.0).map_or(0, |o| o as i8)));
                    if let Some(p) = p {
                        p.aim = goal;
                    }
                }
            }
            for (i, e) in open.iter().enumerate().filter(|(i, _)| *i < goals.len()) {
                let Some(p) = h.parts.iter_mut().find(|p| p.key == e.key) else { continue };
                if refused[i].is_some() {
                    continue;
                }
                let to = next(from[i], goals[i], STEP * step as f32);
                going |= to < goals[i];
                // Nothing to do for one that is there already (its hardware may round).
                if (step == 1 && goals[i] == p.left) || (step > 1 && from[i] >= goals[i]) {
                    continue;
                }
                // Rounding can have taken it past the finger already: never back against the finger's way.
                if (way[i] < 0 && to > p.left) || (way[i] > 0 && to < p.left) {
                    continue;
                }
                match e.dial.set(to) {
                    Ok(()) => {
                        *wrote = true;
                        p.asked = Some(to);
                        match e.dial.get() {
                            Ok(level) => p.left = level,
                            Err(why) => refused[i] = Some(why),
                        }
                    }
                    Err(why) => refused[i] = Some(why),
                }
            }
        }
        if !going || refused.iter().all(Option::is_some) {
            break;
        }
        std::thread::sleep(STEP_PAUSE);
    }
    each(open, gone, |i, e| match &refused[i] {
        Some(why) => Err(why.clone()),
        None => {
            let level = e.dial.get()?;
            // A newer change or somebody else may have moved it since; that one answers for itself.
            if (level - goals[i]).abs() > NEAR && lock(hold).is(turn) {
                return Err(Fault::Refused(format!("Windows has it at {}%, not at {}%.", percent(level), percent(goals[i]))));
            }
            Ok(())
        }
    })?;
    Ok(Done::Yes)
}

fn noted(e: &Entry, level: f32, was: Option<f32>) -> Usual {
    Usual { level, was, at: now(), app: (e.app != e.key).then(|| e.app.clone()), left: None }
}

/// Before an entry's first change: its level goes on the note. Gives everyone's usual level.
fn note_first(dir: &Path, open: &[Entry]) -> Result<Vec<f32>, String> {
    let _one = lock(&NOTES);
    let (mut all, mut write) = notes_load(dir)?;
    let holds = pcsound::holds(dir);
    let mut usual = Vec::new();
    for e in open {
        // One that ended or can't be read isn't changed either: `glide` finds the same.
        let Ok(level) = e.dial.get() else {
            usual.push(all.get(&e.key).map_or(0.0, |u| u.level));
            continue;
        };
        let was = before(e, level, &all, &holds).unwrap_or(level);
        if !all.contains_key(&e.key) {
            all.insert(e.key.clone(), noted(e, was, None));
            write = true;
        }
        usual.push(was);
    }
    if write {
        notes_write(dir, &mut all)?;
    }
    Ok(usual)
}

fn make_usual(dir: &Path, open: &[Entry], gone: &str) -> Result<(), String> {
    let _one = lock(&NOTES);
    let mut all = notes_load(dir)?.0;
    each(open, gone, |_, e| {
        let level = e.dial.get()?;
        let was = all.get(&e.key).map(|u| u.level);
        all.insert(e.key.clone(), noted(e, level, was));
        Ok(())
    })?;
    notes_write(dir, &mut all)
}

/// Writes down where Hangar left a program's entries, unless a newer change is under way.
fn remember_left(dir: &Path, hold: &Mutex<Hold>, turn: Turn) {
    let parts = {
        let h = lock(hold);
        if !h.is(turn) {
            return;
        }
        h.parts.clone()
    };
    let _one = lock(&NOTES);
    let Ok((mut all, _)) = notes_load(dir) else { return };
    for p in parts {
        if let Some(u) = all.get_mut(&p.key).filter(|u| u.app.is_some()) {
            u.left = Some(p.left);
            u.at = now();
        }
    }
    // Not saved: a later run of the program counts as set by hand. The note itself stays.
    let _ = notes_write(dir, &mut all);
}

/// The sliders of this run of Hangar, outputs and programs.
pub fn mixer() -> &'static Mixer {
    static MIXER: OnceLock<Mixer> = OnceLock::new();
    MIXER.get_or_init(Mixer::default)
}

/// One output as the note's rules see it.
pub fn output_entry(id: &str, dial: Box<dyn Dial>) -> Entry {
    Entry { key: id.into(), app: id.into(), handle: id.into(), output: id.into(), program: String::new(), alone: true, dial }
}

/// The usual level of an output that stands at `level`.
pub fn output_usual(notes: &Notes, holds: &Holds, id: &str, level: f32) -> Option<u8> {
    struct Nothing;
    impl Dial for Nothing {
        fn get(&self) -> Result<f32, Fault> {
            Err(Fault::Gone)
        }
        fn set(&self, _: f32) -> Result<(), Fault> {
            Err(Fault::Gone)
        }
    }
    usual_of(&[(&output_entry(id, Box::new(Nothing)), level)], notes, holds)
}

/// Whether an output is as near to its usual level as its own steps allow (`Answer::at_usual`).
pub fn output_at_usual(notes: &Notes, id: &str, level: f32) -> bool {
    notes.get(id).is_some_and(|u| mixer().at_usual(id, id, u.level, level))
}

/// This PC's outputs.
#[cfg(not(test))]
fn outputs() -> impl Dials {
    struct Pc;
    impl Dials for Pc {
        fn open(&self, id: &str) -> Result<Vec<Entry>, String> {
            crate::sound::os::open_output(id).map(|d| vec![output_entry(id, d)])
        }
        fn reopen(&self, id: &str, _: &[String]) -> Result<Vec<Entry>, String> {
            self.open(id)
        }
        fn gone(&self) -> &'static str {
            crate::sound::GONE
        }
    }
    Pc
}

/// Test builds never reach the real outputs.
#[cfg(test)]
fn outputs() -> impl Dials {
    tests::shared()
}

/// One change of an output's level, or taking hold of its slider (blocking).
pub fn output_blocking(dir: &Path, id: &str, turn: Turn, want: Want) -> Result<Answer, String> {
    mixer().act(&outputs(), dir, id, turn, want)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::pcsound::tests::{other_holds, touched, touched_mute};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A made-up level. Keeps what is written, and can refuse, disappear, dawdle or be coarse.
    #[derive(Default, Clone, Debug)]
    pub struct Made {
        pub level: f32,
        pub muted: bool,
        pub refuses: bool,
        pub gone: bool,
        /// Hardware steps of this size (0 = none).
        pub coarse: f32,
        /// It always rounds down, so it can be a whole step off.
        pub floors: bool,
        /// The rounding shows this much later (0 = at once).
        pub late: Duration,
        pub settles: Option<(Instant, f32)>,
        /// Goes away after this many more writes.
        pub leaves_after: Option<usize>,
        /// Every reading takes this long.
        pub slow: Duration,
        /// Every level written, in order.
        pub writes: Vec<f32>,
        /// Which run of the program it is. Empty: an output.
        pub run: String,
        /// Another copy of the program plays too.
        pub copy: bool,
    }

    /// Made-up outputs or programs: id, and the levels behind it.
    #[derive(Clone, Default)]
    pub struct World(pub Arc<Mutex<HashMap<String, Vec<Made>>>>, pub Arc<AtomicU64>);

    struct MadeDial(World, String, usize);

    const GONE: &str = "That output isn't there anymore.";

    impl MadeDial {
        fn with<T>(&self, f: impl FnOnce(&mut Made) -> Result<T, Fault>) -> Result<T, Fault> {
            let mut w = lock(&self.0 .0);
            let m = &mut w.get_mut(&self.1).expect("there")[self.2];
            if let Some((_, to)) = m.settles.filter(|(at, _)| Instant::now() >= *at) {
                (m.level, m.settles) = (to, None);
            }
            if m.gone { Err(Fault::Gone) } else { f(m) }
        }
    }

    impl Dial for MadeDial {
        fn get(&self) -> Result<f32, Fault> {
            std::thread::sleep(self.with(|m| Ok(m.slow))?);
            self.with(|m| Ok(m.level))
        }
        fn set(&self, level: f32) -> Result<(), Fault> {
            self.with(|m| {
                if m.refuses {
                    return Err(Fault::Refused("Windows refused the level: access denied".into()));
                }
                if m.leaves_after == Some(0) {
                    m.gone = true;
                    return Err(Fault::Gone);
                }
                m.leaves_after = m.leaves_after.map(|n| n - 1);
                m.writes.push(level);
                let steps = level / m.coarse.max(0.0001);
                let rounded = if m.coarse > 0.0 { (if m.floors { (steps + 0.001).floor() } else { steps.round() }) * m.coarse } else { level };
                (m.level, m.settles) = if m.late.is_zero() { (rounded, None) } else { (level, Some((Instant::now() + m.late, rounded))) };
                Ok(())
            })
        }
        fn muted(&self) -> Result<bool, Fault> {
            self.with(|m| Ok(m.muted))
        }
        fn set_mute(&self, muted: bool) -> Result<(), Fault> {
            self.with(|m| {
                if m.refuses {
                    return Err(Fault::Refused("Windows refused the mute switch: access denied".into()));
                }
                m.muted = muted;
                Ok(())
            })
        }
    }

    impl World {
        fn entries(&self, id: &str) -> Result<Vec<Entry>, String> {
            let w = lock(&self.0);
            let there = w.get(id).filter(|l| l.iter().any(|m| !m.gone)).ok_or(GONE)?;
            let entry = |(i, m): (usize, &Made)| {
                let dial = Box::new(MadeDial(self.clone(), id.to_string(), i));
                if m.run.is_empty() && there.len() == 1 {
                    return output_entry(id, dial);
                }
                let (key, app) = (format!("p:{id}#{i}{}", m.run), format!("{id}#{i}"));
                Entry { handle: key.clone(), key, app, output: format!("out{i}"), program: format!(r"c:\apps\{id}.exe"), alone: !m.copy, dial }
            };
            Ok(there.iter().enumerate().filter(|(_, m)| !m.gone).map(entry).collect())
        }
        pub fn with(id: &str, level: f32) -> World {
            let w = World::default();
            w.put(id, vec![Made { level, ..Default::default() }]);
            w
        }
        pub fn put(&self, id: &str, made: Vec<Made>) {
            lock(&self.0).insert(id.into(), made);
        }
        pub fn edit(&self, id: &str, f: impl FnOnce(&mut Made)) {
            f(&mut lock(&self.0).get_mut(id).unwrap()[0]);
        }
        pub fn see(&self, id: &str) -> Made {
            lock(&self.0)[id][0].clone()
        }
        fn levels(&self, id: &str) -> Vec<f32> {
            lock(&self.0)[id].iter().map(|m| m.level).collect()
        }
    }

    impl Dials for World {
        fn open(&self, id: &str) -> Result<Vec<Entry>, String> {
            self.1.fetch_add(1, Ordering::SeqCst);
            self.entries(id)
        }
        fn reopen(&self, id: &str, handles: &[String]) -> Result<Vec<Entry>, String> {
            let mut all = self.entries(id)?;
            all.retain(|e| handles.contains(&e.handle));
            if all.is_empty() { Err(GONE.into()) } else { Ok(all) }
        }
        fn gone(&self) -> &'static str {
            GONE
        }
    }

    /// What the routes change in a test build.
    pub fn shared() -> World {
        static W: OnceLock<World> = OnceLock::new();
        W.get_or_init(World::default).clone()
    }

    pub struct Dir(pub PathBuf);

    impl Dir {
        pub fn new(tag: &str) -> Dir {
            static N: AtomicU64 = AtomicU64::new(0);
            let d = std::env::temp_dir().join(format!("hangar-levels-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn usual(&self, id: &str) -> Option<f32> {
            notes_read(&self.0).unwrap().get(id).map(|u| u.level)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn turn(ticket: u64, n: u64) -> Turn {
        Turn { ticket, n, until: Instant::now() + LIMIT, sent: None }
    }

    pub fn take(m: &Mixer, w: &World, d: &Dir) -> u64 {
        m.act(w, &d.0, "a", turn(0, 0), Want::Take).unwrap().ticket.unwrap()
    }

    pub fn act(m: &Mixer, w: &World, d: &Dir, ticket: u64, n: u64, want: Want) -> Result<Answer, String> {
        m.act(w, &d.0, "a", turn(ticket, n), want)
    }

    /// A program with these levels on as many outputs, in its first run.
    fn program(levels: &[f32]) -> World {
        let w = World::default();
        w.put("a", levels.iter().map(|&level| Made { level, run: "r1".into(), ..Default::default() }).collect());
        w
    }

    fn near(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001)
    }

    /// Starts a change on another thread and comes back once it has written three levels.
    fn rising(m: &Arc<Mixer>, w: &World, d: &Dir, ticket: u64) -> std::thread::JoinHandle<Result<Answer, String>> {
        let (m, w2, dir) = (m.clone(), w.clone(), d.0.clone());
        let t = std::thread::spawn(move || m.act(&w2, &dir, "a", turn(ticket, 1), Want::Level(100)));
        while w.see("a").writes.len() < 3 {
            std::thread::sleep(Duration::from_millis(2));
        }
        t
    }

    #[test]
    fn the_level_is_noted_before_the_first_change_and_only_then() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.853), Dir::new("first"));
        let t = take(&m, &w, &d);
        assert_eq!(d.usual("a"), None, "taking hold changes and notes nothing");
        let a = act(&m, &w, &d, t, 1, Want::Level(40)).unwrap();
        assert_eq!((a.volume, a.usual, a.superseded, a.changed), (40, Some(85), false, false));
        assert_eq!(d.usual("a"), Some(0.853));
        act(&m, &w, &d, t, 2, Want::Level(30)).unwrap();
        assert_eq!(d.usual("a"), Some(0.853), "moving it again leaves the usual level alone");
        // Back is exact, also after a restart of Hangar (a new mixer, the same folder).
        let m = Mixer::default();
        let t = take(&m, &w, &d);
        assert_eq!(act(&m, &w, &d, t, 1, Want::Usual(85)).unwrap().volume, 85);
        assert_eq!(w.see("a").level, 0.853);
        // And so is going back to where the finger began.
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(60)).unwrap();
        act(&m, &w, &d, t, 2, Want::Level(85)).unwrap();
        assert_eq!(w.see("a").level, 0.853);
    }

    #[test]
    fn nothing_changes_when_the_note_cannot_be_saved() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.85), Dir::new("nosave"));
        // The folder it should go in is a file.
        std::fs::write(d.0.join("file"), "x").unwrap();
        let bad = d.0.join("file");
        let t = m.act(&w, &bad, "a", turn(0, 0), Want::Take).unwrap().ticket.unwrap();
        assert!(m.act(&w, &bad, "a", turn(t, 1), Want::Level(40)).is_err());
        assert!(w.see("a").writes.is_empty());
    }

    #[test]
    fn a_crash_between_the_note_and_the_change_loses_nothing() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.85), Dir::new("crash"));
        note_first(&d.0, &w.entries("a").unwrap()).unwrap();
        assert!(w.see("a").writes.is_empty());
        // Hangar died here, and the output was turned down on the PC before it came back.
        w.edit("a", |o| o.level = 0.5);
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(20)).unwrap();
        assert_eq!(d.usual("a"), Some(0.85));
        assert_eq!(act(&m, &w, &d, t, 2, Want::Usual(85)).unwrap().volume, 85);
    }

    /// The main file, and later the copy.
    #[test]
    fn two_files_damaged_one_after_the_other_lose_nothing() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.85), Dir::new("damaged"));
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(40)).unwrap();
        std::fs::write(d.0.join("sound-usual.json"), "{ half").unwrap();
        assert_eq!(act(&m, &w, &d, t, 2, Want::Level(35)).unwrap().usual, Some(85));
        std::fs::write(d.0.join("sound-usual.copy.json"), "{ half").unwrap();
        assert_eq!(act(&m, &w, &d, t, 3, Want::Level(30)).unwrap().usual, Some(85), "never the 35 it had by then");
        assert_eq!(d.usual("a"), Some(0.85));
        // One bad entry in each file: the other file has it.
        let u = |level: f32, at: i64| serde_json::to_value(Usual { level, at, ..Default::default() }).unwrap();
        std::fs::write(d.0.join("sound-usual.json"), serde_json::json!({"x": "bad", "y": u(0.7, 5), "z": u(0.3, 9)}).to_string()).unwrap();
        std::fs::write(d.0.join("sound-usual.copy.json"), serde_json::json!({"x": u(0.6, 5), "y": 7, "z": u(0.2, 8)}).to_string()).unwrap();
        assert_eq!(["x", "y", "z"].map(|k| d.usual(k)), [Some(0.6), Some(0.7), Some(0.3)], "z: the newer one");
    }

    #[test]
    fn the_usual_level_becomes_the_number_that_was_named_or_nothing() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.85), Dir::new("make"));
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(80)).unwrap();
        // The question named 80. Somebody turned it down before the yes.
        w.edit("a", |o| o.level = 0.05);
        let t = take(&m, &w, &d);
        let a = act(&m, &w, &d, t, 1, Want::MakeUsual(80)).unwrap();
        assert_eq!((a.changed, a.volume, a.usual), (true, 5, Some(85)));
        let t = take(&m, &w, &d);
        assert_eq!(act(&m, &w, &d, t, 1, Want::MakeUsual(5)).unwrap().usual, Some(5));
        assert_eq!(notes_read(&d.0).unwrap()["a"].was, Some(0.85), "the old one stays readable in the file");
        // The same for the way back: the button named a level that isn't the usual one anymore.
        let t = take(&m, &w, &d);
        assert!(act(&m, &w, &d, t, 1, Want::Usual(85)).unwrap().changed);
        assert_eq!(w.see("a").level, 0.05);
    }

    #[test]
    fn up_in_small_steps_down_at_once_and_never_over_100() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.5), Dir::new("steps"));
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(100)).unwrap();
        let ups = w.see("a").writes;
        assert!(ups.len() >= 25, "{} steps", ups.len());
        let mut last = 0.5;
        for l in ups {
            assert!(l > last && l - last < STEP + 0.001 && l <= 1.0, "{last} -> {l}");
            last = l;
        }
        assert_eq!(last, 1.0);
        w.edit("a", |o| o.writes.clear());
        act(&m, &w, &d, t, 2, Want::Level(10)).unwrap();
        assert_eq!(w.see("a").writes, [0.1]);
        act(&m, &w, &d, t, 3, Want::Level(255)).unwrap();
        assert_eq!(w.see("a").level, 1.0);
    }

    #[test]
    fn late_and_repeated_changes_do_nothing() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.9), Dir::new("late"));
        let one = take(&m, &w, &d);
        act(&m, &w, &d, one, 5, Want::Level(20)).unwrap();
        for n in [1, 4, 5] {
            let a = act(&m, &w, &d, one, n, Want::Level(90)).unwrap();
            assert_eq!((a.superseded, a.volume), (true, 20), "number {n} after 5");
        }
        // A second phone takes hold: what the first one still sends is older, whatever its number.
        let two = take(&m, &w, &d);
        assert!(two > one);
        assert!(act(&m, &w, &d, one, 6, Want::Level(90)).unwrap().superseded);
        assert_eq!(act(&m, &w, &d, two, 1, Want::Level(30)).unwrap().volume, 30);
        assert!(act(&m, &w, &d, one, 7, Want::Usual(90)).unwrap().superseded);
        assert!(act(&m, &w, &d, one, 8, Want::MakeUsual(30)).unwrap().superseded);
        // Tickets nobody was given, and none at all.
        assert!(act(&m, &w, &d, two + 1, 9, Want::Level(90)).unwrap().superseded);
        assert!(act(&m, &w, &d, 0, 9, Want::Level(90)).unwrap().superseded);
        assert_eq!((w.see("a").level, d.usual("a")), (0.3, Some(0.9)));
    }

    /// Only from where the ticket or the last own step left it.
    #[test]
    fn a_level_somebody_else_moved_is_left_alone() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.85), Dir::new("else"));
        // Between the finger going down and its first level.
        let t = take(&m, &w, &d);
        w.edit("a", |o| o.level = 0.1);
        let a = act(&m, &w, &d, t, 1, Want::Level(84)).unwrap();
        assert_eq!((a.changed, a.volume), (true, 10));
        assert_eq!(d.usual("a"), None, "and nothing was noted");
        // The ticket is used up: the rest of that drag does nothing either.
        assert!(act(&m, &w, &d, t, 2, Want::Level(80)).unwrap().superseded);
        // In the middle, between two levels of a drag; up as well as down.
        for (theirs, then) in [(0.01, 6), (0.7, 9)] {
            w.edit("a", |o| o.level = 0.1);
            let t = take(&m, &w, &d);
            act(&m, &w, &d, t, 1, Want::Level(8)).unwrap();
            w.edit("a", |o| (o.level, o.writes) = (theirs, vec![]));
            assert!(act(&m, &w, &d, t, 2, Want::Level(then)).unwrap().changed);
            assert!(w.see("a").writes.is_empty() && w.see("a").level == theirs);
        }
    }

    #[test]
    fn turning_it_down_stops_a_rise_that_is_under_way() {
        let (m, w, d) = (Arc::new(Mixer::default()), World::with("a", 0.1), Dir::new("stop"));
        let t = take(&m, &w, &d);
        let up = rising(&m, &w, &d, t);
        assert_eq!(act(&m, &w, &d, t, 2, Want::Level(5)).unwrap().volume, 5);
        assert!(up.join().unwrap().unwrap().superseded);
        assert_eq!(w.see("a").writes.last(), Some(&0.05), "nothing written after the newer one");
    }

    #[test]
    fn moved_on_the_pc_during_a_rise_stays_there() {
        for theirs in [0.0, 0.95] {
            let (m, w, d) = (Arc::new(Mixer::default()), World::with("a", 0.4), Dir::new("pc"));
            let t = take(&m, &w, &d);
            let up = rising(&m, &w, &d, t);
            w.edit("a", |o| o.level = theirs);
            let a = up.join().unwrap().unwrap();
            assert_eq!((a.changed, a.volume), (true, percent(theirs)));
        }
    }

    /// Windows is stuck on the reading right before the write, longer than the change may take.
    #[test]
    fn a_change_past_its_time_writes_nothing() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.5), Dir::new("limit"));
        let t = take(&m, &w, &d);
        w.edit("a", |o| o.slow = Duration::from_millis(120));
        let soon = Turn { until: Instant::now() + Duration::from_millis(60), ..turn(t, 1) };
        assert!(m.act(&w, &d.0, "a", soon, Want::Level(90)).unwrap_err().contains("too long"));
        assert!(w.see("a").writes.is_empty());
        // In the middle of a rise it stops there.
        w.edit("a", |o| o.slow = Duration::ZERO);
        let t = take(&m, &w, &d);
        let soon = Turn { until: Instant::now() + Duration::from_millis(200), ..turn(t, 1) };
        assert!(m.act(&w, &d.0, "a", soon, Want::Level(100)).is_err());
        let there = w.see("a").level;
        assert!(there < 0.8, "{there}");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(w.see("a").level, there);
        // One that dawdled on the way here: sent right after the ticket, arrived much later.
        let t = take(&m, &w, &d);
        lock(&m.hold("a")).taken = Instant::now() - LIMIT - Duration::from_secs(2);
        let old = Turn { sent: Some(Duration::from_millis(300)), ..turn(t, 1) };
        assert!(m.act(&w, &d.0, "a", old, Want::Level(100)).unwrap_err().contains("too long"));
        let fresh = Turn { sent: Some(Duration::from_secs(5)), ..turn(t, 1) };
        assert_eq!(m.act(&w, &d.0, "a", fresh, Want::Level(20)).unwrap().volume, 20);
    }

    #[test]
    fn refusing_disappearing_and_coarse_outputs() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.5), Dir::new("bad"));
        let t = take(&m, &w, &d);
        w.edit("a", |o| o.refuses = true);
        assert!(act(&m, &w, &d, t, 1, Want::Level(20)).unwrap_err().contains("refused"));
        assert_eq!(w.see("a").level, 0.5);
        // Steps of 5%: lands beside it, which is fine, and the next change goes on from there.
        w.edit("a", |o| (o.refuses, o.coarse) = (false, 0.05));
        assert_eq!(act(&m, &w, &d, t, 2, Want::Level(72)).unwrap().volume, 70);
        assert_eq!(act(&m, &w, &d, t, 3, Want::Level(83)).unwrap().volume, 85);
        // It says yes and does something else: said, not hidden.
        w.edit("a", |o| o.coarse = 10.0);
        assert!(act(&m, &w, &d, t, 4, Want::Level(30)).unwrap_err().contains("Windows has it at 0%"));
        // Unplugged on the way up.
        w.edit("a", |o| (o.level, o.coarse, o.leaves_after) = (0.2, 0.0, Some(3)));
        let t = take(&m, &w, &d);
        assert!(act(&m, &w, &d, t, 1, Want::Level(90)).unwrap_err().contains("isn't there"));
        assert!(m.act(&w, &d.0, "a", turn(0, 0), Want::Take).is_err());
        // Plugged in again: the note is still there.
        w.edit("a", |o| (o.gone, o.leaves_after) = (false, None));
        let t = take(&m, &w, &d);
        assert_eq!(act(&m, &w, &d, t, 1, Want::Usual(50)).unwrap().volume, 50);
    }

    // ---------- Programs: several entries behind one slider ----------

    #[test]
    fn lowering_a_program_raises_none_of_its_sounds() {
        let (m, w, d) = (Mixer::default(), program(&[0.8, 0.1]), Dir::new("quiet"));
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(70)).unwrap();
        assert!(near(&w.levels("a"), &[0.7, 0.0875]), "{:?}", w.levels("a"));
        act(&m, &w, &d, t, 2, Want::Level(0)).unwrap();
        assert_eq!(w.levels("a"), [0.0, 0.0]);
        // Up again in the same drag, and from 0 in a new one: still in proportion.
        act(&m, &w, &d, t, 3, Want::Level(40)).unwrap();
        assert!(near(&w.levels("a"), &[0.4, 0.05]));
        act(&m, &w, &d, t, 4, Want::Level(0)).unwrap();
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(100)).unwrap();
        assert!(near(&w.levels("a"), &[1.0, 0.125]), "{:?}", w.levels("a"));
        // Any drag, any levels.
        for (a, b, goal) in [(0.8, 0.1, 30u8), (0.3, 0.29, 31), (0.05, 1.0, 99), (0.004, 0.0, 3), (0.5, 0.5, 49)] {
            let up = f32::from(goal) / 100.0 > f32::max(a, b);
            for (was, to) in [a, b].iter().zip(targets(&[a, b], &[1.0, 0.2], f32::from(goal) / 100.0)) {
                assert!(if up { to >= *was } else { to <= *was }, "{a} {b} -> {goal}: {was} -> {to}");
            }
        }
    }

    #[test]
    fn a_programs_levels_are_noted_and_come_back_each_to_its_own() {
        let (m, w, d) = (Mixer::default(), program(&[0.4, 0.1]), Dir::new("prog-note"));
        let t = take(&m, &w, &d);
        assert_eq!(act(&m, &w, &d, t, 1, Want::Level(20)).unwrap().usual, Some(40));
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(100)).unwrap();
        assert_eq!(act(&m, &w, &d, t, 2, Want::Usual(40)).unwrap().volume, 40);
        assert_eq!(w.levels("a"), [0.4, 0.1]);
        // Lowered, and the program is started anew: Windows gives it the level it had last.
        act(&m, &w, &d, t, 3, Want::Level(10)).unwrap();
        remember_left(&d.0, &m.hold("a"), turn(t, 3));
        let again = |levels: [f32; 2], run: &str| w.put("a", levels.map(|level| Made { level, run: run.into(), ..Default::default() }).to_vec());
        again([0.1, 0.025], "r2");
        let a = m.act(&w, &d.0, "a", turn(0, 0), Want::Take).unwrap();
        assert_eq!(a.usual, Some(40), "still what it was before Hangar");
        assert_eq!(act(&m, &w, &d, a.ticket.unwrap(), 1, Want::Usual(40)).unwrap().volume, 40);
        assert_eq!(w.levels("a"), [0.4, 0.1]);
        // A run that stands somewhere else was set by somebody else: that is its own level.
        again([0.9, 0.9], "r3");
        assert_eq!(m.act(&w, &d.0, "a", turn(0, 0), Want::Take).unwrap().usual, None);
    }

    // Another app has turned it down for a while.

    #[test]
    fn during_another_app_the_usual_level_is_the_one_from_before_it() {
        // The other app turned it down to 20, or to its lowest.
        for low in [0.2, 0.01f32] {
            let (m, w, d) = (Mixer::default(), World::with("a", low), Dir::new("other"));
            other_holds(&d.0, &[("output:a", (0.8, low), (false, false))]);
            let a = m.act(&w, &d.0, "a", turn(0, 0), Want::Take).unwrap();
            assert_eq!((a.volume, a.usual), (percent(low), Some(80)));
            assert!(touched(&d.0).is_empty(), "taking hold changes nothing");
            act(&m, &w, &d, a.ticket.unwrap(), 1, Want::Level(50)).unwrap();
            assert_eq!((d.usual("a"), touched(&d.0)), (Some(0.8), vec!["output:a".to_string()]));
            assert!(touched_mute(&d.0).is_empty(), "a slider is no mute switch");
            // The other app is done, its hold gone.
            other_holds(&d.0, &[]);
            let t = take(&m, &w, &d);
            assert_eq!(act(&m, &w, &d, t, 1, Want::Usual(80)).unwrap().volume, 80);
        }
    }

    #[test]
    fn the_same_level_chosen_on_purpose_counts_as_the_persons() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.2), Dir::new("other-same"));
        other_holds(&d.0, &[("output:a", (0.8, 0.2), (false, false))]);
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(20)).unwrap();
        assert_eq!((w.see("a").level, touched(&d.0)), (0.2, vec!["output:a".to_string()]));
    }

    #[test]
    fn a_program_the_other_app_made_silent_gets_its_level_from_before() {
        // Two outputs; the other app holds one of them, near silent.
        let (m, w, d) = (Mixer::default(), program(&[0.001, 0.4]), Dir::new("other-prog"));
        other_holds(&d.0, &[(r"program:c:\apps\a.exe|out0", (0.4, 0.001), (false, false)), (r"program:c:\apps\b.exe|out1", (0.9, 0.4), (false, false))]);
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(10)).unwrap();
        assert_eq!(touched(&d.0).len(), 2);
        assert_eq!(act(&m, &w, &d, t, 2, Want::Usual(40)).unwrap().volume, 40);
        assert_eq!(w.levels("a"), [0.4, 0.4]);
    }

    #[test]
    fn what_another_app_holds_goes_after_hangars_own_note() {
        let w = program(&[0.2]);
        let e = &w.entries("a").unwrap()[0];
        let held = Holds::from([(r"program:c:\apps\a.exe|out0".to_string(), pcsound::Held { level: Some((0.8, 0.2)), muted: None, at: 1 })]);
        assert_eq!(before(e, 0.2, &Notes::new(), &held), Some(0.8));
        assert_eq!(before(e, 0.2, &Notes::new(), &Holds::new()), None);
        let u = |level: f32| Usual { level, ..Default::default() };
        assert_eq!(before(e, 0.2, &Notes::from([(e.key.clone(), u(0.5))]), &held), Some(0.5));
        // An earlier run was at 60, Hangar left it at 80, and then the other app took it from there.
        let old = Usual { app: Some(e.app.clone()), left: Some(0.8), ..u(0.6) };
        // The other app's level is gone, somebody set another one: the hold is old news.
        assert_eq!(before(e, 0.5, &Notes::new(), &held), None);
        assert_eq!(before(e, 0.2, &Notes::from([("old run".to_string(), old)]), &held), Some(0.6));
    }

    #[test]
    fn one_sound_that_refuses_is_reported_and_one_that_ended_is_not() {
        let (m, w, d) = (Mixer::default(), program(&[0.8, 0.4, 0.2]), Dir::new("refuse-one"));
        let t = take(&m, &w, &d);
        lock(&w.0).get_mut("a").unwrap()[1].gone = true;
        assert_eq!(act(&m, &w, &d, t, 1, Want::Level(40)).unwrap().volume, 40);
        lock(&w.0).get_mut("a").unwrap()[2].refuses = true;
        let e = act(&m, &w, &d, t, 2, Want::Level(20)).unwrap_err();
        assert!(e.contains("1 of its 2 sounds refused"), "{e}");
        assert!(near(&[w.levels("a")[0], w.levels("a")[2]], &[0.2, 0.1]), "the other one went");
        assert!(act(&m, &w, &d, t, 3, Want::Mute(true)).unwrap_err().contains("refused"));
    }

    #[test]
    fn unmuting_a_program_leaves_what_was_muted_before() {
        let (m, w, d) = (Mixer::default(), program(&[0.8, 0.4]), Dir::new("mute"));
        lock(&w.0).get_mut("a").unwrap()[1].muted = true;
        let muted = || lock(&w.0)["a"].iter().map(|x| x.muted).collect::<Vec<_>>();
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Mute(true)).unwrap();
        assert_eq!(muted(), [true, true]);
        assert!(act(&m, &w, &d, t, 1, Want::Mute(false)).unwrap().superseded, "a repeated one does nothing");
        act(&m, &w, &d, t, 2, Want::Mute(false)).unwrap();
        assert_eq!(muted(), [false, true]);
        // Muted by another app for now: it was on, and comes back with the rest. Told as a mute switch.
        lock(&w.0).get_mut("a").unwrap()[1].muted = true;
        other_holds(&d.0, &[(r"program:c:\apps\a.exe|out1", (0.4, 0.4), (false, true))]);
        act(&m, &w, &d, t, 3, Want::Mute(true)).unwrap();
        assert!(touched_mute(&d.0).len() == 2 && touched_mute(&d.0).iter().all(|m| m.1));
        act(&m, &w, &d, t, 4, Want::Mute(false)).unwrap();
        assert_eq!(muted(), [false, false]);
        // Muted by nobody Hangar knows: all of it comes on.
        lock(&w.0).get_mut("a").unwrap()[0].muted = true;
        act(&m, &w, &d, t, 5, Want::Mute(false)).unwrap();
        assert_eq!((muted(), w.levels("a")), (vec![false, false], vec![0.8, 0.4]));
    }

    #[test]
    fn unmute_switches_on_a_sound_that_opened_meanwhile() {
        let (m, w, d) = (Mixer::default(), program(&[0.8, 0.4]), Dir::new("note"));
        let muted = || lock(&w.0)["a"].iter().map(|x| x.muted).collect::<Vec<_>>();
        lock(&w.0).get_mut("a").unwrap()[1].muted = true;
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Mute(true)).unwrap();
        // Windows hands the mute on to the program's next sound.
        lock(&w.0).get_mut("a").unwrap().push(Made { level: 0.8, muted: true, run: "r1".into(), ..Default::default() });
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Mute(false)).unwrap();
        assert_eq!(muted(), [false, true, false], "all but the one that was muted before");
        // A further tap switches on that one too.
        act(&m, &w, &d, t, 2, Want::Mute(false)).unwrap();
        assert_eq!(muted(), [false, false, false]);
    }

    #[test]
    fn a_mute_switch_leaves_the_level_to_the_other_app() {
        let (m, w, d) = (Mixer::default(), program(&[0.2]), Dir::new("note"));
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Mute(true)).unwrap();
        assert!(touched(&d.0).is_empty() && touched_mute(&d.0).len() == 1);
        act(&m, &w, &d, t, 2, Want::Level(10)).unwrap();
        assert_eq!((touched(&d.0).len(), touched_mute(&d.0).len()), (1, 1));
        // A hold whose level isn't there anymore says nothing about the level from before.
        let (m, w, d) = (Mixer::default(), World::with("a", 0.5), Dir::new("note-old"));
        other_holds(&d.0, &[("output:a", (0.8, 0.2), (false, false))]);
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(40)).unwrap();
        assert_eq!(d.usual("a"), Some(0.5));
    }

    #[test]
    fn the_level_is_saved_before_the_touch_and_a_failed_change_takes_it_back() {
        let (m, w, d) = (Mixer::default(), World::with("a", 0.2), Dir::new("note"));
        other_holds(&d.0, &[("output:a", (0.8, 0.2), (false, false))]);
        // The usual level can't be saved, so nothing may have been said either.
        std::fs::create_dir_all(d.0.join("sound-usual.copy.json").join("x")).unwrap();
        let t = take(&m, &w, &d);
        assert!(act(&m, &w, &d, t, 1, Want::Level(10)).is_err());
        assert!(touched(&d.0).is_empty(), "the note comes first");
        std::fs::remove_dir_all(d.0.join("sound-usual.copy.json")).unwrap();
        // The output refuses: taken back.
        w.edit("a", |o| o.refuses = true);
        let t = take(&m, &w, &d);
        assert!(act(&m, &w, &d, t, 1, Want::Level(10)).is_err());
        assert!(touched(&d.0).is_empty());
        w.edit("a", |o| o.refuses = false);
        act(&m, &w, &d, t, 2, Want::Level(10)).unwrap();
        assert_eq!((touched(&d.0).len(), d.usual("a")), (1, Some(0.8)));
        // A program's mute switch, one of two refusing: only that one is taken back.
        let (m, w, d) = (Mixer::default(), program(&[0.2, 0.2]), Dir::new("note-mute"));
        lock(&w.0).get_mut("a").unwrap()[1].refuses = true;
        let t = take(&m, &w, &d);
        assert!(act(&m, &w, &d, t, 1, Want::Mute(true)).is_err());
        assert_eq!(touched_mute(&d.0), [(r"program:c:\apps\a.exe|out0".to_string(), true)]);
    }

    #[test]
    fn a_note_is_not_offered_to_another_copy_and_not_forever() {
        let (m, w, d) = (Mixer::default(), program(&[0.4]), Dir::new("note"));
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(100)).unwrap();
        remember_left(&d.0, &m.hold("a"), turn(t, 1));
        // Another copy stands at 100 for its own reasons while the first one runs.
        w.put("a", vec![Made { level: 1.0, run: "r2".into(), copy: true, ..Default::default() }]);
        assert_eq!(m.act(&w, &d.0, "a", turn(0, 0), Want::Take).unwrap().usual, None);
        w.edit("a", |o| o.copy = false);
        assert_eq!(m.act(&w, &d.0, "a", turn(0, 0), Want::Take).unwrap().usual, Some(40));
        // Not used for a month: gone. An output's note stays.
        let mut all = notes_read(&d.0).unwrap();
        all.values_mut().for_each(|u| u.at = now() - PROGRAM_DAYS - 10);
        all.insert("out".into(), Usual { level: 0.85, at: 5, ..Default::default() });
        notes_write(&d.0, &mut all).unwrap();
        assert_eq!(notes_read(&d.0).unwrap().keys().collect::<Vec<_>>(), ["out"]);
    }

    #[test]
    fn as_near_to_the_usual_level_as_the_steps_allow_counts_as_usual() {
        for late in [0, 60] {
            let (m, w, d) = (Mixer::default(), World::with("a", 0.853), Dir::new("near"));
            w.edit("a", |o| (o.coarse, o.late) = (0.0625, Duration::from_millis(late)));
            let settle = || std::thread::sleep(Duration::from_millis(late + 10));
            let see = || w.entries("a").unwrap()[0].dial.get().unwrap();
            let t = take(&m, &w, &d);
            assert!(!act(&m, &w, &d, t, 1, Want::Level(40)).unwrap().at_usual);
            settle();
            assert!(act(&m, &w, &d, t, 2, Want::Usual(85)).unwrap().at_usual);
            settle();
            let usual = notes_read(&d.0).unwrap()["a"].level;
            assert!((see() - usual).abs() > 0.02 && m.at_usual("a", "a", usual, see()), "{}", see());
            // Beside it on purpose, or moved by somebody else: that is not the usual level.
            let t = take(&m, &w, &d);
            assert!(!act(&m, &w, &d, t, 1, Want::Level(79)).unwrap().at_usual);
            settle();
            act(&m, &w, &d, t, 2, Want::Usual(85)).unwrap();
            settle();
            assert!(m.at_usual("a", "a", usual, see()));
            w.edit("a", |o| o.level = 0.6);
            assert!(!m.at_usual("a", "a", usual, see()));
        }
    }

    #[test]
    fn an_output_with_steps_of_its_own_takes_every_drag() {
        for step in [0.01, 0.02, 0.05, 0.0625f32] {
            for (late, floors) in [(0, false), (40, false), (150, false), (0, true), (40, true)] {
                let (m, w, d) = (Mixer::default(), World::with("a", 0.8), Dir::new("note"));
                w.edit("a", |o| (o.coarse, o.late, o.floors) = (step, Duration::from_millis(late), floors));
                let off = if floors { step } else { step / 2.0 } + 0.001;
                let see = || w.entries("a").unwrap()[0].dial.get().unwrap();
                let name = format!("steps of {step}, {late} ms late, down {floors}");
                let (mut t, mut last) = (take(&m, &w, &d), 0.8);
                // Down with uneven steps and pauses, up again, and a new drag right after the other.
                for (n, v) in [77u8, 74, 72, 68, 59, 58, 57, 41].into_iter().enumerate() {
                    let a = act(&m, &w, &d, t, n as u64 + 1, Want::Level(v)).unwrap();
                    assert!(!a.changed && !a.superseded, "{name}: refused at {v}");
                    std::thread::sleep(Duration::from_millis(n as u64 * 9));
                    let now = see();
                    assert!(now <= last + off, "{name}: {last} -> {now} on the way down");
                    last = now;
                }
                t = take(&m, &w, &d);
                for (n, v) in [43u8, 44, 52, 63].into_iter().enumerate() {
                    let a = act(&m, &w, &d, t, n as u64 + 1, Want::Level(v)).unwrap();
                    assert!(!a.changed, "{name}: refused at {v} on the way up");
                }
                std::thread::sleep(Duration::from_millis(late + 10));
                assert!((see() - 0.63).abs() <= off, "{name}: ends at {}", see());
                // Somebody else's change is still seen, and a small one never turns the finger around.
                w.edit("a", |o| o.level = 0.4);
                assert!(act(&m, &w, &d, t, 9, Want::Level(70)).unwrap().changed, "{name}");
            }
        }
        let (m, w, d) = (Mixer::default(), World::with("a", 0.5), Dir::new("note-way"));
        let t = take(&m, &w, &d);
        act(&m, &w, &d, t, 1, Want::Level(40)).unwrap();
        w.edit("a", |o| o.level = 0.37);
        act(&m, &w, &d, t, 2, Want::Level(39)).unwrap();
        assert_eq!(w.see("a").level, 0.37, "down never raises");
        act(&m, &w, &d, t, 3, Want::Level(30)).unwrap();
        assert_eq!(w.see("a").level, 0.3);
    }

    /// A drag looks through everything once.
    #[test]
    fn a_drag_lists_everything_only_when_it_begins() {
        let (m, w, d) = (Mixer::default(), program(&[0.8, 0.4]), Dir::new("once"));
        let t = take(&m, &w, &d);
        for n in 1..=20 {
            act(&m, &w, &d, t, n, Want::Level(80 - n as u8)).unwrap();
        }
        assert_eq!(w.1.load(Ordering::SeqCst), 1);
    }
}
