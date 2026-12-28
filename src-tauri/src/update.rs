//! Check for updates: Hangar updates itself from GitHub. It fetches `origin/main`, lists the new
//! changes, then fast-forwards the folder, runs `npm install` when the packages changed, and
//! builds a new hangar.exe. Restart swaps to the new build.
//!
//! Only a git clone can update this way. Nothing local is thrown away: uncommitted edits stop the
//! update, other branches are kept, and a `main` that has its own commits is never overwritten.
//! While the build runs, the running hangar.exe is renamed to hangar.prev.exe (Windows allows
//! renaming a running program) so the build can write the new one; a failed build renames it back.

use serde::Serialize;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;

const BRANCH: &str = "main";
const LOG_LINES: usize = 12;

#[derive(Serialize, Clone, Default)]
pub struct UpdateState {
    /// idle | checking | ready (updates found) | current | updating | built (restart to finish) | failed
    pub stage: String,
    pub message: String,
    /// The new changes, newest first: "abc1234 Subject".
    pub changes: Vec<String>,
    /// The last lines of the running step's output.
    pub log: Vec<String>,
    /// The step running now, e.g. "Building Hangar (several minutes)".
    pub step: String,
    /// A chat asked for this update and the owner said yes: restart by itself once it is built and
    /// no chat is working (src/components/ChatRequests.tsx).
    pub restart: bool,
    /// The chat that asked, to open again after the restart.
    pub return_to: String,
}

static STATE: Mutex<Option<UpdateState>> = Mutex::new(None);

fn set(f: impl FnOnce(&mut UpdateState)) {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(|| UpdateState { stage: "idle".into(), ..Default::default() });
    f(s);
}

fn get() -> UpdateState {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or(UpdateState { stage: "idle".into(), ..Default::default() })
}

/// Starts a check or an install unless one is running: only one ever works in Hangar's folder.
fn claim(stage: &str) -> bool {
    let mut free = false;
    set(|s| {
        free = !matches!(s.stage.as_str(), "checking" | "updating");
        if free {
            s.stage = stage.into();
            s.message.clear();
            s.step.clear();
            s.log.clear();
            s.restart = false;
        }
    });
    free
}

fn failed(message: String) {
    set(|s| {
        s.stage = "failed".into();
        s.message = message;
        s.restart = false;
    });
}

const BUSY: &str = "Hangar is already checking for updates or installing one. See Settings > Updates.";

fn cmd(program: &str, args: &[&str], dir: &Path) -> Command {
    // npm is npm.cmd on Windows: run it through cmd.
    let mut c = if cfg!(windows) && program == "npm" {
        let mut c = Command::new("cmd");
        c.arg("/C").arg("npm");
        c
    } else {
        Command::new(program)
    };
    c.args(args).current_dir(dir).stdin(Stdio::null());
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// Runs git and returns its trimmed output, or its error text.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = cmd("git", args, dir).output().map_err(|e| format!("Couldn't run git ({e}). Is Git installed?"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { format!("git {} failed", args.join(" ")) } else { err })
    }
}

/// The git clone Hangar runs from.
fn repo() -> Result<PathBuf, String> {
    let home = crate::registry::hangar_home();
    if !home.join(".git").exists() {
        return Err("This copy of Hangar wasn't installed with git, so it can't update itself. Clone it from GitHub to get updates.".into());
    }
    Ok(home)
}

/// Commits on origin/main that this folder's main doesn't have yet, newest first.
fn new_changes(dir: &Path) -> Result<Vec<String>, String> {
    let base = if git(dir, &["rev-parse", "--verify", "--quiet", BRANCH]).is_ok() { BRANCH.to_string() } else { "HEAD".to_string() };
    let log = git(dir, &["log", "--format=%h %s", &format!("{base}..origin/{BRANCH}")])?;
    Ok(log.lines().map(str::to_string).filter(|l| !l.is_empty()).collect())
}

