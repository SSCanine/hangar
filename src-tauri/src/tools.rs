//! Status checks, start, stop and focus for tools in the registry.

use crate::procs;
use crate::registry::{self, Tool};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::Manager;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

#[derive(Serialize, Clone)]
pub struct ToolStatus {
    pub id: String,
    pub running: bool,
    /// How the check was done: http | tcp | process | none
    pub via: &'static str,
    pub ms: u64,
    /// You stopped it a moment ago, so its going down is no news.
    pub stopped_by_you: bool,
}

/// When you last stopped each tool, here or on the phone. "" = a program ended in Processes, which
/// can be any tool's.
static STOPPED: std::sync::Mutex<Vec<(String, Instant)>> = std::sync::Mutex::new(Vec::new());
/// A tool only counts as down after 12 s without an answer, and some take a while to end.
const JUST_STOPPED: Duration = Duration::from_secs(60);

pub(crate) fn note_stop(id: &str) {
    let mut all = STOPPED.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(other, at)| other != id && at.elapsed() < JUST_STOPPED);
    all.push((id.to_string(), Instant::now()));
}

fn just_stopped(id: &str) -> bool {
    let all = STOPPED.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().any(|(other, at)| (other == id || other.is_empty()) && at.elapsed() < JUST_STOPPED)
}

fn host_of(tool: &Tool) -> String {
    tool.url
        .as_deref()
        .and_then(|u| u.split("://").nth(1))
        .and_then(|rest| rest.split(['/', ':']).next())
        .filter(|h| !h.is_empty())
        .unwrap_or("127.0.0.1")
        .to_string()
}

async fn tcp_open(host: &str, port: u16) -> bool {
    let hosts: Vec<String> = if host == "localhost" {
        vec!["127.0.0.1".into(), "[::1]".into()]
    } else {
        vec![host.to_string()]
    };
    for h in hosts {
        let fut = tokio::net::TcpStream::connect(format!("{h}:{port}"));
        if let Ok(Ok(_)) = tokio::time::timeout(Duration::from_millis(600), fut).await {
            return true;
        }
    }
    false
}

async fn check(client: &reqwest::Client, tool: &Tool, procs_snapshot: &[procs::Proc]) -> ToolStatus {
    let t0 = Instant::now();
    let (running, via) = if let Some(port) = tool.port {
        let host = host_of(tool);
        match &tool.health {
            Some(path) if !path.is_empty() => {
                let url = format!("http://{host}:{port}{path}");
                let ok = client.get(&url).send().await.map(|r| r.status().as_u16() < 500).unwrap_or(false);
                (ok, "http")
            }
            _ => (tcp_open(&host, port).await, "tcp"),
        }
    } else if let Some(exe) = &tool.exe {
        (!procs::pids_for_exe_in(procs_snapshot, exe).is_empty(), "process")
    } else {
        (false, "none")
    };
    ToolStatus { id: tool.id.clone(), running, via, ms: t0.elapsed().as_millis() as u64, stopped_by_you: just_stopped(&tool.id) }
}

/// One HTTP client for every status poll. The Tools page polls about 70 tools every 5 s;
/// building a client per poll opened a fresh socket per tool per poll (about half of all
/// socket binds on the PC, task #385). A shared client keeps one idle connection per tool
/// alive between polls, for the tools whose servers allow keep-alive.
fn status_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_millis(1500))
            .no_proxy()
            // Polls are 5 s apart; keep idle sockets well past that.
            .pool_idle_timeout(Duration::from_secs(60))
            .pool_max_idle_per_host(1)
            .build()
            .unwrap_or_default()
    })
}

#[tauri::command]
pub async fn status_all() -> Result<Vec<ToolStatus>, String> {
    let reg = registry::load()?;
    let client = status_client();
    let snapshot = tokio::task::spawn_blocking(procs::list).await.map_err(|e| e.to_string())?;
    let checks = reg.tools.iter().map(|t| check(client, t, &snapshot));
    Ok(futures_util::future::join_all(checks).await)
}

