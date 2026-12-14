//! Recent Claude Code sessions, the one you were last in first. The Sessions panel (panel.rs)
//! lists them, and anything that has to guess "which chat did they mean" starts here.
//!
//! The list is everything in the inbox (one row per session, its newest reply or wait) plus
//! running background sessions that haven't replied yet. Each row also carries when YOU last
//! wrote to it, read from its transcript, so a chat you just typed in beats one that merely
//! finished later.

use crate::chats;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::AppHandle;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Candidate {
    pub session_id: String,
    /// Background job id, when Claude Code still has the job.
    pub id: String,
    pub project: String,
    pub title: String,
    pub cwd: String,
    /// done | waiting (from the inbox) | working (running, no reply yet)
    pub kind: String,
    /// When it last replied (epoch seconds); 0 = not yet.
    pub at: f64,
    pub snippet: String,
    /// When you last wrote to it (epoch seconds), from its transcript; 0 = unknown.
    pub you_at: f64,
    /// The background job is running; `status` is its live state (busy, idle, waiting).
    pub running: bool,
    pub status: String,
    /// What the panel calls it.
    pub label: String,
}

impl Candidate {
    /// The last time this conversation moved, from either side.
    pub fn active_at(&self) -> f64 {
        self.at.max(self.you_at)
    }
}

/// The time (epoch ms) of the last message a person wrote in a transcript tail: typed, pasted
/// or sent from Hangar. Tool results, system notes and task notifications don't count.
pub fn last_user_ms(tail: &str) -> Option<i64> {
    const NOT_A_PERSON: [&str; 5] = ["<system-reminder", "<task-notification", "<command-", "<local-command", "[Request interrupted"];
    let typed = |t: &str| {
        let t = t.trim_start();
        !t.is_empty() && !NOT_A_PERSON.iter().any(|p| t.starts_with(p))
    };
    let stamp = |v: &Value| v["timestamp"].as_str().or(v["attachment"]["timestamp"].as_str()).and_then(chats::parse_iso_ms);
    for line in tail.lines().rev() {
        // Cheap filter first: request blobs can be megabytes long.
        let human = line.contains("\"origin\":{\"kind\":\"human\"");
        let queued = line.contains("\"type\":\"queue-operation\"") && line.contains("\"operation\":\"enqueue\"");
        let user = line.contains("\"type\":\"user\"") && !line.contains("\"origin\":{");
        if !(human || queued || user) {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v["isMeta"] == true || v["isSidechain"] == true {
            continue;
        }
        let mine = if human {
            // Claude Code tags what a person typed (a prompt, or a message sent mid-task).
            true
        } else if queued {
            typed(v["content"].as_str().unwrap_or(""))
        } else {
            // Older transcripts have no origin tag: a user entry with real text.
            v["type"] == "user"
                && match &v["message"]["content"] {
                    Value::String(s) => typed(s),
                    Value::Array(a) => a.iter().any(|b| b["type"] == "text" && typed(b["text"].as_str().unwrap_or(""))),
                    _ => false,
                }
        };
        if mine {
            if let Some(ms) = stamp(&v) {
                return Some(ms);
            }
        }
    }
    None
}

/// When a person last wrote in a transcript. Reads backwards in growing chunks: request blobs
/// make transcripts many MB, so the last typed message can sit well over 1 MB from the end.
pub fn last_user_in(p: &std::path::Path) -> Option<i64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    for size in [1u64 << 20, 4 << 20, 16 << 20, 64 << 20] {
        let start = len.saturating_sub(size);
        f.seek(SeekFrom::Start(start)).ok()?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).ok()?;
        let text = String::from_utf8_lossy(&buf);
        // Drop the partial first line when we started mid-file.
        let text = if start > 0 { text.split_once('\n').map(|(_, r)| r).unwrap_or_default() } else { &text };
        if let Some(ms) = last_user_ms(text) {
            return Some(ms);
        }
        if start == 0 {
            break;
        }
    }
    None
}

