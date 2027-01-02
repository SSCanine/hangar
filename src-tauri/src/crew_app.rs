//! Crew: share chosen Claude chats and git repos with people you pair with, across the internet.
//! Off until switched on in the Crew page. The work happens in the `hangar-crew` crate; this file
//! connects it to Hangar's chats and turns its calls into Tauri commands.
//!
//! Pairing shows a security code on both screens that the two people compare. Guests only ever
//! reach the chats and repos shared with them, and their messages wait for approval unless the
//! chat's owner lets them straight in (never into a chat running without permission prompts).

use crew::{Change, ChatLine, ChatRef, Crew, Net, Rule};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Emitter, Manager};

pub struct CrewState {
    dir: PathBuf,
    crew: tokio::sync::Mutex<Option<Crew>>,
    /// Why Crew is on but could not start.
    failed: std::sync::Mutex<String>,
}

impl CrewState {
    pub fn new(app_dir: PathBuf) -> CrewState {
        CrewState { dir: app_dir.join("crew"), crew: tokio::sync::Mutex::new(None), failed: Default::default() }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Settings {
    enabled: bool,
}

fn settings_file(dir: &std::path::Path) -> PathBuf {
    dir.join("crew-settings.json")
}

fn load_settings(dir: &std::path::Path) -> Settings {
    std::fs::read_to_string(settings_file(dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Hangar's side of Crew: its own chats, read from transcripts and sent through `claude`.
struct HangarHost {
    app: tauri::AppHandle,
}

fn send_error(e: String) -> anyhow::Error {
    if crate::chats::unconfirmed(&e) { anyhow::Error::new(crew::Unconfirmed(e)) } else { anyhow::anyhow!(e) }
}

fn codex_ref(chat: &ChatRef) -> bool {
    [&chat.id, &chat.session_id].iter().any(|s| s.trim().to_ascii_lowercase().starts_with("codex:"))
}

fn codex_messages(_app: &tauri::AppHandle, chat: &ChatRef) -> Result<Vec<ChatLine>, String> {
    crate::chats::crew_codex_lines(&chat.id, &chat.session_id)
}

fn device_counts() -> Value {
    let profiles:Vec<_>=(1..=2).filter_map(|p| crate::accounts::codex_home(p).ok().map(|home|(p.to_string(),home))).collect();
    let (ids, roots): (Vec<_>,Vec<_>) = profiles.into_iter().unzip();
    let mut totals = crew::codex_counts(roots);
    // Profile labels are used by the local dropdown only. The wire projection drops this map.
    let mut local = serde_json::Map::new();
    if let Some(rows) = totals["profiles"].as_array() {
        for (key, row) in ids.into_iter().zip(rows) { local.insert(key, row.clone()); }
    }
    totals["profiles"] = Value::Object(local);
    totals
}

impl crew::Host for HangarHost {
    fn chat_read(&self, chat: &ChatRef) -> anyhow::Result<Vec<ChatLine>> {
        if codex_ref(chat) {
            return codex_messages(&self.app, chat).map_err(anyhow::Error::msg);
        }
        let Some(path) = crate::sessions::find_transcript(&chat.session_id, &chat.cwd) else { return Ok(vec![]) };
        let text = String::from_utf8_lossy(&std::fs::read(path)?).to_string();
        let (msgs, _, _) = crate::sessions::parse_transcript_with(&text, false);
        Ok(msgs.into_iter().map(|m| ChatLine { role: m.role.to_string(), text: m.text, at: m.at }).collect())
    }

    fn chat_send(&self, chat: &ChatRef, text: &str) -> anyhow::Result<ChatRef> {
        self.chat_send_if(chat, text, &|| true)
    }

    fn chat_send_if(&self, chat: &ChatRef, text: &str, still: &dyn Fn() -> bool) -> anyhow::Result<ChatRef> {
        if codex_ref(chat) {
            crate::chats::crew_codex_send(&chat.id, &chat.session_id, text, still).map_err(send_error)?;
            return Ok(chat.clone());
        }
        let sent = crate::chats::send_if(&chat.id, &chat.session_id, &chat.cwd, &chat.name, text, still).map_err(send_error)?;
        Ok(ChatRef { id: sent.id, session_id: sent.session_id, cwd: chat.cwd.clone(), name: chat.name.clone() })
    }

    fn chat_prompts_off(&self, chat: &ChatRef) -> bool {
        codex_ref(chat) || crate::chats::prompts_off(&chat.id)
    }

    fn changed(&self, what: Change) {
        let _ = self.app.emit("hangar://crew", what);
        if what == Change::Assist {
            let app = self.app.clone();
            tauri::async_runtime::spawn(async move { assist_windows(&app).await });
        }
    }

    fn codex_usage(&self) -> Option<Value> { Some(device_counts()) }

    fn usage(&self) -> Option<Value> {
        crate::usage::share_summary(&self.app.path().app_data_dir().ok()?)
    }

    fn recycle(&self, path: &std::path::Path) -> bool {
        trash::delete(path).is_ok()
    }

    fn partner_command(&self) -> String {
        format!("\"{}\" crew say", crate::tasks::exe_path())
    }
}

static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

/// A chat was continued as a new session (chats.rs): what Crew shares follows it, also when Crew is
/// off right now. In the background, since Crew itself may be waiting for that send.
#[cfg_attr(test, allow(dead_code))]
pub fn chat_moved(old_id: &str, old_session: &str, id: &str, session_id: &str, cwd: &str, name: &str) {
    let Some(app) = APP.get().cloned() else { return };
    // The page's own notes about the chat (its star) follow it too, whichever page is open.
    let _ = app.emit_to("main", "hangar://chat-moved", serde_json::json!({"from": {"id": old_id, "session_id": old_session}, "to": {"id": id, "session_id": session_id}}));
    let chat = |id: &str, session_id: &str| ChatRef { id: id.into(), session_id: session_id.into(), cwd: cwd.into(), name: name.into() };
    let (old, new) = (chat(old_id, old_session), chat(id, session_id));
    tauri::async_runtime::spawn(async move {
        let st = app.state::<CrewState>();
        // Held to the end: Crew must not start and read the old file in between.
        let slot = st.crew.lock().await;
        let r = match slot.as_ref() {
            Some(c) => c.chat_moved(&old, &new),
            None => crew::store::load(&st.dir).and_then(|mut s| if crew::store::chat_moved(&mut s, &old, &new) { crew::store::save(&st.dir, &s) } else { Ok(()) }).map_err(Into::into),
        };
        if let Err(e) = r {
            eprintln!("crew: couldn't follow a chat that went on as {}: {e}", new.id);
        }
    });
}

fn crew_now() -> Option<Crew> {
    let app = APP.get()?;
    tauri::async_runtime::block_on(async { app.state::<CrewState>().crew.lock().await.clone() })
}

/// The folder a Codex chat on this link sends through. None while Crew is off. Not for the async
/// runtime's own threads.
pub fn codex_out(link: &str) -> Option<PathBuf> {
    crew_now()?.partner_out(link).ok()
}

/// The same for every link a Codex chat of mine is on.
pub fn codex_outs(chat: &str) -> Vec<PathBuf> {
    let Some(c) = crew_now() else { return vec![] };
    c.partner_codex_links(chat).iter().filter_map(|l| c.partner_out(l).ok()).collect()
}

/// Crew's folder for the command line (`hangar.exe crew ...`), which runs without Tauri:
/// the app's data folder (%APPDATA%\<app id>) plus `crew`, as Tauri itself names it.
pub fn cli_dir(app_id: &str) -> PathBuf {
    PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join(app_id).join("crew")
}

async fn start(app: &tauri::AppHandle) -> Result<(), String> {
    let st = app.state::<CrewState>();
    let mut slot = st.crew.lock().await;
    if slot.is_some() {
        return Ok(());
    }
    let version = app.package_info().version.to_string();
    let host = Arc::new(HangarHost { app: app.clone() });
    let r = Crew::start(&st.dir, &format!("Hangar {version}"), host, Net::Internet).await.map_err(|e| format!("{e:#}"));
    *st.failed.lock().unwrap_or_else(|e| e.into_inner()) = r.as_ref().err().cloned().unwrap_or_default();
    *slot = Some(r?);
    drop(slot);
    // Messages kept from last time show now, not at the next change.
    let _ = app.emit("hangar://crew", Change::Partner);
    Ok(())
}

/// Starts Crew at launch when it was left on.
pub fn autostart(app: &tauri::AppHandle) {
    let _ = APP.set(app.clone());
    let dir = app.state::<CrewState>().dir.clone();
    if !load_settings(&dir).enabled {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = start(&app).await {
            eprintln!("crew: {e}");
        }
    });
}

/// Closes Crew's connections when Hangar exits.
pub fn shutdown(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::block_on(async move {
        let c = app.state::<CrewState>().crew.lock().await.take();
        if let Some(c) = c {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), c.shutdown()).await;
        }
    });
}

async fn get(app: &tauri::AppHandle) -> Result<Crew, String> {
    app.state::<CrewState>().crew.lock().await.clone().ok_or_else(|| "Crew is off. Turn it on first.".to_string())
}

fn e(err: anyhow::Error) -> String {
    err.to_string()
}

#[derive(Serialize)]
pub struct CrewStatus {
    enabled: bool,
    running: bool,
    /// Why it is on but not running; "" otherwise.
    error: String,
    #[serde(flatten)]
    status: Option<crew::Status>,
}

#[tauri::command]
pub async fn crew_status(app: tauri::AppHandle) -> Result<CrewStatus, String> {
    let dir = app.state::<CrewState>().dir.clone();
    let c = app.state::<CrewState>().crew.lock().await.clone();
    let enabled = load_settings(&dir).enabled;
    let error = if enabled && c.is_none() { app.state::<CrewState>().failed.lock().unwrap_or_else(|e| e.into_inner()).clone() } else { String::new() };
    Ok(CrewStatus { enabled, running: c.is_some(), error, status: c.map(|c| c.status()) })
}

/// Switches Crew on or off. Off closes every connection; pairings and shares are kept for next time.
#[tauri::command]
pub async fn crew_enable(app: tauri::AppHandle, on: bool) -> Result<CrewStatus, String> {
    let dir = app.state::<CrewState>().dir.clone();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    crate::fsx::write_atomic(&settings_file(&dir), serde_json::to_string(&Settings { enabled: on }).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())?;
    if on {
        start(&app).await?;
    } else {
        // A statement of its own, so the lock is free again before `assist_windows` asks for it.
        let taken = app.state::<CrewState>().crew.lock().await.take();
        if let Some(c) = taken {
            c.shutdown().await;
            assist_windows(&app).await;
        }
    }
    crew_status(app).await
}

#[tauri::command]
pub async fn crew_set_name(app: tauri::AppHandle, name: String) -> Result<(), String> {
    get(&app).await?.set_name(&name).map_err(e)
}

#[tauri::command]
pub async fn crew_invite(app: tauri::AppHandle) -> Result<String, String> {
    get(&app).await?.invite().map_err(e)
}

#[tauri::command]
pub async fn crew_cancel_invites(app: tauri::AppHandle) -> Result<(), String> {
    get(&app).await?.cancel_invites();
    Ok(())
}

#[tauri::command]
pub async fn crew_join(app: tauri::AppHandle, invite: String) -> Result<crew::PeerView, String> {
    get(&app).await?.join(&invite).await.map_err(e)
}

#[tauri::command]
pub async fn crew_peers(app: tauri::AppHandle) -> Result<Vec<crew::PeerView>, String> {
    Ok(get(&app).await?.peers())
}

#[tauri::command]
pub async fn crew_confirm(app: tauri::AppHandle, peer: String, matches: bool) -> Result<(), String> {
    get(&app).await?.confirm(&peer, matches).await.map_err(e)
}

#[tauri::command]
pub async fn crew_remove(app: tauri::AppHandle, peer: String) -> Result<(), String> {
    get(&app).await?.remove_peer(&peer).await.map_err(e)
}

// The saved links matter even when Crew is turned off or still starting.
pub(crate) fn personal_chat(app: &tauri::AppHandle, id: &str, session: &str) -> bool {
    let Ok(state) = crew::store::load(&app.state::<CrewState>().dir) else { return false };
    !state.shares.iter().filter_map(|s| s.chat.as_ref())
        .chain(state.joined.iter().filter_map(|s| s.chat.as_ref()))
        .any(|c| c.id == id || (!session.is_empty() && c.session_id == session))
}

#[tauri::command]
pub async fn voice_private(app: tauri::AppHandle, id: String, session: String) -> Result<(), String> {
    let dir = app.state::<CrewState>().dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = crew::store::load(&dir).map_err(|_| "Could not verify chat privacy.")?;
        let shared = state.shares.iter().filter_map(|s| s.chat.as_ref())
            .chain(state.joined.iter().filter_map(|s| s.chat.as_ref()))
            .any(|chat| chat.id == id || (!session.is_empty() && chat.session_id == session));
        if shared { Err("Voice is available in personal chats only.".to_string()) } else { Ok(()) }
    }).await.map_err(|_| "Could not verify chat privacy.")?
}

