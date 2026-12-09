//! Close & wipe a Claude session: end the session (which also drops its link to claude.ai and
//! the phone app), close the processes only it was using (`judge` decides; anything another
//! chat, app or tool still uses stays open), then archive it and wipe it like Done & wipe
//! (wipe.rs: a short note kept, the rest to the Recycle Bin).
//!
//! A session's processes are found two ways: everything under the session's own process,
//! and anything carrying `CLAUDE_CODE_SESSION_ID=<session>` in its environment. Claude Code
//! sets that for every command it runs and children inherit it, so a dev server whose
//! launching shell exited long ago is still found. Hangar itself, whatever launched it and
//! whatever it launched are never touched (a session that started Hangar passed its id on).

use crate::{chats, monitor};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const SID_VAR: &str = "CLAUDE_CODE_SESSION_ID=";

#[derive(Clone, Debug)]
struct P {
    pid: u32,
    ppid: Option<u32>,
    name: String,
    /// Start time (s since epoch): with the pid, it tells a process from a later one that reused its pid.
    start: u64,
    cmd: String,
    mem: u64,
    sid: Option<String>,
}

fn snapshot() -> Vec<P> {
    let mut sys = System::new();
    let kind = ProcessRefreshKind::nothing().with_memory().with_cmd(UpdateKind::Always).with_environ(UpdateKind::Always);
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    sys.processes()
        .iter()
        .filter(|(pid, _)| pid.as_u32() > 4)
        .map(|(pid, p)| P {
            pid: pid.as_u32(),
            ppid: p.parent().map(|x| x.as_u32()),
            name: p.name().to_string_lossy().into_owned(),
            start: p.start_time(),
            cmd: p
                .cmd()
                .iter()
                .map(|a| {
                    let a = a.to_string_lossy();
                    if a.contains(' ') { format!("\"{a}\"") } else { a.into_owned() }
                })
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(300)
                .collect(),
            mem: p.memory() / (1024 * 1024),
            sid: p.environ().iter().find_map(|e| e.to_str()?.strip_prefix(SID_VAR).map(String::from)),
        })
        .collect()
}

fn is_claude(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "claude.exe" | "claude")
}

/// Every process below `root`. A child must have started after its parent, so a pid Windows
/// handed to something new after the real parent exited doesn't drag in strangers.
fn descendants(procs: &[P], root: u32) -> HashSet<u32> {
    let by_pid: HashMap<u32, &P> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in procs {
        if let Some(pp) = p.ppid {
            if by_pid.get(&pp).is_none_or(|parent| parent.start <= p.start) {
                kids.entry(pp).or_default().push(p.pid);
            }
        }
    }
    let mut out = HashSet::new();
    let mut todo = vec![root];
    while let Some(pid) = todo.pop() {
        for &k in kids.get(&pid).into_iter().flatten() {
            if out.insert(k) {
                todo.push(k);
            }
        }
    }
    out
}

fn ancestors(procs: &[P], pid: u32) -> HashSet<u32> {
    let by_pid: HashMap<u32, &P> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut out = HashSet::new();
    let mut cur = by_pid.get(&pid).copied();
    while let Some(p) = cur {
        let Some(parent) = p.ppid.and_then(|pp| by_pid.get(&pp).copied()) else { break };
        if parent.start > p.start || !out.insert(parent.pid) {
            break;
        }
        cur = Some(parent);
    }
    out
}

/// The session's processes, each with how it was found: "child" (below the session's own
/// process) or "env" (carries the session id). Never the session process itself, never Hangar
/// (`me`), its children or its parents. Other Claude processes only count when they run below
/// this session: the Claude Code daemon can carry the id of whichever session started it.
fn pick(procs: &[P], sid: &str, worker: Option<u32>, me: u32) -> Vec<(u32, &'static str)> {
    let mut hangar = descendants(procs, me);
    hangar.extend(ancestors(procs, me));
    hangar.insert(me);
    let under = worker.map(|w| descendants(procs, w)).unwrap_or_default();
    procs
        .iter()
        .filter(|p| Some(p.pid) != worker && !hangar.contains(&p.pid))
        .filter_map(|p| {
            if under.contains(&p.pid) {
                Some((p.pid, "child"))
            } else if p.sid.as_deref() == Some(sid) && !is_claude(&p.name) {
                Some((p.pid, "env"))
            } else {
                None
            }
        })
        .collect()
}

