//! The picture library: pictures you added to Hangar, to use for chats, projects, tools and themes.
//! Each is a square crop and the picture it was cut from (so it can be cropped again), in
//! <app data>/pictures/ with a small index.json. The page redraws every still picture before it
//! hands it over, and `picture_clean` rebuilds every file, so no camera data or location is kept.
//!
//! What a chat or a tool shows is a small copy of its own (`chat_thumbs.rs`, `registry/pictures`).
//! The index remembers which picture each copy came from, by the copy's own name or contents, so a
//! copy that is replaced some other way, moved to a new chat or renamed never has to be tracked.
//! Moving pictures (GIF, WebP) are kept as they are: a place that uses one shows its still copy,
//! and the page plays the kept file over it, cropped as it draws.

use crate::{chat_thumbs, picture_clean, registry};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;

const FOLDER: &str = "pictures";
const INDEX: &str = "index.json";
const MAX_STILL: usize = 24 * 1024 * 1024;
const MAX_MOVING: usize = 10 * 1024 * 1024;
/// The longest side of anything kept (the page shrinks stills to this).
const MAX_SIDE: u32 = 2048;
const MAX_NAME: usize = 80;
const MAX_ITEMS: usize = 1000;
const GONE: &str = "That picture isn't in the library anymore.";

/// The square that was cut out, in pixels of the kept picture after `turns` quarter turns. It may
/// reach past the edges of a still picture (the whole of a wide one, with room around it).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    x: f64,
    y: f64,
    side: f64,
    #[serde(default)]
    turns: u8,
}

