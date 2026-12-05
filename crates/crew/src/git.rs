//! The git commands shared repos use. Work moves between machines as git bundles, so no one needs
//! a GitHub account and the code never leaves the people it is shared with.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The ref a clone keeps for the shared branch, like `origin/main`.
pub fn tracking(branch: &str) -> String {
    format!("refs/remotes/crew/{branch}")
}

/// The ref a proposal is kept under in the owner's repo.
pub fn proposal_ref(id: &str) -> String {
    format!("refs/crew/proposals/{id}")
}

fn cmd(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.current_dir(dir).env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// Runs git in `dir` and returns its output, trimmed. Fails with git's own message.
pub fn run(dir: &Path, args: &[&str]) -> Result<String> {
    let out = cmd(dir).args(args).output().context("couldn't run git; is Git installed and on PATH?")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("git failed").trim();
        bail!("git {}: {first}", args.first().copied().unwrap_or(""));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// True when git exits 0.
pub fn ok(dir: &Path, args: &[&str]) -> bool {
    cmd(dir).args(args).output().map(|o| o.status.success()).unwrap_or(false)
}

/// A branch or ref name we create or accept: letters, digits and `/._-`, no `..`, no leading `-`.
pub fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.starts_with('-')
        && !s.starts_with('/')
        && !s.ends_with('/')
        && !s.ends_with(".lock")
        && !s.contains("..")
        && !s.contains("//")
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
}

/// A full commit id.
pub fn is_sha(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn is_repo(dir: &Path) -> bool {
    ok(dir, &["rev-parse", "--git-dir"])
}

pub fn current_branch(dir: &Path) -> Result<String> {
    run(dir, &["symbolic-ref", "--short", "HEAD"]).context("the folder isn't on a branch")
}

pub fn rev(dir: &Path, r: &str) -> Result<String> {
    run(dir, &["rev-parse", "--verify", "--quiet", &format!("{r}^{{commit}}")]).with_context(|| format!("no commit {r}"))
}

pub fn has_commit(dir: &Path, sha: &str) -> bool {
    is_sha(sha) && ok(dir, &["cat-file", "-e", &format!("{sha}^{{commit}}")])
}

/// Uncommitted changes to tracked files (untracked files don't count).
pub fn dirty(dir: &Path) -> Result<bool> {
    Ok(!run(dir, &["status", "--porcelain", "--untracked-files=no"])?.is_empty())
}

/// A temporary file path for a bundle, removed when the guard drops.
pub struct TempFile(pub PathBuf);
impl TempFile {
    pub fn new(tag: &str) -> TempFile {
        TempFile(std::env::temp_dir().join(format!("crew-{tag}-{}.bundle", crate::code::random_hex(8))))
    }
}
impl Drop for TempFile {
    fn drop(&mut self) {
        // Our own scratch file, never a user's: a plain remove is right here.
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A bundle of `refname` holding only what came after `have` (when we have that commit).
/// None when there is nothing newer than `have`.
pub fn bundle(dir: &Path, refname: &str, have: Option<&str>) -> Result<Option<Vec<u8>>> {
    let tip = rev(dir, refname)?;
    let have = have.filter(|h| has_commit(dir, h));
    if let Some(h) = have {
        if *h == tip || ok(dir, &["merge-base", "--is-ancestor", &tip, h]) {
            return Ok(None);
        }
    }
    let f = TempFile::new("out");
    let path = f.0.to_string_lossy().to_string();
    let range;
    let mut args = vec!["bundle", "create", "--quiet", path.as_str()];
    match have {
        Some(h) => {
            range = format!("^{h}");
            args.push(refname);
            args.push(&range);
        }
        None => args.push(refname),
    }
    run(dir, &args)?;
    Ok(Some(std::fs::read(&f.0)?))
}

/// The refs a bundle carries (name -> commit).
pub fn bundle_heads(dir: &Path, bundle: &Path) -> Result<Vec<(String, String)>> {
    let out = run(dir, &["bundle", "list-heads", &bundle.to_string_lossy()])?;
    Ok(out
        .lines()
        .filter_map(|l| l.split_once(' ').map(|(sha, name)| (name.trim().to_string(), sha.trim().to_string())))
        .collect())
}

/// Writes `data` to a temp bundle, checks it applies to `dir`, and fetches `src` into `dst`.
/// Returns the commit `dst` now points at.
pub fn fetch_bundle(dir: &Path, data: &[u8], src: &str, dst: &str) -> Result<String> {
    let f = TempFile::new("in");
    std::fs::write(&f.0, data)?;
    let p = f.0.to_string_lossy().to_string();
    run(dir, &["bundle", "verify", "--quiet", &p]).context("the update doesn't fit this repo")?;
    if !bundle_heads(dir, &f.0)?.iter().any(|(n, _)| n == src) {
        bail!("the update doesn't contain {src}");
    }
    run(dir, &["fetch", "--quiet", "--no-tags", "--no-write-fetch-head", &p, &format!("+{src}:{dst}")])?;
    rev(dir, dst)
}

/// Clones a full bundle into `dest` (which must not exist yet or be empty) and checks out `branch`.
pub fn clone_bundle(data: &[u8], dest: &Path, branch: &str) -> Result<()> {
    if dest.exists() && std::fs::read_dir(dest).map(|mut d| d.next().is_some()).unwrap_or(true) {
        bail!("{} already has files in it; pick an empty or new folder", dest.display());
    }
    let parent = dest.parent().context("pick a folder inside another folder")?;
    std::fs::create_dir_all(parent)?;
    let f = TempFile::new("clone");
    std::fs::write(&f.0, data)?;
    run(parent, &["clone", "--quiet", "--branch", branch, &f.0.to_string_lossy(), &dest.to_string_lossy()])?;
    // The bundle was a scratch file: forget it as a remote, and remember the shared branch as crew/<branch>.
    run(dest, &["remote", "remove", "origin"])?;
    let head = rev(dest, "HEAD")?;
    run(dest, &["update-ref", &tracking(branch), &head])?;
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A repo with one commit on `main`.
    pub fn repo() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        run(p, &["init", "--quiet", "--initial-branch=main"]).unwrap();
        run(p, &["config", "user.email", "test@example.com"]).unwrap();
        run(p, &["config", "user.name", "Test"]).unwrap();
        run(p, &["config", "commit.gpgsign", "false"]).unwrap();
        commit(p, "a.txt", "one", "first");
        d
    }

    pub fn commit(p: &Path, file: &str, body: &str, msg: &str) {
        std::fs::write(p.join(file), body).unwrap();
        run(p, &["add", file]).unwrap();
        run(p, &["commit", "--quiet", "-m", msg]).unwrap();
    }

    pub fn ident(p: &Path) {
        run(p, &["config", "user.email", "test@example.com"]).unwrap();
        run(p, &["config", "user.name", "Test"]).unwrap();
        run(p, &["config", "commit.gpgsign", "false"]).unwrap();
    }

    #[test]
    fn names_are_checked() {
        assert!(safe_name("main"));
        assert!(safe_name("feat/new-thing_2"));
        assert!(!safe_name("-x"));
        assert!(!safe_name("a..b"));
        assert!(!safe_name("a b"));
        assert!(!safe_name("x.lock"));
        assert!(!safe_name(""));
    }

    #[test]
    fn clone_then_incremental_bundle() {
        let owner = repo();
        let full = bundle(owner.path(), "refs/heads/main", None).unwrap().unwrap();
        let guest_dir = tempfile::tempdir().unwrap();
        let dest = guest_dir.path().join("copy");
        clone_bundle(&full, &dest, "main").unwrap();
        assert_eq!(std::fs::read_to_string(dest.join("a.txt")).unwrap(), "one");
        let have = rev(&dest, &tracking("main")).unwrap();

        // Nothing new yet.
        assert!(bundle(owner.path(), "refs/heads/main", Some(&have)).unwrap().is_none());

        commit(owner.path(), "b.txt", "two", "second");
        let inc = bundle(owner.path(), "refs/heads/main", Some(&have)).unwrap().unwrap();
        assert!(inc.len() < full.len() * 4);
        let tip = fetch_bundle(&dest, &inc, "refs/heads/main", &tracking("main")).unwrap();
        assert_eq!(tip, rev(owner.path(), "main").unwrap());
    }

    #[test]
    fn cloning_into_a_folder_with_files_is_refused() {
        let owner = repo();
        let full = bundle(owner.path(), "refs/heads/main", None).unwrap().unwrap();
        let busy = tempfile::tempdir().unwrap();
        std::fs::write(busy.path().join("x"), "x").unwrap();
        assert!(clone_bundle(&full, busy.path(), "main").is_err());
    }
}