#[tauri::command]
pub async fn crew_shares(app: tauri::AppHandle) -> Result<Vec<crew::ShareView>, String> {
    Ok(get(&app).await?.shares())
}

#[tauri::command]
pub async fn crew_share_chat(app: tauri::AppHandle, chat: ChatRef, title: String, peers: Vec<String>, history: bool) -> Result<String, String> {
    if codex_ref(&chat) {
        let (handle, reference) = (app.clone(), chat.clone());
        tauri::async_runtime::spawn_blocking(move || codex_messages(&handle, &reference).map(|_| ())).await.map_err(|e| e.to_string())??;
    }
    get(&app).await?.share_chat(chat, &title, &peers, history).await.map_err(e)
}

#[tauri::command]
pub async fn crew_set_members(app: tauri::AppHandle, share: String, peers: Vec<String>) -> Result<(), String> {
    get(&app).await?.set_members(&share, &peers).map_err(e)
}

#[tauri::command]
pub async fn crew_set_auto(app: tauri::AppHandle, share: String, peer: String, auto: bool) -> Result<(), String> {
    get(&app).await?.set_auto(&share, &peer, auto).map_err(e)
}

#[tauri::command]
pub async fn crew_unshare(app: tauri::AppHandle, share: String) -> Result<(), String> {
    get(&app).await?.unshare(&share).map_err(e)
}

