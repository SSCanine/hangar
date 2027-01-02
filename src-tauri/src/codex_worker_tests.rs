//! What is left running after a Codex turn. The real worker code talks to a pretend Codex: this test
//! program itself, which also plays the tool (MCP server) Codex starts and never stops by itself.
//! Each case runs in a process of its own, with app data in an empty temp folder.
use super::*;
use std::process::Command;

const ROLE: &str = "HANGAR_TEST_ROLE";
const MODE: &str = "HANGAR_TEST_MODE";
const ID: &str = "codex:1-00000000-0000-0000-0000-00000000000a";
const THREAD: &str = "00000000-0000-0000-0000-00000000000b";

/// This test program again, running only `name`.
fn again(name: &str) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", &format!("chats::codex_chat::worker_tests::{name}"), "--ignored", "--nocapture"]);
    c
}

pub(super) fn fake_codex() -> Command {
    let mut c = again("pretend");
    c.env(ROLE, "codex");
    c
}

fn alive(pid: u32) -> bool {
    crate::procs::list().iter().any(|p| p.pid == pid)
}

fn until(what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while !ok() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The pretend processes. Does nothing unless a case below started it.
#[test]
#[ignore]
fn pretend() {
    let role = std::env::var(ROLE).unwrap_or_default();
    match role.as_str() {
        "codex" => codex(&std::env::var(MODE).unwrap_or_default()),
        // Like a tool behind a launcher (npx): it is the launcher's child, not Codex's.
        "launcher" => {
            let mut tool = start("tool");
            fs::write("launcher.pid", std::process::id().to_string()).unwrap();
            let _ = tool.wait();
        }
        "tool" | "app" => {
            fs::write(format!("{role}.pid"), std::process::id().to_string()).unwrap();
            std::thread::sleep(Duration::from_secs(90));
        }
        // A command that opens a program and is done.
        "command" => drop(start("app")),
        _ => {}
    }
}

fn start(role: &str) -> Child {
    again("pretend").env(ROLE, role).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
}

fn codex(mode: &str) {
    start("launcher");
    start("command").wait().unwrap();
    let up = |role: &str| fs::read(format!("{role}.pid")).is_ok_and(|b| !b.is_empty());
    until("the pretend tools did not start", 20, || up("launcher") && up("tool") && up("app"));
    println!();
    for line in std::io::stdin().lines().map_while(Result::ok) {
        let v: Value = serde_json::from_str(&line).unwrap();
        let Some(id) = v.get("id") else { continue };
        let result = match v["method"].as_str().unwrap() {
            "thread/start" | "thread/resume" => json!({"thread":{"id":THREAD}}),
            "turn/start" => json!({"turn":{"id":"t"}}),
            _ => json!({"ok":true}),
        };
        println!("{}", json!({"id":id,"result":result}));
        if v["method"] == "turn/start" {
            match mode {
                "stop" | "quit" => {}
                "crash" => std::process::exit(1),
                _ => println!("{}", json!({"method":"turn/completed","params":{"threadId":THREAD,"turn":{"id":"t","status":"completed"}}})),
            }
        }
    }
    if mode == "lingers" {
        std::thread::sleep(Duration::from_secs(90));
    }
}

/// One case, in its own process (see `case`).
#[test]
#[ignore]
fn worker() {
    let Ok(mode) = std::env::var(MODE) else { return };
    let here = std::env::current_dir().unwrap();
    assert!(root().unwrap().starts_with(&here), "app data must be the temp folder");
    let pid = |role: &str| fs::read_to_string(here.join(format!("{role}.pid"))).unwrap().parse::<u32>().unwrap();
    fs::create_dir_all(root().unwrap()).unwrap();
    let mut r = Record {
        effort: String::new(),
        id: ID.into(),
        cwd: here.display().to_string(),
        name: "Made-up chat".into(),
        thread: None,
        updated: 1,
        archived: false,
        stopped: false,
        failed: false,
        partner: None,
    };
    let (reply, replies) = mpsc::channel();
    let codex = {
        let mut live = LIVE.lock().unwrap();
        let (rx, write) = open_worker(&mut live, ID, 1, &mut r).unwrap();
        let codex = live[ID].child.id();
        if mode == "voice" {
            // A call that ends without a turn of its own.
            std::thread::spawn(move || {
                let mut s = worker_session(&r, rx, write);
                let result = s.connect(&mut r, true).map(|_| true);
                finish_worker(r, s, result);
            });
        } else {
            std::thread::spawn(move || run(r, rx, write, Submission { text: "hello".into(), reply }));
        }
        codex
    };
    while mode != "voice" {
        match replies.recv_timeout(Duration::from_secs(40)).unwrap() {
            Reply::Check(yes) => yes.send(true).unwrap(),
            Reply::Sent => break,
            _ => panic!("the message did not arrive"),
        }
    }
    match mode.as_str() {
        "stop" => stop(ID).unwrap(),
        "quit" => shutdown(),
        _ => {}
    }
    if mode != "quit" {
        until("the chat still counts as working", 30, || working() == 0);
        let saved = Record::load(ID).unwrap();
        assert_eq!((saved.stopped, saved.failed), (mode == "stop", mode == "crash"));
        assert_eq!(saved.thread.as_deref(), Some(THREAD), "the next message goes on in the same conversation");
    }
    until("Codex is still running", 20, || !alive(codex));
    until("a tool is still running", 10, || !alive(pid("launcher")) && !alive(pid("tool")));
    assert!(alive(pid("app")), "a program Codex opened for the person must stay open");
}

fn case(mode: &str) {
    // One at a time: each starts half a dozen processes, and other tests here measure time.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("hangar-worker-{mode}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let log = fs::File::create(dir.join("log.txt")).unwrap();
    let ok = again("worker")
        .env(MODE, mode)
        .env("APPDATA", &dir)
        .env("LOCALAPPDATA", &dir)
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(log.try_clone().unwrap())
        .stderr(log)
        .status()
        .unwrap()
        .success();
    let text = fs::read_to_string(dir.join("log.txt")).unwrap();
    // Only what this case started: each wrote down its own number, and is still this test program.
    let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_string();
    for role in ["launcher", "tool", "app"] {
        let pid = fs::read_to_string(dir.join(format!("{role}.pid"))).ok().and_then(|p| p.parse::<u32>().ok());
        if pid.is_some_and(|pid| crate::procs::list().iter().any(|p| p.pid == pid && p.name.eq_ignore_ascii_case(&me))) {
            let _ = Command::new("taskkill").args(["/F", "/PID", &pid.unwrap().to_string()]).output();
        }
    }
    // Windows lets go of an ended program's folder a moment later.
    for _ in 0..40 {
        if fs::remove_dir_all(&dir).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ok, "{mode}: {text}");
}

#[test]
fn a_finished_turn_leaves_no_tools_running() {
    case("done");
}

#[test]
fn a_codex_that_will_not_leave_is_ended() {
    case("lingers");
}

#[test]
fn stop_ends_the_tools_too_and_frees_the_chat() {
    case("stop");
}

#[test]
fn a_crashed_codex_frees_the_chat_and_its_tools() {
    case("crash");
}

#[test]
fn a_finished_voice_call_leaves_no_tools_running() {
    case("voice");
}

#[test]
fn quitting_hangar_ends_codex_and_its_tools() {
    case("quit");
}
