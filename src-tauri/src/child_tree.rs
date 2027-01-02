//! Ends a Codex worker together with the tools (MCP servers) it started. Windows leaves those running
//! when only their parent is ended, and a tool that inherited Codex's output keeps that pipe open.
//!
//! Not a job object: that would also close a program Codex opened for the person, like an editor or a
//! dev server. Such a program was started by a command that has ended, so it isn't in the tree.
use std::{
    process::Child,
    time::{Duration, Instant},
};

/// How long Codex gets to leave by itself once its input is closed, and then its tools.
const LEAVE: Duration = Duration::from_secs(10);
const TOOLS_LEAVE: Duration = Duration::from_secs(2);

/// Ends Codex and its tools now.
pub(crate) fn kill(child: &mut Child) -> std::io::Result<()> {
    let tools = Tree::of(child);
    child.kill()?;
    tools.end(Duration::ZERO);
    // One that was just being started.
    Tree::of(child).end(Duration::ZERO);
    Ok(())
}

/// After its input was closed: lets Codex save and leave, then ends what stayed behind. `tools` is
/// from before that, because a launcher that leaves would hide the tool it started.
pub(crate) fn finish(child: &mut Child, tools: Tree) {
    let end = Instant::now() + LEAVE;
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    tools.end(TOOLS_LEAVE);
    Tree::of(child).end(Duration::ZERO);
}

pub(crate) use imp::Tree;

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{FILETIME, HANDLE},
        System::{
            SystemInformation::GetSystemTimePreciseAsFileTime,
            Threading::{
                GetProcessTimes, OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                PROCESS_TERMINATE,
            },
        },
    };

    /// The processes below one, parents first. An open handle keeps Windows from giving the number
    /// to another process, so only these can be ended.
    pub(crate) struct Tree(Vec<OwnedHandle>);

    fn ticks(t: FILETIME) -> u64 {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    }

    fn created(h: HANDLE) -> Option<u64> {
        // SAFETY: `h` is an open process handle and the four times are ours.
        unsafe {
            let mut t: [FILETIME; 4] = std::mem::zeroed();
            let [made, ended, kernel, user] = &mut t;
            (GetProcessTimes(h, made, ended, kernel, user) != 0).then(|| ticks(t[0]))
        }
    }

    impl Tree {
        pub(crate) fn of(child: &Child) -> Self {
            let mut found = Vec::new();
            let Some(born) = created(child.as_raw_handle()) else { return Self(found) };
            // SAFETY: fills in our own FILETIME.
            let now = unsafe {
                let mut t: FILETIME = std::mem::zeroed();
                GetSystemTimePreciseAsFileTime(&mut t);
                ticks(t)
            };
            let all = crate::procs::parents();
            let mut todo = std::collections::VecDeque::from([(child.id(), born)]);
            while let Some((parent, parent_born)) = todo.pop_front() {
                for &(pid, _) in all.iter().filter(|(pid, p)| *p == parent && *pid != parent) {
                    // SAFETY: a null handle is checked before it is owned.
                    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
                    if raw.is_null() {
                        continue;
                    }
                    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
                    // Numbers are used again: a real child is younger than its parent, and was there
                    // when the list was made.
                    let Some(at) = created(raw).filter(|at| (parent_born..=now).contains(at)) else { continue };
                    found.push(handle);
                    todo.push_back((pid, at));
                }
            }
            Self(found)
        }

        /// Ends the ones that haven't left after `patience` (for all of them together).
        pub(crate) fn end(self, patience: Duration) {
            let until = Instant::now() + patience;
            for h in &self.0 {
                let left = until.saturating_duration_since(Instant::now()).as_millis() as u32;
                // SAFETY: open handles of our own. One that already left makes the call fail, harmlessly.
                unsafe {
                    if WaitForSingleObject(h.as_raw_handle(), left) != 0 {
                        TerminateProcess(h.as_raw_handle(), 1);
                    }
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub(crate) struct Tree;
    impl Tree {
        pub(crate) fn of(_: &Child) -> Self {
            Tree
        }
        pub(crate) fn end(self, _: Duration) {}
    }
}