#[derive(Serialize)]
pub struct SessionProc {
    pid: u32,
    name: String,
    cmd: String,
    ports: Vec<u16>,
    mem: u64,
    /// "child" (runs under the session) or "env" (started by it; its parent is gone).
    via: &'static str,
    /// Why Hangar won't kill it (part of Windows), if so.
    refused: Option<String>,
    /// A desktop app you likely use yourself (a session that ran `code .` passed its id on to
    /// VS Code).
    yours: bool,
    /// Hangar's own call: close it with the session, or leave it running.
    close: bool,
    /// Why, in plain words ("only this chat used it", "Chat X uses it too").
    why: String,
}

// ---------- Deciding what to close ----------
//
// You may run many chats at once, so Close decides on its own instead of showing a checklist.
// A process this session started is closed unless something says it is not only this
// session's: it is part of Windows, it is one of your own desktop apps, it runs
// under another live chat, it serves a port that one of Hangar's tools uses, or something outside
// this session (another chat, a browser tab, Hangar) has a live connection to its port. A
// launcher whose child stays open stays open with it.

/// TCP state from one `netstat -ano -p TCP`: who listens where, and who is connected to which
/// port on this PC.
#[derive(Default, Debug)]
struct Net {
    listen: HashMap<u32, Vec<u16>>,
    /// (pid that opened the connection, port on this PC it connects to).
    conns: Vec<(u32, u16)>,
}

fn host_port(addr: &str) -> Option<(&str, u16)> {
    let (host, port) = addr.rsplit_once(':')?;
    Some((host, port.parse().ok()?))
}

fn parse_netstat(text: &str) -> Net {
    let mut net = Net::default();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() != 5 || f[0] != "TCP" {
            continue;
        }
        let Ok(pid) = f[4].parse::<u32>() else { continue };
        let (Some((lhost, lport)), Some((rhost, rport))) = (host_port(f[1]), host_port(f[2])) else { continue };
        match f[3] {
            "LISTENING" => {
                let v = net.listen.entry(pid).or_default();
                if !v.contains(&lport) {
                    v.push(lport);
                }
            }
            // A connection to a port on this same PC (loopback, or this PC's own address).
            "ESTABLISHED" if rhost.starts_with("127.") || rhost == "[::1]" || rhost == lhost => net.conns.push((pid, rport)),
            _ => {}
        }
    }
    net
}

