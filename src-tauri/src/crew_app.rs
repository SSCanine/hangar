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
}

impl CrewState {
    pub fn new(app_dir: PathBuf) -> CrewState {
        CrewState { dir: app_dir.join("crew"), crew: tokio::sync::Mutex::new(None) }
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

impl crew::Host for HangarHost {
    fn chat_read(&self, chat: &ChatRef) -> anyhow::Result<Vec<ChatLine>> {
        let Some(path) = crate::sessions::find_transcript(&chat.session_id, &chat.cwd) else { return Ok(vec![]) };
        let text = String::from_utf8_lossy(&std::fs::read(path)?).to_string();
        let (msgs, _, _) = crate::sessions::parse_transcript_with(&text, false);
        Ok(msgs.into_iter().map(|m| ChatLine { role: m.role.to_string(), text: m.text, at: m.at }).collect())
    }

    fn chat_send(&self, chat: &ChatRef, text: &str) -> anyhow::Result<ChatRef> {
        let sent = crate::chats::send_blocking(&chat.id, &chat.session_id, &chat.cwd, &chat.name, text).map_err(|e| anyhow::anyhow!(e))?;
        Ok(ChatRef { id: sent.id, session_id: sent.session_id, cwd: chat.cwd.clone(), name: chat.name.clone() })
    }

    fn chat_prompts_off(&self, chat: &ChatRef) -> bool {
        crate::chats::prompts_off(&chat.id)
    }

    fn changed(&self, what: Change) {
        let _ = self.app.emit("hangar://crew", what);
    }

    fn usage(&self) -> Option<Value> {
        crate::usage::share_summary(&self.app.path().app_data_dir().ok()?)
    }
}

async fn start(app: &tauri::AppHandle) -> Result<(), String> {
    let st = app.state::<CrewState>();
    let mut slot = st.crew.lock().await;
    if slot.is_some() {
        return Ok(());
    }
    let version = app.package_info().version.to_string();
    let host = Arc::new(HangarHost { app: app.clone() });
    let c = Crew::start(&st.dir, &format!("Hangar {version}"), host, Net::Internet).await.map_err(|e| e.to_string())?;
    *slot = Some(c);
    Ok(())
}

/// Starts Crew at launch when it was left on.
pub fn autostart(app: &tauri::AppHandle) {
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
    #[serde(flatten)]
    status: Option<crew::Status>,
}

#[tauri::command]
pub async fn crew_status(app: tauri::AppHandle) -> Result<CrewStatus, String> {
    let dir = app.state::<CrewState>().dir.clone();
    let c = app.state::<CrewState>().crew.lock().await.clone();
    Ok(CrewStatus { enabled: load_settings(&dir).enabled, running: c.is_some(), status: c.map(|c| c.status()) })
}

/// Switches Crew on or off. Off closes every connection; pairings and shares are kept for next time.
#[tauri::command]
pub async fn crew_enable(app: tauri::AppHandle, on: bool) -> Result<CrewStatus, String> {
    let dir = app.state::<CrewState>().dir.clone();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(settings_file(&dir), serde_json::to_string(&Settings { enabled: on }).unwrap_or_default()).map_err(|e| e.to_string())?;
    if on {
        start(&app).await?;
    } else if let Some(c) = app.state::<CrewState>().crew.lock().await.take() {
        c.shutdown().await;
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

#[tauri::command]
pub async fn crew_shares(app: tauri::AppHandle) -> Result<Vec<crew::ShareView>, String> {
    Ok(get(&app).await?.shares())
}

#[tauri::command]
pub async fn crew_share_chat(app: tauri::AppHandle, chat: ChatRef, title: String, peers: Vec<String>, history: bool) -> Result<String, String> {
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

/// Leaves a chat or repo a friend shares with me (their app takes me off it).
#[tauri::command]
pub async fn crew_leave(app: tauri::AppHandle, peer: String, share: String) -> Result<(), String> {
    get(&app).await?.leave(&peer, &share).await.map_err(e)
}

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

/// Lets a friend see my Claude usage numbers, or stops it.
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