fn check_blocking() -> Result<(), String> {
    let dir = repo()?;
    git(&dir, &["fetch", "--quiet", "origin", BRANCH]).map_err(|e| format!("Couldn't reach GitHub: {e}"))?;
    let changes = new_changes(&dir)?;
    set(|s| {
        if changes.is_empty() {
            s.stage = "current".into();
            s.message = "Hangar is up to date.".into();
        } else {
            s.stage = "ready".into();
            s.message = format!("{} new change{} on GitHub.", changes.len(), if changes.len() == 1 { "" } else { "s" });
        }
        s.changes = changes;
        s.log.clear();
    });
    Ok(())
}

/// Runs a long step, keeping its last output lines in the state for the Settings card.
fn run_logged(step: &str, mut c: Command) -> Result<(), String> {
    set(|s| {
        s.step = step.into();
        s.log.clear();
    });
    let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{step}: couldn't start ({e})"))?;
    let err = child.stderr.take();
    let errs = std::thread::spawn(move || {
        if let Some(e) = err {
            for line in BufReader::new(e).lines().map_while(Result::ok) {
                push_log(&line);
            }
        }
    });
    if let Some(o) = child.stdout.take() {
        for line in BufReader::new(o).lines().map_while(Result::ok) {
            push_log(&line);
        }
    }
    let _ = errs.join();
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{step} failed. The last lines of its output are below."))
    }
}

fn push_log(line: &str) {
    let line = line.trim_end();
    if line.is_empty() {
        return;
    }
    set(|s| {
        s.log.push(line.chars().take(300).collect());
        let n = s.log.len();
        if n > LOG_LINES {
            s.log.drain(..n - LOG_LINES);
        }
    });
}

/// The release exe and, while a build runs, where the running one is parked.
fn exe_paths(dir: &Path) -> (PathBuf, PathBuf) {
    let rel = dir.join("src-tauri").join("target").join("release");
    (rel.join("hangar.exe"), rel.join("hangar.prev.exe"))
}

/// Moves the running hangar.exe aside so the build can write a new one. Returns true if it did.
fn park_running_exe(dir: &Path) -> Result<bool, String> {
    let (exe, prev) = exe_paths(dir);
    let running = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
    let is_running = exe.canonicalize().ok().is_some_and(|e| Some(e) == running);
    if !is_running {
        return Ok(false);
    }
    if prev.exists() {
        // An older parked build: to the Recycle Bin, never a permanent delete.
        trash::delete(&prev).map_err(|e| format!("Couldn't clear the previous build ({e}). Close any other Hangar and try again."))?;
    }
    std::fs::rename(&exe, &prev).map_err(|e| format!("Couldn't move the running Hangar aside ({e})."))?;
    Ok(true)
}

fn unpark(dir: &Path) {
    let (exe, prev) = exe_paths(dir);
    if !exe.exists() && prev.exists() {
        let _ = std::fs::rename(&prev, &exe);
    }
}

/// Fast-forwards the folder to origin/main. Returns (before, after) commits.
fn pull(dir: &Path) -> Result<(String, String), String> {
    let dir = dir.to_path_buf();
    set(|s| s.step = "Getting the changes from GitHub".into());
    git(&dir, &["fetch", "--quiet", "origin", BRANCH]).map_err(|e| format!("Couldn't reach GitHub: {e}"))?;

    // Uncommitted edits to Hangar's own files would be at risk: stop instead.
    let dirty = git(&dir, &["status", "--porcelain", "--untracked-files=no"])?;
    if !dirty.is_empty() {
        let files: Vec<&str> = dirty.lines().take(5).collect();
        return Err(format!(
            "Hangar's folder has changes that aren't committed, so it won't update over them:\n{}\nCommit or undo them, then try again.",
            files.join("\n")
        ));
    }
    // Get onto main. Other branches stay as they are.
    let branch = git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if branch != BRANCH {
        if git(&dir, &["rev-parse", "--verify", "--quiet", BRANCH]).is_ok() {
            git(&dir, &["checkout", "--quiet", BRANCH])?;
        } else {
            git(&dir, &["checkout", "--quiet", "-b", BRANCH, &format!("origin/{BRANCH}")])?;
        }
    }
    let before = git(&dir, &["rev-parse", "HEAD"])?;
    git(&dir, &["merge", "--ff-only", "--quiet", &format!("origin/{BRANCH}")]).map_err(|_| {
        "This PC's main branch has its own commits that aren't on GitHub, so Hangar won't overwrite it. Ask for help merging them.".to_string()
    })?;
    let after = git(&dir, &["rev-parse", "HEAD"])?;
    Ok((before, after))
}

