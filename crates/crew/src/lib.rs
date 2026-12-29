//! Crew: work with other people's copies of the app, across the internet.
//!
//! - **Pairing.** One person makes an invite (a line of text they send privately). The other pastes
//!   it. Both screens then show the same 16-digit security code; each person checks it with the
//!   other (in person, on a call) and confirms. Until a side confirms, it answers nothing but the
//!   pairing hello.
//! - **Shared chats.** You pick a chat and who sees it. They read it live and suggest messages. Each
//!   suggestion waits for your approval unless you set that person to auto-accept in that chat; a
//!   chat running without Claude's permission prompts always waits.
//! - **Shared repos.** You pick a repo folder and who's in. They clone it, work on branches with
//!   their own Claude, and propose them back. A proposal merges on your machine once the others
//!   approve (everyone, or any one, as you set). Anyone can branch off and keep their own copy.
//!
//! - **Shared folders.** You pick a folder and who's in. They keep a copy that can update by itself,
//!   and, where you allow it, send their changes back. Nothing is overwritten without a kept copy.
//!
//! Connections are iroh QUIC: direct between the two machines when possible, otherwise through a
//! public relay that only forwards encrypted bytes. Each machine is known by its public key.

pub mod assist;
pub mod code;
mod dns;
pub mod git;
pub mod host;
pub mod outbox;
pub mod partner;
pub mod phone;
pub mod store;
pub mod wire;

mod chat;
pub mod folder;
mod repo;
mod talk;
mod usage;
mod codex_counts;
pub use codex_counts::codex_counts;

pub use chat::{hidden, plain_text, ShareView, SuggestionView};
pub use host::{codex_line, Change, ChatLine, ChatRef, Host, Unconfirmed};
pub use repo::ProposalView;
pub use usage::{clean_usage, FriendUsage};
pub use assist::{AssistStatus, LogEntry as AssistLogEntry};
pub use store::{LinkState, Member, Rule, ShareKind};
pub use wire::PartnerAction;

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use iroh::endpoint::{presets, Connection};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use store::{now_ms, Peer, State};
use wire::{Request, ALPN, PROTO};

/// How long an invite works.
pub const INVITE_MINUTES: i64 = 30;
/// Wrong invite secrets tolerated before every open invite is cancelled.
const BAD_INVITES: u32 = 10;
const TICKET_PREFIX: &str = "crew1.";

/// Where connections go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Net {
    /// Direct when possible, public relays otherwise, and lookup of peers by key. The normal mode.
    Internet,
    /// This machine's own addresses only, no relays and no lookup. For tests.
    Local,
}

#[derive(Serialize, Deserialize)]
struct Ticket {
    v: u32,
    addr: EndpointAddr,
    secret: String,
    name: String,
}