#[tauri::command]
pub async fn crew_suggestions(app: tauri::AppHandle) -> Result<Vec<crew::SuggestionView>, String> {
    Ok(get(&app).await?.suggestions())
}

#[tauri::command]
pub async fn crew_decide(app: tauri::AppHandle, id: String, approve: bool, text: Option<String>) -> Result<(), String> {
    get(&app).await?.decide(&id, approve, text.as_deref()).await.map_err(e)
}

#[tauri::command]
pub async fn crew_remote_shares(app: tauri::AppHandle, peer: String) -> Result<Value, String> {
    get(&app).await?.remote_shares(&peer).await.map_err(e)
}

#[tauri::command]
pub async fn crew_remote_chat(app: tauri::AppHandle, peer: String, share: String, after: usize) -> Result<Value, String> {
    get(&app).await?.remote_chat(&peer, &share, after).await.map_err(e)
}

#[tauri::command]
pub async fn crew_remote_suggest(app: tauri::AppHandle, peer: String, share: String, text: String) -> Result<Value, String> {
    get(&app).await?.remote_suggest(&peer, &share, &text).await.map_err(e)
}

// ---- the room beside a shared chat: people only, Claude never reads it ----
// `peer` is the friend who shares the chat; none means a chat I share myself.

#[tauri::command]
pub async fn crew_talk_read(app: tauri::AppHandle, share: String, peer: Option<String>, after: usize) -> Result<Value, String> {
    let c = get(&app).await?;
    match peer {
        Some(p) => c.remote_talk_read(&p, &share, after).await,
        None => c.talk_read(&share, after),
    }
    .map_err(e)
}