pub(crate) fn log_dir(app: &tauri::AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("hangar"))
        .join("logs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// One argument of the `cmd /c start` line. cmd acts on `& | < > ( ) ^` and splits on spaces
/// outside quotes, so those are quoted. A `"` can't be put inside a quoted cmd argument,
/// a line break ends the command, and `%NAME%` is expanded even inside quotes, so those are
/// refused instead of being run as a second command or passed on changed. (The tool list's own
/// `%NAME%` parts are filled in before this; see `registry::expand`.)
fn quote(arg: &str) -> Result<String, String> {
    if arg.contains(['"', '%', '\r', '\n']) {
        return Err(format!("A minimized start can't pass {arg:?} through cmd (it has a \", a % or a line break)"));
    }
    if arg.is_empty() || arg.contains([' ', '\t', '&', '|', '<', '>', '(', ')', '^']) {
        Ok(format!("\"{arg}\""))
    } else {
        Ok(arg.to_string())
    }
}

#[cfg(windows)]
fn spawn_with_breakaway(mut build: impl FnMut() -> Command, flags: u32) -> std::io::Result<()> {
    // Breaking away from a job keeps the tool alive if whatever launched Hangar
    // closes its job. Some jobs forbid it, so fall back without the flag.
    match build().creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB).spawn() {
        Ok(_) => Ok(()),
        Err(_) => build().creation_flags(flags).spawn().map(|_| ()),
    }
}

#[cfg(not(windows))]
fn spawn_with_breakaway(mut build: impl FnMut() -> Command, _flags: u32) -> std::io::Result<()> {
    build().spawn().map(|_| ())
}

