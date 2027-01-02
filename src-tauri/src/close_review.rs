//! A local close receipt and optional, review-bound cleanup. The UI cannot supply paths.
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

#[derive(Serialize, Default, Debug)]
pub(crate) struct Review {
    #[serde(skip)]
    pub version: String,
    pub path: String,
    pub files: u64,
    pub bytes: u64,
    pub top: Vec<String>,
    pub blocked: String,
    pub fingerprint: String,
    pub terminals: bool,
    pub notes: String,
    pub haiku: bool,
    pub recovery: String,
}

pub(crate) fn build_root(key: &str) -> Option<PathBuf> {
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let parent = std::env::temp_dir().join("HangarCodexBuild");
    // Only normal, local drive paths qualify. Never resolve a network path.
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        let drive = parent.ancestors().last()?;
        let root: Vec<u16> = drive.to_str()?.encode_utf16().chain(Some(0)).collect();
        if unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
            return None;
        }
    }
    if !parent.is_absolute()
        || !matches!(parent.components().next(),
         Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
    {
        return None;
    }
    Some(parent.join(key))
}

pub(crate) fn guidance(key: &str) -> String {
    build_root(key).map(|dir|format!(
         "\nFor disposable Rust checks only, use CARGO_TARGET_DIR={} if writable. This private target can be recycled on chat close. Never put source, installed programs, final builds or shared files there. Respect project instructions and sandbox restrictions.",dir.display()
     )).unwrap_or_default()
}

pub(crate) fn ordinary(p: &Path) -> Result<fs::Metadata, String> {
    let m = fs::symlink_metadata(p).map_err(|_| "Cannot inspect every path. Keep this folder.")?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) != 0 {
            return Err("Linked or cloud-managed content. Keep this folder.".into());
        }
    }
    if m.is_symlink() || !(m.is_dir() || m.is_file()) || crate::bin::path_len(p) >= 240 {
        return Err("Link, special file or long path. Keep this folder.".into());
    }
    Ok(m)
}

fn scan(p: &Path, r: &mut Review, hash: &mut Sha256) -> Result<(), String> {
    for a in p.ancestors().skip(1).collect::<Vec<_>>().into_iter().rev() {
        if !a
            .try_exists()
            .map_err(|_| "Cannot check the build location.")?
        {
            return Ok(());
        }
        ordinary(a)?;
    }
    if !p
        .try_exists()
        .map_err(|_| "Cannot check the build folder.")?
    {
        return Ok(());
    }
    if !ordinary(p)?.is_dir() {
        return Err("Build path is not a folder.".into());
    }
    let tag = p.join("CACHEDIR.TAG");
    if !ordinary(&tag)?.is_file()
        || fs::metadata(&tag).map_err(|_| "Missing cache tag")?.len() > 4096
        || !fs::read(&tag)
            .map_err(|_| "Cannot read cache tag")?
            .starts_with(b"Signature: 8a477f597d28d172789f06886806bc55")
    {
        return Err("No valid Cargo cache tag. Kept for review.".into());
    }
    let mut stack = vec![p.to_owned()];
    let mut seen = 0;
    while let Some(dir) = stack.pop() {
        let mut paths = Vec::new();
        for e in fs::read_dir(&dir).map_err(|_| "Cannot inspect this entire folder.")? {
            seen += 1;
            if seen > 150_000 {
                return Err("Too many items to verify safely.".into());
            }
            paths.push(e.map_err(|_| "Unreadable entry.")?.path());
        }
        paths.sort();
        for f in paths {
            let m = ordinary(&f)?;
            let name = f
                .file_name()
                .and_then(|x| x.to_str())
                .ok_or("Unreadable name.")?;
            if name == ".cargo-lock" {
                let file = fs::File::open(&f).map_err(|_| "Cannot check the Cargo build lock.")?;
                file.try_lock()
                    .map_err(|_| "A build may still be running. Keep this folder.")?;
            }
            if dir == p {
                match (name, m.is_dir()) {
                    ("debug" | "release" | "tmp", true)
                    | ("CACHEDIR.TAG" | ".rustc_info.json", false) => {}
                    _ => return Err("Unexpected item at the build root. Kept for review.".into()),
                }
                r.top.push(name.into());
            }
            if matches!(
                name.to_ascii_lowercase().as_str(),
                ".git" | ".env" | "cargo.toml" | "package.json" | ".hg" | ".svn" | ".ssh"
            ) {
                return Err("Project or private files found. Kept for review.".into());
            }
            let t = m
                .modified()
                .map_err(|_| "No modification time.")?
                .duration_since(UNIX_EPOCH)
                .map_err(|_| "Invalid modification time.")?;
            hash.update(format!(
                "{:?}:{}:{}:{}\n",
                f,
                m.is_dir(),
                m.len(),
                t.as_nanos()
            ));
            if m.is_dir() {
                stack.push(f)
            } else {
                r.files += 1;
                r.bytes = r.bytes.saturating_add(m.len())
            }
        }
    }
    Ok(())
}