impl Crop {
    fn ok(&self) -> bool {
        let max = MAX_SIDE as f64 * 2.0;
        self.x.abs() <= max && self.y.abs() <= max && self.side >= 1.0 && self.side <= max && self.turns < 4
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct Entry {
    id: String,
    name: String,
    /// Unix ms.
    created: u64,
    /// File name of the square crop.
    file: String,
    /// File name of the picture it was cut from.
    original: String,
    w: u32,
    h: u32,
    #[serde(default)]
    moving: bool,
    crop: Crop,
}

/// Where a copy came from.
#[derive(Serialize, Deserialize, Debug, Clone)]
struct Use {
    picture: String,
    crop: Crop,
    /// The name of the chat or project, for the list of where a picture is used.
    #[serde(default)]
    label: String,
}

#[derive(Serialize, Deserialize, Default, Debug)]
struct Index {
    #[serde(default)]
    items: Vec<Entry>,
    /// Mark of a copy (see `marks`) -> where it came from.
    #[serde(default)]
    uses: BTreeMap<String, Use>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Place {
    scope: &'static str,
    key: String,
    label: String,
}

#[derive(Serialize, Debug)]
pub struct Picture {
    id: String,
    name: String,
    created: u64,
    path: String,
    /// None when the file was taken away by hand; the crop still works.
    original: Option<String>,
    w: u32,
    h: u32,
    moving: bool,
    crop: Crop,
    used: Vec<Place>,
}

/// A moving picture to play over a still copy.
#[derive(Serialize, Debug)]
pub struct Moving {
    path: String,
    w: u32,
    h: u32,
    crop: Crop,
}

#[derive(Serialize, Debug)]
pub struct Library {
    items: Vec<Picture>,
    /// "tools/<id>", "themes/<id>" or the full path of a chat's or project's copy.
    moving: BTreeMap<String, Moving>,
    /// The picture that was just added.
    added: Option<String>,
}

/// Where things are: Hangar's app data, and the folder of the tool list.
pub struct Dirs {
    data: PathBuf,
    registry: PathBuf,
}

static LOCK: Mutex<()> = Mutex::new(());

fn hex8(s: &str) -> bool {
    s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Only names made here: 8 hex characters and a picture extension.
fn file_ok(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, ext)| hex8(stem) && matches!(ext, "jpg" | "png" | "gif" | "webp"))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(MAX_NAME).collect()
}

fn picture_name(name: &str) -> String {
    Some(one_line(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Picture".into())
}

/// The mark of a tool's or theme's picture: its contents, so it survives a new id.
fn mark_of(data_url: &str) -> String {
    let hash = Sha256::digest(data_url.as_bytes());
    format!("png-{}", hash[..12].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

impl Dirs {
    fn folder(&self) -> PathBuf {
        self.data.join(FOLDER)
    }

    fn load(&self) -> Result<Index, String> {
        let mut ix: Index = crate::fsx::read_json(&self.folder().join(INDEX))?.unwrap_or_default();
        ix.items.retain(|e| hex8(&e.id) && file_ok(&e.file) && file_ok(&e.original) && e.crop.ok() && e.w > 0 && e.h > 0);
        ix.uses.retain(|_, u| u.crop.ok() && ix.items.iter().any(|e| e.id == u.picture));
        Ok(ix)
    }

    fn store(&self, ix: &Index) -> Result<(), String> {
        let json = serde_json::to_string_pretty(ix).map_err(|e| e.to_string())?;
        crate::fsx::write_atomic(&self.folder().join(INDEX), json.as_bytes()).map_err(|e| format!("Couldn't save the picture library: {e}"))
    }

    /// Every picture shown right now: its mark, the key the page knows it by, and who shows it.
    fn marks(&self) -> Vec<(String, String, &'static str, String)> {
        let mut out = Vec::new();
        let thumbs = chat_thumbs::read(&self.data);
        for (scope, map) in [("chat", thumbs.chats), ("project", thumbs.projects)] {
            for (key, path) in map {
                let file = Path::new(&path).file_name().unwrap_or_default().to_string_lossy().into_owned();
                out.push((file, path, scope, key));
            }
        }
        for (key, data) in registry::pictures(&self.registry) {
            if let Some((kind, id)) = key.split_once('/') {
                let scope = if kind == "tools" { "tool" } else { "theme" };
                out.push((mark_of(&data), key.clone(), scope, id.to_string()));
            }
        }
        out
    }

    fn library(&self, ix: &Index, added: Option<String>) -> Library {
        let folder = self.folder();
        let full = |f: &str| Some(folder.join(f)).filter(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned());
        let mut used: BTreeMap<&str, Vec<Place>> = BTreeMap::new();
        let mut moving = BTreeMap::new();
        for (mark, shown, scope, key) in self.marks() {
            let Some(u) = ix.uses.get(&mark) else { continue };
            used.entry(&u.picture).or_default().push(Place { scope, key, label: u.label.clone() });
            let Some(e) = ix.items.iter().find(|e| e.id == u.picture && e.moving) else { continue };
            if let Some(path) = full(&e.original) {
                moving.insert(shown, Moving { path, w: e.w, h: e.h, crop: u.crop });
            }
        }
        let mut items: Vec<Picture> = ix
            .items
            .iter()
            .filter_map(|e| {
                Some(Picture {
                    path: full(&e.file)?,
                    original: full(&e.original),
                    id: e.id.clone(),
                    name: e.name.clone(),
                    created: e.created,
                    w: e.w,
                    h: e.h,
                    moving: e.moving,
                    crop: e.crop,
                    used: used.remove(e.id.as_str()).unwrap_or_default(),
                })
            })
            .collect();
        items.sort_by_key(|p| std::cmp::Reverse(p.created));
        Library { items, moving, added }
    }

    fn new_id(&self, ix: &Index) -> Result<String, String> {
        for _ in 0..8 {
            let mut b = [0u8; 4];
            getrandom::fill(&mut b).map_err(|e| e.to_string())?;
            let id: String = b.iter().map(|x| format!("{x:02x}")).collect();
            let taken = ix.items.iter().any(|e| e.id == id) || ["jpg", "png", "gif", "webp"].iter().any(|x| self.folder().join(format!("{id}.{x}")).exists());
            if !taken {
                return Ok(id);
            }
        }
        Err("Couldn't find a free name for the picture.".into())
    }

    fn write(&self, ix: &Index, c: &picture_clean::Clean) -> Result<String, String> {
        let file = format!("{}.{}", self.new_id(ix)?, c.ext);
        crate::fsx::write_atomic(&self.folder().join(&file), &c.bytes).map_err(|e| format!("Couldn't save the picture: {e}"))?;
        Ok(file)
    }

    fn list(&self) -> Result<Library, String> {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self.library(&self.load()?, None))
    }

    fn add(&self, name: &str, square: &[u8], original: &[u8], crop: Crop) -> Result<Library, String> {
        let square = still(square)?;
        let original = checked(original)?;
        if !crop.ok() || (original.moving && crop.turns != 0) {
            return Err("That crop doesn't fit the picture.".into());
        }
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ix = self.load()?;
        if ix.items.len() >= MAX_ITEMS {
            return Err(format!("The library holds {MAX_ITEMS} pictures at most. Remove some first."));
        }
        let id = self.new_id(&ix)?;
        let (file, kept) = (self.write(&ix, &square)?, self.write(&ix, &original)?);
        let created = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        ix.items.push(Entry { id: id.clone(), name: picture_name(name), created, file, original: kept, w: original.w, h: original.h, moving: original.moving, crop });
        self.store(&ix)?;
        Ok(self.library(&ix, Some(id)))
    }

    /// A new crop of a picture in the library. Copies already in use stay as they are.
    fn recrop(&self, id: &str, square: &[u8], crop: Crop, remove: Remove) -> Result<Library, String> {
        let square = still(square)?;
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ix = self.load()?;
        let at = ix.items.iter().position(|e| e.id == id).ok_or(GONE)?;
        if !crop.ok() || (ix.items[at].moving && crop.turns != 0) {
            return Err("That crop doesn't fit the picture.".into());
        }
        let file = self.write(&ix, &square)?;
        let old = std::mem::replace(&mut ix.items[at].file, file);
        ix.items[at].crop = crop;
        self.store(&ix)?;
        let _ = remove(&self.folder().join(old)); // left in the folder if the Recycle Bin refuses
        Ok(self.library(&ix, None))
    }

    fn rename(&self, id: &str, name: &str) -> Result<Library, String> {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ix = self.load()?;
        ix.items.iter_mut().find(|e| e.id == id).ok_or(GONE)?.name = picture_name(name);
        self.store(&ix)?;
        Ok(self.library(&ix, None))
    }

    fn remove(&self, id: &str, remove: Remove) -> Result<Library, String> {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ix = self.load()?;
        let at = ix.items.iter().position(|e| e.id == id).ok_or(GONE)?;
        // The crop goes last: if one of them stays, the picture is still listed and can be tried again.
        for f in [&ix.items[at].original, &ix.items[at].file] {
            let p = self.folder().join(f);
            if p.is_file() {
                remove(&p)?;
            }
        }
        ix.items.remove(at);
        ix.uses.retain(|_, u| u.picture != id);
        self.store(&ix)?;
        Ok(self.library(&ix, None))
    }

    /// Gives a chat, project, tool or theme a small copy of a library picture, or takes its picture off.
    fn give(&self, to: &Target, copy: Option<(&[u8], Use)>, remove: Remove) -> Result<Library, String> {
        let clean = copy.as_ref().map(|(b, _)| still(b)).transpose()?;
        let bytes = clean.as_ref().map(|c| c.bytes.as_slice());
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ix = self.load()?;
        if let Some((_, u)) = &copy {
            let e = ix.items.iter().find(|e| e.id == u.picture).ok_or(GONE)?;
            if !u.crop.ok() || (e.moving && u.crop.turns != 0) {
                return Err("That crop doesn't fit the picture.".into());
            }
        }
        let mark = match to.scope.as_str() {
            "chat" | "project" => {
                let t = chat_thumbs::set_with(&self.data, &to.scope, &to.key, bytes, |p| {
                    let _ = remove(p); // left in place if the Recycle Bin refuses
                })?;
                let shown = if to.scope == "chat" { t.chats.get(&to.key) } else { t.projects.get(&chat_thumbs::project_key(&to.key)) };
                shown.and_then(|p| Path::new(p).file_name()).map(|f| f.to_string_lossy().into_owned())
            }
            "tool" | "theme" => {
                let kind = if to.scope == "tool" { "tools" } else { "themes" };
                registry::picture_set(&self.registry, kind, &to.key, bytes, remove)?;
                registry::pictures(&self.registry).get(&format!("{kind}/{}", to.key)).map(|d| mark_of(d))
            }
            _ => return Err("Pictures are for chats, projects, tools and themes.".into()),
        };
        if let (Some(mark), Some((_, mut u))) = (mark, copy) {
            u.label = one_line(&u.label);
            ix.uses.insert(mark, u);
        }
        let live: BTreeSet<String> = self.marks().into_iter().map(|m| m.0).collect();
        ix.uses.retain(|mark, _| live.contains(mark));
        self.store(&ix)?;
        Ok(self.library(&ix, None))
    }
}

/// What happens to a file that is no longer needed (the Recycle Bin in the app).
type Remove<'a> = &'a dyn Fn(&Path) -> Result<(), String>;

fn recycle(p: &Path) -> Result<(), String> {
    trash::delete(p).map_err(|e| format!("The Recycle Bin didn't take the picture, so it stays: {e}"))
}

fn checked(b: &[u8]) -> Result<picture_clean::Clean, String> {
    if b.is_empty() || b.len() > MAX_STILL {
        return Err("That picture is too big.".into());
    }
    let c = picture_clean::clean(b)?;
    if c.w > MAX_SIDE || c.h > MAX_SIDE {
        return Err(format!("That picture is too big: {MAX_SIDE} pixels a side at most."));
    }
    if c.moving && c.bytes.len() > MAX_MOVING {
        return Err(format!("A moving picture can be {} MB at most.", MAX_MOVING / 1024 / 1024));
    }
    Ok(c)
}

fn still(b: &[u8]) -> Result<picture_clean::Clean, String> {
    checked(b).and_then(|c| if matches!(c.ext, "jpg" | "png") { Ok(c) } else { Err("A crop has to be a JPEG or PNG picture.".into()) })
}

#[derive(Deserialize, Debug)]
pub struct Target {
    /// "chat", "project", "tool" or "theme".
    scope: String,
    key: String,
}

/// The copy to show, and the library picture it was cut from.
#[derive(Deserialize)]
pub struct Copy {
    data: String,
    picture: String,
    crop: Crop,
    label: String,
}

fn decode(data: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    if data.len() > MAX_STILL / 3 * 4 + 8 {
        return Err("That picture is too big.".into());
    }
    base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())
}

async fn run(app: tauri::AppHandle, f: impl FnOnce(Dirs) -> Result<Library, String> + Send + 'static) -> Result<Library, String> {
    let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let registry = registry::registry_path().parent().map(Path::to_path_buf).ok_or("The tool list has no folder.")?;
    tauri::async_runtime::spawn_blocking(move || f(Dirs { data, registry })).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn pictures_list(app: tauri::AppHandle) -> Result<Library, String> {
    run(app, |d| d.list()).await
}

/// `square` and `original` are picture files as base64.
#[tauri::command]
pub async fn picture_add(app: tauri::AppHandle, name: String, square: String, original: String, crop: Crop) -> Result<Library, String> {
    run(app, move |d| d.add(&name, &decode(&square)?, &decode(&original)?, crop)).await
}

#[tauri::command]
pub async fn picture_recrop(app: tauri::AppHandle, id: String, square: String, crop: Crop) -> Result<Library, String> {
    run(app, move |d| d.recrop(&id, &decode(&square)?, crop, &recycle)).await
}

#[tauri::command]
pub async fn picture_rename(app: tauri::AppHandle, id: String, name: String) -> Result<Library, String> {
    run(app, move |d| d.rename(&id, &name)).await
}

#[tauri::command]
pub async fn picture_remove(app: tauri::AppHandle, id: String) -> Result<Library, String> {
    run(app, move |d| d.remove(&id, &recycle)).await
}

/// No `copy` takes the picture off.
#[tauri::command]
pub async fn picture_give(app: tauri::AppHandle, to: Target, copy: Option<Copy>) -> Result<Library, String> {
    run(app, move |d| match copy {
        Some(c) => d.give(&to, Some((&decode(&c.data)?, Use { picture: c.picture, crop: c.crop, label: c.label })), &recycle),
        None => d.give(&to, None, &recycle),
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture_clean::samples;

    const CROP: Crop = Crop { x: 1.0, y: 2.0, side: 20.0, turns: 0 };

    fn scratch() -> Dirs {
        let d = std::env::temp_dir().join(format!("hangar-library-{:x}", getrandom::u64().unwrap()));
        Dirs { data: d.join("data"), registry: d.join("registry") }
    }

    /// Stands in for the Recycle Bin: moved aside, never deleted.
    fn aside(p: &Path) -> Result<(), String> {
        std::fs::rename(p, p.with_extension("gone")).map_err(|e| e.to_string())
    }

    fn to(scope: &str, key: &str) -> Target {
        Target { scope: scope.into(), key: key.into() }
    }

    fn from(id: &str, label: &str) -> Use {
        Use { picture: id.into(), crop: CROP, label: label.into() }
    }

    fn add(d: &Dirs, name: &str, original: &[u8]) -> String {
        d.add(name, &samples::png(20, 20), original, CROP).unwrap().added.unwrap()
    }

    #[test]
    fn add_rename_crop_again_and_remove() {
        let d = scratch();
        assert!(d.list().unwrap().items.is_empty());
        let id = add(&d, "  Blue\n fox ", &samples::jpeg(40, 30));
        let lib = d.list().unwrap();
        let p = &lib.items[0];
        assert_eq!((p.name.as_str(), p.w, p.h, p.moving, p.crop), ("Blue fox", 40, 30, false, CROP));
        let (first, original) = (p.path.clone(), p.original.clone().unwrap());
        assert!(!std::fs::read(&original).unwrap().windows(6).any(|w| w == b"SECRET"), "no camera data is kept");

        let lib = d.recrop(&id, &samples::jpeg(9, 9), Crop { turns: 1, ..CROP }, &aside).unwrap();
        assert_ne!(lib.items[0].path, first, "a new name, so no old picture is shown from memory");
        assert!(!Path::new(&first).exists() && Path::new(&first).with_extension("gone").exists());
        assert_eq!(lib.items[0].original.as_deref(), Some(original.as_str()));
        assert_eq!(d.rename(&id, " ").unwrap().items[0].name, "Picture");

        // The Recycle Bin refuses: nothing is lost and it is still listed.
        assert!(d.remove(&id, &|_| Err("full".into())).is_err());
        assert_eq!(d.list().unwrap().items.len(), 1);
        assert!(d.remove(&id, &aside).unwrap().items.is_empty());
        assert!(!Path::new(&original).exists() && Path::new(&original).with_extension("gone").exists());
        assert!(d.remove(&id, &aside).is_err());
    }

    #[test]
    fn one_picture_for_a_chat_a_project_a_tool_and_a_theme() {
        let d = scratch();
        let id = add(&d, "Fox", &samples::gif(40, 30, 3));
        let small = samples::png(16, 16);
        for (scope, key, label) in [("chat", "sess-1", "My chat"), ("project", "D:/Work/Game", "Game"), ("tool", "my-tool", ""), ("theme", "games", "")] {
            d.give(&to(scope, key), Some((&small, from(&id, label))), &aside).unwrap();
        }
        let lib = d.list().unwrap();
        let used: Vec<_> = lib.items[0].used.iter().map(|p| (p.scope, p.key.as_str(), p.label.as_str())).collect();
        // The tool and the theme hold the same picture, so they share what is remembered about it.
        assert_eq!(used, [("chat", "sess-1", "My chat"), ("project", "d:/work/game", "Game"), ("theme", "games", ""), ("tool", "my-tool", "")]);
        assert_eq!(lib.moving.len(), 4, "each one plays");
        assert_eq!(lib.moving["tools/my-tool"].crop, CROP);

        // A tool with a new id keeps its picture and still counts.
        registry::picture_rename(&d.registry, "my-tool", "new-tool");
        assert!(d.list().unwrap().items[0].used.iter().any(|p| p.key == "new-tool"));
        // So does a chat that goes on under a new id.
        chat_thumbs::move_chat(&d.data, &["sess-1".into(), "job-1".into()], "sess-2").unwrap();
        assert!(d.list().unwrap().items[0].used.iter().any(|p| p.key == "sess-2"));

        // Taken off, or replaced some other way: no longer counted.
        d.give(&to("theme", "games"), None, &aside).unwrap();
        chat_thumbs::set_with(&d.data, "chat", "sess-2", Some(&samples::jpeg(5, 5)), |_| {}).unwrap();
        assert_eq!(d.list().unwrap().items[0].used.len(), 2);

        // Removed from the library: what uses it keeps its still copy.
        let lib = d.remove(&id, &aside).unwrap();
        assert!(lib.items.is_empty() && lib.moving.is_empty());
        assert!(registry::pictures(&d.registry).contains_key("tools/new-tool"));
        assert_eq!(chat_thumbs::read(&d.data).projects.len(), 1);
    }

    #[test]
    fn pictures_set_before_the_library_stay_as_they_are() {
        let d = scratch();
        chat_thumbs::set_with(&d.data, "chat", "sess-1", Some(&samples::jpeg(5, 5)), |_| {}).unwrap();
        std::fs::create_dir_all(d.registry.join("pictures/tools")).unwrap();
        std::fs::write(d.registry.join("pictures/tools/mine.png"), samples::png(48, 48)).unwrap();
        let before = (chat_thumbs::read(&d.data), registry::pictures(&d.registry));
        let id = add(&d, "Fox", &samples::png(40, 30));
        d.give(&to("tool", "other"), Some((&samples::png(8, 8), from(&id, ""))), &aside).unwrap();
        assert_eq!(chat_thumbs::read(&d.data), before.0);
        assert_eq!(registry::pictures(&d.registry)["tools/mine"], before.1["tools/mine"]);
        assert_eq!(d.list().unwrap().items[0].used.len(), 1);
        // Replacing one you put there by hand moves your file out; it is never overwritten.
        d.give(&to("tool", "mine"), Some((&samples::png(8, 8), from(&id, ""))), &aside).unwrap();
        assert_eq!(std::fs::read(d.registry.join("pictures/tools/mine.gone")).unwrap(), samples::png(48, 48));
    }

    #[test]
    fn refuses_what_does_not_belong() {
        let d = scratch();
        let (png, gif) = (samples::png(20, 20), samples::gif(20, 20, 2));
        assert!(d.add("x", &gif, &png, CROP).is_err(), "a crop is a still");
        assert!(d.add("x", &png, b"<svg/>", CROP).is_err());
        assert!(d.add("x", &png, &samples::png(MAX_SIDE + 1, 10), CROP).is_err());
        assert!(d.add("x", &png, &gif, Crop { turns: 1, ..CROP }).is_err(), "a moving picture isn't turned");
        for bad in [Crop { side: 0.0, ..CROP }, Crop { x: f64::NAN, ..CROP }, Crop { y: 1e9, ..CROP }, Crop { turns: 4, ..CROP }] {
            assert!(d.add("x", &png, &png, bad).is_err());
        }
        let id = add(&d, "x", &png);
        for (scope, key) in [("tool", "../up"), ("tool", ""), ("theme", "a/b"), ("chat", "../x"), ("project", " "), ("file", "x")] {
            assert!(d.give(&to(scope, key), Some((&png, from(&id, ""))), &aside).is_err(), "{scope} {key}");
        }
        assert!(d.give(&to("tool", "x"), Some((&png, from("00000000", ""))), &aside).is_err());
        assert!(registry::pictures(&d.registry).is_empty());
    }

    #[test]
    fn an_index_edited_by_hand_cannot_point_outside_the_folder() {
        let d = scratch();
        add(&d, "x", &samples::png(20, 20));
        let index = d.folder().join(INDEX);
        let mut ix: serde_json::Value = serde_json::from_slice(&std::fs::read(&index).unwrap()).unwrap();
        ix["items"][0]["original"] = "../../secret.png".into();
        std::fs::write(&index, ix.to_string()).unwrap();
        assert!(d.list().unwrap().items.is_empty());
    }
}
