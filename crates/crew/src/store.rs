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

pub fn load(dir: &Path) -> State {
    std::fs::read_to_string(file(dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Writes through a temporary file so a crash never leaves half a file.
pub fn save(dir: &Path, st: &State) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("crew.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(st)?)?;
    std::fs::rename(tmp, file(dir))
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
        let back = load(d.path());
        assert_eq!(back.name, "A");
        assert_eq!(back.peers[0].name, "B");
    }

    #[test]
    fn a_missing_or_broken_file_is_an_empty_state() {
        let d = tempfile::tempdir().unwrap();
        assert!(load(d.path()).peers.is_empty());
        std::fs::write(file(d.path()), "{not json").unwrap();
        assert!(load(d.path()).peers.is_empty());
    }
}
