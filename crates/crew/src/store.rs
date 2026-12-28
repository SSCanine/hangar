//! Crew's saved state: people paired with, what is shared with whom, waiting messages, proposals
//! and the repos cloned from others. One JSON file in the app's data folder.

use crate::host::ChatRef;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Who a proposal or vote comes from when it is this machine's user.
pub const ME: &str = "me";

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct State {
    /// The name others see.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub peers: Vec<Peer>,
    #[serde(default)]
    pub shares: Vec<Share>,
    #[serde(default)]
    pub suggestions: Vec<Suggestion>,
    #[serde(default)]
    pub proposals: Vec<Proposal>,
    #[serde(default)]
    pub clones: Vec<RepoClone>,
    /// "Let paired people ask to see my screen" (remote help). Off until switched on.
    #[serde(default)]
    pub assist_allowed: bool,
    /// "Let people in my shared chats bring their own Claude". Off until turned on.
    #[serde(default)]
    pub partner_allowed: bool,
    /// Messages the two Claudes may send each other with no person writing before the link
    /// pauses. 0 = the default.
    #[serde(default)]
    pub partner_cap: u32,
    /// Partner Claude links on chats this machine shares (this machine is the owner).
    #[serde(default)]
    pub links: Vec<Link>,
    /// Partner Claude links this machine joined, on chats someone else shares.
    #[serde(default)]
    pub joined: Vec<Joined>,
    /// Messages to or from my Codex chats on a link, until I say yes or no.
    #[serde(default)]
    pub held: Vec<Held>,
    /// Folders this machine shares. Kept apart from `shares` so an older app can still read this file.
    #[serde(default)]
    pub folders: Vec<FolderShare>,
    /// This machine's copies of folders others share.
    #[serde(default)]
    pub follows: Vec<Follow>,
    /// Where new shared folders and copies go. Empty = `Crew` in the home folder.
    #[serde(default)]
    pub folder_home: String,
    /// Largest file shared folders send or take here, in bytes. 0 = the most there is.
    #[serde(default)]
    pub folder_max: u64,
}

/// A folder this machine shares.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FolderShare {
    pub id: String,
    pub title: String,
    /// The folder on this machine. Never sent to anyone.
    pub path: String,
    /// `auto` = they may change files in it, not only read them.
    pub members: Vec<Member>,
    pub created: i64,
}

