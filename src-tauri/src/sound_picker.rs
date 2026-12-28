//! The Sound picker (src/views/SoundPickerView.tsx): find a sound in your own folders, make a
//! simple one, or search Openverse (free sounds from Freesound, Wikimedia and others), listen, and
//! put it in a project's folder. An online sound's author, licence and page are written next to it.
//!
//! Only folders you picked are searched and read. Openverse gets the words you search for, and only
//! when you press Search.

use base64::Engine;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

const KINDS: &[&str] = &["wav", "mp3", "ogg", "oga", "opus", "flac", "m4a", "aac"];
const MAX_FILES: usize = 60_000;
const MAX_DEPTH: usize = 10;
const MAX_HITS: usize = 200;
const MAX_BYTES: u64 = 60_000_000;
const CREDITS: &str = "SOUND-CREDITS.txt";

fn settings() -> PathBuf {
    crate::tasks::default_dir().join("sound-picker.json")
}

fn kind_of(p: &Path) -> Option<&'static str> {
    let e = p.extension()?.to_str()?.to_ascii_lowercase();
    KINDS.iter().find(|k| **k == e).copied()
}

#[tauri::command]
pub fn picker_folders() -> Vec<String> {
    crate::fsx::read_json::<Vec<String>>(&settings()).ok().flatten().unwrap_or_default()
}

#[tauri::command]
pub fn picker_set_folders(folders: Vec<String>) -> Result<Vec<String>, String> {
    let mut keep: Vec<String> = vec![];
    for f in folders.into_iter().take(20) {
        if !Path::new(&f).is_dir() {
            return Err(format!("That folder isn't there: {f}"));
        }
        if !keep.iter().any(|k| k.eq_ignore_ascii_case(&f)) {
            keep.push(f);
        }
    }
    let bytes = serde_json::to_vec_pretty(&keep).map_err(|e| e.to_string())?;
    crate::fsx::write_atomic(&settings(), &bytes).map_err(|e| e.to_string())?;
    Ok(keep)
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Hit {
    path: String,
    name: String,
    /// Where it is under the folder you picked.
    place: String,
    size: u64,
}

/// Every word of `query` in the file's name or folder. Returns the hits and whether it stopped early.
fn search(folders: &[String], query: &str) -> (Vec<Hit>, bool) {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
    let (mut hits, mut seen) = (vec![], 0);
    for root in folders {
        let mut todo = vec![(PathBuf::from(root), 0)];
        while let Some((dir, depth)) = todo.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                seen += 1;
                if seen > MAX_FILES || hits.len() >= MAX_HITS {
                    return (hits, true);
                }
                // Links are left out: they can lead anywhere, also back here.
                let Ok(t) = e.file_type() else { continue };
                let p = e.path();
                let name = e.file_name().to_string_lossy().into_owned();
                if t.is_dir() && depth < MAX_DEPTH && !name.starts_with('.') && name != "node_modules" {
                    todo.push((p, depth + 1));
                } else if t.is_file() && kind_of(&p).is_some() {
                    let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().to_lowercase();
                    if words.iter().all(|w| rel.contains(w.as_str())) {
                        let place = dir.strip_prefix(root).unwrap_or(&dir).to_string_lossy().into_owned();
                        hits.push(Hit { path: p.display().to_string(), name, place, size: e.metadata().map(|m| m.len()).unwrap_or(0) });
                    }
                }
            }
        }
    }
    (hits, false)
}

#[tauri::command]
pub async fn picker_search(query: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (mut hits, more) = search(&picker_folders(), &query);
        hits.sort_by_key(|h| h.name.to_lowercase());
        json!({"hits": hits, "more": more})
    })
    .await
    .map_err(|e| e.to_string())
}

/// A sound file inside one of the picked folders, with links followed.
fn mine(folders: &[String], path: &str) -> Result<PathBuf, String> {
    let real = std::fs::canonicalize(path).map_err(|_| "That sound isn't there any more".to_string())?;
    let inside = folders.iter().filter_map(|f| std::fs::canonicalize(f).ok()).any(|f| real.starts_with(f));
    if !inside || kind_of(&real).is_none() || !real.is_file() {
        return Err("That isn't a sound in your sound folders".into());
    }
    Ok(real)
}

#[tauri::command]
pub async fn picker_read(path: String) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = mine(&picker_folders(), &path)?;
        if p.metadata().map(|m| m.len()).unwrap_or(0) > MAX_BYTES {
            return Err("That file is too big to play here".to_string());
        }
        std::fs::read(p).map(tauri::ipc::Response::new).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn web() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("sound-picker/1.0")
        .timeout(Duration::from_secs(60))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| e.to_string())
}

