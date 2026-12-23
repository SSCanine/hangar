//! The room beside a shared chat: messages and pictures between the people in it. Claude never
//! reads the room. A room message reaches Claude only when someone sends it there on purpose
//! (as a normal message or suggestion).
//!
//! The chat's owner keeps the room: `talk/<share>.json`, pictures in `talk/files/`. Guests read
//! and post through the owner's app, and keep pictures they opened in `talk/seen/<peer>/`.

use crate::store::{now_ms, ShareKind, State, ME};
use crate::wire::Request;
use crate::{code, store, Crew};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

/// Longest room message.
const MAX_TEXT: usize = 8_000;
/// Largest picture.
pub const MAX_PICTURE: u64 = 10 << 20;
/// Messages kept per room; older ones (and their pictures) go.
const KEEP: usize = 1000;
/// Messages sent per read; the reader asks again for the rest.
const PAGE: usize = 200;

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Line {
    id: String,
    /// Its place in the room, counting from 1 and never reused, so readers keep their place when
    /// old messages go. 0 in rooms from before this was kept: its place in the file then.
    #[serde(default)]
    n: usize,
    /// Who wrote it: a peer id, or `store::ME` for the room's owner.
    from: String,
    text: String,
    at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture: Option<Picture>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Picture {
    /// The stored file's name in `talk/files/`.
    file: String,
    /// The name it had on the sender's PC, for display only.
    name: String,
    size: u64,
}

/// The picture format by its first bytes: only real pictures go in a room.
pub fn picture_ext(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some("gif")
    } else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// Picture file names are made here (`<hex>.<ext>`); anything else asked for is refused.
fn safe_file(f: &str) -> bool {
    let Some((id, ext)) = f.split_once('.') else { return false };
    id.len() == 16 && id.bytes().all(|c| c.is_ascii_hexdigit()) && ["png", "jpg", "gif", "webp"].contains(&ext)
}

/// How many messages came before the first one still kept.
fn gone(lines: &[Line]) -> usize {
    lines.last().map_or(0, |l| l.n.saturating_sub(lines.len()))
}

fn safe_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|c| c.is_ascii_alphanumeric())
}

impl Crew {
    fn talk_dir(&self) -> PathBuf {
        self.inner.dir.join("talk")
    }

    fn room_file(&self, share: &str) -> Result<PathBuf> {
        if !safe_id(share) {
            bail!("bad share id");
        }
        Ok(self.talk_dir().join(format!("{share}.json")))
    }

    fn room_load(&self, share: &str) -> Result<Vec<Line>> {
        store::read_json(&self.room_file(share)?).context("couldn't read the room")
    }

    /// A chat this machine shares, and whether `peer` (or `ME`) may use its room.
    fn room_check(st: &State, share: &str, peer: &str) -> Result<()> {
        let s = st.shares.iter().find(|s| s.id == share).ok_or_else(|| anyhow!("That isn't shared any more"))?;
        if s.kind != ShareKind::Chat {
            bail!("Only shared chats have a room");
        }
        if peer != ME && !s.members.iter().any(|m| m.peer == peer) {
            bail!("That isn't shared with you any more");
        }
        Ok(())
    }

    fn room_view(&self, share: &str, reader: &str, after: usize) -> Result<Value> {
        let lines = self.room_load(share)?;
        let st = self.lock();
        let gone = gone(&lines);
        let start = after.saturating_sub(gone).min(lines.len());
        let page: Vec<Value> = lines[start..(start + PAGE).min(lines.len())]
            .iter()
            .map(|l| {
                json!({
                    "id": l.id,
                    "name": Crew::name_of(&st, &l.from, &st.name),
                    "mine": l.from == reader,
                    "text": l.text,
                    "at": l.at,
                    "picture": l.picture.as_ref().map(|p| json!({"file": p.file, "name": p.name, "size": p.size})),
                })
            })
            .collect();
        Ok(json!({"ok": true, "total": gone + lines.len(), "start": gone + start, "lines": page}))
    }