/// This machine's copy of a folder `peer` shares.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Follow {
    pub peer: String,
    pub share: String,
    pub title: String,
    pub path: String,
    /// Get updates by itself.
    #[serde(default)]
    pub auto: bool,
    /// Send my changes by itself too.
    #[serde(default)]
    pub auto_send: bool,
    pub created: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Peer {
    /// Their public key (endpoint id).
    pub id: String,
    pub name: String,
    /// Their app and version, e.g. "Hangar 0.1.0".
    #[serde(default)]
    pub app: String,
    /// The last address we know for them (an iroh EndpointAddr as JSON), when we have one.
    #[serde(default)]
    pub addr: Option<serde_json::Value>,
    /// The security code shown when we paired.
    pub code: String,
    /// This machine's user checked the code. Nothing but the pairing hello is answered before this.
    #[serde(default)]
    pub confirmed: bool,
    /// They sent the invite (so we joined them).
    #[serde(default)]
    pub invited_me: bool,
    #[serde(default)]
    pub added: i64,
    #[serde(default)]
    pub last_seen: i64,
    /// This machine's user lets them see their Claude usage numbers. Off until switched on.
    #[serde(default)]
    pub share_usage: bool,
    /// Independent consent. Existing Claude grants never include Codex.
    #[serde(default)]
    pub share_codex_usage: bool,
    /// Device model totals are a second, revocable opt-in.
    #[serde(default)]
    pub share_codex_models: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShareKind {
    Chat,
    Repo,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// Everyone else in the repo approves.
    All,
    /// Any one other person approves.
    Any,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RepoShare {
    /// The repo folder on this machine. Never sent to anyone.
    pub path: String,
    /// The shared branch, e.g. "main".
    pub branch: String,
    pub rule: Rule,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Member {
    pub peer: String,
    /// Chats: their messages go straight in without waiting for approval. Folders: they may change files.
    #[serde(default)]
    pub auto: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Share {
    pub id: String,
    pub kind: ShareKind,
    pub title: String,
    #[serde(default)]
    pub chat: Option<ChatRef>,
    #[serde(default)]
    pub repo: Option<RepoShare>,
    /// Chats only: guests see messages from this index on (0 = the whole chat).
    #[serde(default)]
    pub from: usize,
    /// Chats only, once the chat has gone on in another transcript: guests see messages written
    /// from this time on (ms), instead of from `from`. 0 = not set.
    #[serde(default)]
    pub since: i64,
    pub members: Vec<Member>,
    pub created: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionState {
    Waiting,
    Sent,
    Rejected,
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Suggestion {
    pub id: String,
    pub share: String,
    pub peer: String,
    pub text: String,
    pub at: i64,
    pub state: SuggestionState,
    /// Why it is waiting or failed, in words.
    #[serde(default)]
    pub note: String,
    /// Set when the guest's Claude wrote it, through this partner link (not the guest).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// When it was last typed into the chat (ms). 0 = never.
    #[serde(default)]
    pub tried: i64,
    /// Failed, but it may have arrived: the app typed it and didn't see Claude take it.
    #[serde(default)]
    pub unsure: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    Open,
    /// Enough approvals; waiting for the owner's folder to be ready to merge.
    Approved,
    Merged,
    Rejected,
    /// Doesn't merge cleanly: the proposer should get the latest and propose again.
    Conflict,
    /// Withdrawn by the proposer.
    Closed,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Proposal {
    pub id: String,
    pub share: String,
    /// `ME` or a peer id.
    pub from: String,
    pub title: String,
    pub branch: String,
    /// The commit the work starts from and its tip.
    pub base: String,
    pub head: String,
    pub approvals: Vec<String>,
    pub rejections: Vec<String>,
    pub state: ProposalState,
    #[serde(default)]
    pub note: String,
    pub at: i64,
}

/// A repo someone else shares, cloned onto this machine.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RepoClone {
    pub peer: String,
    pub share: String,
    pub title: String,
    pub path: String,
    pub branch: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    Active,
    Paused,
    Ended,
}

/// A guest's own Claude linked to a chat this machine shares. Kept by the chat's owner, who
/// counts the messages between the two Claudes.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Link {
    pub id: String,
    pub share: String,
    /// The guest whose Claude it is.
    pub guest: String,
    pub state: LinkState,
    /// Why it is paused or ended.
    #[serde(default)]
    pub note: String,
    /// Messages between the Claudes since a person last wrote in either chat.
    #[serde(default)]
    pub hops: u32,
    /// Messages people wrote in each chat, when last counted.
    #[serde(default)]
    pub owner_humans: usize,
    #[serde(default)]
    pub guest_humans: usize,
    /// The guest's last message number, so a resent message is taken once.
    #[serde(default)]
    pub guest_seq: u64,
    /// The owner's chat has had the full explanation of the link.
    #[serde(default)]
    pub intro_sent: bool,
    pub created: i64,
}

/// A message on a link that waits for this machine's person, because my chat on it is a Codex chat.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Held {
    pub id: String,
    pub link: String,
    /// From my Codex to the other person's assistant; else from theirs to my Codex.
    pub out: bool,
    pub text: String,
    pub at: i64,
    /// I said yes, and the connection dropped before the answer: it may have arrived.
    #[serde(default)]
    pub unsure: bool,
}

/// A link this machine joined: my own Claude chat, linked to a chat `peer` shares with me.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Joined {
    pub link: String,
    pub peer: String,
    pub share: String,
    pub title: String,
    /// My chat for the link, once it has started.
    #[serde(default)]
    pub chat: Option<ChatRef>,
    /// The owner keeps the real state; this is the last one heard.
    pub state: LinkState,
    #[serde(default)]
    pub seq: u64,
    /// The owner's message cap when I joined, for my Claude's instructions.
    #[serde(default)]
    pub cap: u32,
    pub created: i64,
}

pub fn file(dir: &Path) -> PathBuf {
    dir.join("crew.json")
}

/// Friends, shares and the rest. Only a missing file is an empty list. One that can't be read or
/// parsed is an error: going on with an empty list would have the next save drop every friend and
/// share. A damaged file stays where it is, with a copy beside it as `crew.json.broken-<ms>`.
pub fn load(dir: &Path) -> std::io::Result<State> {
    let f = file(dir);
    let Some(bytes) = read_there(&f)? else { return Ok(State::default()) };
    serde_json::from_slice(&bytes).map_err(|e| {
        let kept = keep_copy(&f, &bytes).map(|p| format!("; a copy is in {}", p.display())).unwrap_or_default();
        std::io::Error::new(std::io::ErrorKind::InvalidData, format!("crew.json is damaged ({e}){kept}"))
    })
}

pub fn save(dir: &Path, st: &State) -> std::io::Result<()> {
    let f = file(dir);
    // The last line of defense for the list of friends: whatever led here, a file nobody could
    // read is never replaced by an empty list.
    if st.peers.is_empty() && st.shares.is_empty() && st.folders.is_empty() && st.follows.is_empty() && st.clones.is_empty() && st.joined.is_empty() {
        if let Some(bytes) = read_there(&f)? {
            if serde_json::from_slice::<State>(&bytes).is_err() {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "crew.json is damaged, so it isn't replaced by an empty list"));
            }
        }
    }
    write_whole(&f, &serde_json::to_vec_pretty(st)?)
}

/// A file's bytes, None when there is no such file. Tried a few times: a backup or a virus scanner
/// can hold it for a moment.
fn read_there(f: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let mut tries = 0;
    loop {
        match std::fs::read(f) {
            Ok(b) => return Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) if tries < 4 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Copies a damaged file's bytes to `<name>.broken-<ms>`, once: each new start finds the same damage.
fn keep_copy(f: &Path, bytes: &[u8]) -> Option<PathBuf> {
    let start = format!("{}.broken-", f.file_name()?.to_string_lossy());
    let had = std::fs::read_dir(f.parent()?).ok()?.flatten().find(|e| e.file_name().to_string_lossy().starts_with(&start) && std::fs::read(e.path()).is_ok_and(|b| b == bytes));
    if let Some(e) = had {
        return Some(e.path());
    }
    let to = f.with_file_name(format!("{start}{}", now_ms()));
    std::fs::write(&to, bytes).ok().map(|_| to)
}

/// Reads one of Crew's message files (a room, a link's log). A missing file is an empty value. One
/// that can't be read right now is an error, and a damaged one is set aside as `<name>.broken-<ms>`,
/// so the next save doesn't write over what is in it.
pub(crate) fn read_json<T: serde::de::DeserializeOwned + Default>(f: &Path) -> std::io::Result<T> {
    let Some(bytes) = read_there(f)? else { return Ok(T::default()) };
    match serde_json::from_slice(&bytes) {
        Ok(v) => Ok(v),
        Err(_) => {
            let name = f.file_name().unwrap_or_default().to_string_lossy();
            std::fs::rename(f, f.with_file_name(format!("{name}.broken-{}", now_ms())))?;
            Ok(T::default())
        }
    }
}

/// Writes through a temporary file, so a crash never leaves half a file and nobody reads one.
/// One writer per file at a time.
pub(crate) fn write_whole(f: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = f.with_file_name(format!("{}.tmp", f.file_name().unwrap_or_default().to_string_lossy()));
    let mut t = std::fs::File::create(&tmp)?;
    std::io::Write::write_all(&mut t, bytes)?;
    t.sync_all()?;
    drop(t);
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, f) {
            // Windows refuses while another program has the file open for a moment.
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            r => return r,
        }
    }
}

/// A chat went on under new ids (the app continued it as a new session): everything here that
/// pointed at the old one follows it. Returns whether anything did.
pub fn chat_moved(st: &mut State, old: &ChatRef, new: &ChatRef) -> bool {
    if old.id == new.id && old.session_id == new.session_id {
        return false;
    }
    let is_old = |c: &ChatRef| c.id == old.id || (!old.session_id.is_empty() && c.session_id == old.session_id);
    let mut any = false;
    for s in &mut st.shares {
        if s.chat.as_ref().is_some_and(is_old) {
            s.chat = Some(new.clone());
            // `from` counted the old transcript's messages. The time says the same for any transcript.
            if s.from > 0 {
                s.since = s.created;
            }
            any = true;
        }
    }
    for j in &mut st.joined {
        if j.chat.as_ref().is_some_and(is_old) {
            j.chat = Some(new.clone());
            any = true;
        }
    }
    any
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads() {
        let d = tempfile::tempdir().unwrap();
        let mut st = State { name: "A".into(), ..Default::default() };
        st.peers.push(Peer { id: "k".into(), name: "B".into(), code: "1".into(), ..Default::default() });
        save(d.path(), &st).unwrap();
        let back = load(d.path()).unwrap();
        assert_eq!(back.name, "A");
        assert_eq!(back.peers[0].name, "B");
    }

    #[test]
    fn a_missing_file_is_empty_but_a_damaged_one_is_an_error_and_stays() {
        let d = tempfile::tempdir().unwrap();
        assert!(load(d.path()).unwrap().peers.is_empty());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
        for half in ["{\"name\":\"A\",\"peers\":[{\"id\":\"k\",\"na", ""] {
            std::fs::write(file(d.path()), half).unwrap();
            let e = load(d.path()).unwrap_err().to_string();
            assert!(e.contains("damaged") && e.contains(".broken-"), "{e}");
            assert!(load(d.path()).is_err(), "still an error at the next start");
            assert!(save(d.path(), &State::default()).is_err(), "never replaced by an empty list");
            assert_eq!(std::fs::read_to_string(file(d.path())).unwrap(), half, "left where it is");
            let kept = std::fs::read_dir(d.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("crew.json.broken-") && std::fs::read_to_string(e.path()).unwrap() == half).count();
            assert_eq!(kept, 1, "one copy, not one per start");
        }
        // The list in memory is still good: saving it puts the file right.
        let mut st = State::default();
        st.peers.push(Peer { id: "k".into(), name: "Ben".into(), ..Default::default() });
        save(d.path(), &st).unwrap();
        assert_eq!(load(d.path()).unwrap().peers.len(), 1);
        // And someone who really removes their last friend can.
        save(d.path(), &State::default()).unwrap();
        assert!(load(d.path()).unwrap().peers.is_empty());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_error_not_an_empty_state() {
        let d = tempfile::tempdir().unwrap();
        // A folder in its place reads as an error on every system.
        std::fs::create_dir(file(d.path())).unwrap();
        assert!(load(d.path()).is_err());
    }
}