/// Starts a tool, writing hidden tools' output to `<logs>/<id>.log`.
pub fn start_tool_in(logs: &Path, tool: &Tool) -> Result<(), String> {
    let _ = std::fs::create_dir_all(logs);
    let log_path = logs.join(format!("{}.log", tool.id));

    let (cmd, cwd, window): (Vec<String>, Option<String>, String) = match (&tool.start, &tool.exe) {
        (Some(s), _) => (s.cmd.clone(), s.cwd.clone(), s.window.clone()),
        (None, Some(exe)) => {
            let dir = Path::new(exe).parent().map(|p| p.display().to_string());
            (vec![exe.clone()], dir, "detached".into())
        }
        (None, None) => return Err(format!("{} has no start command", tool.name)),
    };
    if cmd.is_empty() {
        return Err(format!("{} has an empty start command", tool.name));
    }
    if let Some(dir) = &cwd {
        if !Path::new(dir).is_dir() {
            return Err(format!("Start folder not found: {dir}"));
        }
    }
    let strip = tool.env_strip_claude;
    let extra_env = tool.start.as_ref().map(|s| s.env.clone()).unwrap_or_default();

    let base = |program: &str| {
        let mut c = Command::new(program);
        if let Some(dir) = &cwd {
            c.current_dir(dir);
        }
        if strip {
            for (k, _) in std::env::vars() {
                let up = k.to_uppercase();
                if up.starts_with("CLAUDE") || up == "ANTHROPIC_API_KEY" {
                    c.env_remove(k);
                }
            }
        }
        for (k, v) in &extra_env {
            if k == "PATH_PREPEND" {
                let path = std::env::var("PATH").unwrap_or_default();
                c.env("PATH", format!("{v};{path}"));
            } else {
                c.env(k, v);
            }
        }
        c
    };

    let result = match window.as_str() {
        "console" => spawn_with_breakaway(
            || {
                let mut c = base(&cmd[0]);
                c.args(&cmd[1..]);
                c
            },
            CREATE_NEW_CONSOLE | CREATE_NEW_PROCESS_GROUP,
        ),
        "minimized" => {
            let line = cmd.iter().map(|a| quote(a)).collect::<Result<Vec<_>, _>>()?.join(" ");
            spawn_with_breakaway(
                || {
                    let mut c = base("cmd.exe");
                    #[cfg(windows)]
                    c.raw_arg(format!("/c start \"\" /min {line}"));
                    c
                },
                CREATE_NO_WINDOW,
            )
        }
        "detached" => spawn_with_breakaway(
            || {
                let mut c = base(&cmd[0]);
                c.args(&cmd[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                c
            },
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
        ),
        _ => {
            let log = std::fs::File::create(&log_path).map_err(|e| e.to_string())?;
            let log2 = log.try_clone().map_err(|e| e.to_string())?;
            let mut slot = Some((log, log2));
            spawn_with_breakaway(
                || {
                    let mut c = base(&cmd[0]);
                    c.args(&cmd[1..]).stdin(Stdio::null());
                    match slot.take() {
                        Some((a, b)) => {
                            c.stdout(a).stderr(b);
                        }
                        None => {
                            // Retry path: reopen the log in append mode.
                            if let Ok(f) = std::fs::OpenOptions::new().append(true).open(&log_path) {
                                if let Ok(f2) = f.try_clone() {
                                    c.stdout(f).stderr(f2);
                                }
                            }
                        }
                    }
                    c
                },
                CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
            )
        }
    };
    result.map_err(|e| format!("Couldn't start {}: {e}", tool.name))
}

#[tauri::command]
pub async fn tool_start(app: tauri::AppHandle, id: String) -> Result<(), String> {
    start_by_id(&log_dir(&app), &id).await
}

/// How long a `restart_stuck` tool's app may run with its port closed (it may still be
/// starting) before Turn on treats it as stuck and restarts it.
const STUCK_GRACE: Duration = Duration::from_secs(8);
const STUCK_POLL: Duration = Duration::from_millis(500);

#[derive(Debug, PartialEq)]
enum StartPlan {
    AlreadyUp,
    Start,
    /// The app runs (these pids) but its port never came up: kill it, then start.
    Restart(Vec<u32>),
}

/// The exe a tool is started with (first word of its start command, else `exe`).
fn start_exe(tool: &Tool) -> Option<String> {
    tool.start
        .as_ref()
        .and_then(|s| s.cmd.first().cloned())
        .or_else(|| tool.exe.clone())
}

/// Polls `open` until it says true or `grace` runs out.
async fn port_comes_up<F, Fut>(mut open: F, grace: Duration, poll: Duration) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = Instant::now() + grace;
    loop {
        if open().await {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(poll).await;
    }
}

/// Decides what Turn on does. `app_pids` = running processes of the tool's start exe.
async fn plan_start<F, Fut>(tool: &Tool, app_pids: Vec<u32>, mut open: F, grace: Duration, poll: Duration) -> StartPlan
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    if tool.port.is_none() {
        return StartPlan::Start;
    }
    if open().await {
        return StartPlan::AlreadyUp;
    }
    if !tool.restart_stuck || app_pids.is_empty() {
        return StartPlan::Start;
    }
    if port_comes_up(open, grace, poll).await {
        StartPlan::AlreadyUp
    } else {
        StartPlan::Restart(app_pids)
    }
}

/// How long after Hangar starts a tool that has no port another start of it is skipped. With no
/// port to watch, a second Turn on (a double click, the phone and the desktop together, Focus
/// while it opens) would open a second copy.
const PORTLESS_GRACE: Duration = Duration::from_secs(15);

/// When Hangar last started each tool that has no port.
static STARTS: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Whether a start of a tool with no port goes ahead: not while its `exe` runs, nor while a
/// copy Hangar started under `grace` ago may still be opening (otherwise `now` is recorded).
fn portless_should_start(starts: &mut HashMap<String, Instant>, id: &str, exe_running: bool, now: Instant, grace: Duration) -> bool {
    if exe_running || starts.get(id).is_some_and(|at| now.saturating_duration_since(*at) < grace) {
        return false;
    }
    starts.insert(id.to_string(), now);
    true
}

fn kill_trees(pids: &[u32]) {
    for pid in pids {
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/T", "/F"]);
        #[cfg(windows)]
        c.creation_flags(CREATE_NO_WINDOW);
        let _ = c.output();
    }
}

pub async fn start_by_id(logs: &Path, id: &str) -> Result<(), String> {
    let tool = registry::find(id)?;
    let app_pids = match (tool.restart_stuck, start_exe(&tool)) {
        (true, Some(exe)) => tokio::task::spawn_blocking(move || procs::pids_for_exe_in(&procs::list(), &exe))
            .await
            .map_err(|e| e.to_string())?,
        _ => Vec::new(),
    };
    let host = host_of(&tool);
    let port = tool.port.unwrap_or(0);
    match plan_start(&tool, app_pids, || tcp_open(&host, port), STUCK_GRACE, STUCK_POLL).await {
        StartPlan::AlreadyUp => Ok(()),
        StartPlan::Start if tool.port.is_none() => {
            let running = match tool.exe.clone() {
                Some(exe) => !tokio::task::spawn_blocking(move || procs::pids_for_exe_in(&procs::list(), &exe))
                    .await
                    .map_err(|e| e.to_string())?
                    .is_empty(),
                None => false,
            };
            let starts = || STARTS.lock().unwrap_or_else(|e| e.into_inner());
            if !portless_should_start(&mut starts(), &tool.id, running, Instant::now(), PORTLESS_GRACE) {
                return Ok(());
            }
            start_tool_in(logs, &tool).inspect_err(|_| {
                starts().remove(&tool.id); // a start that failed holds nothing up
            })
        }
        StartPlan::Start => start_tool_in(logs, &tool),
        StartPlan::Restart(pids) => {
            tokio::task::spawn_blocking(move || kill_trees(&pids)).await.map_err(|e| e.to_string())?;
            tokio::time::sleep(Duration::from_millis(1500)).await; // let the old app let go of its tray icon and files
            start_tool_in(logs, &tool)
        }
    }
}

/// How long the next tool waits for the one before it to answer.
const AUTOSTART_TURN: Duration = Duration::from_secs(20);

/// Starts the tools with "Start with Hangar" on, in the background and one after another. One that
/// runs already is left alone, also when its page doesn't answer yet.
pub fn autostart(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // A tool list that can't be read is shown in the window.
        let Ok(Ok(reg)) = tokio::task::spawn_blocking(registry::load).await else { return };
        let tools = registry::autostarts(&reg);
        if !tools.is_empty() {
            autostart_in(&log_dir(&app), tools, AUTOSTART_TURN).await;
        }
    });
}