fn update_blocking() -> Result<(), String> {
    let dir = repo()?;
    let (before, after) = pull(&dir)?;

    // New packages only when the package files changed.
    let changed = git(&dir, &["diff", "--name-only", &before, &after])?;
    if changed.lines().any(|f| f == "package.json" || f == "package-lock.json") || !dir.join("node_modules").exists() {
        run_logged("Installing packages", cmd("npm", &["install", "--no-audit", "--no-fund"], &dir))?;
    }

    let parked = park_running_exe(&dir)?;
    let built = run_logged("Building Hangar (this takes a few minutes)", cmd("npm", &["run", "tauri", "build", "--", "--no-bundle"], &dir));
    if let Err(e) = built {
        if parked {
            unpark(&dir);
        }
        return Err(e);
    }
    if !exe_paths(&dir).0.is_file() {
        if parked {
            unpark(&dir);
        }
        return Err("The build finished but no hangar.exe came out of it.".into());
    }
    Ok(())
}

/// Looks for new changes on GitHub (nothing is changed on this PC).
#[tauri::command]
pub async fn update_check() -> Result<UpdateState, String> {
    if !claim("checking") {
        return Ok(get());
    }
    let r = tauri::async_runtime::spawn_blocking(check_blocking).await.map_err(|e| e.to_string())?;
    if let Err(e) = r {
        failed(e);
    }
    Ok(get())
}

/// For a chat's request (chat_requests.rs): the changes waiting, or None when there is nothing to
/// do. An update that is already built is worth asking for too: only the restart is left.
pub(crate) fn look() -> Result<Option<Vec<String>>, String> {
    if get().stage == "built" {
        return Ok(Some(vec![]));
    }
    if !claim("checking") {
        return Err(BUSY.into());
    }
    if let Err(e) = check_blocking() {
        failed(e.clone());
        return Err(e);
    }
    let s = get();
    Ok((s.stage == "ready").then_some(s.changes))
}

/// The owner approved a chat's request: install, then restart once no chat is working.
pub(crate) fn install_then_restart(chat: &str) -> Result<(), String> {
    if get().stage != "built" && !claim("updating") {
        return Err(BUSY.into());
    }
    let mut build = false;
    set(|s| {
        s.restart = true;
        s.return_to = chat.into();
        build = s.stage == "updating";
    });
    if build {
        spawn_install();
    }
    Ok(())
}

/// "Not now" on the restart: the update stays built.
#[tauri::command]
pub fn update_restart_cancel() {
    set(|s| s.restart = false);
}

/// Pulls the changes and builds the new Hangar in the background. Follow it with `update_status`.
#[tauri::command]
pub fn update_install() -> UpdateState {
    if claim("updating") {
        spawn_install();
    }
    get()
}

fn spawn_install() {
    std::thread::spawn(|| {
        let r = update_blocking();
        set(|s| {
            s.step.clear();
            match r {
                Ok(()) => {
                    s.stage = "built".into();
                    s.message = "The update is built. Restart Hangar to use it.".into();
                    s.changes.clear();
                }
                Err(e) => {
                    s.stage = "failed".into();
                    s.message = e;
                    s.restart = false;
                }
            }
        });
    });
}