/// Sessions that recently replied or asked for something, newest first, one per session.
pub fn candidates_from_inbox(text: &str, limit: usize) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    for line in text.lines().rev() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let sid = v["session_id"].as_str().unwrap_or("");
        if sid.is_empty() || !chats::valid(sid) || out.iter().any(|c| c.session_id == sid) {
            continue;
        }
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let snippet: String = s("text").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(220).collect();
        out.push(Candidate {
            session_id: sid.to_string(),
            project: s("project"),
            title: s("title"),
            cwd: s("cwd"),
            kind: s("kind"),
            at: v["at"].as_f64().unwrap_or(0.0),
            snippet,
            ..Default::default()
        });
        if out.len() >= limit {
            break;
        }
    }
    out
}

/// Most recently active conversation first (your last message or its last reply).
pub fn sort_by_activity(cands: &mut [Candidate]) {
    cands.sort_by(|a, b| b.active_at().partial_cmp(&a.active_at()).unwrap_or(std::cmp::Ordering::Equal));
}

pub fn folder_name(path: &str) -> String {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

/// "project · title", or for a session with no title the first words of its last reply.
pub fn label_for(c: &Candidate) -> String {
    let proj = if c.project.is_empty() { folder_name(&c.cwd) } else { c.project.clone() };
    if !c.title.is_empty() {
        return format!("{proj} · {}", c.title);
    }
    let words: Vec<&str> = c.snippet.split_whitespace().filter(|w| w.chars().any(|ch| ch.is_alphanumeric())).take(7).collect();
    if words.is_empty() {
        proj
    } else {
        format!("{proj} · \u{201c}{}\u{2026}\u{201d}", words.join(" "))
    }
}

/// Adds what `claude agents` knows: job ids and live state for the inbox rows, plus running
/// background sessions that haven't replied yet (those aren't in the inbox).
pub fn merge_agents(cands: &mut Vec<Candidate>, agents: &[Value]) {
    let fill = |c: &mut Candidate, a: &Value| {
        c.id = a["id"].as_str().unwrap_or("").to_string();
        if c.title.is_empty() {
            c.title = a["name"].as_str().unwrap_or("").to_string();
        }
        c.running = a["pid"].is_number();
        c.status = a["status"].as_str().unwrap_or("").to_string();
    };
    for c in cands.iter_mut() {
        if let Some(a) = agents.iter().find(|a| a["sessionId"].as_str() == Some(c.session_id.as_str())) {
            fill(c, a);
        }
    }
    for a in agents.iter().filter(|a| a["pid"].is_number() && a["kind"].as_str() == Some("background")) {
        let sid = a["sessionId"].as_str().unwrap_or("");
        if sid.is_empty() || !chats::valid(sid) || cands.iter().any(|c| c.session_id == sid) {
            continue;
        }
        let cwd = a["cwd"].as_str().unwrap_or("").to_string();
        let mut c = Candidate { session_id: sid.into(), project: folder_name(&cwd), cwd, kind: "working".into(), ..Default::default() };
        fill(&mut c, a);
        cands.push(c);
    }
}

/// Recent sessions, most recently active first, labelled and with live state filled in.
pub(crate) async fn gather(app: &AppHandle, limit: usize) -> Vec<Candidate> {
    let inbox = crate::inbox::inbox_path(app).ok().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let mut cands = candidates_from_inbox(&inbox, limit);
    // One `claude agents` call for all of them.
    let agents = tauri::async_runtime::spawn_blocking(|| chats::agents_json(true)).await.ok().and_then(|r| r.ok()).unwrap_or_default();
    merge_agents(&mut cands, &agents);
    let mut cands = tauri::async_runtime::spawn_blocking(move || {
        for c in &mut cands {
            c.you_at = crate::sessions::find_transcript(&c.session_id, &c.cwd)
                .and_then(|p| last_user_in(&p))
                .map(|ms| ms as f64 / 1000.0)
                .unwrap_or(0.0);
        }
        cands
    })
    .await
    .unwrap_or_default();
    sort_by_activity(&mut cands);
    for c in &mut cands {
        c.label = label_for(c);
    }
    cands
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "aaaaaaaa-1111-4111-8111-111111111111";
    const B: &str = "bbbbbbbb-2222-4222-8222-222222222222";

    fn inbox() -> String {
        [
            json!({"id":"1","at":1000.0,"kind":"done","session_id":A,"cwd":"C:\\work\\shop","project":"shop","title":"coupon flow","text":"Coupons done."}),
            json!({"id":"2","at":2000.0,"kind":"done","session_id":B,"cwd":"C:\\work\\notes-app","project":"notes-app","title":"search box","text":"Built   it.\nTests pass."}),
            json!({"id":"3","at":3000.0,"kind":"waiting","session_id":A,"cwd":"C:\\work\\shop","project":"shop","title":"coupon flow","text":"Need approval"}),
            json!({"id":"4","at":4000.0,"kind":"done","session_id":"../../not-a-session","cwd":"C:\\work","project":"x","title":"","text":"skip me"}),
        ]
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("\n")
    }

    #[test]
    fn candidates_newest_first_one_per_session() {
        let c = candidates_from_inbox(&inbox(), 10);
        assert_eq!(c.iter().map(|c| c.session_id.as_str()).collect::<Vec<_>>(), [A, B]);
        assert_eq!(c[0].kind, "waiting");
        assert_eq!(c[0].at, 3000.0);
        // Line breaks and runs of spaces in a reply become single spaces.
        assert_eq!(c[1].snippet, "Built it. Tests pass.");
        assert_eq!(candidates_from_inbox(&inbox(), 1).len(), 1);
        assert!(candidates_from_inbox("not json\n\n{}", 10).is_empty());
    }

    #[test]
    fn labels() {
        let c = candidates_from_inbox(&inbox(), 10);
        assert_eq!(label_for(&c[0]), "shop · coupon flow");
        // No title: the start of its last reply says which one it is.
        let c = Candidate { project: "notes-app".into(), snippet: "# Plan for the search box and the tag filter, step one".into(), ..Default::default() };
        assert_eq!(label_for(&c), "notes-app · \u{201c}Plan for the search box and the\u{2026}\u{201d}");
        // No project either: the folder's name.
        let c = Candidate { cwd: "C:\\work\\notes-app\\".into(), ..Default::default() };
        assert_eq!(label_for(&c), "notes-app");
        assert_eq!(folder_name("/home/sam/site/"), "site");
    }

    #[test]
    fn last_user_message_skips_tool_results_and_system_notes() {
        let tail = [
            json!({"type":"user","timestamp":"2026-11-12T20:49:54.000Z","message":{"role":"user","content":"Hmm tried it and nothing happened"}}),
            json!({"type":"assistant","timestamp":"2026-11-12T20:50:10.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Checking"}]}}),
            json!({"type":"user","timestamp":"2026-11-12T20:50:20.000Z","message":{"role":"user","content":[{"type":"tool_result","content":"ok"}]}}),
            json!({"type":"user","timestamp":"2026-11-12T20:50:30.000Z","message":{"role":"user","content":"<task-notification>done</task-notification>"}}),
            json!({"type":"user","isMeta":true,"timestamp":"2026-11-12T20:50:40.000Z","message":{"role":"user","content":"meta"}}),
        ]
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("\n");
        assert_eq!(last_user_ms(&tail), chats::parse_iso_ms("2026-11-12T20:49:54.000Z"));
        let pasted = json!({"type":"user","timestamp":"2026-11-12T20:51:00.000Z","message":{"role":"user","content":[{"type":"text","text":"<pasted_content id=\"1\">hi</pasted_content id=\"1\">"}]}});
        assert_eq!(last_user_ms(&format!("{tail}\n{pasted}")), chats::parse_iso_ms("2026-11-12T20:51:00.000Z"));
        assert_eq!(last_user_ms("not json\n{}"), None);
    }

    #[test]
    fn human_origin_and_mid_task_messages_count_task_notifications_dont() {
        let lines = [
            json!({"type":"user","timestamp":"2026-11-13T04:50:05.329Z","origin":{"kind":"human"},"message":{"role":"user","content":"Attached files: x.png"}}),
            json!({"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-13T04:51:45.233Z","content":"So it went to the other session"}),
            json!({"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-13T04:55:00.000Z","content":"<task-notification>\n<task-id>x</task-id>"}),
            json!({"type":"user","timestamp":"2026-11-13T04:56:00.000Z","origin":{"kind":"task-notification"},"message":{"role":"user","content":"done"}}),
        ]
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("\n");
        assert_eq!(last_user_ms(&lines), chats::parse_iso_ms("2026-11-13T04:51:45.233Z"));
    }

    #[test]
    fn last_user_in_reads_a_transcript_file() {
        let dir = std::env::temp_dir().join(format!("hangar-recent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.jsonl");
        let lines = [
            json!({"type":"user","timestamp":"2026-11-12T20:49:54.000Z","message":{"role":"user","content":"first"}}),
            json!({"type":"assistant","timestamp":"2026-11-12T20:50:10.000Z","message":{"role":"assistant","content":[{"type":"text","text":"ok"}]}}),
        ];
        std::fs::write(&p, lines.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n")).unwrap();
        assert_eq!(last_user_in(&p), chats::parse_iso_ms("2026-11-12T20:49:54.000Z"));
        assert_eq!(last_user_in(&dir.join("missing.jsonl")), None);
    }

    #[test]
    fn the_chat_you_were_typing_in_beats_one_that_just_finished() {
        let mut c = vec![
            Candidate { session_id: "just-finished".into(), at: 1000.0, ..Default::default() },
            Candidate { session_id: "typing-here".into(), at: 900.0, you_at: 1100.0, ..Default::default() },
            Candidate { session_id: "old".into(), at: 500.0, ..Default::default() },
        ];
        sort_by_activity(&mut c);
        assert_eq!(c.iter().map(|c| c.session_id.as_str()).collect::<Vec<_>>(), ["typing-here", "just-finished", "old"]);
    }

    #[test]
    fn agents_fill_in_job_ids_and_add_sessions_still_working() {
        const C: &str = "cccccccc-3333-4333-8333-333333333333";
        let mut c = candidates_from_inbox(&inbox(), 10);
        let agents = vec![
            json!({"id":"job-a","sessionId":A,"name":"ignored, the inbox has a title","pid":4242,"status":"busy","kind":"background","cwd":"C:\\work\\shop"}),
            json!({"id":"job-c","sessionId":C,"name":"importer","pid":4343,"status":"busy","kind":"background","cwd":"C:\\work\\importer"}),
            // Not running, and an interactive one that never replied: neither is added.
            json!({"id":"job-d","sessionId":"dddddddd-4444-4444-8444-444444444444","name":"stopped","kind":"background","cwd":"C:\\work"}),
            json!({"id":"job-e","sessionId":"eeeeeeee-5555-4555-8555-555555555555","pid":1,"kind":"interactive","cwd":"C:\\work"}),
        ];
        merge_agents(&mut c, &agents);
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].id.as_str(), c[0].running, c[0].status.as_str(), c[0].title.as_str()), ("job-a", true, "busy", "coupon flow"));
        assert_eq!((c[1].id.as_str(), c[1].running), ("", false));
        assert_eq!((c[2].session_id.as_str(), c[2].kind.as_str(), c[2].project.as_str(), c[2].title.as_str()), (C, "working", "importer", "importer"));
    }
}