/// Posts a message, and optionally a picture (a file path on this PC), to a room.
#[tauri::command]
pub async fn crew_talk_post(app: tauri::AppHandle, share: String, peer: Option<String>, text: String, picture: Option<String>) -> Result<Value, String> {
    let c = get(&app).await?;
    let pic = match picture {
        Some(path) => {
            let size = std::fs::metadata(&path).map_err(|er| format!("Couldn't read that picture: {er}"))?.len();
            if size > 10 << 20 {
                return Err("That picture is too big (10 MB at most)".into());
            }
            Some((path.clone(), std::fs::read(&path).map_err(|er| format!("Couldn't read that picture: {er}"))?))
        }
        None => None,
    };
    let pic_ref = pic.as_ref().map(|(n, b)| (n.as_str(), b.clone()));
    match peer {
        Some(p) => c.remote_talk_post(&p, &share, &text, pic_ref).await,
        None => c.talk_post(&share, &text, pic_ref),
    }
    .map_err(e)
}

/// Where a room picture is on this PC (a friend's is fetched once and kept).
#[tauri::command]
pub async fn crew_talk_picture(app: tauri::AppHandle, share: String, peer: Option<String>, file: String) -> Result<String, String> {
    let c = get(&app).await?;
    match peer {
        Some(p) => c.remote_talk_picture(&p, &share, &file).await,
        None => c.talk_picture(&share, &file),
    }
    .map(|p| p.to_string_lossy().into_owned())
    .map_err(e)
}

/// Local profile details plus opt-in device summaries from Crew.
#[tauri::command]
pub async fn crew_codex_numbers(app: tauri::AppHandle) -> Result<Value, String> {
    let mine = tauri::async_runtime::spawn_blocking(device_counts).await.map_err(|e| e.to_string())?;
    let peers = match crew_or_off(&app).await {
        Some(c) => c.friends_numbers(true).await,
        None => Vec::new(),
    };
    Ok(serde_json::json!({"mine":mine,"peers":peers}))
}

#[tauri::command]
pub async fn crew_share_codex(app: tauri::AppHandle, peer: String, on: bool, models: Option<bool>) -> Result<(), String> {
    get(&app).await?.set_codex_sharing(&peer, on, models.unwrap_or(false)).map_err(e)
}

#[tauri::command]
pub async fn crew_share_usage(app: tauri::AppHandle, peer: String, on: bool) -> Result<(), String> {
    get(&app).await?.set_share_usage(&peer, on).map_err(e)
}

/// Each friend's usage numbers, for those who share them with me. Empty while Crew is off.
#[tauri::command]
pub async fn crew_friends_usage(app: tauri::AppHandle) -> Result<Vec<crew::FriendUsage>, String> {
    match app.state::<CrewState>().crew.lock().await.clone() {
        Some(c) => Ok(c.friends_usage().await),
        None => Ok(vec![]),
    }
}

fn rule(s: &str) -> Rule {
    if s == "any" {
        Rule::Any
    } else {
        Rule::All
    }
}

#[tauri::command]
pub async fn crew_share_repo(app: tauri::AppHandle, path: String, peers: Vec<String>, rule_name: String) -> Result<String, String> {
    get(&app).await?.share_repo(&path, &peers, rule(&rule_name)).await.map_err(e)
}

#[tauri::command]
pub async fn crew_set_rule(app: tauri::AppHandle, share: String, rule_name: String) -> Result<(), String> {
    get(&app).await?.set_rule(&share, rule(&rule_name)).map_err(e)
}

#[tauri::command]
pub async fn crew_proposals(app: tauri::AppHandle, share: Option<String>) -> Result<Vec<crew::ProposalView>, String> {
    Ok(get(&app).await?.proposals(share.as_deref()).await)
}

#[tauri::command]
pub async fn crew_propose_local(app: tauri::AppHandle, share: String, branch: String, title: String) -> Result<String, String> {
    get(&app).await?.propose_local(&share, &branch, &title).await.map_err(e)
}

#[tauri::command]
pub async fn crew_vote_local(app: tauri::AppHandle, id: String, approve: bool) -> Result<(), String> {
    get(&app).await?.vote_local(&id, approve).await.map_err(e)
}

#[tauri::command]
pub async fn crew_merge_now(app: tauri::AppHandle, id: String) -> Result<(), String> {
    get(&app).await?.merge_now(&id).await.map_err(e)
}

#[tauri::command]
pub async fn crew_clones(app: tauri::AppHandle) -> Result<Vec<crew::store::RepoClone>, String> {
    Ok(get(&app).await?.clones())
}

#[tauri::command]
pub async fn crew_repo_clone(app: tauri::AppHandle, peer: String, share: String, dest: String) -> Result<crew::store::RepoClone, String> {
    get(&app).await?.repo_clone(&peer, &share, &dest).await.map_err(e)
}

