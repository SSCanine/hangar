//! A single WebRTC call owned by its originating window. Media never crosses IPC.
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::ipc::Channel;

struct Call {
    key: String,
    thread: String,
    events: Channel<Value>,
    last_seen: Instant,
    ended: bool,
    captions: Captions,
}

static ACTIVE: Mutex<Option<Call>> = Mutex::new(None);
pub struct Lease(String);

fn slot() -> std::sync::MutexGuard<'static, Option<Call>> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Lease {
    pub fn claim(key: String, thread: &str, events: Channel<Value>) -> Result<Self, String> {
        let mut active = slot();
        if active.is_some() {
            return Err("End the current voice call first.".into());
        }
        *active = Some(Call {
            key: key.clone(), thread: thread.into(), events, last_seen: Instant::now(), ended: false, captions: Captions::default(),
        });
        Ok(Self(key))
    }

    pub fn live(&self) -> bool {
        slot().as_ref().is_some_and(|c| c.key == self.0 && !c.ended && c.last_seen.elapsed() < Duration::from_secs(18))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut active = slot();
        if active.as_ref().is_some_and(|c| c.key == self.0) {
            *active = None;
        }
    }
}

#[tauri::command]
pub fn voice_presence(key: String, end: bool) {
    if let Some(call) = slot().as_mut().filter(|c| c.key == key) {
        call.last_seen = Instant::now();
        call.ended |= end;
    }
}

pub fn offer(thread: &str, sdp: String) -> Result<Value, String> {
    if sdp.len() > 65536 || !sdp.starts_with("v=0") || !sdp.contains("m=audio ") || sdp.contains("m=video ") {
        return Err("An audio offer is required.".into());
    }
    Ok(json!({"threadId":thread, "outputModality":"audio", "transport":{"type":"webrtc","sdp":sdp}}))
}

// Forward only the negotiation, visible captions and call state.
pub fn project(method: &str, p: &Value) -> Option<Value> {
    let thread = p["threadId"].as_str()?;
    let kind = method.strip_prefix("thread/realtime/")?;
    let mut out = json!({"threadId":thread, "kind":kind});
    match kind {
        "sdp" => out["sdp"] = json!(p["sdp"].as_str()?),
        "transcript/delta" | "transcript/done" => {
            let role = p["role"].as_str()?;
            if !matches!(role, "assistant" | "user") { return None; }
            out["role"] = json!(role);
            out["text"] = json!(p["text"].as_str().or_else(|| p["delta"].as_str())?);
        }
        "item/completed" if p["item"]["type"] == "transcriptSegment" => {
            let role = p["item"]["role"].as_str()?;
            if !matches!(role, "assistant" | "user") { return None; }
            out["role"] = json!(role);
            out["text"] = json!(p["item"]["text"].as_str()?);
        }
        "closed" | "error" => {}
        _ => return None,
    }
    Some(out)
}

// Some versions send both the timeline item and a flat final caption.
// Pair only opposite formats. Saying the same thing twice must still work.
#[derive(Default)]
struct Captions {
    last: Option<(bool, String, String, Instant)>,
}

impl Captions {
    fn accept(&mut self, event: &mut Value) -> bool {
        let canonical = event["kind"] == "item/completed";
        if !canonical && event["kind"] != "transcript/done" { return true; }
        event["kind"] = json!("transcript/done");
        let role = event["role"].as_str().unwrap_or("");
        let text = event["text"].as_str().unwrap_or("");
        if self.last.take().is_some_and(|(other, who, words, at)| {
            other != canonical && who == role && words == text && at.elapsed() < Duration::from_secs(2)
        }) { return false; }
        self.last = Some((canonical, role.into(), text.into(), Instant::now()));
        true
    }
}

pub fn deliver(mut event: Value) -> Option<Value> {
    let (key, tx) = {
        let mut active = slot();
        let c = active.as_mut().filter(|c| !c.ended && event["threadId"] == c.thread)?;
        if !c.captions.accept(&mut event) { return None; }
        (c.key.clone(), c.events.clone())
    };
    let done = matches!(event["kind"].as_str(), Some("closed" | "error"));
    if tx.send(event.clone()).is_err() || done {
        voice_presence(key, true);
    }
    Some(event)
}

#[tauri::command]
pub async fn launch_skydive() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        tauri::async_runtime::spawn_blocking(|| {
            // Resolve the registered Start entry. No commands, chat data or keystrokes go to the app.
            let script = r#"$ErrorActionPreference = 'Stop'
$apps = (New-Object -ComObject Shell.Application).NameSpace('shell:AppsFolder')
$item = $apps.ParseName('OpenAI.Codex_2p2nqsd0c76g0!Skydive')
if (!$item) { exit 1 }
$item.InvokeVerb('open')"#;
            let ok = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .creation_flags(0x08000000).output().is_ok_and(|o| o.status.success());
            if ok { Ok(()) } else { Err("Open Skydive once in the latest ChatGPT desktop app, then retry.".to_string()) }
        }).await.map_err(|_| "Could not open Skydive.")?
    }
    #[cfg(not(windows))]
    Err("This shortcut needs ChatGPT for Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paired_captions_are_shown_once_in_either_order() {
        let mut state = Captions::default();
        let mut show = |kind: &str| state.accept(&mut json!({"kind":kind,"role":"user","text":"yes"}));
        assert!(show("item/completed"));
        assert!(!show("transcript/done"));
        assert!(show("transcript/done"));
        assert!(!show("item/completed"));
        assert!(show("transcript/done"));
        assert!(show("transcript/done"));
    }

    #[test]
    fn restrict_voice_events_to_visible_captions() {
        let p = json!({"threadId":"demo", "role":"user", "delta":"hello", "internal":"omit"});
        let ev = project("thread/realtime/transcript/delta", &p).unwrap();
        assert_eq!(ev, json!({"threadId":"demo","kind":"transcript/delta","role":"user","text":"hello"}));
        assert!(project("thread/realtime/itemAdded", &p).is_none());
        assert!(project("thread/realtime/transcript/done", &json!({"threadId":"demo","role":"tool","text":"hidden"})).is_none());
        assert!(offer("demo","v=0\nm=audio 9\nm=video 9".into()).is_err());
        assert_eq!(offer("demo","v=0\nm=audio 9".into()).unwrap()["transport"]["type"],"webrtc");
    }
}
