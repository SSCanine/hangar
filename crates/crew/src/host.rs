//! What the app (Hangar or another app built on this crate) does for Crew: read and send to its own
//! Claude chats, and hear about changes. Crew never touches a chat except through these.

use serde::{Deserialize, Serialize};

/// One Claude chat on this machine, as the app identifies it.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq, Default)]
pub struct ChatRef {
    pub id: String,
    pub session_id: String,
    pub cwd: String,
    pub name: String,
}

/// One message in a chat.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct ChatLine {
    /// "user" or "assistant".
    pub role: String,
    pub text: String,
    /// When it was written, as the transcript gives it.
    #[serde(default)]
    pub at: String,
}

/// What changed, so the app can refresh a view or show a badge.
#[derive(Clone, Copy, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Peers,
    Shares,
    Suggestions,
    Proposals,
    /// Remote help: a question, a session starting, changing or ending.
    Assist,
    /// Partner Claudes: a link starting, a message between the Claudes, a pause or an end.
    Partner,
    /// Shared folders: one shared or followed, files that moved, a comparison done.
    Folders,
}

pub trait Host: Send + Sync + 'static {
    /// Every message of the chat so far, oldest first. Called off the async runtime.
    fn chat_read(&self, chat: &ChatRef) -> anyhow::Result<Vec<ChatLine>>;
    /// Sends `text` as the next message. Returns the chat as it is afterwards: an app may
    /// continue a finished chat as a new session with new ids. Called off the async runtime.
    fn chat_send(&self, chat: &ChatRef, text: &str) -> anyhow::Result<ChatRef>;
    /// True when the chat runs without Claude's permission prompts. Crew then holds every guest
    /// message for approval, even from guests set to auto-accept.
    fn chat_prompts_off(&self, chat: &ChatRef) -> bool;
    /// Something changed. Default: nothing.
    fn changed(&self, _what: Change) {}
    /// This machine's Claude usage numbers, for friends it is shared with (see `usage.rs` for
    /// the fields). Called off the async runtime. Default: none to share.
    fn usage(&self) -> Option<serde_json::Value> {
        None
    }
    /// The command a Claude chat on this machine runs to message its partner Claude, without
    /// the link and the text: the app's own program and `crew say`, quoted for any shell.
    fn partner_command(&self) -> String {
        "crew say".into()
    }
    /// Moves a file Crew no longer needs to the Recycle Bin. False when it couldn't: Crew then
    /// keeps the file. Default: keep everything.
    fn recycle(&self, _path: &std::path::Path) -> bool {
        false
    }
    /// The desktop remote help shares (screens, capture, input). Default: this computer's own,
    /// where supported. Tests give a fake.
    fn desk(&self) -> Option<std::sync::Arc<dyn crate::assist::Desk>> {
        crate::assist::system_desk()
    }
}