#[tauri::command]
pub async fn crew_repo_sync(app: tauri::AppHandle, peer: String, share: String) -> Result<Value, String> {
    get(&app).await?.repo_sync(&peer, &share).await.map_err(e)
}

#[tauri::command]
pub async fn crew_repo_propose(app: tauri::AppHandle, peer: String, share: String, branch: String, title: String) -> Result<Value, String> {
    get(&app).await?.repo_propose(&peer, &share, &branch, &title).await.map_err(e)
}

#[tauri::command]
pub async fn crew_remote_proposals(app: tauri::AppHandle, peer: String, share: String) -> Result<Value, String> {
    get(&app).await?.remote_proposals(&peer, &share).await.map_err(e)
}

#[tauri::command]
pub async fn crew_remote_proposal_fetch(app: tauri::AppHandle, peer: String, share: String, proposal: String) -> Result<String, String> {
    get(&app).await?.remote_proposal_fetch(&peer, &share, &proposal).await.map_err(e)
}

#[tauri::command]
pub async fn crew_remote_vote(app: tauri::AppHandle, peer: String, share: String, proposal: String, approve: bool) -> Result<Value, String> {
    get(&app).await?.remote_vote(&peer, &share, &proposal, approve).await.map_err(e)
}

#[tauri::command]
pub async fn crew_branch_off(app: tauri::AppHandle, peer: String, share: String) -> Result<(), String> {
    get(&app).await?.branch_off(&peer, &share).map_err(e)
}

/// Local branches of a repo folder, current one first, for the "propose a branch" picker.
#[tauri::command]
pub async fn crew_branches(path: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = std::path::Path::new(&path);
        let cur = crew::git::current_branch(dir).unwrap_or_default();
        let all = crew::git::run(dir, &["for-each-ref", "--format=%(refname:short)", "refs/heads"]).map_err(e)?;
        let mut v: Vec<String> = all.lines().map(String::from).filter(|b| *b != cur).collect();
        if !cur.is_empty() {
            v.insert(0, cur);
        }
        Ok(v)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---- shared folders: the rules live in the crate (`crew::folder`) ----

#[tauri::command]
pub async fn crew_folders(app: tauri::AppHandle) -> Result<crew::folder::Folders, String> {
    Ok(get(&app).await?.folders())
}

/// Where new shared folders and copies go.
#[tauri::command]
pub async fn crew_folder_home(app: tauri::AppHandle, path: String) -> Result<(), String> {
    get(&app).await?.set_folder_home(&path).map_err(e)
}

#[tauri::command]
pub async fn crew_folder_share(app: tauri::AppHandle, title: String, path: String, peers: Vec<String>) -> Result<String, String> {
    get(&app).await?.share_folder(&title, &path, &peers).map_err(e)
}

#[tauri::command]
pub async fn crew_folder_members(app: tauri::AppHandle, share: String, peers: Vec<String>) -> Result<(), String> {
    get(&app).await?.folder_members(&share, &peers).map_err(e)
}

#[tauri::command]
pub async fn crew_folder_can_send(app: tauri::AppHandle, share: String, peer: String, on: bool) -> Result<(), String> {
    get(&app).await?.folder_can_send(&share, &peer, on).map_err(e)
}

#[tauri::command]
pub async fn crew_folder_unshare(app: tauri::AppHandle, share: String) -> Result<(), String> {
    get(&app).await?.unshare_folder(&share).map_err(e)
}

/// Starts my copy of a friend's folder. Returns where it is; the files follow in the background.
#[tauri::command]
pub async fn crew_folder_follow(app: tauri::AppHandle, peer: String, share: String, dest: String, auto: bool) -> Result<String, String> {
    get(&app).await?.folder_follow(&peer, &share, &dest, auto).await.map_err(e)
}

#[tauri::command]
pub async fn crew_folder_auto(app: tauri::AppHandle, peer: String, share: String, on: bool) -> Result<(), String> {
    get(&app).await?.folder_auto(&peer, &share, on).map_err(e)
}

/// Stops what is moving, and automatic updates with it. The next update goes on from there.
#[tauri::command]
pub async fn crew_folder_pause(app: tauri::AppHandle, peer: String, share: String) -> Result<(), String> {
    get(&app).await?.folder_pause(&peer, &share).map_err(e)
}

/// The largest file shared folders send or take on this PC.
#[tauri::command]
pub async fn crew_folder_max(app: tauri::AppHandle, bytes: u64) -> Result<(), String> {
    get(&app).await?.set_folder_max(bytes).map_err(e)
}

/// Sends my changes to the owner by themselves too.
#[tauri::command]
pub async fn crew_folder_auto_send(app: tauri::AppHandle, peer: String, share: String, on: bool) -> Result<(), String> {
    get(&app).await?.folder_auto_send(&peer, &share, on).map_err(e)
}

#[tauri::command]
pub async fn crew_folder_unfollow(app: tauri::AppHandle, peer: String, share: String) -> Result<(), String> {
    get(&app).await?.folder_unfollow(&peer, &share).map_err(e)
}

/// Compares my copy now ("check"), and gets every update ("get") or sends my changes ("send").
#[tauri::command]
pub async fn crew_folder_sync(app: tauri::AppHandle, peer: String, share: String, what: String, approved: Vec<crew::folder::Approved>) -> Result<usize, String> {
    let what = match what.as_str() {
        "get" => crew::folder::Do::Get,
        "send" => crew::folder::Do::Send,
        _ => crew::folder::Do::Check,
    };
    get(&app).await?.folder_sync(&peer, &share, what, &approved).await.map_err(e)
}

/// A file changed on both sides: take theirs, or keep mine.
#[tauri::command]
pub async fn crew_folder_pick(app: tauri::AppHandle, peer: String, share: String, path: String, theirs: bool, hash: String) -> Result<(), String> {
    get(&app).await?.folder_pick(&peer, &share, &path, theirs, &hash).await.map_err(e)
}

/// Copies files the user picked into a shared folder (`peer` = none: one I share).
#[tauri::command]
pub async fn crew_folder_add(app: tauri::AppHandle, peer: Option<String>, share: String, files: Vec<PathBuf>) -> Result<usize, String> {
    get(&app).await?.folder_add(peer.as_deref(), &share, files).await.map_err(e)
}

// ---- remote help: one paired person sees (and, if allowed, controls) the other's screen ----
// The rules live in the crate (`crew::assist`): off until switched on, every step a question the
// sharer answers, local input wins, 15 minutes at most. Here: the commands, and the sharer's three
// windows (the question, the bar with Stop, the colored border), which open and close with it.

const ASK_WINDOW: &str = "assist-ask";
const BAR_WINDOW: &str = "assist-bar";
const BORDER_WINDOW: &str = "assist-border";

/// One window change at a time.
static WINDOWS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn assist_window(app: &tauri::AppHandle, label: &str, title: &str) -> Option<tauri::WebviewWindow> {
    if let Some(w) = app.get_webview_window(label) {
        return Some(w);
    }
    let border = label == BORDER_WINDOW;
    let w = tauri::WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::App("index.html".into()))
        .title(title)
        .inner_size(460.0, 300.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(label != ASK_WINDOW)
        .resizable(false)
        .focused(false)
        .focusable(!border)
        .visible(false)
        .build()
        .map_err(|e| eprintln!("remote help: {label} window: {e}"))
        .ok()?;
    if border {
        let _ = w.set_ignore_cursor_events(true);
        #[cfg(windows)]
        if let Ok(h) = w.hwnd() {
            crew::assist::window::click_through(h.0 as isize);
        }
    }
    Some(w)
}

/// Puts a window at a physical rectangle and shows it on top, without taking focus.
fn place(w: &tauri::WebviewWindow, x: i32, y: i32, width: u32, height: u32) {
    let _ = w.set_size(tauri::PhysicalSize::new(width.max(1), height.max(1)));
    let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
    #[cfg(windows)]
    if let Ok(h) = w.hwnd() {
        crew::assist::window::show_on_top(h.0 as isize);
        return;
    }
    let _ = w.show();
}

fn close_window(app: &tauri::AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.destroy();
    }
}

