//! Shared chats: who sees which chat, and the queue of messages guests suggest.

use crate::host::{Change, ChatLine, ChatRef, Unconfirmed};
use crate::store::{now_ms, Member, Share, ShareKind, Suggestion, SuggestionState, State};
use crate::wire::Request;
use crate::{code, store, Crew};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use serde_json::{json, Value};

/// Longest message a guest can suggest.
const MAX_SUGGESTION: usize = 20_000;
/// Messages sent per chat read; the guest asks again for the rest.
const PAGE: usize = 200;

const APPROVAL: &str = "Waiting for approval";
const PAUSED: &str = "Waiting for approval: this chat runs without Claude's permission prompts, so auto-accept is paused";
const HELD: &str = "An earlier message to this chat isn't confirmed yet, so this one waits. Check the chat's Terminal, then dismiss that message or send it again.";
const HANDLED: &str = "That message was already handled";

/// `text` without control characters, except line breaks and tabs. Typed into a terminal, an escape
/// sequence could end the paste early and turn the rest of a message into keystrokes.
pub fn plain_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect()
}

/// [`plain_text`] with everything that doesn't show taken out: marks that reverse or hide text,
/// zero-width letters, tags, private-use characters and odd spaces. An assistant could hide
/// something in them, and a person must see all of what they approve.
pub fn clear_text(text: &str) -> String {
    let s: String = plain_text(text).chars().filter(|c| !hidden(*c)).map(|c| if c.is_whitespace() && !matches!(c, '\n' | '\t') { ' ' } else { c }).collect();
    s.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// A character that doesn't show, or changes how the text around it shows.
pub fn hidden(c: char) -> bool {
    matches!(c as u32,
            0xAD | 0x34F | 0x61C | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F
            | 0x2800 | 0x3164 | 0xE000..=0xF8FF | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFFC | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..=0x10FFFF)
}

#[test]
fn nothing_hidden_survives_clear_text() {
    let tags: String = "secret".chars().map(|c| char::from_u32(0xE0000 + c as u32).unwrap()).collect();
    assert_eq!(clear_text(&format!("Tests pass{tags}\u{200b}\u{202e} \u{fe01}\u{e001}\t \n\u{a0}ok\u{3164}")), "Tests pass\n ok");
    assert_eq!(clear_text("Größe: 5 €\n\tcode 日本 🐺"), "Größe: 5 €\n\tcode 日本 🐺");
}

#[derive(Serialize, Clone, Debug)]
pub struct MemberView {
    pub peer: String,
    pub name: String,
    pub auto: bool,
}

/// Something this machine shares.
#[derive(Serialize, Clone, Debug)]
pub struct ShareView {
    pub id: String,
    pub kind: ShareKind,
    pub title: String,
    pub members: Vec<MemberView>,
    pub chat: Option<ChatRef>,
    /// Repos: the shared branch and approval rule.
    pub branch: Option<String>,
    pub rule: Option<crate::Rule>,
    /// Repos: the folder on this machine (local view only).
    pub path: Option<String>,
    pub from: usize,
    pub created: i64,
    /// Suggestions waiting for approval.
    pub waiting: usize,
}

/// A suggested message, as the chat's owner sees it.
#[derive(Serialize, Clone, Debug)]
pub struct SuggestionView {
    pub id: String,
    pub share: String,
    pub share_title: String,
    pub peer: String,
    pub peer_name: String,
    pub text: String,
    pub at: i64,
    pub state: SuggestionState,
    pub note: String,
    /// Written by the guest's Claude through a partner link, not by the guest.
    pub claude: bool,
    /// Failed, but it may have arrived: check the chat before sending it again.
    pub unsure: bool,
}

/// What a guest's message looks like in the owner's chat, without the note a link's messages end with.
fn typed_as(who: &str, g: &Suggestion) -> String {
    plain_text(&if g.link.is_empty() {
        format!("[{who}, via Crew] {}", g.text)
    } else {
        format!("[Crew: from {who}'s assistant] {}", g.text)
    })
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether two messages, squashed, are the same one: `line` may go on (a link's note follows).
fn starts_as(line: &str, want: &str) -> bool {
    line == want || line.strip_prefix(want).is_some_and(|rest| rest.starts_with(" (Crew: a request from "))
}

/// Which of a chat's unconfirmed messages the transcript shows after all. Each line proves one
/// message, and only one written after that message was typed.
fn arrived(st: &State, share: &str, lines: &[ChatLine]) -> Vec<String> {
    let mut unsure: Vec<&Suggestion> = st.suggestions.iter().filter(|g| g.share == share && g.unsure && g.state == SuggestionState::Failed).collect();
    unsure.sort_by_key(|g| g.tried);
    if unsure.is_empty() {
        return vec![];
    }
    let said: Vec<(i64, String)> = lines.iter().filter(|l| l.role == "user").filter_map(|l| Some((l.at_ms()?, squash(&l.text)))).collect();
    let mut used = vec![false; said.len()];
    unsure
        .into_iter()
        .filter(|g| {
            let want = squash(&typed_as(&Crew::name_of(st, &g.peer, "You"), g));
            let hit = (0..said.len()).find(|&i| !used[i] && said[i].0 >= g.tried && starts_as(&said[i].1, &want));
            if let Some(i) = hit {
                used[i] = true;
            }
            hit.is_some()
        })
        .map(|g| g.id.clone())
        .collect()
}

/// Whether another message than `but` is unconfirmed in this chat.
fn unsure_in(st: &State, share: &str, but: &str) -> bool {
    st.suggestions.iter().any(|g| g.share == share && g.id != but && g.unsure && g.state == SuggestionState::Failed)
}

fn member<'a>(st: &'a State, share: &str, peer: &str) -> Result<(&'a Share, &'a Member)> {
    let s = st.shares.iter().find(|s| s.id == share).ok_or_else(|| anyhow!("That isn't shared any more"))?;
    let m = s.members.iter().find(|m| m.peer == peer).ok_or_else(|| anyhow!("That isn't shared with you any more"))?;
    Ok((s, m))
}

impl Crew {
    /// Everything this machine shares, newest first.
    pub fn shares(&self) -> Vec<ShareView> {
        let st = self.lock();
        let mut v: Vec<ShareView> = st
            .shares
            .iter()
            .map(|s| ShareView {
                id: s.id.clone(),
                kind: s.kind.clone(),
                title: s.title.clone(),
                members: s
                    .members
                    .iter()
                    .map(|m| MemberView { peer: m.peer.clone(), name: Crew::name_of(&st, &m.peer, "You"), auto: m.auto })
                    .collect(),
                chat: s.chat.clone(),
                branch: s.repo.as_ref().map(|r| r.branch.clone()),
                rule: s.repo.as_ref().map(|r| r.rule.clone()),
                path: s.repo.as_ref().map(|r| r.path.clone()),
                from: s.from,
                created: s.created,
                waiting: st.suggestions.iter().filter(|g| g.share == s.id && g.state == SuggestionState::Waiting).count(),
            })
            .collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.created));
        v
    }

    /// Shares a chat with `peers` (or changes who it's shared with, when it already is).
    /// `history`: they see the messages from before now too.
    pub async fn share_chat(&self, chat: ChatRef, title: &str, peers: &[String], history: bool) -> Result<String> {
        self.check_peers(peers)?;
        let existing = self.lock().shares.iter().find(|s| s.chat.as_ref().is_some_and(|c| c.id == chat.id)).map(|s| s.id.clone());
        if let Some(id) = existing {
            self.set_members(&id, peers)?;
            return Ok(id);
        }
        let from = if history {
            0
        } else {
            let host = self.inner.host.clone();
            let c = chat.clone();
            tokio::task::spawn_blocking(move || host.chat_read(&c)).await??.len()
        };
        let id = code::random_hex(8);
        let title = if title.trim().is_empty() { chat.name.clone() } else { title.trim().chars().take(80).collect() };
        let share = Share {
            id: id.clone(),
            kind: ShareKind::Chat,
            title,
            chat: Some(chat),
            repo: None,
            from,
            since: 0,
            members: peers.iter().map(|p| Member { peer: p.clone(), auto: false }).collect(),
            created: now_ms(),
        };
        self.update(|st| {
            st.shares.push(share);
            Ok(())
        })?;
        self.inner.host.changed(Change::Shares);
        Ok(id)
    }

    pub(crate) fn check_peers(&self, peers: &[String]) -> Result<()> {
        let st = self.lock();
        for p in peers {
            let peer = st.peers.iter().find(|x| &x.id == p).ok_or_else(|| anyhow!("Not paired with one of those people"))?;
            if !peer.confirmed {
                bail!("Check the security code with {} first", peer.name);
            }
        }
        Ok(())
    }

    /// Sets who a share is shared with. People who stay keep their auto-accept setting.
    pub fn set_members(&self, share: &str, peers: &[String]) -> Result<()> {
        self.check_peers(peers)?;
        self.update(|st| {
            let s = st.shares.iter_mut().find(|s| s.id == share).ok_or_else(|| anyhow!("Not shared"))?;
            let old = std::mem::take(&mut s.members);
            s.members = peers
                .iter()
                .map(|p| Member { peer: p.clone(), auto: old.iter().find(|m| &m.peer == p).is_some_and(|m| m.auto) })
                .collect();
            // Messages from people taken off the chat no longer go anywhere.
            let keep: Vec<String> = peers.to_vec();
            let sid = share.to_string();
            st.suggestions.retain(|g| !(g.share == sid && g.state == SuggestionState::Waiting && !keep.contains(&g.peer)));
            Ok(())
        })?;
        let keep = peers.to_vec();
        self.end_links(|l| l.share == share && !keep.contains(&l.guest), "Ended: the chat isn't shared with them any more");
        self.inner.host.changed(Change::Shares);
        Ok(())
    }

    /// Lets `peer`'s messages in this chat go straight to Claude (or back to waiting for approval).
    pub fn set_auto(&self, share: &str, peer: &str, auto: bool) -> Result<()> {
        self.update(|st| {
            let s = st.shares.iter_mut().find(|s| s.id == share).ok_or_else(|| anyhow!("Not shared"))?;
            if s.kind != ShareKind::Chat {
                bail!("Auto-accept is for chats");
            }
            if auto && s.chat.as_ref().is_some_and(|c| c.id.starts_with("codex:")) {
                bail!("Codex suggestions need owner approval");
            }
            let m = s.members.iter_mut().find(|m| m.peer == peer).ok_or_else(|| anyhow!("They aren't in this chat"))?;
            m.auto = auto;
            Ok(())
        })?;
        if !auto {
            // Kept-back messages of theirs wait for a yes now, even if auto-accept comes back on.
            let st = self.lock();
            let theirs = |id: &String| st.suggestions.iter().any(|g| &g.id == id && g.share == share && g.peer == peer);
            self.inner.held.lock().unwrap_or_else(|e| e.into_inner()).retain(|id| !theirs(id));
        }
        self.inner.host.changed(Change::Shares);
        Ok(())
    }

    /// Stops sharing. Waiting suggestions for it are dropped.
    pub fn unshare(&self, share: &str) -> Result<()> {
        self.update(|st| {
            st.shares.retain(|s| s.id != share);
            st.suggestions.retain(|g| !(g.share == share && g.state == SuggestionState::Waiting));
            Ok(())
        })?;
        self.end_links(|l| l.share == share, "Ended: the chat isn't shared any more");
        self.inner.host.changed(Change::Shares);
        Ok(())
    }

    /// Suggestions to chats this machine shares: waiting ones first, then the latest others.
    pub fn suggestions(&self) -> Vec<SuggestionView> {
        let st = self.lock();
        let mut v: Vec<SuggestionView> = st
            .suggestions
            .iter()
            .map(|g| SuggestionView {
                id: g.id.clone(),
                share: g.share.clone(),
                share_title: st.shares.iter().find(|s| s.id == g.share).map(|s| s.title.clone()).unwrap_or_default(),
                peer: g.peer.clone(),
                peer_name: if g.link.is_empty() { Crew::name_of(&st, &g.peer, "You") } else { format!("{}'s assistant", Crew::name_of(&st, &g.peer, "Someone")) },
                text: plain_text(&g.text),
                at: g.at,
                state: g.state.clone(),
                note: g.note.clone(),
                claude: !g.link.is_empty(),
                unsure: g.unsure,
            })
            .collect();
        v.sort_by(|a, b| (b.state == SuggestionState::Waiting).cmp(&(a.state == SuggestionState::Waiting)).then(b.at.cmp(&a.at)));
        v.truncate(100);
        v
    }

    /// Approve (optionally with your edits) or reject a waiting suggestion. One that couldn't be
    /// sent can be approved again, or put away.
    pub async fn decide(&self, id: &str, approve: bool, text: Option<&str>) -> Result<()> {
        // An unconfirmed one may have arrived since: look before sending it a second time.
        let unsure = self.lock().suggestions.iter().find(|g| g.id == id && g.unsure).map(|g| g.share.clone());
        if let Some(share) = &unsure {
            self.settle(share).await?;
        }
        if approve && self.inner.queued.lock().unwrap_or_else(|e| e.into_inner()).contains(id) {
            bail!("That message is already on its way");
        }
        let edited = text.map(|t| plain_text(t).trim().to_string()).filter(|t| !t.is_empty());
        let mut sent_before = None;
        self.update(|st| {
            // Checked with the state locked: a message is marked as being typed under the same lock.
            if self.inner.sending.lock().unwrap_or_else(|e| e.into_inner()).contains(id) {
                bail!("That message is being sent right now");
            }
            let g = st.suggestions.iter_mut().find(|g| g.id == id).ok_or_else(|| anyhow!("That message is gone"))?;
            if !matches!(g.state, SuggestionState::Waiting | SuggestionState::Failed) {
                bail!(HANDLED);
            }
            if !approve {
                g.note = if g.unsure { "Not confirmed".into() } else { "Not sent".into() };
                g.state = SuggestionState::Rejected;
                g.unsure = false;
            } else if let Some(t) = &edited {
                sent_before = g.unsure.then(|| g.text.clone());
                g.text = t.chars().take(MAX_SUGGESTION).collect();
            }
            Ok(())
        })?;
        if approve {
            let r = self.deliver(id, false).await;
            if let (Some(t), Err(e)) = (sent_before, &r) {
                if !e.is::<Unconfirmed>() {
                    // The edited version never went: keep looking for the one that may have.
                    let _ = self.update(|st| {
                        if let Some(g) = st.suggestions.iter_mut().find(|g| g.id == id && g.unsure) {
                            g.text = t;
                        }
                        Ok(())
                    });
                }
            }
            r
        } else {
            if unsure.is_some() {
                self.unhold(id);
            }
            self.inner.host.changed(Change::Suggestions);
            Ok(())
        }
    }

    /// Reads a shared chat and marks the unconfirmed messages it shows as sent.
    async fn settle(&self, share: &str) -> Result<()> {
        let Some(chat) = self.lock().shares.iter().find(|s| s.id == share).and_then(|s| s.chat.clone()) else { return Ok(()) };
        let host = self.inner.host.clone();
        let lines = tokio::task::spawn_blocking(move || host.chat_read(&chat)).await??;
        self.settle_with(share, &lines);
        Ok(())
    }

    fn settle_with(&self, share: &str, lines: &[ChatLine]) {
        if arrived(&self.lock(), share, lines).is_empty() {
            return;
        }
        let _ = self.update(|st| {
            for id in arrived(st, share, lines) {
                let Some(g) = st.suggestions.iter_mut().find(|g| g.id == id) else { continue };
                g.state = SuggestionState::Sent;
                g.unsure = false;
                g.note.clear();
                let link = g.link.clone();
                if let Some(l) = st.links.iter_mut().find(|l| l.id == link) {
                    l.intro_sent = true;
                }
            }
            Ok(())
        });
        self.inner.host.changed(Change::Suggestions);
        self.release(share);
    }

    /// Sends the auto-accepted messages that were kept back in `share`, once nothing there is
    /// unconfirmed any more. Every check is made again when each one's turn comes.
    fn release(&self, share: &str) {
        let ids: Vec<String> = {
            let st = self.lock();
            if unsure_in(&st, share, "") {
                return;
            }
            let here = |id: &String| st.suggestions.iter().any(|g| &g.id == id && g.share == share);
            let mut held = self.inner.held.lock().unwrap_or_else(|e| e.into_inner());
            let (go, stay) = std::mem::take(&mut *held).into_iter().partition(here);
            *held = stay;
            go
        };
        if ids.is_empty() {
            return;
        }
        let c = Crew { inner: self.inner.clone() };
        let go: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> = Box::pin(async move {
            for id in ids {
                let _ = c.deliver(&id, true).await;
            }
        });
        tokio::spawn(go);
    }

    /// An unconfirmed message was put away. Its text may still sit in the chat's message box, so
    /// what was kept back behind it doesn't go by itself any more: each one waits for a yes.
    fn unhold(&self, id: &str) {
        let _ = self.update(|st| {
            let share = st.suggestions.iter().find(|g| g.id == id).map(|g| g.share.clone()).unwrap_or_default();
            let mut held = self.inner.held.lock().unwrap_or_else(|e| e.into_inner());
            for g in st.suggestions.iter_mut().filter(|g| g.share == share && g.state == SuggestionState::Waiting) {
                if held.contains(&g.id) {
                    g.note = APPROVAL.into();
                    held.retain(|h| h != &g.id);
                }
            }
            Ok(())
        });
    }

    /// Keeps looking for an unconfirmed message for a while: Claude often takes it a little later.
    fn watch_for(&self, id: &str, share: &str) {
        let weak = std::sync::Arc::downgrade(&self.inner);
        let (id, share) = (id.to_string(), share.to_string());
        tokio::spawn(async move {
            for i in 0..50u64 {
                tokio::time::sleep(std::time::Duration::from_secs(if i < 10 { 3 } else { 15 })).await;
                let Some(inner) = weak.upgrade() else { return };
                let c = Crew { inner };
                let _ = c.settle(&share).await;
                if !c.lock().suggestions.iter().any(|g| g.id == id && g.unsure) {
                    return;
                }
            }
        });
    }

    /// The app continued one of its chats as a new session (new ids): shares and links on the old
    /// one follow it, so friends keep seeing the conversation and their messages keep reaching it.
    pub fn chat_moved(&self, old: &ChatRef, new: &ChatRef) -> Result<()> {
        // Looked at first: nearly every chat that moves has nothing to do with Crew.
        if !store::chat_moved(&mut self.lock().clone(), old, new) {
            return Ok(());
        }
        self.update(|st| {
            store::chat_moved(st, old, new);
            Ok(())
        })?;
        self.inner.host.changed(Change::Shares);
        Ok(())
    }

    /// Sends a suggestion to its chat, labelled with who wrote it. `auto`: nobody approved it, so it
    /// goes only while auto-accept is still on when its turn comes; otherwise it stays Waiting
    /// (which is not an error).
    async fn deliver(&self, id: &str, auto: bool) -> Result<()> {
        if !self.inner.queued.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string()) {
            bail!("That message is already on its way");
        }
        let r = self.deliver_now(id, auto).await;
        self.inner.sending.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        self.inner.queued.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        r
    }

    /// The last look before a message is typed (it may have waited minutes for its turn): says why
    /// not, or marks it as being typed, after which "Don't send" is too late.
    fn may_type(&self, id: &str, auto: bool) -> std::result::Result<(), String> {
        if auto {
            let chat = {
                let st = self.lock();
                st.suggestions.iter().find(|g| g.id == id).and_then(|g| st.shares.iter().find(|s| s.id == g.share)).and_then(|s| s.chat.clone())
            };
            if chat.is_some_and(|c| self.inner.host.chat_prompts_off(&c)) {
                return Err(PAUSED.into());
            }
        }
        let st = self.lock();
        let g = st.suggestions.iter().find(|g| g.id == id).ok_or("That message is gone")?;
        if !matches!(g.state, SuggestionState::Waiting | SuggestionState::Failed) {
            return Err(HANDLED.into());
        }
        if auto {
            match member(&st, &g.share, &g.peer) {
                Ok((_, m)) if m.auto => {}
                Ok(_) => return Err(APPROVAL.into()),
                Err(e) => return Err(e.to_string()),
            }
        }
        self.inner.sending.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string());
        Ok(())
    }

    /// Leaves a message unsent, with the reason on it.
    fn stays(&self, id: &str, auto: bool, why: &str) -> Result<()> {
        let _ = self.update(|st| {
            if let Some(g) = st.suggestions.iter_mut().find(|g| g.id == id && g.state == SuggestionState::Waiting) {
                g.note = why.to_string();
            }
            Ok(())
        });
        self.inner.host.changed(Change::Suggestions);
        if auto {
            Ok(())
        } else {
            Err(anyhow!(why.to_string()))
        }
    }

    async fn deliver_now(&self, id: &str, auto: bool) -> Result<()> {
        let share = self.lock().suggestions.iter().find(|g| g.id == id).map(|g| g.share.clone()).ok_or_else(|| anyhow!("That message is gone"))?;
        let _turn = self.queue_for(&format!("chat {share}")).await;
        // An unconfirmed message may still sit in the chat's message box: typing behind it would
        // submit two people's texts as one.
        if unsure_in(&self.lock(), &share, id) {
            let _ = self.settle(&share).await;
            let held = {
                let st = self.lock();
                let held = unsure_in(&st, &share, id);
                if held && auto {
                    let mut h = self.inner.held.lock().unwrap_or_else(|e| e.into_inner());
                    if !h.iter().any(|x| x == id) {
                        h.push(id.to_string());
                    }
                }
                held
            };
            if held {
                return self.stays(id, auto, HELD);
            }
        }
        let (chat, text, share, intro_for) = {
            let st = self.lock();
            let g = st.suggestions.iter().find(|g| g.id == id).ok_or_else(|| anyhow!("That message is gone"))?;
            if !matches!(g.state, SuggestionState::Waiting | SuggestionState::Failed) {
                bail!(HANDLED);
            }
            let s = st.shares.iter().find(|s| s.id == g.share).ok_or_else(|| anyhow!("That chat isn't shared any more"))?;
            let chat = s.chat.clone().ok_or_else(|| anyhow!("Not a chat"))?;
            let who = Crew::name_of(&st, &g.peer, "You");
            if g.link.is_empty() {
                (chat, typed_as(&who, g), s.id.clone(), None)
            } else {
                // From the guest's Claude: framed so it never reads as a person, and the first one
                // on a link carries the full explanation for the owner's Claude.
                let mut text = crate::partner::framed(&who, &g.text, &self.inner.host.partner_command(), &g.link);
                let first = st.links.iter().find(|l| l.id == g.link).is_some_and(|l| !l.intro_sent);
                if first {
                    text.push_str("\n\n");
                    text.push_str(&self.partner_rules_owner(&st, &g.link, &who, &s.title));
                }
                (chat, text, s.id.clone(), first.then(|| g.link.clone()))
            }
        };
        let host = self.inner.host.clone();
        let tried = now_ms();
        let (old, c) = (chat.clone(), chat);
        let (me, mid) = (Crew { inner: self.inner.clone() }, id.to_string());
        let (res, stop) = tokio::task::spawn_blocking(move || {
            let stop = std::cell::RefCell::new(None);
            let still = || {
                *stop.borrow_mut() = me.may_type(&mid, auto).err();
                stop.borrow().is_none()
            };
            let res = host.chat_send_if(&c, &text, &still);
            (res, stop.into_inner())
        })
        .await?;
        if let Some(why) = stop.filter(|_| res.is_err()) {
            return self.stays(id, auto, &why);
        }
        let unsure = res.as_ref().is_err_and(|e| e.is::<Unconfirmed>());
        let out = self.update(|st| {
            let g = st.suggestions.iter_mut().find(|g| g.id == id).ok_or_else(|| anyhow!("That message is gone"))?;
            // An earlier try that may have arrived still may, however this one went: keep looking
            // for it from when it was typed.
            if !g.unsure {
                g.tried = tried;
            }
            g.unsure = unsure || (g.unsure && res.is_err());
            let still_unsure = g.unsure;
            match &res {
                Ok(new_ref) => {
                    g.state = SuggestionState::Sent;
                    g.note.clear();
                    if let Some(link) = &intro_for {
                        if let Some(l) = st.links.iter_mut().find(|l| &l.id == link) {
                            l.intro_sent = true;
                        }
                    }
                    store::chat_moved(st, &old, new_ref);
                }
                Err(e) => {
                    g.state = SuggestionState::Failed;
                    g.note = e.to_string().chars().take(300).collect();
                }
            }
            Ok(still_unsure)
        });
        self.inner.host.changed(Change::Suggestions);
        if out? {
            self.watch_for(id, &share);
        } else {
            self.release(&share);
        }
        res.map(|_| ())
    }

    // ---- answering a guest ----

    pub(crate) fn shares_for(&self, peer: &str) -> Value {
        let st = self.lock();
        let list: Vec<Value> = st
            .shares
            .iter()
            .filter_map(|s| {
                let m = s.members.iter().find(|m| m.peer == peer)?;
                Some(json!({
                    "id": s.id,
                    "kind": s.kind,
                    "title": s.title,
                    "auto": m.auto,
                    "branch": s.repo.as_ref().map(|r| r.branch.clone()),
                    "rule": s.repo.as_ref().map(|r| r.rule.clone()),
                    "members": s.members.iter().map(|m| Crew::name_of(&st, &m.peer, "")).collect::<Vec<_>>(),
                }))
            })
            .collect();
        json!({"ok": true, "owner": st.name, "shares": list, "folders": Crew::folders_for(&st, peer), "partner": st.partner_allowed})
    }

    pub(crate) async fn serve_chat_read(&self, peer: &str, share: &str, after: usize) -> Result<Value> {
        let (chat, from, since, title, auto) = {
            let st = self.lock();
            let (s, m) = member(&st, share, peer)?;
            (s.chat.clone().ok_or_else(|| anyhow!("Not a chat"))?, s.from, s.since, s.title.clone(), m.auto)
        };
        let host = self.inner.host.clone();
        let c = chat.clone();
        let (lines, prompts_off) = tokio::task::spawn_blocking(move || (host.chat_read(&c), host.chat_prompts_off(&c))).await?;
        let mut lines = lines?;
        self.settle_with(share, &lines);
        let visible = if since > 0 {
            // A line with no time could be from before the chat was shared: not shown.
            lines.retain(|l| l.at_ms().is_some_and(|t| t >= since));
            &lines[..]
        } else {
            &lines[from.min(lines.len())..]
        };
        let start = after.min(visible.len());
        let page = &visible[start..(start + PAGE).min(visible.len())];
        let mine: Vec<Value> = {
            let st = self.lock();
            let mut v: Vec<&Suggestion> = st.suggestions.iter().filter(|g| g.share == share && g.peer == peer).collect();
            v.sort_by_key(|g| g.at);
            v.iter()
                .rev()
                .take(30)
                .rev()
                .map(|g| json!({"id": g.id, "text": g.text, "at": g.at, "state": g.state, "note": g.note, "unsure": g.unsure}))
                .collect()
        };
        Ok(json!({
            "ok": true,
            "title": title,
            "total": visible.len(),
            "start": start,
            "lines": page,
            "mine": mine,
            "auto": auto && !prompts_off,
        }))
    }

    pub(crate) async fn serve_suggest(&self, peer: &str, share: &str, text: &str) -> Result<Value> {
        self.suggest_from(peer, share, text, "").await
    }

    /// A message for a shared chat from a guest (`link` empty) or from the guest's Claude through
    /// a partner link. Both take the same way in: approval, auto-accept and the permission-prompt
    /// rule are the same for either.
    pub(crate) async fn suggest_from(&self, peer: &str, share: &str, text: &str, link: &str) -> Result<Value> {
        let text = plain_text(text);
        let text = text.trim();
        if text.is_empty() {
            bail!("Nothing to send");
        }
        if text.chars().count() > MAX_SUGGESTION {
            bail!("That message is too long");
        }
        let (chat, auto) = {
            let st = self.lock();
            let (s, m) = member(&st, share, peer)?;
            if st.suggestions.iter().filter(|g| g.peer == peer && g.state == SuggestionState::Waiting).count() >= 50 {
                bail!("You have 50 messages waiting already. Wait for them to be handled.");
            }
            (s.chat.clone().ok_or_else(|| anyhow!("Not a chat"))?, m.auto)
        };
        let prompts_off = if auto {
            let host = self.inner.host.clone();
            tokio::task::spawn_blocking(move || host.chat_prompts_off(&chat)).await?
        } else {
            false
        };
        let id = code::random_hex(8);
        let note = if auto && prompts_off {
            PAUSED.to_string()
        } else if auto {
            String::new()
        } else {
            APPROVAL.to_string()
        };
        let g = Suggestion {
            id: id.clone(),
            share: share.to_string(),
            peer: peer.to_string(),
            text: text.to_string(),
            at: now_ms(),
            state: SuggestionState::Waiting,
            note,
            link: link.to_string(),
            tried: 0,
            unsure: false,
        };
        self.update(|st| {
            st.suggestions.push(g);
            // Keep the file small: old handled messages go.
            let handled = st.suggestions.iter().filter(|g| g.state != SuggestionState::Waiting).count();
            if handled > 500 {
                let mut n = handled - 500;
                st.suggestions.retain(|g| {
                    if n > 0 && g.state != SuggestionState::Waiting {
                        n -= 1;
                        false
                    } else {
                        true
                    }
                });
            }
            Ok(())
        })?;
        if auto && !prompts_off {
            let r = self.deliver(&id, true).await;
            // What became of it: its turn may have come after the owner changed their mind.
            let now = self.lock().suggestions.iter().find(|g| g.id == id).map(|g| (g.state.clone(), g.unsure, g.note.clone()));
            let (state, unsure, note) = match now {
                Some((SuggestionState::Sent, ..)) => ("sent", false, String::new()),
                Some((SuggestionState::Waiting, _, note)) => ("waiting", false, note),
                Some((SuggestionState::Failed, unsure, note)) => ("failed", unsure, r.err().map_or(note, |e| e.to_string())),
                Some((SuggestionState::Rejected, _, note)) => ("failed", false, note),
                None => ("failed", false, "That isn't shared with you any more".to_string()),
            };
            return Ok(json!({"ok": true, "id": id, "state": state, "unsure": unsure, "note": note}));
        }
        self.inner.host.changed(Change::Suggestions);
        Ok(json!({"ok": true, "id": id, "state": "waiting"}))
    }

    // ---- as a guest ----

    /// What `peer` shares with me.
    pub async fn remote_shares(&self, peer: &str) -> Result<Value> {
        Ok(self.call(peer, &Request::Shares, &[]).await?.0)
    }

    /// A chat `peer` shares with me, from message `after`.
    pub async fn remote_chat(&self, peer: &str, share: &str, after: usize) -> Result<Value> {
        Ok(self.call(peer, &Request::ChatRead { share: share.into(), after }, &[]).await?.0)
    }

    /// Suggest a message in a chat `peer` shares with me.
    pub async fn remote_suggest(&self, peer: &str, share: &str, text: &str) -> Result<Value> {
        Ok(self.call(peer, &Request::Suggest { share: share.into(), text: text.into(), key: code::random_hex(8) }, &[]).await?.0)
    }
}