fn netstat() -> Net {
    let mut c = std::process::Command::new("netstat");
    c.args(["-ano", "-p", "TCP"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.output().map(|o| parse_netstat(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

/// Another chat that is running now: its name and its own Claude process.
#[derive(Clone, Debug)]
struct OtherChat {
    name: String,
    worker: u32,
}

fn other_chats(session_id: &str) -> Vec<OtherChat> {
    chats::agents_json(false)
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a["sessionId"].as_str() != Some(session_id))
        .filter_map(|a| {
            let worker = a["pid"].as_u64()? as u32;
            let name = a["name"].as_str().filter(|s| !s.trim().is_empty()).or(a["id"].as_str()).unwrap_or("another chat");
            Some(OtherChat { name: name.chars().take(40).collect(), worker })
        })
        .collect()
}

/// Ports that belong to tools in Hangar's Tools list, with the tool's name.
fn tool_ports() -> HashMap<u16, String> {
    crate::registry::load().map(|r| r.tools.into_iter().filter_map(|t| Some((t.port?, t.name))).collect()).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
struct Verdict {
    close: bool,
    why: String,
}

fn keep(why: impl Into<String>) -> Verdict {
    Verdict { close: false, why: why.into() }
}

/// Hangar's call for each process the session started (`cands`, from `pick`).
fn judge(procs: &[P], cands: &[(u32, &'static str)], net: &Net, others: &[OtherChat], tools: &HashMap<u16, String>) -> HashMap<u32, Verdict> {
    let by_pid: HashMap<u32, &P> = procs.iter().map(|p| (p.pid, p)).collect();
    let mine: HashSet<u32> = cands.iter().map(|c| c.0).collect();
    // Every process under another running chat, with that chat's name.
    let mut theirs: HashMap<u32, &str> = HashMap::new();
    for o in others {
        theirs.insert(o.worker, &o.name);
        for d in descendants(procs, o.worker) {
            theirs.entry(d).or_insert(&o.name);
        }
    }
    let name_of = |pid: u32| by_pid.get(&pid).map(|p| p.name.clone()).unwrap_or_else(|| format!("process {pid}"));
    let mut out: HashMap<u32, Verdict> = HashMap::new();
    for &(pid, _) in cands {
        let Some(p) = by_pid.get(&pid) else { continue };
        let ports = net.listen.get(&pid).cloned().unwrap_or_default();
        let v = if let Some(w) = monitor::refusal(&p.name) {
            keep(format!("{} {w}", p.name))
        } else if likely_yours(&p.name) {
            keep("one of your own apps; close it yourself when you're done with it")
        } else if let Some(chat) = theirs.get(&pid) {
            keep(format!("runs under \"{chat}\", which is still open"))
        } else if let Some((port, tool)) = ports.iter().find_map(|port| tools.get(port).map(|t| (port, t))) {
            keep(format!("serves :{port}, the {tool} tool in Hangar's Tools list"))
        } else if let Some((port, user)) = ports.iter().find_map(|port| {
            net.conns
                .iter()
                .find(|(c, p2)| p2 == port && *c != pid && !mine.contains(c))
                .map(|(c, _)| (port, theirs.get(c).map(|chat| format!("\"{chat}\"")).unwrap_or_else(|| name_of(*c))))
        }) {
            keep(format!("{user} is still using it on :{port}"))
        } else if ports.is_empty() {
            Verdict { close: true, why: "only this chat used it".into() }
        } else {
            Verdict { close: true, why: format!("only this chat used it (:{})", ports.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", :")) }
        };
        out.insert(pid, v);
    }
    // A launcher stays open while anything it runs stays open.
    loop {
        let staying: Vec<u32> = out.iter().filter(|(_, v)| !v.close).map(|(p, _)| *p).collect();
        let mut changed = false;
        for pid in staying {
            for up in ancestors(procs, pid) {
                if let Some(v) = out.get_mut(&up) {
                    if v.close {
                        *v = keep(format!("runs {}, which stays open", name_of(pid)));
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    out
}

/// Apps that inherit a session's id when it opens them, but are yours to close.
fn likely_yours(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    const APPS: [&str; 12] = [
        "code.exe", "cursor.exe", "windowsterminal.exe", "wt.exe", "chrome.exe", "msedge.exe", "firefox.exe", "obs64.exe",
        "discord.exe", "telegram.exe", "notepad.exe", "notepad++.exe",
    ];
    APPS.contains(&n.as_str())
}

#[derive(Serialize)]
pub struct SessionProcs {
    running: bool,
    /// background | interactive ("" when it isn't running).
    kind: String,
    /// The session's own Claude process.
    worker: Option<u32>,
    procs: Vec<SessionProc>,
}

fn rows(procs: &[P], picked: &[(u32, &'static str)], net: &Net, verdicts: &HashMap<u32, Verdict>) -> Vec<SessionProc> {
    let ports = &net.listen;
    let by_pid: HashMap<u32, &P> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut out: Vec<SessionProc> = picked
        .iter()
        .filter_map(|(pid, via)| {
            let p = by_pid.get(pid)?;
            Some(SessionProc {
                pid: *pid,
                name: p.name.clone(),
                cmd: p.cmd.clone(),
                ports: ports.get(pid).cloned().unwrap_or_default(),
                mem: p.mem,
                via,
                refused: monitor::refusal(&p.name).map(|w| format!("{} {w}", p.name)),
                yours: likely_yours(&p.name),
                close: verdicts.get(pid).is_some_and(|v| v.close),
                why: verdicts.get(pid).map(|v| v.why.clone()).unwrap_or_default(),
            })
        })
        .collect();
    // What closes first, then servers (they hold ports), then the biggest.
    out.sort_by(|a, b| b.close.cmp(&a.close).then(a.ports.is_empty().cmp(&b.ports.is_empty())).then(b.mem.cmp(&a.mem)));
    out
}

fn check(id: &str, session_id: &str) -> Result<(), String> {
    if !chats::valid(session_id) || (!id.is_empty() && !chats::valid(id)) {
        return Err("Not a session id".into());
    }
    Ok(())
}

/// What closing a session would end: whether it runs, and every process it started.
#[tauri::command]
pub async fn chats_procs(session_id: String) -> Result<SessionProcs, String> {
    tauri::async_runtime::spawn_blocking(move || {
        check("", &session_id)?;
        let live = chats::live_entry(&session_id)?;
        let worker = live.as_ref().and_then(|a| a["pid"].as_u64()).map(|p| p as u32);
        let procs = snapshot();
        let picked = pick(&procs, &session_id, worker, std::process::id());
        let net = netstat();
        let verdicts = judge(&procs, &picked, &net, &other_chats(&session_id), &tool_ports());
        Ok(SessionProcs {
            running: live.is_some(),
            kind: live.as_ref().and_then(|a| a["kind"].as_str()).unwrap_or("").to_string(),
            worker,
            procs: rows(&procs, &picked, &net, &verdicts),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct Closed {
    /// The session was running and has ended.
    ended: bool,
    /// "name (pid)" of each process killed.
    killed: Vec<String>,
    /// Ones still alive afterwards.
    left: Vec<String>,
    /// "name: why" of each process left running on purpose (another chat or app uses it).
    kept: Vec<String>,
    /// The archive folder, "" when nothing was left on disk.
    archived: String,
    /// The wipe that followed: note kept, files recycled. None when there was nothing to wipe.
    wiped: Option<crate::wipe::Wiped>,
    /// Why the wipe didn't happen (the note couldn't be written); the chat is then archived only.
    wipe_error: String,
}

fn wait_gone(session_id: &str, secs: u64) -> Result<bool, String> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while chats::live_entry(session_id)?.is_some() {
        if Instant::now() > deadline {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(700));
    }
    Ok(true)
}

/// Kills exactly these processes (no /T: whatever runs under them was matched on its own, and
/// a tree kill could reach Hangar when a session started it). A pid only counts while it is still
/// the process that was matched (same start time).
fn kill_exact(targets: &HashMap<u32, (u64, String)>) -> Vec<String> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let mut killed = Vec::new();
    for (pid, (start, name)) in targets {
        if let Some(p) = sys.process(Pid::from_u32(*pid)) {
            if p.start_time() == *start && p.kill() {
                killed.push(format!("{name} ({pid})"));
            }
        }
    }
    killed.sort();
    killed
}

/// Close: ends the session, closes the processes only it was using (`judge`), then archives
/// and wipes the chat like Done & wipe (a short note kept, the rest to the Recycle Bin).
#[tauri::command]
pub async fn chats_close(id: String, session_id: String, cwd: String, name: String) -> Result<Closed, String> {
    tauri::async_runtime::spawn_blocking(move || close_blocking(&id, &session_id, &cwd, &name))
        .await
        .map_err(|e| e.to_string())?
}

/// The background job id Claude Code knows this session by ("" for terminal / VS Code sessions).
/// Callers that only have the session id (the bell) leave `id` empty.
fn job_id(session_id: &str) -> Result<String, String> {
    Ok(chats::agents_json(true)?
        .into_iter()
        .find(|a| a["sessionId"].as_str() == Some(session_id) && a["kind"].as_str() == Some("background"))
        .and_then(|a| a["id"].as_str().map(String::from))
        .unwrap_or_default())
}

fn close_blocking(id: &str, session_id: &str, cwd: &str, name: &str) -> Result<Closed, String> {
    check(id, session_id)?;
    let found;
    let id = if id.is_empty() {
        found = job_id(session_id)?;
        found.as_str()
    } else {
        id
    };
    let me = std::process::id();
    let live = chats::live_entry(session_id)?;
    let worker = live.as_ref().and_then(|a| a["pid"].as_u64()).map(|p| p as u32);
    let before = snapshot();
    // Matched before the session ends: once its process is gone, "runs under it" can't be seen.
    let mut cands: Vec<(u32, &'static str)> = pick(&before, session_id, worker, me);
    let starts: HashMap<u32, u64> = before.iter().map(|p| (p.pid, p.start)).collect();

    // 1. End the session.
    let mut ended = false;
    if let Some(a) = &live {
        if a["kind"].as_str() == Some("background") {
            if id.is_empty() {
                return Err("No job id for this background session".into());
            }
            let out = chats::claude_cmd().args(["stop", id]).output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(300).collect());
            }
            if !wait_gone(session_id, 20)? {
                return Err("Asked it to stop, but it is still running after 20 seconds. Nothing else was touched; try again in a moment.".into());
            }
        } else {
            // A terminal or VS Code session: Claude Code can't stop those from outside, so end its process.
            let w = worker.ok_or("Couldn't find the session's process")?;
            let p = before.iter().find(|p| p.pid == w).ok_or("The session's process is already gone")?;
            if !is_claude(&p.name) && !p.cmd.to_ascii_lowercase().contains("claude") {
                return Err(format!("Process {w} ({}) doesn't look like Claude Code, so Hangar left it alone.", p.name));
            }
            kill_exact(&HashMap::from([(w, (p.start, p.name.clone()))]));
            if !wait_gone(session_id, 10)? {
                return Err("Ended its process, but Claude Code still lists it as running. Try again in a moment.".into());
            }
        }
        ended = true;
    }

    // 2. Everything it started, including anything that appeared while it was stopping, that
    // only this session was using. Decided now, with the session gone, so its own connections
    // don't count as "someone else uses this".
    let after = snapshot();
    let after_start: HashMap<u32, u64> = after.iter().map(|p| (p.pid, p.start)).collect();
    // A pid from before only counts while it is still that same process.
    cands.retain(|(pid, _)| after_start.get(pid).is_some() && after_start.get(pid) == starts.get(pid));
    for c in pick(&after, session_id, None, me) {
        if !cands.iter().any(|x| x.0 == c.0) {
            cands.push(c);
        }
    }
    let verdicts = judge(&after, &cands, &netstat(), &other_chats(session_id), &tool_ports());
    let mut targets: HashMap<u32, (u64, String)> = HashMap::new();
    let mut kept = Vec::new();
    for (pid, _) in &cands {
        let Some(p) = after.iter().find(|p| p.pid == *pid) else { continue };
        match verdicts.get(pid) {
            Some(v) if v.close && *pid != me => {
                targets.insert(*pid, (p.start, p.name.clone()));
            }
            Some(v) => kept.push(format!("{} ({pid}): {}", p.name, v.why)),
            None => {}
        }
    }
    kept.sort();
    let killed = kill_exact(&targets);
    std::thread::sleep(Duration::from_millis(800));
    let still: HashMap<u32, u64> = snapshot().into_iter().map(|p| (p.pid, p.start)).collect();
    let mut left: Vec<String> = targets
        .iter()
        .filter(|(pid, (start, _))| still.get(pid) == Some(start))
        .map(|(pid, (_, name))| format!("{name} ({pid})"))
        .collect();
    left.sort();

    // 3. The conversation is archived, then wiped: a short note kept, the rest to the Recycle Bin.
    // Terminal / VS Code sessions have no job folder; their archive folder takes the session id's
    // first 8 characters, which is how Claude Code names job ids too.
    let label = if id.is_empty() { &session_id[..session_id.len().min(8)] } else { id };
    let archived = chats::done_blocking(label, session_id, cwd, name)?;
    let (wiped, wipe_error) = if archived.is_empty() {
        (None, String::new())
    } else {
        match crate::wipe::wipe_archived(&archived) {
            Ok(w) => (Some(w), String::new()),
            Err(e) => (None, e),
        }
    };
    Ok(Closed { ended, killed, left, kept, archived, wiped, wipe_error })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, ppid: u32, name: &str, start: u64, sid: Option<&str>) -> P {
        P { pid, ppid: Some(ppid), name: name.into(), start, cmd: String::new(), mem: 0, sid: sid.map(String::from) }
    }

    const SID: &str = "aaaa1111-2222-3333-4444-555566667777";

    #[test]
    fn picks_what_the_session_started_and_spares_hangar() {
        let procs = vec![
            p(10, 1, "claude.exe", 100, None),           // the session (worker)
            p(11, 10, "bash.exe", 110, Some(SID)),       // its shell
            p(12, 11, "node.exe", 120, Some(SID)),       // a dev server it started
            p(13, 10, "python.exe", 115, None),          // an MCP server without the variable
            p(20, 999, "python.exe", 130, Some(SID)),    // orphaned: its shell exited
            p(30, 1, "claude.exe", 50, Some(SID)),       // the daemon, started by this session
            p(40, 11, "hangar.exe", 140, Some(SID)),       // Hangar, launched by the session
            p(41, 40, "uvicorn.exe", 150, Some(SID)),    // a tool Hangar started
            p(50, 1, "node.exe", 160, Some("other-session")),
        ];
        let mut got: Vec<_> = pick(&procs, SID, Some(10), 40);
        got.sort();
        // 11 (bash) launched Hangar, so it is spared too: ending it could take Hangar along.
        assert_eq!(got, vec![(12, "child"), (13, "child"), (20, "env")]);
    }

    #[test]
    fn reads_listeners_and_local_connections() {
        let text = "\
  Proto  Local Address          Foreign Address        State           PID
  TCP    0.0.0.0:5173           0.0.0.0:0              LISTENING       12
  TCP    127.0.0.1:50001        127.0.0.1:5173         ESTABLISHED     77
  TCP    127.0.0.1:5173         127.0.0.1:50001        ESTABLISHED     12
  TCP    172.16.0.5:50002      172.16.0.5:8188       ESTABLISHED     78
  TCP    172.16.0.5:50003      140.82.112.3:443       ESTABLISHED     79
  TCP    [::]:8188              [::]:0                 LISTENING       13
  TCP    [::1]:50004            [::1]:8188             ESTABLISHED     80
";
        let net = parse_netstat(text);
        assert_eq!(net.listen[&12], vec![5173]);
        assert_eq!(net.listen[&13], vec![8188]);
        // Internet connections don't count; the server's own side of a connection is harmless.
        assert!(net.conns.contains(&(77, 5173)) && net.conns.contains(&(78, 8188)) && net.conns.contains(&(80, 8188)));
        assert!(!net.conns.iter().any(|c| c.0 == 79));
    }

    /// Close decides on its own: what only this chat used closes; anything another chat, app,
    /// Hangar tool or Windows still needs stays open, and so does whatever launched it.
    #[test]
    fn closes_only_what_no_one_else_uses() {
        let procs = vec![
            p(10, 1, "claude.exe", 100, None),           // this chat
            p(11, 10, "bash.exe", 110, Some(SID)),       // its shell
            p(12, 11, "node.exe", 120, Some(SID)),       // its dev server :5173, nobody else connected
            p(13, 11, "cmd.exe", 121, Some(SID)),        // launcher of 14
            p(14, 13, "python.exe", 122, Some(SID)),     // a server :8000 the other chat talks to
            p(15, 11, "python.exe", 123, Some(SID)),     // :8188, a Hangar tool (Image tool)
            p(16, 11, "Code.exe", 124, Some(SID)),       // VS Code it opened
            p(17, 11, "svchost.exe", 125, Some(SID)),    // part of Windows
            p(18, 11, "node.exe", 126, Some(SID)),       // its test runner, no port
            p(20, 1, "claude.exe", 200, None),           // another chat
            p(21, 20, "node.exe", 210, Some("other")),   // the other chat's client of :8000
            p(22, 20, "esbuild.exe", 211, Some(SID)),    // carries this id, but runs under the other chat
            p(30, 1, "chrome.exe", 50, None),            // a browser tab on :5174
            p(19, 11, "vite.exe", 127, Some(SID)),       // :5174, open in the browser
        ];
        let mut cands = pick(&procs, SID, Some(10), 999);
        cands.push((22, "env"));
        let net = Net {
            listen: HashMap::from([(12, vec![5173]), (14, vec![8000]), (15, vec![8188]), (19, vec![5174])]),
            conns: vec![(21, 8000), (30, 5174), (11, 5173)], // 11 is this chat's own shell: doesn't count
        };
        let others = vec![OtherChat { name: "Other chat".into(), worker: 20 }];
        let tools = HashMap::from([(8188u16, "Image tool".to_string())]);
        let v = judge(&procs, &cands, &net, &others, &tools);
        let closes = |pid: u32| v[&pid].close;
        assert!(closes(12) && closes(18), "only this chat used them: {v:?}");
        assert!(!closes(14) && v[&14].why.contains("Other chat"), "{:?}", v[&14]);
        assert!(!closes(13) && v[&13].why.contains("python.exe"), "the launcher of a kept server stays: {:?}", v[&13]);
        assert!(!closes(15) && v[&15].why.contains("Image tool"));
        assert!(!closes(16) && v[&16].why.contains("your own apps"));
        assert!(!closes(17));
        assert!(!closes(19) && v[&19].why.contains("chrome.exe"), "{:?}", v[&19]);
        assert!(!closes(22) && v[&22].why.contains("Other chat"));
        // The shell launched kept servers, so it stays too.
        assert!(!closes(11));
    }

    /// Read-only: what Close would close and keep for every chat running now. Kills nothing.
    /// `cargo test --lib live_judge_all -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_judge_all() {
        let procs = snapshot();
        let net = netstat();
        let tools = tool_ports();
        for a in chats::agents_json(false).unwrap() {
            let (Some(sid), Some(worker)) = (a["sessionId"].as_str(), a["pid"].as_u64()) else { continue };
            let cands = pick(&procs, sid, Some(worker as u32), std::process::id());
            let v = judge(&procs, &cands, &net, &other_chats(sid), &tools);
            eprintln!("== {} ({})", a["name"].as_str().unwrap_or(""), &sid[..8]);
            for r in rows(&procs, &cands, &net, &v) {
                eprintln!("   {:6} {:<18} {:>6} {}", if r.close { "close" } else { "stay" }, r.name, r.pid, r.why);
            }
        }
    }

    #[test]
    fn desktop_apps_start_unticked() {
        assert!(likely_yours("Code.exe") && likely_yours("obs64.exe") && likely_yours("msedge.exe"));
        assert!(!likely_yours("node.exe") && !likely_yours("python.exe"));
    }

    #[test]
    fn a_reused_pid_is_not_a_child() {
        // 61's parent pid is 60, but 60 started after it: Windows reused the pid.
        let procs = vec![p(60, 1, "claude.exe", 200, None), p(61, 60, "notepad.exe", 100, None)];
        assert!(pick(&procs, SID, Some(60), 999).is_empty());
    }

    #[test]
    fn past_sessions_match_by_environment_only() {
        let procs = vec![p(70, 1, "node.exe", 10, Some(SID)), p(71, 70, "esbuild.exe", 11, Some(SID)), p(72, 1, "claude.exe", 12, Some(SID))];
        let mut got = pick(&procs, SID, None, 999);
        got.sort();
        assert_eq!(got, vec![(70, "env"), (71, "env")]);
    }

    /// The session id is read from a process's environment (this test's own, run from Claude Code or not).
    #[test]
    #[cfg(windows)]
    fn reads_environments() {
        let me = snapshot().into_iter().find(|p| p.pid == std::process::id()).expect("own process listed");
        assert_eq!(me.sid, std::env::var("CLAUDE_CODE_SESSION_ID").ok());
    }
}