async fn is_up(tool: &Tool, with_program: bool) -> bool {
    let procs = tokio::task::spawn_blocking(procs::list).await.unwrap_or_default();
    check(status_client(), tool, &procs).await.running
        || (with_program && tool.exe.as_ref().is_some_and(|exe| !procs::pids_for_exe_in(&procs, exe).is_empty()))
}

async fn autostart_in(logs: &Path, tools: Vec<Tool>, turn: Duration) {
    for mut tool in tools {
        // Restarting an app that looks stuck is for a click: at sign-in it may just be slow.
        if tool.restart_stuck && tool.exe.is_none() {
            tool.exe = start_exe(&tool);
        }
        if is_up(&tool, true).await {
            continue;
        }
        if let Err(e) = start_tool_in(logs, &tool) {
            // Shown by the tool's "Show log".
            if let Some(path) = log_file(logs, &tool.id) {
                let _ = std::fs::write(path, format!("Hangar could not start this tool when it opened.\n{e}\n"));
            }
            continue;
        }
        if tool.port.is_none() {
            STARTS.lock().unwrap_or_else(|e| e.into_inner()).insert(tool.id.clone(), Instant::now());
        }
        let until = Instant::now() + turn;
        while !is_up(&tool, false).await && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

fn listening_pids(port: u16) -> Vec<u32> {
    let mut c = Command::new("netstat");
    c.args(["-ano"]);
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    let Ok(out) = c.output() else { return Vec::new() };
    parse_netstat(&String::from_utf8_lossy(&out.stdout), port)
}

fn parse_netstat(text: &str, port: u16) -> Vec<u32> {
    let suffix = format!(":{port}");
    let mut pids: Vec<u32> = text
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() == 5 && f[0] == "TCP" && f[3] == "LISTENING" && f[1].ends_with(&suffix))
                .then(|| f[4].parse().ok())
                .flatten()
        })
        .filter(|&p: &u32| p > 4 && p != std::process::id())
        .collect();
    pids.sort();
    pids.dedup();
    pids
}

/// Why Stop needs a yes first, or `None`. Stop kills whatever listens on the port, so a
/// tool that shares its port with one marked not safe to stop asks too: the listener may
/// be that other tool. A port-mate with the same start command in the same folder is the same server
/// ("npm run dev" in two folders is two).
pub(crate) fn stop_needs_yes(tool: &Tool, all: &[Tool]) -> Option<String> {
    if !tool.stoppable {
        return Some(format!("{} is marked as not safe to stop from Hangar", tool.name));
    }
    let port = tool.port?;
    let folder = |s: &crate::registry::StartSpec| s.cwd.as_deref().unwrap_or("").replace('\\', "/").trim_end_matches('/').to_lowercase();
    let same_server = |t: &Tool| matches!((&t.start, &tool.start), (Some(a), Some(b)) if a.cmd == b.cmd && folder(a) == folder(b));
    all.iter()
        .find(|t| t.id != tool.id && t.port == Some(port) && !t.stoppable && !same_server(t))
        .map(|t| format!("{} shares port {port} with {}, which is marked as not safe to stop", tool.name, t.name))
}