pub(crate) fn preview(id: &str, key: &str, version: &str, terminals: bool) -> Review {
    let mut r = Review {
        version: version.into(),
        terminals,
        notes: crate::wipe::notes_dir().display().to_string(),
        ..Default::default()
    };
    let mut hash = Sha256::new();
    hash.update(format!("{id}\0{key}\0{version}\0{terminals}"));
    if let Some(p) = build_root(key) {
        hash.update(format!("{:?}", p));
        r.path = p.display().to_string();
        if let Err(reason) = scan(&p, &mut r, &mut hash) {
            r.blocked = reason;
            r.files = 0;
            r.bytes = 0;
            r.top.clear();
        }
    }
    hash.update(&r.blocked);
    r.fingerprint = format!("{:x}", hash.finalize());
    r
}

pub(crate) fn validate(r: &Review, expected: &str, recycle: bool) -> Result<(), String> {
    if expected != r.fingerprint {
        return Err("The chat or its files changed. Review again.".into());
    }
    if recycle && (r.files == 0 || !r.blocked.is_empty() || r.path.is_empty()) {
        return Err("No verified build to recycle.".into());
    }
    Ok(())
}

pub(crate) fn ensure_idle(busy: bool) -> Result<(), String> {
    if busy {
        Err("Wait for Codex to finish or stop the reply first.".into())
    } else {
        Ok(())
    }
}

pub(crate) fn receipt(
    id: &str,
    name: &str,
    cwd: &str,
    note: &str,
    generated: Option<&str>,
    stamp: crate::wipe::CloseStamp,
    r: &Review,
    recycle: bool,
) -> Result<String, String> {
    if note.chars().count() > 3000 {
        return Err("Shorten the note to 3,000 characters.".into());
    }
    let plan = if recycle {
        format!("Approved for recycling: {} files ({} bytes) in {}. Check the closing result for completion.",r.files,r.bytes,r.path)
    } else {
        "Build files kept.".into()
    };
    if generated.is_none() && note.trim().is_empty() {
        return Err("Write a note before closing.".into());
    }
    let body = [generated.unwrap_or(""), note.trim(), &plan].into_iter()
        .filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n\n");
    crate::wipe::codex_note(id, name, cwd, &body, generated.is_some(), Some(stamp))
}

#[cfg(windows)]
fn recycle_only(p: &Path) -> Result<(), String> {
    use windows::{
        core::HSTRING,
        Win32::{System::Com::*, UI::Shell::*},
    };
    let path = HSTRING::from(p.as_os_str());
    // A dedicated STA. Never fall back to unlinking or request a permanent delete.
    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        let result = (|| -> windows::core::Result<bool> {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            op.SetOperationFlags(
                FOF_NO_UI | FOFX_RECYCLEONDELETE | FOF_ALLOWUNDO | FOF_WANTNUKEWARNING,
            )?;
            let item: IShellItem = SHCreateItemFromParsingName(&path, None)?;
            op.DeleteItem(&item, None)?;
            op.PerformOperations()?;
            Ok(!op.GetAnyOperationsAborted()?.as_bool())
        })();
        CoUninitialize();
        match result {
            Ok(true) => Ok(()),
            _ => Err(
                "Windows did not confirm recycling. Check the folder and Recycle Bin.".to_string(),
            ),
        }
    })
    .join()
    .map_err(|_| "Recycle operation was interrupted.")?
}

#[cfg(not(windows))]
fn recycle_only(_: &Path) -> Result<(), String> {
    Err("Build recycling requires Windows.".into())
}

pub(crate) fn check_transcript(path: &Path) -> Result<u64, String> {
    for parent in path.ancestors().skip(1).collect::<Vec<_>>().into_iter().rev() {
        ordinary(parent)?;
    }
    let meta = ordinary(path)?;
    if !meta.is_file() { return Err("Expected a regular transcript.".into()); }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
        let f = fs::File::open(path).map_err(|_| "Cannot open transcript.")?;
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 || info.nNumberOfLinks != 1 {
            return Err("Cannot verify a single transcript file.".into());
        }
    }
    Ok(meta.len())
}

pub(crate) fn recycle_transcript(path: &Path) -> Result<(), String> {
    let bytes = check_transcript(path)?;
    let available = crate::bin::room(path)?.ok_or("Cannot confirm Recycle Bin capacity.")?;
    crate::bin::fits(crate::bin::Measured { bytes, longest: crate::bin::path_len(path) }, Some(available))?;
    recycle_only(path)?;
    if path.try_exists().unwrap_or(true) { return Err("Transcript recycling was not confirmed.".into()); }
    crate::chat_search::tidy_soon();
    Ok(())
}

