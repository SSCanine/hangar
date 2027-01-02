//! The Handoffs page (src/views/HandoffsView.tsx): Markdown notes that let a new chat go on with
//! older work. Only folders the person picked are looked in, and Hangar's own closing notes
//! (wipe.rs, `chat-notes\<YYYY-MM>`) when they turn that on. Nothing is looked at until then.
//!
//! What a note says is only ever shown, never acted on here. Done moves it to a `done` folder next
//! to it; deleting goes to the Recycle Bin.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const DONE: &str = "done";
const MAX_NOTES: usize = 500;
const MAX_LOOKED_AT: usize = 20_000;
const MAX_READ: u64 = 400_000;

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Sources {
    folders: Vec<String>,
    /// Hangar's own closing notes too.
    closing: bool,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Note {
    path: String,
    title: String,
    /// The first words after the title.
    about: String,
    /// The folder you picked that it is in ("" for Hangar's closing notes).
    folder: String,
    modified: u64,
    done: bool,
    /// The folder a closed chat worked in, when it is still there.
    project: String,
}

#[derive(Serialize, Debug, Default)]
pub struct Notes {
    notes: Vec<Note>,
    /// There are more than are listed.
    more: bool,
    /// Picked folders that can't be read now.
    missing: Vec<String>,
}

fn settings() -> PathBuf {
    crate::tasks::default_dir().join("handoffs.json")
}

fn sources() -> Result<Sources, String> {
    Ok(crate::fsx::read_json(&settings())?.unwrap_or_default())
}

fn is_note(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

fn start_of(p: &Path, most: u64) -> std::io::Result<String> {
    let mut b = Vec::new();
    std::fs::File::open(p)?.take(most).read_to_end(&mut b)?;
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b);
    Ok(String::from_utf8_lossy(b).into_owned())
}

/// A note's title (its first heading, else its file name) and the first words after it.
fn heading(text: &str, name: &str) -> (String, String) {
    let cut = |s: &str, n: usize| s.chars().filter(|c| !c.is_control()).take(n).collect::<String>().trim().to_string();
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && *l != "---").collect();
    let at = lines.iter().position(|l| l.starts_with('#'));
    let title = at.map(|i| cut(lines[i].trim_start_matches('#'), 160)).filter(|t| !t.is_empty());
    let about = lines[at.map_or(0, |i| i + 1).min(lines.len())..].iter().find(|l| !l.starts_with('#')).map(|l| cut(l, 220)).unwrap_or_default();
    (title.unwrap_or_else(|| name.to_string()), about)
}

/// The folder in a closing note's second line, `<date> · chat <id> · <folder>` (wipe.rs save_note).
fn worked_in(text: &str) -> String {
    let line = text.lines().skip(1).map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let Some((_, dir)) = line.split_once(" · chat ").and_then(|(_, r)| r.split_once(" · ")) else { return String::new() };
    let b = dir.as_bytes();
    // Only a drive of this PC: looking up a network folder signs in to that server.
    let local = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    if local && Path::new(dir).is_dir() { dir.into() } else { String::new() }
}

/// Every folder that may hold notes, with the picked folder it belongs to: each picked folder
/// itself, and the month folders of the closing notes. `Err` has the picked ones that can't be read.
fn places(s: &Sources, closing: &Path) -> (Vec<(PathBuf, String)>, Vec<String>) {
    let (mut out, mut missing) = (vec![], vec![]);
    for f in &s.folders {
        if std::fs::read_dir(f).is_ok() {
            out.push((PathBuf::from(f), f.clone()));
        } else {
            missing.push(f.clone());
        }
    }
    if s.closing {
        for e in std::fs::read_dir(closing).into_iter().flatten().flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                out.push((e.path(), String::new()));
            }
        }
    }
    (out, missing)
}

fn list(s: &Sources, closing: &Path) -> Notes {
    let (places, missing) = places(s, closing);
    let mut found: Vec<(u64, PathBuf, String, bool)> = vec![];
    let mut seen = 0;
    let mut more = false;
    'all: for (dir, folder) in &places {
        for done in [false, true] {
            let dir = if done { dir.join(DONE) } else { dir.clone() };
            // A link could lead anywhere, so neither a linked `done` folder nor a linked note counts.
            if done && !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
                continue;
            }
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                seen += 1;
                if seen > MAX_LOOKED_AT {
                    more = true;
                    break 'all;
                }
                if !is_note(&e.path()) || !e.file_type().is_ok_and(|t| t.is_file()) {
                    continue;
                }
                let at = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
                found.push((at, e.path(), folder.clone(), done));
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.dedup_by(|a, b| a.1 == b.1);
    more |= found.len() > MAX_NOTES;
    found.truncate(MAX_NOTES);
    let notes = found.into_iter().map(|(modified, p, folder, done)| {
        let text = start_of(&p, 6000).unwrap_or_default();
        let (title, about) = heading(&text, &p.file_stem().unwrap_or_default().to_string_lossy());
        let project = if folder.is_empty() { worked_in(&text) } else { String::new() };
        Note { path: p.display().to_string(), title, about, folder, modified, done, project }
    });
    Notes { notes: notes.collect(), more, missing }
}