/// Scale of the screen at a physical point (1.0 when unknown).
fn scale_at(app: &tauri::AppHandle, x: i32, y: i32) -> f64 {
    app.monitor_from_point(x as f64, y as f64).ok().flatten().map(|m| m.scale_factor()).unwrap_or(1.0)
}

/// Opens or closes the sharer's windows to match the session.
async fn assist_windows(app: &tauri::AppHandle) {
    let _one = WINDOWS.lock().await;
    let c = app.state::<CrewState>().crew.lock().await.clone();
    let st = c.map(|c| c.assist_status());
    let incoming = st.as_ref().and_then(|s| s.incoming.clone());
    let sharing = st.as_ref().and_then(|s| s.sharing.clone());

    match &incoming {
        Some(q) => {
            let new = app.get_webview_window(ASK_WINDOW).is_none();
            if let Some(w) = assist_window(app, ASK_WINDOW, "Remote help request") {
                if new {
                    // The middle of the main screen (or the shared one during a session).
                    let r = sharing.as_ref().map(|s| s.rect).filter(|r| r.w > 0).or_else(|| {
                        app.primary_monitor().ok().flatten().map(|m| crew::assist::input::Rect { x: m.position().x, y: m.position().y, w: m.size().width as i32, h: m.size().height as i32 })
                    });
                    let r = r.unwrap_or(crew::assist::input::Rect { x: 0, y: 0, w: 1280, h: 720 });
                    let s = scale_at(app, r.x + r.w / 2, r.y + r.h / 2);
                    let (ww, wh) = ((460.0 * s) as i32, (match q.kind {
                        crew::assist::state::Kind::View => 270.0,
                        crew::assist::state::Kind::Control => 245.0,
                        crew::assist::state::Kind::More => 225.0,
                    } * s) as i32);
                    place(&w, r.x + (r.w - ww) / 2, r.y + (r.h - wh) / 3, ww as u32, wh as u32);
                    let _ = w.request_user_attention(Some(tauri::UserAttentionType::Informational));
                }
            }
        }
        None => close_window(app, ASK_WINDOW),
    }

    match &sharing {
        Some(s) if s.rect.w > 0 => {
            let r = s.rect;
            let sc = scale_at(app, r.x + r.w / 2, r.y + r.h / 2);
            if let Some(w) = assist_window(app, BORDER_WINDOW, "Remote help border") {
                place(&w, r.x, r.y, r.w as u32, r.h as u32);
            }
            if let Some(w) = assist_window(app, BAR_WINDOW, "Remote help") {
                let (bw, bh) = ((600.0 * sc) as i32, (64.0 * sc) as i32);
                // Keep a bar the sharer dragged elsewhere where they put it, unless the screen changed.
                let at = w.outer_position().ok();
                let on_screen = at.is_some_and(|p| p.x >= r.x && p.x < r.x + r.w && p.y >= r.y && p.y < r.y + r.h) && w.is_visible().unwrap_or(false);
                if on_screen {
                    let p = at.unwrap();
                    place(&w, p.x, p.y, bw as u32, bh as u32);
                } else {
                    place(&w, r.x + (r.w - bw) / 2, r.y + (8.0 * sc) as i32, bw as u32, bh as u32);
                }
            }
        }
        _ => {
            close_window(app, BAR_WINDOW);
            close_window(app, BORDER_WINDOW);
        }
    }
}