pub(crate) fn recycle_checked(r: &Review, rescan: impl FnOnce() -> Review) -> Result<(), String> {
    validate(r, &r.fingerprint, true)?;
    let p = Path::new(&r.path);
    let room = crate::bin::room(p)?.ok_or("Recycle Bin capacity is unknown. Keep this folder.")?;
    crate::bin::fits(
        crate::bin::Measured {
            bytes: r.bytes,
            longest: 0,
        },
        Some(room),
    )?;
    validate(&rescan(), &r.fingerprint, true)?;
    recycle_only(p)?;
    if p.try_exists().unwrap_or(true) {
        return Err("Recycling not confirmed. Check the build folder.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn close_excludes_other_operations_on_the_same_chat() {
        assert!(ensure_idle(true).is_err());
        assert!(ensure_idle(false).is_ok());
        let one = reserve("one").unwrap();
        assert!(reserve("one").is_err());
        assert!(reserve("two").is_ok());
        drop(one);
        assert!(reserve("one").is_ok());
    }

    #[test]
    fn reviews_real_paths_without_recycling() {
        let path =
            std::env::temp_dir().join(format!("review-test-{:016x}", getrandom::u64().unwrap()));
        fs::create_dir(&path).unwrap();
        let check = || {
            let mut hash = Sha256::new();
            let mut r = Review::default();
            scan(&path, &mut r, &mut hash)?;
            r.fingerprint = format!("{:x}", hash.finalize());
            Ok::<_, String>(r)
        };
        assert!(check().is_err());
        fs::write(
            path.join("CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55",
        )
        .unwrap();
        let debug = path.join("debug");
        fs::create_dir(&debug).unwrap();
        let before = check().unwrap();
        fs::write(debug.join("output.obj"), "pretend build").unwrap();
        let after = check().unwrap();
        assert_ne!(after.fingerprint, before.fingerprint);
        assert_eq!(after.files, 2);
        let guard = fs::File::create(debug.join(".cargo-lock")).unwrap();
        guard.lock().unwrap();
        assert!(check().is_err());
        drop(guard);
        assert!(check().is_ok());
        fs::write(debug.join("Cargo.toml"), "project").unwrap();
        assert!(check().is_err());
        assert!(debug.join("output.obj").is_file());
    }

    #[test]
    fn rejects_paths_and_unowned_builds() {
        for key in ["", "..", "/file", "bad", "0000000000000000000000000000000/"] {
            assert!(build_root(key).is_none())
        }
        let plan = preview("chat", "", "v1", false);
        assert!(validate(&plan, &plan.fingerprint, false).is_ok());
        assert!(validate(&plan, &plan.fingerprint, true).is_err());
        assert!(validate(&plan, &preview("other", "", "v1", false).fingerprint, false).is_err());
        assert!(validate(&plan, &preview("chat", "", "v2", false).fingerprint, false).is_err());
        assert!(validate(&plan, &preview("chat", "", "v1", true).fingerprint, false).is_err());
    }
    #[test]
    fn rejects_blocked_files_even_if_selected() {
        let mut r = Review {
            files: 2,
            path: "example".into(),
            fingerprint: "original".into(),
            ..Default::default()
        };
        assert!(validate(&r, "changed", true).is_err());
        assert!(validate(&r, "original", true).is_ok());
        r.blocked = "unsafe".into();
        assert!(validate(&r, "original", true).is_err());
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct Approval {
    pub fingerprint: String,
    pub note: String,
    pub typed: bool,
    pub recycle: bool,
    pub terminals: bool,
}

// Per chat, so an unrelated conversation need not wait for a disk check.
static RESERVED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);
pub(crate) struct Guard(String);
impl Drop for Guard {
    fn drop(&mut self) {
        RESERVED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}
pub(crate) fn reserved(id: &str) -> bool {
    RESERVED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(id)
}
pub(crate) fn reserve(id: &str) -> Result<Guard, String> {
    if !RESERVED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id.into())
    {
        return Err("Another operation is using this chat. Try again when it finishes.".into());
    }
    Ok(Guard(id.into()))
}

#[tauri::command]
pub(crate) async fn codex_close_plan(app: tauri::AppHandle, id: String) -> Result<Review, String> {
    tauri::async_runtime::spawn_blocking(move || crate::chats::codex_chat::review_chat(&app, &id))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn codex_close_apply(
    app: tauri::AppHandle,
    id: String,
    approval: Approval,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::chats::codex_chat::finish_chat(&app, &id, approval)
    })
    .await
    .map_err(|e| e.to_string())?
}