/// A listed note: a real Markdown file right in one of the places, or in the `done` folder there.
/// Returns it and whether it is done. Checked again before every read, move and delete.
fn mine(s: &Sources, closing: &Path, path: &str) -> Result<(PathBuf, bool), String> {
    let gone = || "That note isn't there any more. Refresh the list.".to_string();
    let p = PathBuf::from(path);
    let parent = p.parent().ok_or_else(gone)?;
    let (places, _) = places(s, closing);
    let done = places.iter().any(|(d, _)| d.join(DONE) == parent);
    if !is_note(&p) || !(done || places.iter().any(|(d, _)| d == parent)) {
        return Err("That isn't a note in the folders you picked.".into());
    }
    let real = |p: &Path| std::fs::symlink_metadata(p).ok();
    if (done && !real(parent).is_some_and(|m| m.is_dir())) || !real(&p).is_some_and(|m| m.is_file()) {
        return Err(gone());
    }
    Ok((p, done))
}

/// Moves a note into `done`, or back out of it. Another note of that name is never written over.
fn set_done(s: &Sources, closing: &Path, path: &str, want: bool) -> Result<String, String> {
    let (p, done) = mine(s, closing, path)?;
    if done == want {
        return Ok(path.into());
    }
    let here = p.parent().unwrap_or(Path::new("."));
    let to = if want { here.join(DONE) } else { here.parent().unwrap_or(here).to_path_buf() };
    if want {
        std::fs::create_dir_all(&to).map_err(|e| format!("Couldn't make the done folder: {e}"))?;
        if !std::fs::symlink_metadata(&to).is_ok_and(|m| m.is_dir()) {
            return Err("The done folder there is a link, so the note stays where it is.".into());
        }
    }
    let (stem, ext) = (p.file_stem().unwrap_or_default().to_string_lossy(), p.extension().unwrap_or_default().to_string_lossy());
    let free = (1..1000)
        .map(|n| to.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") }))
        .find(|t| std::fs::symlink_metadata(t).is_err())
        .ok_or("There are too many notes with that name already.")?;
    std::fs::rename(&p, &free).map_err(|e| format!("Couldn't move the note: {e}"))?;
    Ok(free.display().to_string())
}

async fn off_ui<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn handoffs_sources() -> Result<Sources, String> {
    off_ui(sources).await
}

#[tauri::command]
pub async fn handoffs_set_sources(folders: Vec<String>, closing: bool) -> Result<Sources, String> {
    off_ui(move || {
        // Reading first: a file that can't be read now is never saved over.
        let old = sources()?;
        let mut s = Sources { folders: vec![], closing };
        for f in folders.into_iter().take(20) {
            // A folder picked earlier may be on a drive that is away now: it stays.
            if !Path::new(&f).is_absolute() || !(old.folders.contains(&f) || Path::new(&f).is_dir()) {
                return Err(format!("That folder isn't there: {f}"));
            }
            if !s.folders.iter().any(|k| k.eq_ignore_ascii_case(&f)) {
                s.folders.push(f);
            }
        }
        let bytes = serde_json::to_vec_pretty(&s).map_err(|e| e.to_string())?;
        crate::fsx::write_atomic(&settings(), &bytes).map_err(|e| e.to_string())?;
        Ok(s)
    })
    .await
}

#[tauri::command]
pub async fn handoffs_list() -> Result<Notes, String> {
    off_ui(|| Ok(list(&sources()?, &crate::wipe::notes_dir()))).await
}

#[tauri::command]
pub async fn handoffs_read(path: String) -> Result<String, String> {
    off_ui(move || {
        let (p, _) = mine(&sources()?, &crate::wipe::notes_dir(), &path)?;
        let long = p.metadata().is_ok_and(|m| m.len() > MAX_READ);
        let text = start_of(&p, MAX_READ).map_err(|e| format!("Couldn't read the note: {e}"))?;
        Ok(if long { format!("{text}\n\n(This note is longer than Hangar shows.)") } else { text })
    })
    .await
}

#[tauri::command]
pub async fn handoffs_done(path: String, done: bool) -> Result<String, String> {
    off_ui(move || set_done(&sources()?, &crate::wipe::notes_dir(), &path, done)).await
}

/// To the Recycle Bin. The page asks first.
#[tauri::command]
pub async fn handoffs_delete(path: String) -> Result<(), String> {
    off_ui(move || {
        let (p, _) = mine(&sources()?, &crate::wipe::notes_dir(), &path)?;
        crate::voice_keep::to_bin(&p, &mut crate::bin::room(&p))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn put(p: &Path, text: &str, secs: u64) -> String {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
        std::fs::File::options().write(true).open(p).unwrap().set_modified(UNIX_EPOCH + std::time::Duration::from_secs(secs)).unwrap();
        p.display().to_string()
    }

    /// A picked folder, a folder nobody picked, and closing notes.
    fn setup() -> (Dir, Sources, PathBuf) {
        let d = Dir(std::env::temp_dir().join(format!("hangar-handoffs-{:016x}", getrandom::u64().unwrap())));
        let picked = d.0.join("picked");
        put(&picked.join("a.md"), "\u{feff}# Shop cart\n\n## State\nCoupons work.\n", 1000);
        put(&picked.join("b.MD"), "No heading here", 3000);
        put(&picked.join("x.txt"), "not a note", 1);
        put(&picked.join("deeper").join("c.md"), "# Not listed", 1);
        put(&picked.join("done").join("old.md"), "# Old work", 500);
        put(&d.0.join("private").join("p.md"), "# Private", 1);
        let closing = d.0.join("chat-notes");
        put(&closing.join("2027-01").join("2027-01-02_ab.md"), &format!("# Site menu\n\n2027-01-02 · chat ab · {}\n\n- Fixed it\n", d.0.display()), 2000);
        let s = Sources { folders: vec![picked.display().to_string()], closing: false };
        (d, s, closing)
    }

    fn titles(n: &Notes) -> Vec<(&str, bool)> {
        n.notes.iter().map(|n| (n.title.as_str(), n.done)).collect()
    }

    #[test]
    fn nothing_until_a_folder_is_picked() {
        let (_d, _, closing) = setup();
        assert!(list(&Sources::default(), &closing).notes.is_empty());
        assert_eq!(serde_json::from_str::<Sources>("{}").unwrap(), Sources::default());
    }

    #[test]
    fn notes_are_listed_newest_first_from_picked_folders_only() {
        let (d, mut s, closing) = setup();
        assert_eq!(titles(&list(&s, &closing)), [("b", false), ("Shop cart", false), ("Old work", true)]);
        s.closing = true;
        s.folders.push(d.0.join("gone").display().to_string());
        let n = list(&s, &closing);
        assert_eq!(titles(&n), [("b", false), ("Site menu", false), ("Shop cart", false), ("Old work", true)]);
        assert_eq!((n.missing.len(), n.more), (1, false));
        assert_eq!((&*n.notes[1].project, &*n.notes[1].folder), (&*d.0.display().to_string(), ""));
        assert_eq!((&*n.notes[2].about, &*n.notes[2].project), ("Coupons work.", ""));
    }

    #[test]
    fn only_listed_notes_can_be_touched() {
        let (d, s, closing) = setup();
        let at = |p: &str| d.0.join(p).display().to_string();
        assert!(mine(&s, &closing, &at("picked/a.md")).is_ok());
        for no in ["private/p.md", "picked/x.txt", "picked/deeper/c.md", "picked/../private/p.md", "picked/missing.md", "chat-notes/2027-01/2027-01-02_ab.md", "picked"] {
            assert!(mine(&s, &closing, &at(no)).is_err(), "{no}");
            assert!(set_done(&s, &closing, &at(no), true).is_err(), "{no}");
        }
    }

    #[test]
    fn done_moves_a_note_and_back_without_writing_over_another() {
        let (d, s, closing) = setup();
        let picked = d.0.join("picked");
        put(&picked.join("old.md"), "# New work", 9);
        let moved = set_done(&s, &closing, &picked.join("old.md").display().to_string(), true).unwrap();
        assert!(moved.ends_with("old (2).md"));
        assert_eq!(std::fs::read_to_string(picked.join("done").join("old.md")).unwrap(), "# Old work");
        let back = set_done(&s, &closing, &moved, false).unwrap();
        assert_eq!(std::fs::read_to_string(back).unwrap(), "# New work");
        // The first done note makes the folder.
        std::fs::remove_dir_all(picked.join("done")).unwrap();
        set_done(&s, &closing, &picked.join("a.md").display().to_string(), true).unwrap();
        assert!(picked.join("done").join("a.md").is_file());
    }

    #[test]
    fn titles_and_folders_from_the_text() {
        assert_eq!(heading("---\nintro\n# One\n## Two\nwords", "f"), ("One".into(), "words".into()));
        assert_eq!(heading("just words\nmore", "f"), ("f".into(), "just words".into()));
        assert_eq!(heading("", "f"), ("f".into(), String::new()));
        assert_eq!(heading("# ", "f").0, "f");
        for bad in ["# T\n\n2027-01-02 · chat ab", r"# T\n\n2027-01-02 · chat ab · \\server\share", "# T\n\n2027-01-02 · chat ab · \\\\server\\share", "# T\n\nx · chat ab · C:\\no-such-folder-here"] {
            assert_eq!(worked_in(bad), "");
        }
    }
}