async fn crew_or_off(app: &tauri::AppHandle) -> Option<Crew> {
    app.state::<CrewState>().crew.lock().await.clone()
}

/// Remote help as this PC sees it: a question waiting, a screen being shared, or helping someone.
/// None while Crew is off.
#[tauri::command]
pub async fn crew_assist_status(app: tauri::AppHandle) -> Result<Option<crew::AssistStatus>, String> {
    Ok(crew_or_off(&app).await.map(|c| c.assist_status()))
}

/// "Let paired people ask to see my screen".
#[tauri::command]
pub async fn crew_assist_allow(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    get(&app).await?.set_assist_allowed(on).map_err(e)
}

/// Asks a paired person to see their screen. Returns the session id; the answer shows in the status.
#[tauri::command]
pub async fn crew_assist_request(app: tauri::AppHandle, peer: String, reason: String) -> Result<String, String> {
    get(&app).await?.assist_request(&peer, &reason).map_err(e)
}

/// My answer to the question on screen. Only this PC's own windows call it: there is no other way in.
#[tauri::command]
pub async fn crew_assist_answer(app: tauri::AppHandle, id: String, allow: bool) -> Result<(), String> {
    get(&app).await?.assist_answer(&id, allow).map_err(e)
}

/// Asks the person I'm helping for control ("control") or more time ("more").
#[tauri::command]
pub async fn crew_assist_ask(app: tauri::AppHandle, kind: String) -> Result<(), String> {
    let k = match kind.as_str() {
        "control" => crew::assist::state::Kind::Control,
        "more" => crew::assist::state::Kind::More,
        _ => return Err("Ask for control or more time".into()),
    };
    get(&app).await?.assist_ask(k).map_err(e)
}

#[tauri::command]
pub async fn crew_assist_view_only(app: tauri::AppHandle) -> Result<(), String> {
    get(&app).await?.assist_view_only().map_err(e)
}

#[tauri::command]
pub async fn crew_assist_stop(app: tauri::AppHandle, id: String) -> Result<(), String> {
    if let Some(c) = crew_or_off(&app).await {
        c.assist_stop(&id);
    }
    Ok(())
}

#[tauri::command]
pub async fn crew_assist_dismiss(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(c) = crew_or_off(&app).await {
        c.assist_dismiss();
    }
    Ok(())
}

/// My mouse and keys for the screen I'm helping with. Returns true while they are paused because
/// the other person is using their own mouse or keyboard.
#[tauri::command]
pub async fn crew_assist_input(app: tauri::AppHandle, events: Vec<crew::assist::input::InputEvent>) -> Result<bool, String> {
    get(&app).await?.assist_input(events).await.map_err(e)
}

#[tauri::command]
pub async fn crew_assist_screen(app: tauri::AppHandle, screen: usize) -> Result<(), String> {
    get(&app).await?.assist_screen(screen).await.map_err(e)
}