    fn room_post(&self, share: &str, from: &str, text: &str, picture: Option<(&str, Vec<u8>)>) -> Result<Value> {
        let text = text.trim();
        if text.is_empty() && picture.is_none() {
            bail!("Nothing to send");
        }
        if text.chars().count() > MAX_TEXT {
            bail!("That message is too long");
        }
        Crew::room_check(&self.lock(), share, from)?;
        let id = code::random_hex(8);
        let picture = match picture {
            None => None,
            Some((name, bytes)) => {
                if bytes.len() as u64 > MAX_PICTURE {
                    bail!("That picture is too big (10 MB at most)");
                }
                let ext = picture_ext(&bytes).ok_or_else(|| anyhow!("Only PNG, JPEG, GIF and WebP pictures can go in the room"))?;
                let file = format!("{}.{ext}", code::random_hex(8));
                let dir = self.talk_dir().join("files");
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join(&file), &bytes).context("couldn't save the picture")?;
                let name: String = name.rsplit(['\\', '/']).next().unwrap_or("picture").chars().take(80).collect();
                Some(Picture { file, name, size: bytes.len() as u64 })
            }
        };
        let _guard = self.inner.talk.lock().unwrap_or_else(|e| e.into_inner());
        let mut lines = self.room_load(share)?;
        let n = gone(&lines) + lines.len() + 1;
        lines.push(Line { id: id.clone(), n, from: from.to_string(), text: text.to_string(), at: now_ms(), picture });
        let old: Vec<Line> = lines.drain(..lines.len().saturating_sub(KEEP)).collect();
        store::write_whole(&self.room_file(share)?, &serde_json::to_vec(&lines)?).context("couldn't save the room")?;
        for p in old.into_iter().filter_map(|l| l.picture) {
            let _ = std::fs::remove_file(self.talk_dir().join("files").join(p.file));
        }
        Ok(json!({"ok": true, "id": id}))
    }

    fn room_picture_path(&self, share: &str, peer: &str, file: &str) -> Result<PathBuf> {
        Crew::room_check(&self.lock(), share, peer)?;
        if !safe_file(file) || !self.room_load(share)?.iter().any(|l| l.picture.as_ref().is_some_and(|p| p.file == file)) {
            bail!("That picture isn't in this room");
        }
        let p = self.talk_dir().join("files").join(file);
        if !p.is_file() {
            bail!("That picture is gone");
        }
        Ok(p)
    }

    // ---- the owner, on this machine ----

    /// The room of a chat this machine shares, from message `after`.
    pub fn talk_read(&self, share: &str, after: usize) -> Result<Value> {
        Crew::room_check(&self.lock(), share, ME)?;
        self.room_view(share, ME, after)
    }

    /// Posts to the room of a chat this machine shares. `picture` is (file name, bytes).
    pub fn talk_post(&self, share: &str, text: &str, picture: Option<(&str, Vec<u8>)>) -> Result<Value> {
        self.room_post(share, ME, text, picture)
    }

    /// Where a picture of a room this machine keeps is stored.
    pub fn talk_picture(&self, share: &str, file: &str) -> Result<PathBuf> {
        self.room_picture_path(share, ME, file)
    }

    // ---- a guest, through the owner's app ----

    /// The room of a chat `peer` shares with me, from message `after`.
    pub async fn remote_talk_read(&self, peer: &str, share: &str, after: usize) -> Result<Value> {
        Ok(self.call(peer, &Request::TalkRead { share: share.into(), after }, &[]).await?.0)
    }

    /// Posts to the room of a chat `peer` shares with me.
    pub async fn remote_talk_post(&self, peer: &str, share: &str, text: &str, picture: Option<(&str, Vec<u8>)>) -> Result<Value> {
        let (name, bytes) = match picture {
            Some((n, b)) => {
                if b.len() as u64 > MAX_PICTURE {
                    bail!("That picture is too big (10 MB at most)");
                }
                if picture_ext(&b).is_none() {
                    bail!("Only PNG, JPEG, GIF and WebP pictures can go in the room");
                }
                (Some(n.to_string()), b)
            }
            None => (None, Vec::new()),
        };
        let req = Request::TalkPost { share: share.into(), text: text.into(), picture: name, key: code::random_hex(8) };
        Ok(self.call(peer, &req, &bytes).await?.0)
    }

    /// A picture from the room of a chat `peer` shares with me, saved on this PC (once).
    pub async fn remote_talk_picture(&self, peer: &str, share: &str, file: &str) -> Result<PathBuf> {
        if !safe_file(file) || !safe_id(peer) {
            bail!("bad picture name");
        }
        let dir = self.talk_dir().join("seen").join(peer);
        let path = dir.join(file);
        if path.is_file() {
            return Ok(path);
        }
        let (_, bytes) = self.call(peer, &Request::TalkPicture { share: share.into(), file: file.into() }, &[]).await?;
        if picture_ext(&bytes).is_none() {
            bail!("That isn't a picture");
        }
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&path, &bytes)?;
        Ok(path)
    }

    // ---- answering a guest ----

    pub(crate) fn serve_talk_read(&self, peer: &str, share: &str, after: usize) -> Result<Value> {
        Crew::room_check(&self.lock(), share, peer)?;
        self.room_view(share, peer, after)
    }

    pub(crate) fn serve_talk_post(&self, peer: &str, share: &str, text: &str, picture: Option<&str>, blob: Vec<u8>) -> Result<Value> {
        let picture = match picture {
            Some(name) if !blob.is_empty() => Some((name, blob)),
            Some(_) => bail!("The picture didn't arrive"),
            None if !blob.is_empty() => bail!("unexpected attachment"),
            None => None,
        };
        self.room_post(share, peer, text, picture)
    }

    pub(crate) fn serve_talk_picture(&self, peer: &str, share: &str, file: &str) -> Result<(Value, Vec<u8>)> {
        let p = self.room_picture_path(share, peer, file)?;
        Ok((json!({"ok": true}), std::fs::read(p)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_are_taken() {
        assert_eq!(picture_ext(b"\x89PNG\r\n\x1a\n...."), Some("png"));
        assert_eq!(picture_ext(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(picture_ext(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(picture_ext(b"MZ\x90\0"), None);
        assert_eq!(picture_ext(b"<svg"), None);
    }

    #[test]
    fn picture_names_cannot_leave_the_folder() {
        assert!(safe_file("0123456789abcdef.png"));
        assert!(!safe_file("../crew-key"));
        assert!(!safe_file("0123456789abcdef.exe"));
        assert!(!safe_file("..\\..\\0123456789abcdef.png"));
        assert!(!safe_id("../x"));
    }
}