/// An Openverse result as the page and the credits need it.
fn online_hit(r: &Value) -> Option<Value> {
    let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
    let url = s("url");
    let licence = match s("license").as_str() {
        "" => return None,
        "cc0" => "CC0".to_string(),
        "pdm" => "Public domain".to_string(),
        l => format!("CC {} {}", l.to_uppercase(), s("license_version")).trim().to_string(),
    };
    url.starts_with("https://").then(|| {
        json!({"title": s("title"), "creator": s("creator"), "licence": licence, "licence_url": s("license_url"), "page": s("foreign_landing_url"),
               "source": s("source"), "url": url, "kind": s("filetype"), "ms": r["duration"].as_u64()})
    })
}

/// Free sounds online. `sell`: only ones that may be used in something you sell and change.
#[tauri::command]
pub async fn picker_online(query: String, sell: bool, page: u32) -> Result<Value, String> {
    let q: String = query.trim().chars().take(100).collect();
    if q.is_empty() {
        return Err("What sound are you looking for?".into());
    }
    let page = page.clamp(1, 12).to_string();
    let mut ask = vec![("q", q.as_str()), ("page_size", "20"), ("page", page.as_str())];
    if sell {
        ask.push(("license_type", "commercial,modification"));
    }
    let r = web()?.get("https://api.openverse.org/v1/audio/").query(&ask).send().await.map_err(|_| "Couldn't reach openverse.org")?;
    if r.status() == 429 {
        return Err("Openverse asks to wait a bit: too many searches. Try again in a minute.".into());
    }
    if !r.status().is_success() {
        return Err(format!("openverse.org answered with an error ({})", r.status().as_u16()));
    }
    let v: Value = r.json().await.map_err(|_| "openverse.org sent an answer that couldn't be read")?;
    let hits: Vec<Value> = v["results"].as_array().into_iter().flatten().filter_map(online_hit).collect();
    Ok(json!({"hits": hits, "total": v["result_count"], "pages": v["page_count"]}))
}

#[derive(Deserialize)]
pub struct Pick {
    /// A file in one of your sound folders.
    #[serde(default)]
    path: String,
    /// A sound made on the page (WAV, base64).
    #[serde(default)]
    wav: String,
    /// An online result, as `picker_online` gave it.
    #[serde(default)]
    online: Option<Online>,
}

#[derive(Deserialize)]
pub struct Online {
    url: String,
    title: String,
    creator: String,
    licence: String,
    licence_url: String,
    page: String,
    kind: String,
}

/// A plain file name: letters, digits, spaces, `-` and `_`.
fn file_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '-' }).take(60).collect();
    let s = s.trim_matches([' ', '-']).to_string();
    let reserved = ["con", "prn", "aux", "nul"].contains(&s.to_lowercase().as_str()) || (s.len() == 4 && s.get(..3).is_some_and(|p| ["com", "lpt"].contains(&p.to_lowercase().as_str())));
    if s.is_empty() || reserved { format!("sound {s}").trim().to_string() } else { s }
}