/// The newest frame of the screen I'm helping with, after `after`, waiting up to 1.5 s.
/// Bytes: `[u32 header length][JSON {seq, w, h}][JPEG]`; just 4 zero bytes when there's none.
#[tauri::command]
pub async fn crew_assist_frame(app: tauri::AppHandle, after: u64) -> Result<tauri::ipc::Response, String> {
    let Some(c) = crew_or_off(&app).await else { return Ok(tauri::ipc::Response::new(vec![0; 4])) };
    let Some(f) = c.assist_frame(after, 1500).await else { return Ok(tauri::ipc::Response::new(vec![0; 4])) };
    let head = serde_json::to_vec(&serde_json::json!({"seq": f.seq, "w": f.w, "h": f.h})).unwrap_or_default();
    let mut out = Vec::with_capacity(4 + head.len() + f.jpeg.len());
    out.extend_from_slice(&(head.len() as u32).to_be_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(&f.jpeg);
    Ok(tauri::ipc::Response::new(out))
}

/// Past remote help sessions on this PC, newest first (no screen content is ever kept).
#[tauri::command]
pub async fn crew_assist_log(app: tauri::AppHandle) -> Result<Vec<crew::AssistLogEntry>, String> {
    Ok(crew_or_off(&app).await.map(|c| c.assist_log()).unwrap_or_default())
}

// ---- partner Claudes: each person's own Claude, linked over Crew ----

/// "Let people in my shared chats bring their own Claude" and the message cap. None while Crew is off.
#[tauri::command]
pub async fn crew_partner_settings(app: tauri::AppHandle) -> Result<Option<Value>, String> {
    Ok(app.state::<CrewState>().crew.lock().await.clone().map(|c| c.partner_settings()))
}

#[tauri::command]
pub async fn crew_partner_allow(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    get(&app).await?.set_partner_allowed(on).map_err(e)
}

#[tauri::command]
pub async fn crew_partner_cap(app: tauri::AppHandle, cap: u32) -> Result<u32, String> {
    get(&app).await?.set_partner_cap(cap).map_err(e)
}

/// Every link I'm part of (as owner and as guest). Empty while Crew is off.
#[tauri::command]
pub async fn crew_partner_links(app: tauri::AppHandle) -> Result<Value, String> {
    match app.state::<CrewState>().crew.lock().await.clone() {
        Some(c) => Ok(c.partner_links()),
        None => Ok(serde_json::json!({"owned": [], "joined": []})),
    }
}

/// The messages between the Claudes on a shared chat. `peer` = the friend who shares it; none = my own chat.
#[tauri::command]
pub async fn crew_partner_read(app: tauri::AppHandle, share: String, peer: Option<String>, after: usize) -> Result<Value, String> {
    let c = get(&app).await?;
    match peer {
        Some(p) => c.remote_partner_read(&p, &share, after).await,
        None => c.partner_read(&share, after),
    }
    .map_err(e)
}

#[derive(Serialize)]
pub struct Joined {
    link: String,
    /// My new chat for the link (its job id), to open it.
    chat: String,
}

/// Links my own Claude to a chat `peer` shares with me: asks their app, then starts my partner
/// chat in `cwd` with the link explained in its system prompt.
#[tauri::command]
pub async fn crew_partner_join(app: tauri::AppHandle, peer: String, share: String, cwd: String, engine: String, account: String) -> Result<Joined, String> {
    let c = get(&app).await?;
    let codex = match engine.as_str() {
        "codex" => true,
        "claude" => false,
        _ => return Err("Pick Claude or Codex".into()),
    };
    if !std::path::Path::new(&cwd).is_dir() {
        return Err("Pick a folder for your assistant to work in".into());
    }
    let v = c.partner_join(&peer, &share).await.map_err(e)?;
    let link = v["link"].as_str().unwrap_or_default().to_string();
    let owner = v["owner"].as_str().unwrap_or("Your friend").to_string();
    let title = v["title"].as_str().unwrap_or("Shared chat").to_string();
    let rules = c.partner_guest_rules(&link, codex).map_err(e)?;
    let me = c.status().name;
    let first = format!(
        "[Crew: link started] {owner} shared the chat \"{title}\" with {me}, and {me} linked you to {owner}'s assistant. Greet {me} in one or two short lines, say you're ready, and wait for {me} to say what to work on. Don't message {owner}'s assistant until {me} asks you to."
    );
    let name: String = format!("With {owner}'s assistant: {title}").chars().take(80).collect();
    let (cwd2, name2, send, link2) = (cwd.clone(), name.clone(), c.partner_command(), link.clone());
    let started = tauri::async_runtime::spawn_blocking(move || {
        if codex {
            // Its way out must exist before its sandbox is set up.
            crate::chats::start_partner_codex(&cwd2, &name2, &rules, &first, &link2, account.parse().unwrap_or(1))
        } else {
            crate::chats::start_partner_chat(&cwd2, &name2, &rules, &first, &send)
        }
    })
    .await.map_err(|er| er.to_string())?;
    match started {
        Ok((id, session_id)) => {
            c.partner_attach(&link, ChatRef { id: id.clone(), session_id, cwd, name }).map_err(e)?;
            Ok(Joined { link, chat: id })
        }
        Err(er) => {
            // No chat, no link: tell the owner's app it's over.
            let _ = c.partner_control(&link, crew::PartnerAction::End).await;
            Err(er)
        }
    }
}

/// Pause, resume or end a link, from either side.
#[tauri::command]
pub async fn crew_partner_control(app: tauri::AppHandle, link: String, action: String) -> Result<(), String> {
    let action = match action.as_str() {
        "pause" => crew::PartnerAction::Pause,
        "resume" => crew::PartnerAction::Resume,
        "end" => crew::PartnerAction::End,
        _ => return Err("unknown action".into()),
    };
    get(&app).await?.partner_control(&link, action).await.map_err(e)
}

/// What to tell my own Claude about a link on a chat I share (it goes in the message box).
#[tauri::command]
pub async fn crew_partner_intro(app: tauri::AppHandle, link: String) -> Result<String, String> {
    get(&app).await?.partner_intro(&link).map_err(e)
}

/// Messages to and from my Codex chats on links that wait for my yes.
#[tauri::command]
pub async fn crew_partner_held(app: tauri::AppHandle) -> Result<Vec<Value>, String> {
    Ok(app.state::<CrewState>().crew.lock().await.clone().map(|c| c.partner_held()).unwrap_or_default())
}

#[tauri::command]
pub async fn crew_partner_decide(app: tauri::AppHandle, id: String, yes: bool) -> Result<String, String> {
    get(&app).await?.partner_decide(&id, yes).await.map_err(e)
}