struct Invite {
    secret: String,
    expires: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Status {
    /// This machine's public key.
    pub id: String,
    pub name: String,
    pub app: String,
    /// Reachable from the internet (a relay connection is up).
    pub online: bool,
    /// Open invites, with when they stop working (ms).
    pub invites: Vec<i64>,
}

#[derive(Serialize, Clone, Debug)]
pub struct PeerView {
    pub id: String,
    pub name: String,
    pub app: String,
    pub code: String,
    pub confirmed: bool,
    pub invited_me: bool,
    pub added: i64,
    pub last_seen: i64,
    /// I let them see my Claude usage numbers.
    pub share_usage: bool,
}

impl From<&Peer> for PeerView {
    fn from(p: &Peer) -> Self {
        PeerView {
            id: p.id.clone(),
            name: p.name.clone(),
            app: p.app.clone(),
            code: p.code.clone(),
            confirmed: p.confirmed,
            invited_me: p.invited_me,
            added: p.added,
            last_seen: p.last_seen,
            share_usage: p.share_usage,
        }
    }
}

/// The running Crew service. Cheap to clone.
#[derive(Clone)]
pub struct Crew {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    app: String,
    ep: Endpoint,
    host: Arc<dyn Host>,
    state: Mutex<State>,
    invites: Mutex<Vec<Invite>>,
    bad_invites: AtomicU32,
    conns: tokio::sync::Mutex<HashMap<String, Connection>>,
    online: AtomicBool,
    /// One room file write at a time.
    talk: Mutex<()>,
    /// Remote help sessions.
    assist: assist::Hub,
    /// One partner link log write at a time.
    partner: Mutex<()>,
    /// Guest messages on their way (waiting for their turn or being typed), so two clicks never
    /// send one twice.
    queued: Mutex<HashSet<String>>,
    /// The ones being typed into a chat right now: too late to call them off.
    sending: Mutex<HashSet<String>>,
    /// Auto-accepted messages kept back behind an unconfirmed one, in order. They go when it is
    /// found in the chat.
    held: Mutex<Vec<String>>,
    /// One send at a time per chat (see [`Crew::queue_for`]).
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Requests that must take effect once, with their answers, newest last (see [`Crew::once`]).
    done: Mutex<VecDeque<(String, Arc<tokio::sync::Mutex<Option<Value>>>)>>,
    /// Shared folders: what is known about each copy, and one change at a time.
    folders: folder::Hub,
}

fn load_key(dir: &Path) -> Result<SecretKey> {
    load_key_file(dir, "crew-key")
}

/// Reads (or makes, the first time) the endpoint key kept in `dir/name`.
pub(crate) fn load_key_file(dir: &Path, name: &str) -> Result<SecretKey> {
    let f = dir.join(name);
    match std::fs::read_to_string(&f) {
        Ok(t) => {
            let b = hex::decode(t.trim()).with_context(|| format!("{name} is damaged"))?;
            let arr: [u8; 32] = b.try_into().map_err(|_| anyhow!("{name} is damaged"))?;
            return Ok(SecretKey::from_bytes(&arr));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        // Making a new key here would end every pairing.
        Err(e) => return Err(anyhow!("couldn't read {name}: {e}")),
    }
    std::fs::create_dir_all(dir)?;
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| anyhow!("no randomness: {e}"))?;
    std::fs::write(&f, hex::encode(b))?;
    Ok(SecretKey::from_bytes(&b))
}

fn key_bytes(id: &EndpointId) -> [u8; 32] {
    *id.as_bytes()
}

pub fn ticket_encode(addr: &EndpointAddr, secret: &str, name: &str) -> String {
    let t = Ticket { v: 1, addr: addr.clone(), secret: secret.into(), name: name.into() };
    let j = serde_json::to_vec(&t).unwrap_or_default();
    format!("{TICKET_PREFIX}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(j))
}

fn ticket_decode(s: &str) -> Result<Ticket> {
    // People paste invites out of chat apps: tolerate spaces, line breaks and quotes around it.
    let s: String = s.chars().filter(|c| !c.is_whitespace() && *c != '"' && *c != '`').collect();
    let body = s.strip_prefix(TICKET_PREFIX).ok_or_else(|| anyhow!("That isn't a Crew invite. It starts with {TICKET_PREFIX}"))?;
    let j = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(body).map_err(|_| anyhow!("The invite is cut off or changed. Copy the whole thing again."))?;
    let t: Ticket = serde_json::from_slice(&j).map_err(|_| anyhow!("The invite is cut off or changed. Copy the whole thing again."))?;
    if t.v != 1 {
        bail!("This invite is from a newer version. Update the app.");
    }
    Ok(t)
}

impl Crew {
    /// Starts Crew: loads or creates this machine's key in `dir`, opens the network endpoint and
    /// starts answering paired peers. `app` is shown to peers, e.g. "Hangar 0.1.0".
    pub async fn start(dir: &Path, app: &str, host: Arc<dyn Host>, net: Net) -> Result<Crew> {
        let key = load_key(dir)?;
        let state = store::load(dir).context("couldn't read Crew's settings (crew.json)")?;
        let builder = match net {
            Net::Internet => Endpoint::builder(presets::N0).dns_resolver(dns::resolver()),
            Net::Local => Endpoint::builder(presets::Minimal),
        };
        let host_desk = host.desk();
        // How much may be under way at once: the usual 1.25 MB a stream holds a big file to about
        // 200 Mbit/s between two homes. The second number is what one friend can make this app keep.
        let transport = iroh::endpoint::QuicTransportConfig::builder()
            .stream_receive_window((4u32 << 20).into())
            .receive_window((256u32 << 20).into())
            .send_window(32 << 20)
            .build();
        let ep = builder.secret_key(key).alpns(vec![ALPN.to_vec()]).transport_config(transport).bind().await.map_err(|e| anyhow!("couldn't open the network: {e}"))?;
        let crew = Crew {
            inner: Arc::new(Inner {
                dir: dir.to_path_buf(),
                app: app.to_string(),
                ep,
                host,
                state: Mutex::new(state),
                invites: Mutex::new(Vec::new()),
                bad_invites: AtomicU32::new(0),
                conns: tokio::sync::Mutex::new(HashMap::new()),
                online: AtomicBool::new(net == Net::Local),
                talk: Mutex::new(()),
                assist: assist::Hub::new(host_desk),
                partner: Mutex::new(()),
                queued: Mutex::new(HashSet::new()),
                sending: Mutex::new(HashSet::new()),
                held: Mutex::new(Vec::new()),
                turns: Mutex::new(HashMap::new()),
                done: Mutex::new(VecDeque::new()),
                folders: folder::Hub::load(dir),
            }),
        };
        let c = crew.clone();
        tokio::spawn(async move { c.accept_loop().await });
        // Remote help questions and sessions run out on time.
        let weak = Arc::downgrade(&crew.inner);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                let Some(inner) = weak.upgrade() else { break };
                Crew { inner }.assist_tick();
            }
        });
        // Messages chats on this machine left for their partner Claude (`crew say`).
        let weak = Arc::downgrade(&crew.inner);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                let Some(inner) = weak.upgrade() else { break };
                Crew { inner }.outbox_tick().await;
            }
        });
        // Copies of friends' shared folders.
        let weak = Arc::downgrade(&crew.inner);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let Some(inner) = weak.upgrade() else { break };
                if inner.ep.is_closed() {
                    break;
                }
                Crew { inner }.folder_tick();
            }
        });
        if net == Net::Internet {
            let c = crew.clone();
            tokio::spawn(async move {
                c.inner.ep.online().await;
                c.inner.online.store(true, Ordering::SeqCst);
            });
        }
        Ok(crew)
    }

    /// Closes connections politely.
    pub async fn shutdown(&self) {
        self.assist_end_all("Crew was turned off");
        self.inner.ep.close().await;
    }

    pub fn id(&self) -> String {
        self.inner.ep.id().to_string()
    }

    pub fn status(&self) -> Status {
        let now = now_ms();
        Status {
            id: self.id(),
            name: self.lock().name.clone(),
            app: self.inner.app.clone(),
            online: self.inner.online.load(Ordering::SeqCst),
            invites: self.inner.invites.lock().unwrap().iter().filter(|i| i.expires > now).map(|i| i.expires).collect(),
        }
    }

    pub fn set_name(&self, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 {
            bail!("Pick a name of 1 to 40 characters");
        }
        self.update(|st| {
            st.name = name.to_string();
            Ok(())
        })
    }

    /// A one-time invite for one person, valid for [`INVITE_MINUTES`]. Send it privately.
    pub fn invite(&self) -> Result<String> {
        let name = self.lock().name.clone();
        if name.is_empty() {
            bail!("Set your name first, so the other person knows who invited them");
        }
        let secret = code::random_hex(16);
        let now = now_ms();
        let mut inv = self.inner.invites.lock().unwrap();
        inv.retain(|i| i.expires > now);
        inv.push(Invite { secret: secret.clone(), expires: now + INVITE_MINUTES * 60_000 });
        Ok(ticket_encode(&self.inner.ep.addr(), &secret, &name))
    }

    /// Cancels every open invite.
    pub fn cancel_invites(&self) {
        self.inner.invites.lock().unwrap().clear();
    }

    /// Uses an invite someone sent. Returns them as a peer, not yet confirmed: show the code.
    pub async fn join(&self, invite: &str) -> Result<PeerView> {
        let t = ticket_decode(invite)?;
        let my_name = self.lock().name.clone();
        if my_name.is_empty() {
            bail!("Set your name first, so the other person knows who you are");
        }
        let their_id = t.addr.id;
        if their_id == self.inner.ep.id() {
            bail!("That's your own invite. Send it to the other person instead.");
        }
        let id = their_id.to_string();
        let conn = self.inner.ep.connect(t.addr.clone(), ALPN).await.map_err(|e| anyhow!("Couldn't reach {}: {e}. Is their app open?", t.name))?;
        let hello = Request::Hello { proto: PROTO, name: my_name, app: self.inner.app.clone(), invite: Some(t.secret.clone()) };
        let (v, _) = exchange(&conn, &hello, &[]).await?;
        let code = code::security_code(&key_bytes(&self.inner.ep.id()), &key_bytes(&their_id), &t.secret);
        let peer = Peer {
            id: id.clone(),
            name: v["name"].as_str().unwrap_or(&t.name).chars().take(40).collect(),
            app: v["app"].as_str().unwrap_or("").chars().take(60).collect(),
            addr: serde_json::to_value(&t.addr).ok(),
            code,
            confirmed: false,
            invited_me: true,
            added: now_ms(),
            last_seen: now_ms(),
            share_usage: false, share_codex_usage: false, share_codex_models: false,
        };
        self.inner.conns.lock().await.insert(id.clone(), conn);
        let view = PeerView::from(&peer);
        self.update(|st| {
            st.peers.retain(|p| p.id != id);
            st.peers.push(peer);
            Ok(())
        })?;
        self.inner.host.changed(Change::Peers);
        Ok(view)
    }

    pub fn peers(&self) -> Vec<PeerView> {
        self.lock().peers.iter().map(PeerView::from).collect()
    }

    /// The user compared the codes. Matching: the peer is trusted from now on. Not matching: the
    /// pairing is thrown away.
    pub async fn confirm(&self, peer: &str, codes_match: bool) -> Result<()> {
        if !codes_match {
            return self.remove_peer(peer).await;
        }
        self.update(|st| {
            let p = st.peers.iter_mut().find(|p| p.id == peer).ok_or_else(|| anyhow!("Not paired with them"))?;
            p.confirmed = true;
            Ok(())
        })?;
        self.inner.host.changed(Change::Peers);
        Ok(())
    }

    /// Unpairs: they lose access to everything at once, and their waiting messages are dropped.
    pub async fn remove_peer(&self, peer: &str) -> Result<()> {
        self.update(|st| {
            st.peers.retain(|p| p.id != peer);
            for s in st.shares.iter_mut() {
                s.members.retain(|m| m.peer != peer);
            }
            for f in st.folders.iter_mut() {
                f.members.retain(|m| m.peer != peer);
            }
            st.follows.retain(|f| f.peer != peer);
            st.suggestions.retain(|s| !(s.peer == peer && s.state == store::SuggestionState::Waiting));
            Ok(())
        })?;
        self.assist_forget(peer);
        self.end_links(|l| l.guest == peer, "Ended: the two apps were unpaired");
        self.end_joined_with(peer);
        if let Some(c) = self.inner.conns.lock().await.remove(peer) {
            c.close(0u32.into(), b"unpaired");
        }
        self.inner.host.changed(Change::Peers);
        self.inner.host.changed(Change::Shares);
        self.inner.host.changed(Change::Folders);
        Ok(())
    }

    // ---- internals ----

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes the state and saves it. The change is kept only if `f` succeeds.
    fn update<T>(&self, f: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        let mut st = self.lock();
        let mut next = st.clone();
        let out = f(&mut next)?;
        // What waits on a link that is over is private text nobody will send: it goes with the link.
        let going: Vec<String> = next.links.iter().filter(|l| l.state != store::LinkState::Ended).map(|l| l.id.clone()).chain(next.joined.iter().filter(|j| j.state != store::LinkState::Ended).map(|j| j.link.clone())).collect();
        next.held.retain(|h| going.contains(&h.link));
        store::save(&self.inner.dir, &next).context("couldn't save Crew's settings")?;
        *st = next;
        Ok(out)
    }

    /// Waits for this caller's turn with `key`, in the order they asked. Two messages typed into one
    /// chat at the same moment would end up glued together or lost.
    async fn queue_for(&self, key: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let m = {
            let mut t = self.inner.turns.lock().unwrap_or_else(|e| e.into_inner());
            t.retain(|k, m| k == key || Arc::strong_count(m) > 1);
            t.entry(key.to_string()).or_default().clone()
        };
        m.lock_owned().await
    }

    /// Runs `f` once for `key`. A second request with the same key (the sender's connection dropped
    /// before our answer reached it, and it asked again) waits for the first and gets its answer.
    /// Only a success is kept: after a refusal the sender may try again.
    async fn once(&self, key: String, f: impl std::future::Future<Output = Result<Value>>) -> Result<Value> {
        let slot = {
            let mut done = self.inner.done.lock().unwrap_or_else(|e| e.into_inner());
            match done.iter().find(|(k, _)| *k == key) {
                Some((_, s)) => s.clone(),
                None => {
                    let s = Arc::new(tokio::sync::Mutex::new(None));
                    done.push_back((key, s.clone()));
                    if done.len() > 500 {
                        done.pop_front();
                    }
                    s
                }
            }
        };
        let mut answer = slot.lock().await;
        if let Some(v) = &*answer {
            return Ok(v.clone());
        }
        let v = f.await?;
        *answer = Some(v.clone());
        Ok(v)
    }

    fn peer(&self, id: &str) -> Option<Peer> {
        self.lock().peers.iter().find(|p| p.id == id).cloned()
    }

    fn seen(&self, id: &str) {
        let mut st = self.lock();
        if let Some(p) = st.peers.iter_mut().find(|p| p.id == id) {
            p.last_seen = now_ms();
        }
        // last_seen is cosmetic: saved with the next real change.
    }

    /// Sends a request to a confirmed peer and returns the reply, reconnecting once if the cached
    /// connection went stale.
    async fn call(&self, peer: &str, req: &Request, blob: &[u8]) -> Result<(Value, Vec<u8>)> {
        self.call_max(peer, req, blob, wire::MAX_BLOB).await
    }

    /// [`Crew::call`], refusing a reply whose attachment is over `max` bytes before reading it.
    async fn call_max(&self, peer: &str, req: &Request, blob: &[u8], max: u64) -> Result<(Value, Vec<u8>)> {
        let p = self.peer(peer).ok_or_else(|| anyhow!("Not paired with them"))?;
        if !p.confirmed {
            bail!("Check the security code with {} first", p.name);
        }
        for attempt in 0..2 {
            let conn = self.connection(&p).await?;
            match exchange_max(&conn, req, blob, max).await {
                Ok(r) => {
                    self.seen(peer);
                    return Ok(r);
                }
                Err(e) if attempt == 0 && conn.close_reason().is_some() => {
                    self.inner.conns.lock().await.remove(peer);
                    let _ = e;
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }

    /// The connection to `peer` is still up.
    async fn connected(&self, peer: &str) -> bool {
        self.inner.conns.lock().await.get(peer).is_some_and(|c| c.close_reason().is_none())
    }

    async fn connection(&self, p: &Peer) -> Result<Connection> {
        // Not held while connecting: one unreachable friend must not hold up the others.
        if let Some(c) = self.inner.conns.lock().await.get(&p.id) {
            if c.close_reason().is_none() {
                return Ok(c.clone());
            }
        }
        let id: EndpointId = p.id.parse().map_err(|_| anyhow!("bad peer key"))?;
        let addr = p.addr.clone().and_then(|v| serde_json::from_value::<EndpointAddr>(v).ok()).filter(|a| a.id == id).unwrap_or_else(|| EndpointAddr::new(id));
        let conn = tokio::time::timeout(std::time::Duration::from_secs(20), self.inner.ep.connect(addr, ALPN))
            .await
            .map_err(|_| anyhow!("{} isn't reachable right now. Is their app open?", p.name))?
            .map_err(|e| anyhow!("Couldn't reach {}: {e}", p.name))?;
        // Say hello so they see our current name and app version.
        let name = self.lock().name.clone();
        let hello = Request::Hello { proto: PROTO, name, app: self.inner.app.clone(), invite: None };
        let (v, _) = exchange(&conn, &hello, &[]).await?;
        if !v["confirmed"].as_bool().unwrap_or(false) {
            bail!("{} hasn't confirmed the security code yet", p.name);
        }
        self.inner.conns.lock().await.insert(p.id.clone(), conn.clone());
        Ok(conn)
    }

    async fn accept_loop(self) {
        while let Some(incoming) = self.inner.ep.accept().await {
            let c = self.clone();
            tokio::spawn(async move {
                let Ok(conn) = incoming.await else { return };
                c.serve(conn).await;
            });
        }
    }

    async fn serve(&self, conn: Connection) {
        let remote = conn.remote_id().to_string();
        while let Ok((mut send, mut recv)) = conn.accept_bi().await {
            let c = self.clone();
            let remote = remote.clone();
            let conn = conn.clone();
            tokio::spawn(async move {
                let fail = |e: anyhow::Error| (json!({"ok": false, "error": e.to_string()}), Vec::new());
                // Held until the reply is written.
                let mut _slot = None;
                let (reply, blob) = match wire::read_head::<Request>(&mut recv).await {
                    Ok((req, n)) => match c.admit(&remote, &req, n) {
                        // Only a confirmed peer's proposal gets its attachment read.
                        Ok(()) => match {
                            if matches!(req, Request::FolderList { .. } | Request::FolderGet { .. } | Request::FolderPut { .. }) {
                                _slot = c.inner.folders.slot(&remote).await;
                            }
                            wire::read_blob(&mut recv, n).await
                        } {
                            // The remote help screen stream answers with many frames.
                            Ok(_) if matches!(req, Request::AssistWatch { .. }) => {
                                if let Request::AssistWatch { id } = req {
                                    c.serve_assist_watch(&remote, &id, send).await;
                                }
                                return;
                            }
                            Ok(blob) => c.handle(&remote, &conn, req, blob).await.unwrap_or_else(fail),
                            Err(e) => fail(e),
                        },
                        Err(e) => fail(e),
                    },
                    Err(e) => fail(e),
                };
                let _ = wire::write_frame(&mut send, &reply, &blob).await;
            });
        }
    }

    /// Whether a request may go on to be read in full: anything but a hello needs a confirmed
    /// peer, and only a proposal, a room picture or a folder's file may carry an attachment.
    fn admit(&self, remote: &str, req: &Request, attachment: u64) -> Result<()> {
        let carries = match req {
            Request::RepoPropose { .. } | Request::FolderPut { hash: Some(_), .. } => true,
            Request::TalkPost { picture: Some(_), .. } => {
                if attachment > talk::MAX_PICTURE {
                    bail!("That picture is too big (10 MB at most)");
                }
                true
            }
            _ => false,
        };
        if attachment > 0 && !carries {
            bail!("unexpected attachment");
        }
        if matches!(req, Request::Hello { .. }) {
            return Ok(());
        }
        match self.peer(remote) {
            None => bail!("not paired"),
            Some(p) if !p.confirmed => bail!("{} hasn't confirmed the security code yet", self.lock().name),
            Some(_) => match req {
                Request::FolderPut { share, path, size, .. } => self.admit_folder_put(remote, share, path, attachment, *size),
                _ => Ok(()),
            },
        }
    }

    async fn handle(&self, remote: &str, conn: &Connection, req: Request, blob: Vec<u8>) -> Result<(Value, Vec<u8>)> {
        if let Request::Hello { proto, name, app, invite } = req {
            return self.hello(remote, conn, proto, &name, &app, invite.as_deref()).map(|v| (v, Vec::new()));
        }
        let p = self.peer(remote).ok_or_else(|| anyhow!("not paired"))?;
        if !p.confirmed {
            bail!("{} hasn't confirmed the security code yet", self.lock().name);
        }
        self.seen(remote);
        match req {
            Request::Hello { .. } => unreachable!(),
            Request::Shares => Ok((self.shares_for(remote), Vec::new())),
            Request::ChatRead { share, after } => self.serve_chat_read(remote, &share, after).await.map(|v| (v, Vec::new())),
            Request::Suggest { share, text, key } if !key.is_empty() => self.once(format!("suggest {remote} {key}"), self.serve_suggest(remote, &share, &text)).await.map(|v| (v, Vec::new())),
            Request::Suggest { share, text, .. } => self.serve_suggest(remote, &share, &text).await.map(|v| (v, Vec::new())),
            Request::RepoFetch { share, have } => self.serve_repo_fetch(remote, &share, have).await,
            Request::RepoPropose { share, title, branch, base } => {
                self.serve_repo_propose(remote, &share, &title, &branch, &base, blob).await.map(|v| (v, Vec::new()))
            }
            Request::RepoProposals { share } => self.serve_repo_proposals(remote, &share).await.map(|v| (v, Vec::new())),
            Request::RepoProposalFetch { share, proposal, have } => self.serve_proposal_fetch(remote, &share, &proposal, have).await,
            Request::RepoVote { share, proposal, approve } => {
                self.serve_repo_vote(remote, &share, &proposal, approve).await.map(|v| (v, Vec::new()))
            }
            Request::CodexUsage => self.serve_numbers(remote, true).await.map(|v| (v, Vec::new())),
            Request::Usage => self.serve_usage(remote).await.map(|v| (v, Vec::new())),
            Request::TalkRead { share, after } => self.serve_talk_read(remote, &share, after).map(|v| (v, Vec::new())),
            Request::TalkPost { share, text, picture, key } if !key.is_empty() => {
                self.once(format!("talk {remote} {key}"), async { self.serve_talk_post(remote, &share, &text, picture.as_deref(), blob) }).await.map(|v| (v, Vec::new()))
            }
            Request::TalkPost { share, text, picture, .. } => self.serve_talk_post(remote, &share, &text, picture.as_deref(), blob).map(|v| (v, Vec::new())),
            Request::TalkPicture { share, file } => self.serve_talk_picture(remote, &share, &file),
            Request::AssistAsk { id, kind, reason } => self.serve_assist_ask(remote, &id, kind, &reason).await.map(|v| (v, Vec::new())),
            Request::AssistWatch { .. } => bail!("unexpected"),
            Request::AssistInput { id, events } => self.serve_assist_input(remote, &id, &events).map(|v| (v, Vec::new())),
            Request::AssistScreen { id, screen } => self.serve_assist_screen(remote, &id, screen).map(|v| (v, Vec::new())),
            Request::AssistStop { id } => self.serve_assist_stop(remote, &id).map(|v| (v, Vec::new())),
            Request::PartnerJoin { share, v } => self.serve_partner_join(remote, &share, v).await.map(|v| (v, Vec::new())),
            Request::PartnerSay { msg, humans } => self.once(format!("say {remote} {} {} {}", msg.link, msg.seq, msg.ts), self.serve_partner_say(remote, msg, humans)).await.map(|v| (v, Vec::new())),
            Request::PartnerDeliver { msg } => self.once(format!("deliver {remote} {} {} {}", msg.link, msg.seq, msg.ts), self.serve_partner_deliver(remote, msg)).await.map(|v| (v, Vec::new())),
            Request::PartnerRead { share, after } => self.serve_partner_read(remote, &share, after).map(|v| (v, Vec::new())),
            Request::PartnerControl { link, action } => self.serve_partner_control(remote, &link, action).map(|v| (v, Vec::new())),
            Request::FolderList { share } => self.serve_folder_list(remote, &share).await.map(|v| (v, Vec::new())),
            Request::FolderGet { share, path, hash, from, len } => self.serve_folder_get(remote, &share, &path, &hash, from, len).await,
            Request::FolderPut { share, path, base, hash, from, size } => self.serve_folder_put(remote, &share, &path, base, hash, from, size, blob).await.map(|v| (v, Vec::new())),
        }
    }

    fn hello(&self, remote: &str, conn: &Connection, proto: u32, name: &str, app: &str, invite: Option<&str>) -> Result<Value> {
        let my_name = self.lock().name.clone();
        let name: String = name.trim().chars().take(40).collect();
        let app: String = app.chars().take(60).collect();
        let mine = json!({"ok": true, "name": my_name, "app": self.inner.app, "proto": PROTO});
        if let Some(secret) = invite {
            let now = now_ms();
            let found = {
                let mut inv = self.inner.invites.lock().unwrap();
                inv.retain(|i| i.expires > now);
                let at = inv.iter().position(|i| code::same_secret(&i.secret, secret));
                // One person per invite.
                at.map(|i| inv.remove(i))
            };
            let Some(inv) = found else {
                if self.inner.bad_invites.fetch_add(1, Ordering::SeqCst) + 1 >= BAD_INVITES {
                    self.cancel_invites();
                    self.inner.bad_invites.store(0, Ordering::SeqCst);
                }
                bail!("That invite has expired or was already used. Ask for a new one.");
            };
            let their: EndpointId = conn.remote_id();
            let code = code::security_code(&key_bytes(&self.inner.ep.id()), &key_bytes(&their), &inv.secret);
            let peer = Peer {
                id: remote.to_string(),
                name: if name.is_empty() { "Someone".into() } else { name },
                app,
                addr: None,
                code,
                confirmed: false,
                invited_me: false,
                added: now,
                last_seen: now,
                share_usage: false, share_codex_usage: false, share_codex_models: false,
            };
            self.update(|st| {
                st.peers.retain(|p| p.id != peer.id);
                st.peers.push(peer);
                Ok(())
            })?;
            self.inner.host.changed(Change::Peers);
            let _ = proto;
            return Ok(mine);
        }
        let known = self.update(|st| {
            let Some(p) = st.peers.iter_mut().find(|p| p.id == remote) else { return Ok(None) };
            if !name.is_empty() {
                p.name = name.clone();
            }
            p.app = app.clone();
            p.last_seen = now_ms();
            Ok(Some(p.confirmed))
        })?;
        match known {
            None => bail!("not paired"),
            Some(confirmed) => {
                let mut v = mine;
                v["confirmed"] = json!(confirmed);
                Ok(v)
            }
        }
    }

    fn name_of(st: &State, id: &str, me_label: &str) -> String {
        if id == store::ME {
            return me_label.to_string();
        }
        st.peers.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_else(|| "Someone".into())
    }
}

/// One request and its reply on a fresh stream of `conn`.
async fn exchange(conn: &Connection, req: &Request, blob: &[u8]) -> Result<(Value, Vec<u8>)> {
    exchange_max(conn, req, blob, wire::MAX_BLOB).await
}

/// The connection went away after something was sent and before the answer came: it may have
/// arrived. Every other error means it didn't.
#[derive(Debug)]
pub(crate) struct Lost(String);

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Lost {}

async fn exchange_max(conn: &Connection, req: &Request, blob: &[u8], max: u64) -> Result<(Value, Vec<u8>)> {
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| anyhow!("connection lost: {e}"))?;
    let lost = |e: anyhow::Error| anyhow::Error::new(Lost(e.to_string()));
    wire::write_frame(&mut send, req, blob).await.map_err(lost)?;
    let (v, n): (Value, u64) = wire::read_head(&mut recv).await.map_err(lost)?;
    if n > max {
        bail!("the other side sent more than it said");
    }
    let blob = wire::read_blob(&mut recv, n).await?;
    if v["ok"].as_bool() != Some(true) {
        bail!("{}", v["error"].as_str().unwrap_or("the other side refused"));
    }
    Ok((v, blob))
}

#[cfg(test)]
mod tests;