/// Saves under a name not taken yet, never over a file.
fn save_new(dir: &Path, name: &str, kind: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    for n in 1..1000 {
        let p = dir.join(if n == 1 { format!("{name}.{kind}") } else { format!("{name} {n}.{kind}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => return std::io::Write::write_all(&mut f, bytes).map(|_| p).map_err(|e| format!("Couldn't save the sound ({e})")),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("Couldn't save the sound ({e})")),
        }
    }
    Err("There are too many sounds with that name".into())
}

fn credit(file: &str, o: &Online) -> String {
    let line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let by = if o.creator.trim().is_empty() { "unknown author".to_string() } else { line(&o.creator) };
    format!("{file}\n  \"{}\" by {by}\n  {} {}\n  {}\n\n", line(&o.title), line(&o.licence), line(&o.licence_url), line(&o.page))
}

async fn download(o: &Online) -> Result<(Vec<u8>, &'static str), String> {
    let kind = KINDS.iter().find(|k| k.eq_ignore_ascii_case(&o.kind)).copied().or_else(|| reqwest::Url::parse(&o.url).ok().and_then(|u| kind_of(Path::new(u.path())))).ok_or("That sound is a kind of file Hangar doesn't know")?;
    let r = web()?.get(&o.url).send().await.map_err(|_| "Couldn't download that sound")?;
    if !r.status().is_success() {
        return Err(format!("Couldn't download that sound ({})", r.status().as_u16()));
    }
    let t = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    if !(t.is_empty() || t.starts_with("audio/") || t.starts_with("application/ogg") || t.starts_with("application/octet-stream") || t.starts_with("binary/")) {
        return Err("That address didn't give a sound".into());
    }
    let mut out = vec![];
    let mut s = r.bytes_stream();
    while let Some(b) = s.next().await {
        out.extend_from_slice(&b.map_err(|_| "The download stopped halfway")?);
        if out.len() as u64 > MAX_BYTES {
            return Err("That sound is too big".into());
        }
    }
    Ok((out, kind))
}

/// Puts a sound in `dest` (made when missing) and returns the new file.
#[tauri::command]
pub async fn picker_import(pick: Pick, dest: String, name: String) -> Result<String, String> {
    let dir = PathBuf::from(&dest);
    let b = dest.as_bytes();
    if b.len() < 4 || b[1] != b':' || !dir.is_absolute() || !dir.parent().is_some_and(Path::is_dir) {
        return Err("Pick a project folder first".into());
    }
    let (bytes, kind) = if let Some(o) = &pick.online {
        download(o).await?
    } else if !pick.wav.is_empty() {
        let b = base64::engine::general_purpose::STANDARD.decode(&pick.wav).map_err(|_| "That sound couldn't be read")?;
        if !b.starts_with(b"RIFF") {
            return Err("That sound couldn't be read".into());
        }
        (b, "wav")
    } else {
        let p = mine(&picker_folders(), &pick.path)?;
        (std::fs::read(&p).map_err(|e| e.to_string())?, kind_of(&p).unwrap_or("wav"))
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't make that folder ({e})"))?;
    let file = save_new(&dir, &file_name(&name), kind, &bytes)?;
    if let Some(o) = &pick.online {
        let text = credit(&file.file_name().unwrap_or_default().to_string_lossy(), o);
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(CREDITS))
            .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
            .map_err(|e| format!("The sound is saved, but its credits aren't ({e}). It is \"{}\" by {}, {}.", o.title, o.creator, o.licence))?;
    }
    Ok(file.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sound-picker-{n}-{:016x}", getrandom::u64().unwrap()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn finds_sounds_by_name_and_folder_only_where_you_said() {
        let d = temp("find");
        std::fs::create_dir_all(d.join("ui").join("node_modules")).unwrap();
        for f in ["ui/Click soft.WAV", "ui/readme.txt", "ui/node_modules/click.wav", "door.ogg"] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        let folders = [d.display().to_string()];
        let names = |q: &str| search(&folders, q).0.into_iter().map(|h| h.name).collect::<Vec<_>>();
        assert_eq!(names("click"), ["Click soft.WAV"]);
        assert_eq!(names("UI soft"), ["Click soft.WAV"]);
        assert_eq!(names("").len(), 2);
        assert!(mine(&folders, &d.join("door.ogg").display().to_string()).is_ok());
        for no in [d.join("ui").join("readme.txt"), std::env::current_exe().unwrap(), d.join("gone.wav")] {
            assert!(mine(&folders, &no.display().to_string()).is_err());
        }
        assert!(mine(&[d.join("ui").display().to_string()], &d.join("ui").join("..").join("door.ogg").display().to_string()).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn names_are_safe_and_nothing_is_saved_over() {
        assert_eq!(file_name("../../a:b?.exe"), "a-b--exe");
        assert_eq!(file_name("con"), "sound con");
        assert_eq!(file_name("..."), "sound");
        assert_eq!((file_name("éé"), file_name("abé"), file_name("Com1")), ("éé".into(), "abé".into(), "sound Com1".into()));
        let d = temp("save");
        let a = save_new(&d, "Coin", "wav", b"1").unwrap();
        let b = save_new(&d, "Coin", "wav", b"2").unwrap();
        assert!(a.ends_with("Coin.wav") && b.ends_with("Coin 2.wav"));
        assert_eq!(std::fs::read(a).unwrap(), b"1");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn online_results_keep_their_licence_and_go_in_the_credits() {
        let r = json!({"title": "Door\nslam", "creator": "Ana", "license": "by", "license_version": "4.0", "license_url": "https://creativecommons.org/licenses/by/4.0/",
                       "foreign_landing_url": "https://example.com/1", "url": "https://example.com/1.mp3", "filetype": "mp3", "duration": 1200, "source": "freesound"});
        let h = online_hit(&r).unwrap();
        assert_eq!((h["licence"].as_str(), h["ms"].as_u64()), (Some("CC BY 4.0"), Some(1200)));
        let o: Online = serde_json::from_value(h).unwrap();
        assert_eq!(credit("Door.mp3", &o), "Door.mp3\n  \"Door slam\" by Ana\n  CC BY 4.0 https://creativecommons.org/licenses/by/4.0/\n  https://example.com/1\n\n");
        assert!(online_hit(&json!({"license": "by", "url": "http://example.com/1.mp3"})).is_none());
        assert!(online_hit(&json!({"url": "https://example.com/1.mp3"})).is_none(), "no licence, no sound");
    }
}