/// The listeners Stop may kill. Never Windows' own processes (`monitor::refusal`):
/// a port in the list can be held by something that isn't the tool at all.
fn stop_targets(pids: &[u32], procs: &[procs::Proc]) -> Result<Vec<u32>, String> {
    for pid in pids {
        if let Some(p) = procs.iter().find(|p| p.pid == *pid) {
            if let Some(why) = crate::monitor::refusal(&p.name) {
                return Err(format!("{} holds that port and {why}", p.name));
            }
        }
    }
    Ok(pids.to_vec())
}

/// Whether the tool's page is on this PC (no `url`, or one on 127.0.0.1, localhost or ::1).
fn on_this_pc(tool: &Tool) -> bool {
    let Some(url) = tool.url.as_deref() else { return true };
    reqwest::Url::parse(url).map_or(true, |u| matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")))
}

/// Stops whatever listens on the tool's port. Tools marked not safe to stop (or sharing
/// their port with one) need `confirmed` (the UI asks first and shows the tool's note).
#[tauri::command]
pub async fn tool_stop(id: String, confirmed: Option<bool>) -> Result<u32, String> {
    let reg = registry::load()?;
    let tool = reg.tools.iter().find(|t| t.id == id).cloned().ok_or_else(|| format!("No tool with id '{id}' in the tool list"))?;
    if let Some(why) = stop_needs_yes(&tool, &reg.tools) {
        if !confirmed.unwrap_or(false) {
            return Err(why);
        }
    }
    let port = tool.port.ok_or_else(|| format!("{} has no port to stop", tool.name))?;
    if !on_this_pc(&tool) {
        // Its port number on this PC belongs to something else.
        return Err(format!("{} runs on another machine; Hangar only stops tools on this PC", tool.name));
    }
    // Every tool on that port goes down with it.
    reg.tools.iter().filter(|t| t.port == Some(port)).for_each(|t| note_stop(&t.id));
    tokio::task::spawn_blocking(move || {
        let pids = stop_targets(&listening_pids(port), &procs::list())?;
        kill_trees(&pids);
        Ok(pids.len() as u32)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Brings a desktop app's window to the front, starting it first if it isn't running.
/// Returns "focused" or "started".
#[tauri::command]
pub async fn tool_focus(app: tauri::AppHandle, id: String) -> Result<&'static str, String> {
    let tool = registry::find(&id)?;
    let exe = tool.exe.clone().ok_or_else(|| format!("{} has no exe to focus", tool.name))?;
    let pids = tokio::task::spawn_blocking(move || procs::pids_for_exe_in(&procs::list(), &exe))
        .await
        .map_err(|e| e.to_string())?;
    if !pids.is_empty() && procs::focus(&pids) {
        return Ok("focused");
    }
    if !pids.is_empty() {
        return Ok("focused"); // running but windowless (tray); nothing more to do
    }
    // Through `start_by_id`, so two quick Focus clicks (or Focus and Turn on) open one copy.
    start_by_id(&log_dir(&app), &id).await?;
    Ok("started")
}

/// The page token for tools that need one (see `token_file`).
#[tauri::command]
pub fn tool_token(id: String) -> Result<Option<String>, String> {
    let tool = registry::find(&id)?;
    let Some(file) = tool.token_file else { return Ok(None) };
    let text = std::fs::read_to_string(&file).map_err(|e| format!("Couldn't read {file}: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(v["token"].as_str().map(String::from))
}

/// `<logs>/<id>.log`, for a tool id only (letters, digits, `-`, `_`), so the
/// name can never climb out of the logs folder (`..\..\x` is refused).
fn log_file(logs: &Path, id: &str) -> Option<PathBuf> {
    let ok = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then(|| logs.join(format!("{id}.log")))
}

/// The last `max` bytes of a file, from the first whole line in them (all of it when smaller).
/// A hidden tool's log grows until its next start, and `tool_log` runs on the UI thread.
fn read_tail(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    let start = f.metadata()?.len().saturating_sub(max);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    f.take(max).read_to_end(&mut buf)?;
    if start > 0 {
        let cut = buf.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
        buf.drain(..cut);
    }
    Ok(buf)
}

/// Enough for the 300 lines shown, even long ones.
const LOG_TAIL: u64 = 512 * 1024;

#[tauri::command]
pub fn tool_log(app: tauri::AppHandle, id: String) -> Result<String, String> {
    let path = log_file(&log_dir(&app), &id).ok_or_else(|| "Not a tool id".to_string())?;
    let text = read_tail(&path, LOG_TAIL).map_err(|_| "Hangar hasn't started this tool yet, so there's no log".to_string())?;
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().collect();
    Ok(lines[lines.len().saturating_sub(300)..].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netstat_parse_picks_listeners_on_exact_port() {
        let text = "  TCP    127.0.0.1:5050    0.0.0.0:0    LISTENING    1234\n\
                    \x20 TCP    127.0.0.1:50500   0.0.0.0:0    LISTENING    999\n\
                    \x20 TCP    [::1]:5050        [::]:0       LISTENING    1234\n\
                    \x20 TCP    127.0.0.1:50000   127.0.0.1:5050 ESTABLISHED 77\n";
        assert_eq!(parse_netstat(text, 5050), vec![1234]);
    }

    fn on_port(id: &str, port: u16, stoppable: bool, cmd: Option<&str>) -> Tool {
        let mut v = serde_json::json!({ "id": id, "name": id, "theme": "ai", "kind": "service", "port": port, "stoppable": stoppable });
        if let Some(c) = cmd {
            v["start"] = serde_json::json!({ "cmd": [c] });
        }
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn stop_asks_when_a_port_mate_is_not_safe_to_stop() {
        // Two tools on one port, the other one marked not safe to stop (it has no start command).
        let page = on_port("page", 8090, true, Some("page.exe"));
        let engine = on_port("engine", 8090, false, None);
        let all = vec![page.clone(), engine.clone()];
        assert!(stop_needs_yes(&page, &all).unwrap().contains("engine"));
        assert!(stop_needs_yes(&engine, &all).unwrap().contains("not safe to stop"));
        // Same start command on the same port = the same server: no extra question.
        let one = on_port("one", 8100, true, Some("server.exe"));
        let two = on_port("two", 8100, false, Some("server.exe"));
        assert_eq!(stop_needs_yes(&one, &[one.clone(), two]), None);
        // The same command in another folder is another server.
        let dev = |id: &str, stoppable, cwd: &str| {
            let mut t = on_port(id, 8100, stoppable, Some("npm"));
            t.start.as_mut().unwrap().cwd = Some(cwd.into());
            t
        };
        let site = dev("site", true, "C:\\work\\site");
        assert!(stop_needs_yes(&site, &[site.clone(), dev("engine", false, "C:\\work\\engine")]).unwrap().contains("engine"));
        assert_eq!(stop_needs_yes(&site, &[site.clone(), dev("again", false, "c:/work/site/")]), None);
        // A port of its own: nothing to ask.
        let solo = on_port("solo", 8110, true, Some("python.exe"));
        assert_eq!(stop_needs_yes(&solo, &[solo.clone(), page, engine]), None);
    }

    #[test]
    fn a_stop_of_yours_is_remembered_for_that_tool() {
        assert!(!just_stopped("stop-test-a"));
        note_stop("stop-test-a");
        assert!(just_stopped("stop-test-a"));
        assert!(!just_stopped("stop-test-b"));
    }

    #[test]
    fn stop_only_for_tools_on_this_pc() {
        let tool = |url: &str| -> Tool {
            serde_json::from_value(serde_json::json!({ "id": "a", "name": "A", "theme": "ai", "kind": "web", "port": 8120, "url": url })).unwrap()
        };
        assert!(on_this_pc(&tool("http://127.0.0.1:8120/")));
        assert!(on_this_pc(&tool("http://localhost:8120/x")));
        assert!(on_this_pc(&tool("http://[::1]:8120/")));
        assert!(!on_this_pc(&tool("http://192.0.2.10:8120/")));
        assert!(!on_this_pc(&tool("http://server.example.com:8120/")));
        assert!(on_this_pc(&on_port("svc", 1, true, None)), "no url: a local service");
    }

    #[test]
    fn stop_never_kills_windows_processes() {
        let procs = vec![
            procs::Proc { pid: 900, name: "svchost.exe".into() },
            procs::Proc { pid: 1234, name: "python.exe".into() },
        ];
        assert_eq!(stop_targets(&[1234], &procs), Ok(vec![1234]));
        assert!(stop_targets(&[1234, 900], &procs).unwrap_err().contains("svchost.exe"));
        // A pid that is already gone is left to taskkill (it fails harmlessly).
        assert_eq!(stop_targets(&[77], &procs), Ok(vec![77]));
    }

    #[test]
    fn minimized_line_quotes_cmd_operators_and_refuses_what_cmd_would_change() {
        assert_eq!(quote(r"C:\Program Files\nodejs\npm.cmd").unwrap(), r#""C:\Program Files\nodejs\npm.cmd""#);
        assert_eq!(quote("--port").unwrap(), "--port");
        assert_eq!(quote("").unwrap(), r#""""#);
        // Pipes and redirects would run or write something else if left bare.
        for op in ["a|calc", "a>out.txt", "a<in.txt", "a&b", "x^y", "(x)"] {
            assert_eq!(quote(op).unwrap(), format!("\"{op}\""), "{op}");
        }
        for bad in ["say \"hi\"", "%TEMP%\\x", "50%", "a\nb", "a\rb"] {
            assert!(quote(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn log_tail_reads_only_the_end_from_a_whole_line() {
        let path = std::env::temp_dir().join(format!("hangar-log-tail-{}.log", std::process::id()));
        let text: String = (0..10_000).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&path, &text).unwrap();
        let tail = String::from_utf8(read_tail(&path, 100).unwrap()).unwrap();
        let whole = String::from_utf8(read_tail(&path, 1 << 20).unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(tail.len() <= 100 && tail.starts_with("line ") && tail.ends_with("line 9999\n"), "{tail}");
        assert!(text.ends_with(&tail));
        assert_eq!(whole, text, "a small log comes back whole");
        assert!(read_tail(&path, 100).is_err(), "no log yet");
    }

    #[test]
    fn portless_tool_starts_once_per_grace_and_never_over_a_running_copy() {
        let mut starts = HashMap::new();
        let t0 = Instant::now();
        let g = Duration::from_secs(15);
        // Already running: no second copy, and no claim recorded.
        assert!(!portless_should_start(&mut starts, "app", true, t0, g));
        assert!(starts.is_empty());
        // First start goes ahead; a second one moments later (double click, phone) does not.
        assert!(portless_should_start(&mut starts, "app", false, t0, g));
        assert!(!portless_should_start(&mut starts, "app", false, t0 + Duration::from_secs(2), g));
        // Another tool is not held up, and after the grace the same tool can start again.
        assert!(portless_should_start(&mut starts, "other", false, t0 + Duration::from_secs(2), g));
        assert!(portless_should_start(&mut starts, "app", false, t0 + g, g));
    }

    #[test]
    fn log_file_stays_in_the_logs_folder() {
        let logs = Path::new("logs");
        assert_eq!(log_file(logs, "hangar-stt"), Some(logs.join("hangar-stt.log")));
        assert_eq!(log_file(logs, "my_tool2"), Some(logs.join("my_tool2.log")));
        for bad in ["", "..", "../x", r"..\..\Windows\x", "a/b", "C:x", "a.b", "a b", &"a".repeat(65)] {
            assert_eq!(log_file(logs, bad), None, "{bad}");
        }
    }

    #[tokio::test]
    async fn tools_start_with_hangar_one_by_one_and_never_twice() {
        let dir = std::env::temp_dir().join(format!("hangar-autostart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let running = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up = running.local_addr().unwrap().port();
        let down = 1; // nothing listens there
        let tool = |id: &str, port: u16, cwd: &Path| -> Tool {
            serde_json::from_value(serde_json::json!({"id":id,"name":id,"theme":"ai","kind":"service","port":port,"autostart":true,
                "start":{"cmd":["cmd.exe", "/c", format!("echo {id}>{id}.txt")],"cwd":cwd}}))
            .unwrap()
        };
        let tools = vec![tool("running", up, &dir), tool("first", down, &dir), tool("broken", down, &dir.join("gone")), tool("second", down, &dir)];
        let (began, turn) = (Instant::now(), Duration::from_millis(300));
        autostart_in(&dir, tools, turn).await;
        assert!(began.elapsed() >= turn * 2, "each start gets its turn");
        assert!(std::fs::read_to_string(dir.join("broken.log")).unwrap().contains("Start folder not found"));
        let ran = |id: &str| dir.join(format!("{id}.txt")).exists();
        let end = Instant::now() + Duration::from_secs(30);
        while !(ran("first") && ran("second")) {
            assert!(Instant::now() < end, "a tool did not start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!ran("running"), "it ran already");
        // The commands may still be closing their files.
        for _ in 0..40 {
            if std::fs::remove_dir_all(&dir).is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[test]
    fn host_defaults_to_loopback() {
        let t: Tool = serde_json::from_str(r#"{"id":"a","name":"A","theme":"ai","kind":"web","url":"http://localhost:7000/x"}"#).unwrap();
        assert_eq!(host_of(&t), "localhost");
        let t: Tool = serde_json::from_str(r#"{"id":"a","name":"A","theme":"ai","kind":"service","port":1}"#).unwrap();
        assert_eq!(host_of(&t), "127.0.0.1");
    }

    fn svc(restart_stuck: bool) -> Tool {
        let mut t: Tool = serde_json::from_str(
            r#"{"id":"ollama","name":"Ollama","theme":"ai","kind":"service","port":11434,
                "start":{"cmd":["C:\\Ollama\\ollama app.exe"]}}"#,
        )
        .unwrap();
        t.restart_stuck = restart_stuck;
        t
    }

    const G: Duration = Duration::from_millis(60);
    const P: Duration = Duration::from_millis(5);

    #[test]
    fn start_exe_is_first_word_of_start_command() {
        assert_eq!(start_exe(&svc(true)).as_deref(), Some("C:\\Ollama\\ollama app.exe"));
    }

    #[test]
    fn restart_stuck_round_trips_and_defaults_off() {
        let t: Tool = serde_json::from_str(r#"{"id":"a","name":"A","theme":"ai","kind":"service","restart_stuck":true}"#).unwrap();
        assert!(t.restart_stuck);
        assert!(serde_json::to_string(&t).unwrap().contains("\"restart_stuck\":true"));
        let t: Tool = serde_json::from_str(r#"{"id":"a","name":"A","theme":"ai","kind":"service"}"#).unwrap();
        assert!(!t.restart_stuck);
        assert!(!serde_json::to_string(&t).unwrap().contains("restart_stuck"));
    }

    #[tokio::test]
    async fn status_polls_reuse_one_connection_per_tool() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;

        // A tiny keep-alive HTTP server that counts how many sockets were opened to it.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepts = Arc::new(AtomicU32::new(0));
        let seen = accepts.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else { break };
                seen.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    loop {
                        if sock.readable().await.is_err() {
                            break;
                        }
                        match sock.try_read(&mut buf) {
                            Ok(0) => break,
                            Ok(_) => {}
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                            Err(_) => break,
                        }
                        let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: keep-alive\r\n\r\nok";
                        if sock.writable().await.is_err() || sock.try_write(ok).is_err() {
                            break;
                        }
                    }
                });
            }
        });

        let tool: Tool = serde_json::from_str(&format!(
            r#"{{"id":"a","name":"A","theme":"ai","kind":"service","port":{port},"health":"/health"}}"#
        ))
        .unwrap();
        assert!(std::ptr::eq(status_client(), status_client()), "one shared client");
        for _ in 0..3 {
            let st = check(status_client(), &tool, &[]).await;
            assert!(st.running);
            assert_eq!(st.via, "http");
        }
        assert_eq!(accepts.load(Ordering::SeqCst), 1, "three polls, one socket");
    }

    #[tokio::test]
    async fn port_up_means_nothing_to_do() {
        let plan = plan_start(&svc(true), vec![42], || async { true }, G, P).await;
        assert_eq!(plan, StartPlan::AlreadyUp);
    }

    #[tokio::test]
    async fn app_not_running_just_starts() {
        let plan = plan_start(&svc(true), vec![], || async { false }, G, P).await;
        assert_eq!(plan, StartPlan::Start);
    }

    #[tokio::test]
    async fn without_the_flag_a_running_app_is_left_alone() {
        let plan = plan_start(&svc(false), vec![42], || async { false }, G, P).await;
        assert_eq!(plan, StartPlan::Start);
    }

    #[tokio::test]
    async fn dead_port_after_grace_restarts_the_app() {
        let t0 = Instant::now();
        let plan = plan_start(&svc(true), vec![42, 43], || async { false }, G, P).await;
        assert_eq!(plan, StartPlan::Restart(vec![42, 43]));
        assert!(t0.elapsed() >= G, "waited the grace period first");
    }

    #[tokio::test]
    async fn port_coming_up_during_grace_is_not_stuck() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let calls = AtomicU32::new(0);
        // Closed for the first check and two polls, then the server answers.
        let plan = plan_start(&svc(true), vec![42], || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            async move { n >= 3 }
        }, G, P)
        .await;
        assert_eq!(plan, StartPlan::AlreadyUp);
        assert!(calls.load(Ordering::SeqCst) >= 4);
    }
}
