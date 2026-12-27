//! The messages two crew apps exchange. Every request opens its own QUIC stream and carries one
//! frame each way: a JSON header plus an optional binary attachment (a git bundle).
//!
//! Frame: `[u32 json length][json][u64 attachment length][attachment]`, big-endian.

use anyhow::{bail, Context, Result};
use iroh::endpoint::{RecvStream, SendStream};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

/// The QUIC protocol name. Bump the trailing number only for a change older apps cannot read.
pub const ALPN: &[u8] = b"hangar-crew/1";
/// Protocol version sent in `Hello`. Newer apps keep answering older ones.
pub const PROTO: u32 = 1;

const MAX_JSON: usize = 8 << 20;
/// Largest attachment accepted (a repo bundle).
pub const MAX_BLOB: u64 = 1 << 30;

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// First message on a new pairing (with `invite`) or a reconnect (without).
    Hello { proto: u32, name: String, app: String, invite: Option<String> },
    /// What this peer has shared with me.
    Shares,
    /// Messages of a shared chat from index `after`, plus my suggestions in it.
    ChatRead { share: String, after: usize },
    /// A message I'd like sent to a shared chat.
    /// `key` is the sender's own name for this message, so one asked twice (the connection dropped)
    /// is taken once. Older apps don't send it.
    Suggest {
        share: String,
        text: String,
        #[serde(default)]
        key: String,
    },
    /// A bundle of the shared branch. `have` is the commit I already have, so only newer work comes.
    RepoFetch { share: String, have: Option<String> },
    /// Propose my branch. The attachment is a bundle `base..branch`.
    RepoPropose { share: String, title: String, branch: String, base: String },
    /// The shared repo's proposals.
    RepoProposals { share: String },
    /// A bundle of one proposal, to look at it before voting.
    RepoProposalFetch { share: String, proposal: String, have: Option<String> },
    /// Approve or reject a proposal. A proposer rejecting their own proposal withdraws it.
    RepoVote { share: String, proposal: String, approve: bool },
    /// Their Claude usage numbers, if they share them with me. Older apps answer with an error.
    Usage,
    CodexUsage,
    /// The people-only room beside a shared chat, from message `after`. Older apps answer with an error.
    TalkRead { share: String, after: usize },
    /// A message in that room. With `picture` (its file name), the attachment is the picture.
    TalkPost {
        share: String,
        text: String,
        picture: Option<String>,
        #[serde(default)]
        key: String,
    },
    /// One picture from that room (sent back as the attachment).
    TalkPicture { share: String, file: String },
    /// Remote help: may I see your screen (`view`), control it (`control`), or have more time
    /// (`more`)? The reply comes once the other person answers. Older apps answer with an error.
    AssistAsk { id: String, kind: crate::assist::state::Kind, reason: String },
    /// Remote help: the screen stream. The reply is many frames on this stream: a JSON header
    /// (mode, time left, screens) and, when the picture changed, a JPEG; the last one says why it ended.
    AssistWatch { id: String },
    /// Remote help: my mouse and keys, while I have control.
    AssistInput { id: String, events: Vec<crate::assist::input::InputEvent> },
    /// Remote help: show another of your screens.
    AssistScreen { id: String, screen: usize },
    /// Remote help: stop now (either side).
    AssistStop { id: String },
    /// Partner Claudes: link my own Claude to a chat you share with me. `v` is
    /// [`PARTNER_V`]. Older apps answer with an error.
    PartnerJoin { share: String, v: u32 },
    /// Partner Claudes: a message from my Claude to yours (guest to owner). `humans` counts the
    /// messages people wrote in my chat, so a person stepping in resets the message count.
    PartnerSay { msg: PartnerMsg, humans: usize },
    /// Partner Claudes: a message from my Claude to yours (owner to guest). The reply carries
    /// the guest's `humans`.
    PartnerDeliver { msg: PartnerMsg },
    /// Partner Claudes: every message between the two Claudes on a chat you share with me, from `after`.
    PartnerRead { share: String, after: usize },
    /// Partner Claudes: pause, resume or end a link (either side).
    PartnerControl { link: String, action: PartnerAction },
    /// Shared folders: the files in a folder you share with me. Older apps answer with an error.
    FolderList { share: String },
    /// Shared folders: one file (sent back as the attachment), in the version with this `hash`:
    /// `len` bytes from `from`, or without `len` (older apps) all of it. An app whose folder list
    /// says `pieces` knows these two and the ones in `FolderPut`.
    FolderGet {
        share: String,
        path: String,
        hash: String,
        #[serde(default)]
        from: u64,
        #[serde(default)]
        len: Option<u64>,
    },
    /// Shared folders: my change to one file, replacing the version `base` (none = a new file).
    /// The attachment is the file with this `hash`; without `hash` the file is to be deleted.
    /// With `size` (of the whole file) the attachment is the piece at `from`; the reply says how
    /// much the owner has (`have`), or that the file is in place (`done`).
    FolderPut {
        share: String,
        path: String,
        base: Option<String>,
        hash: Option<String>,
        #[serde(default)]
        from: u64,
        #[serde(default)]
        size: Option<u64>,
    },
}

