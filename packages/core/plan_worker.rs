//! A planner is a disposable process tree, never a running chat.
//! Only the caller's random run ID can stop it. No PID comes from the UI.
use std::{
    collections::HashMap,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

type Runs = HashMap<String, Arc<AtomicBool>>;

fn runs() -> &'static Mutex<Runs> {
    static RUNS: OnceLock<Mutex<Runs>> = OnceLock::new();
    RUNS.get_or_init(Default::default)
}

pub struct Run {
    id: String,
    stopped: Arc<AtomicBool>,
    deadline: Instant,
}

const LIMIT: Duration = Duration::from_secs(10 * 60);
const STOPPED: &str = "Planning stopped. Your message is still in the box.";
const TIMEOUT: &str = "Planning stopped after 10 minutes. Your message is still in the box.";

impl Run {
    pub fn register(id: String) -> Result<Self, String> {
        let mut active = runs().lock().map_err(|_| "Planning is unavailable.")?;
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) || active.contains_key(&id)
        {
            return Err("Invalid or duplicate plan request.".into());
        }
        let stopped = Arc::new(AtomicBool::new(false));
        active.insert(id.clone(), Arc::clone(&stopped));
        Ok(Self {
            id,
            stopped,
            deadline: Instant::now() + LIMIT,
        })
    }

    fn check(&self) -> Result<(), String> {
        if self.stopped.load(Ordering::Acquire) {
            return Err(STOPPED.into());
        }
        if Instant::now() >= self.deadline {
            return Err(TIMEOUT.into());
        }
        Ok(())
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if let Ok(mut active) = runs().lock() {
            active.remove(&self.id);
        }
    }
}

pub fn stop(id: &str) -> bool {
    let Ok(active) = runs().lock() else {
        return false;
    };
    let Some(flag) = active.get(id) else {
        return false;
    };
    flag.store(true, Ordering::Release);
    true
}

#[cfg(not(windows))]
pub fn execute(_: &Run, _: Command, _: String) -> Result<String, String> {
    Err("Stopping the whole planning session requires Windows.".into())
}

#[cfg(windows)]
pub use windows::execute;

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        io::{Read, Write},
        os::windows::{
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
            process::{ChildExt, CommandExt},
        },
        process::{Child, ExitStatus, Stdio},
        thread,
    };
    use windows_sys::Win32::System::{
        JobObjects::*,
        Threading::{ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED},
    };

    // Assign before the first instruction, so even an immediate subprocess
    // is contained. Closing our only job handle also covers an app exit.
    fn launch(mut cmd: Command) -> Result<(Child, OwnedHandle), String> {
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err("Windows could not isolate the planner.".into());
        }
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = unsafe {
            SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                &info as *const _ as _,
                std::mem::size_of_val(&info) as u32,
            )
        };
        if configured == 0 {
            return Err("Windows could not protect the planning session.".into());
        }
        let mut child = cmd
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Cannot start the planning assistant.")?;
        let resumed = unsafe {
            AssignProcessToJobObject(raw, child.as_raw_handle()) != 0
                && ResumeThread(child.main_thread_handle().as_raw_handle()) == 1
        };
        if !resumed {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cannot start a planner that Windows can stop safely.".into());
        }
        Ok((child, job))
    }

    fn supervise(run: &Run, mut child: Child, job: OwnedHandle) -> Result<ExitStatus, String> {
        let result = loop {
            if let Err(reason) = run.check() {
                break Err(reason);
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => thread::sleep(Duration::from_millis(75)),
                Err(_) => break Err("Planning was interrupted.".into()),
            }
        };
        drop(job);
        let _ = child.wait();
        result
    }

    pub fn execute(run: &Run, cmd: Command, prompt: String) -> Result<String, String> {
        run.check()?;
        let (mut child, job) = launch(cmd)?;
        let mut input = child.stdin.take().ok_or("No planner input.")?;
        let output = child.stdout.take().ok_or("No planner output.")?;
        // Neither a full pipe nor a CLI that never reads stdin can block Stop.
        let writer = thread::spawn(move || input.write_all(prompt.as_bytes()));
        let reader = thread::spawn(move || {
            let mut reply = Vec::new();
            output.take(32_769).read_to_end(&mut reply)?;
            Ok::<_, std::io::Error>(reply)
        });
        let status = supervise(run, child, job)?;
        let reply = reader
            .join()
            .ok()
            .and_then(Result::ok)
            .ok_or("Cannot read the plan.")?;
        if !status.success() || reply.len() > 32_768 || !matches!(writer.join(), Ok(Ok(()))) {
            return Err("Could not make a read-only plan. Check your sign-in and CLI version. Nothing was sent to the working chat.".into());
        }
        run.check()?;
        String::from_utf8(reply).map_err(|_| "Cannot read the checklist.".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::{BufRead, BufReader};
        use std::os::windows::io::AsHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };

        fn tree_test(cancel: bool) {
            let id = format!("{:032x}", getrandom::u64().unwrap());
            let mut run = Run::register(id.clone()).unwrap();
            assert!(Run::register(id.clone()).is_err());
            // Keep both processes alive without requiring a shell to initialize
            // network drives or load a user profile before the test deadline.
            let mut cmd = Command::new("node.exe");
            cmd.args(["-e", r#"
                const child = require("node:child_process").spawn(process.execPath,
                    ["-e", "setTimeout(() => {}, 30000)"],
                    { windowsHide: true, stdio: "ignore" });
                console.log(child.pid);
                setTimeout(() => {}, 30000);
            "#]);
            let (mut child, job) = launch(cmd).unwrap();
            // This fixture never reads stdin. Keep the input pipe full.
            let mut input = child.stdin.take().unwrap();
            let writer = thread::spawn(move || input.write_all(&vec![0; 1024 * 1024]));
            let stdout = child.stdout.take().unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            thread::spawn(move || {
                let _ = tx.send(BufReader::new(stdout).lines().next());
            });
            let line = rx
                .recv_timeout(Duration::from_secs(12))
                .unwrap()
                .unwrap()
                .unwrap();
            let pid = line.trim().parse().unwrap();
            let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
            assert!(!raw.is_null());
            let descendant = unsafe { OwnedHandle::from_raw_handle(raw) };
            let parent = child.as_handle().try_clone_to_owned().unwrap();
            for process in [&parent, &descendant] {
                assert_ne!(
                    unsafe { WaitForSingleObject(process.as_raw_handle(), 0) },
                    0
                );
            }
            assert!(!writer.is_finished());
            if cancel {
                assert!(stop(&id));
            } else {
                run.deadline = Instant::now() + Duration::from_millis(25);
            }
            assert_eq!(
                supervise(&run, child, job).unwrap_err(),
                if cancel { STOPPED } else { TIMEOUT }
            );
            for process in [&parent, &descendant] {
                assert_eq!(
                    unsafe { WaitForSingleObject(process.as_raw_handle(), 3000) },
                    0
                );
            }
            assert!(writer.join().unwrap().is_err());
            drop(run);
            assert!(!stop(&id));
        }

        #[test]
        fn stop_ends_the_tree() {
            tree_test(true);
        }
        #[test]
        fn timeout_ends_the_tree() {
            tree_test(false);
        }
    }
}
