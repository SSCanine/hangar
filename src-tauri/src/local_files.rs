//! Files and folders on this PC named in an assistant's reply (src/components/PathChip.tsx): says
//! what a path points at, and opens it or shows it in Explorer. Only full drive paths count. A
//! network path (`\\server\share`) is refused, because only looking one up already signs this PC
//! in to that server, and a reply can hold text from anywhere.

use std::path::Path;

/// `C:\...` or `C:/...`, with nothing Windows doesn't allow in a file name. A second colon would
/// name a hidden stream of the file.
fn valid_path(p: &str) -> bool {
    let b = p.as_bytes();
    p.len() <= 4096
        && b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && matches!(b[2], b'\\' | b'/')
        && !p[2..].chars().any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PathKind {
    File,
    Dir,
    Missing,
    /// Not a full drive path: never looked up.
    Invalid,
}

fn path_kind(path: &str) -> PathKind {
    if !valid_path(path) {
        return PathKind::Invalid;
    }
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => PathKind::Dir,
        Ok(_) => PathKind::File,
        Err(_) => PathKind::Missing,
    }
}

/// Files a reply may open in their default app: documents, pages, pictures, sound and video. Never
/// programs or scripts. Keep in step with OPENABLE in src/lib/localPaths.ts.
const OPENABLE: &[&str] = &[
    "html", "htm", "md", "markdown", "txt", "log", "pdf", "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "mp4", "webm", "mov", "mp3", "wav", "flac", "ogg", "m4a",
];

fn openable(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| OPENABLE.iter().any(|o| o.eq_ignore_ascii_case(e)))
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    /// Explorer: the file selected in its folder, or the folder itself.
    Show,
    /// The file opens in its default app.
    Open,
}

fn action(path: &str, open_file: bool) -> Result<Action, String> {
    match path_kind(path) {
        PathKind::Invalid => Err("Not a full path on this PC".into()),
        PathKind::Missing => Err(format!("Not found: {path}")),
        PathKind::File if open_file && openable(path) => Ok(Action::Open),
        PathKind::File if open_file => Err("Hangar only opens documents, pages, pictures, sound and video from a chat. Use Show in Explorer.".into()),
        _ => Ok(Action::Show),
    }
}

/// File, folder or missing, for each path. Runs off the UI thread: a sleeping drive can take seconds.
#[tauri::command]
pub async fn local_paths_info(paths: Vec<String>) -> Result<Vec<PathKind>, String> {
    tauri::async_runtime::spawn_blocking(move || paths.iter().take(500).map(|p| path_kind(p)).collect())
        .await
        .map_err(|e| e.to_string())
}

/// Shows a path in Explorer, or with `open_file` opens the file itself.
#[tauri::command]
pub async fn reveal_local(path: String, open_file: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        // Explorer only takes backslashes.
        let path = path.replace('/', "\\");
        match action(&path, open_file)? {
            Action::Show => crate::system::open_folder(path),
            Action::Open => tauri_plugin_opener::open_path(&path, None::<&str>).map_err(|e| e.to_string()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_full_drive_paths_are_looked_up() {
        for ok in [r"C:\a b\c, d's & [e].txt", "D:/work/x", "C:\\"] {
            assert!(valid_path(ok), "{ok}");
        }
        for no in ["", "C:", "C:x", r"relative\x", r"\\server\share\x", "//server/share", r"\\?\C:\x", r"\\.\pipe\x", "C:\\a\nb", "C:\\a.txt:hidden", "C:\\a\" /select", "https://example.com", "é:\\x"] {
            assert_eq!(path_kind(no), PathKind::Invalid, "{no}");
        }
    }

    #[test]
    fn documents_open_and_programs_only_show_in_explorer() {
        let d = std::env::temp_dir().join(format!("hangar-files-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for f in ["notes & stuff.md", "run.bat", "page.md.exe"] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        let s = |name: &str| d.join(name).to_string_lossy().into_owned();
        assert_eq!(path_kind(&s("notes & stuff.md")), PathKind::File);
        assert_eq!(path_kind(&s("")), PathKind::Dir);
        assert_eq!(action(&s("notes & stuff.md"), true), Ok(Action::Open));
        assert_eq!(action(&s("notes & stuff.md"), false), Ok(Action::Show));
        assert_eq!(action(&s(""), true), Ok(Action::Show));
        for f in ["run.bat", "page.md.exe"] {
            assert!(action(&s(f), true).is_err(), "{f} never runs");
            assert_eq!(action(&s(f), false), Ok(Action::Show));
        }
        assert!(action(&s("gone.md"), false).unwrap_err().starts_with("Not found"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