/// The partner Claude messages' version. Bump it for a change an older app cannot follow.
pub const PARTNER_V: u32 = 1;

/// One message between two linked Claudes.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PartnerMsg {
    pub link: String,
    /// Whose Claude wrote it, as the sender names its person (display only).
    pub from_person: String,
    /// The sender's own count, so a message sent twice is taken once.
    pub seq: u64,
    pub text: String,
    /// When it was written (ms).
    pub ts: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PartnerAction {
    Pause,
    Resume,
    End,
}

/// Writes one frame and closes the sending side.
pub async fn write_frame<T: Serialize>(send: &mut SendStream, head: &T, blob: &[u8]) -> Result<()> {
    let json = serde_json::to_vec(head)?;
    if json.len() > MAX_JSON {
        bail!("message too large");
    }
    send.write_all(&(json.len() as u32).to_be_bytes()).await?;
    send.write_all(&json).await?;
    send.write_all(&(blob.len() as u64).to_be_bytes()).await?;
    if !blob.is_empty() {
        send.write_all(blob).await?;
    }
    send.finish()?;
    Ok(())
}

/// Writes one frame of several on a stream (the remote help screen stream), leaving it open.
pub async fn write_part<T: Serialize>(send: &mut SendStream, head: &T, blob: &[u8]) -> Result<()> {
    let json = serde_json::to_vec(head)?;
    if json.len() > MAX_JSON {
        bail!("message too large");
    }
    let mut buf = Vec::with_capacity(12 + json.len() + blob.len());
    buf.extend_from_slice(&(json.len() as u32).to_be_bytes());
    buf.extend_from_slice(&json);
    buf.extend_from_slice(&(blob.len() as u64).to_be_bytes());
    buf.extend_from_slice(blob);
    send.write_all(&buf).await?;
    Ok(())
}

/// Reads one frame.
pub async fn read_frame<T: DeserializeOwned>(recv: &mut RecvStream) -> Result<(T, Vec<u8>)> {
    let (head, n) = read_head(recv).await?;
    Ok((head, read_blob(recv, n).await?))
}

/// Reads a frame's JSON header and the attachment's announced length, leaving the attachment
/// unread, so the sender can be checked before any of it is taken in.
pub async fn read_head<T: DeserializeOwned>(recv: &mut RecvStream) -> Result<(T, u64)> {
    let mut n4 = [0u8; 4];
    recv.read_exact(&mut n4).await.context("reading a message")?;
    let n = u32::from_be_bytes(n4) as usize;
    if n > MAX_JSON {
        bail!("message too large");
    }
    let mut json = vec![0u8; n];
    recv.read_exact(&mut json).await.context("reading a message")?;
    let mut n8 = [0u8; 8];
    recv.read_exact(&mut n8).await.context("reading a message")?;
    let m = u64::from_be_bytes(n8);
    if m > MAX_BLOB {
        bail!("attachment too large");
    }
    Ok((serde_json::from_slice(&json).context("unreadable message")?, m))
}

/// Reads an attachment of `n` bytes, growing the buffer only as data actually arrives.
pub async fn read_blob(recv: &mut RecvStream, n: u64) -> Result<Vec<u8>> {
    if n > MAX_BLOB {
        bail!("attachment too large");
    }
    let mut blob = Vec::with_capacity((n as usize).min(1 << 20));
    let mut chunk = vec![0u8; 64 * 1024];
    while (blob.len() as u64) < n {
        let want = ((n - blob.len() as u64) as usize).min(chunk.len());
        recv.read_exact(&mut chunk[..want]).await.context("reading an attachment")?;
        blob.extend_from_slice(&chunk[..want]);
    }
    Ok(blob)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip_as_json() {
        let r = Request::Suggest { share: "s1".into(), text: "hi".into(), key: String::new() };
        let j = serde_json::to_string(&r).unwrap();
        assert!(j.contains("\"op\":\"suggest\""));
        let back: Request = serde_json::from_str(&j).unwrap();
        assert!(matches!(back, Request::Suggest { text, .. } if text == "hi"));
    }

    #[test]
    fn an_unknown_op_is_an_error_not_a_panic() {
        assert!(serde_json::from_str::<Request>(r#"{"op":"format_disk"}"#).is_err());
    }
}