#[tauri::command]
pub fn update_status() -> UpdateState {
    get()
}

/// Closes Hangar and starts the new build a moment later (only one Hangar can run at a time).
/// With `when_idle` it refuses while a Codex chat is working, because closing Hangar ends its turn.
#[tauri::command]
pub fn update_restart(app: tauri::AppHandle, when_idle: Option<bool>) -> Result<(), String> {
    if when_idle == Some(true) && crate::chats::codex_working() > 0 {
        return Err("A Codex chat is working.".into());
    }
    let dir = repo()?;
    let exe = exe_paths(&dir).0;
    if !exe.is_file() {
        return Err("There's no new build to start.".into());
    }
    let script = format!("Start-Sleep -Seconds 2; Start-Process -FilePath '{}' -WorkingDirectory '{}'", exe.display().to_string().replace('\'', "''"), exe.parent().unwrap_or(&dir).display().to_string().replace('\'', "''"));
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script]);
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    c.spawn().map_err(|e| format!("Couldn't restart Hangar ({e}). Close it and open it again."))?;
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The state is one for the whole program: tests that change it take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn run(dir: &Path, args: &[&str]) {
        let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// A clone two commits behind, parked on a side branch with its own commit (as a friend's PC
    /// was): the update lands on main and keeps the side branch.
    #[test]
    fn pull_brings_main_up_to_date_and_keeps_other_branches() {
        let src = crate::registry::hangar_home();
        if !src.join(".git").exists() {
            return;
        }
        let d = std::env::temp_dir().join(format!("hangar-update-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        run(&std::env::temp_dir(), &["clone", "--quiet", "--no-checkout", &src.display().to_string(), &d.display().to_string()]);
        let head = git(&d, &["rev-parse", "origin/main"]).unwrap();
        // The PC is two commits behind main.
        run(&d, &["checkout", "--quiet", "-B", "main", &format!("{head}~2")]);
        run(&d, &["checkout", "--quiet", "-b", "side"]);
        run(&d, &["-c", "user.name=t", "-c", "user.email=", "commit", "--quiet", "--allow-empty", "-m", "local fix"]);
        let side = git(&d, &["rev-parse", "side"]).unwrap();
        // pull() fetches from the clone's origin: this repo, whose main is the same commit.
        // Two steps back can be more than two commits, when main has merges.
        let behind = git(&d, &["rev-list", "--count", "main..origin/main"]).unwrap();
        assert_eq!(new_changes(&d).unwrap().len().to_string(), behind);
        let (_, after) = pull(&d).unwrap();
        assert_eq!(after, head);
        assert_eq!(git(&d, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap(), "main");
        assert_eq!(git(&d, &["rev-parse", "side"]).unwrap(), side, "the side branch is kept");
        assert!(new_changes(&d).unwrap().is_empty());
        let _ = trash::delete(&d);
    }

    #[test]
    fn only_one_check_or_install_at_a_time() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        assert!(claim("checking"));
        assert!(!claim("updating") && look().is_err() && install_then_restart("").is_err());
        assert!(!get().restart, "a refused update never restarts Hangar later");
        failed("x".into());
        assert!(claim("updating"));
        failed("x".into());
    }

    #[test]
    fn the_log_keeps_only_the_last_lines() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        for i in 0..40 {
            push_log(&format!("line {i}"));
        }
        let log = get().log;
        assert_eq!(log.len(), LOG_LINES);
        assert_eq!(log.last().map(String::as_str), Some("line 39"));
    }

    #[test]
    fn a_folder_without_git_is_not_a_repo_to_update() {
        let d = std::env::temp_dir().join("hangar-update-test-not-a-repo");
        std::fs::create_dir_all(&d).unwrap();
        assert!(git(&d, &["rev-parse", "--show-toplevel"]).map_or(true, |top| !d.starts_with(top)));
    }
}
