//! "Ask me" for Codex (Settings > Chat permissions and workspace). Codex works in its sandbox as
//! always: it may change files in the chat's folder and has no internet. With "Ask me" on, it can ask
//! to do one thing outside of it, and the owner answers on a card (src/components/CodexAsks.tsx).
//! With it off, Codex can't ask and such a step fails.
//!
//! codex_chat.rs owns the talk with Codex. This module turns what Codex asks into something a person
//! can read, keeps it until the click, and writes the answer. What can't be shown in full is
//! declined, and a yes counts once.

use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// More than this in one question isn't something a person reads.
const MAX_TEXT: usize = 100_000;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Change {
    path: String,
    /// "add", "delete" or "update".
    kind: String,
    diff: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Ask {
    id: String,
    /// The chat's id in Chats, and its name.
    chat: String,
    name: String,
    /// "command", "input" (typed into a program that runs), "network", "files" or "tool".
    kind: String,
    /// Codex's own words on why.
    reason: String,
    /// The command, the text, the address or the tool's question.
    text: String,
    cwd: String,
    changes: Vec<Change>,
    /// Codex's number for the question.
    #[serde(skip)]
    rpc: Value,
    /// The item it is about, for files.
    #[serde(skip)]
    item: String,
}

static ASKS: Mutex<Vec<Ask>> = Mutex::new(Vec::new());
#[cfg_attr(test, allow(dead_code))]
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

pub fn start(app: tauri::AppHandle) {
    let _ = APP.set(app);
}

fn asks() -> std::sync::MutexGuard<'static, Vec<Ask>> {
    ASKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Not in tests: a window call needs a part of Windows that only the real program is built with.
#[cfg(test)]
fn changed(_new: bool) {}

#[cfg(not(test))]
fn changed(new: bool) {
    use tauri::{Emitter, Manager};
    let Some(app) = APP.get() else { return };
    let _ = app.emit("hangar://codex-asks", ());
    // The taskbar button flashes; the window you are working in keeps the focus.
    if let Some(w) = app.get_webview_window("main").filter(|_| new) {
        let _ = w.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
}

/// Text as a person must see it. Anything that wouldn't show is written out (`\u{202e}`), not left
/// out: Codex runs its own copy, and the card must not look cleaner than that.
fn shown(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.replace("\r\n", "\n").chars() {
        let odd = (c.is_control() && !matches!(c, '\n' | '\t')) || crew::hidden(c) || (c.is_whitespace() && !matches!(c, ' ' | '\n' | '\t'));
        if odd {
            out.push_str(&format!("\\u{{{:x}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    no_gaps(&out)
}

/// Long gaps push what follows out of sight: they are counted instead.
fn no_gaps(s: &str) -> String {
    let mut lines: Vec<String> = vec![];
    let mut empty = 0;
    let close = |lines: &mut Vec<String>, n: usize| match n {
        0..=2 => lines.extend(std::iter::repeat_n(String::new(), n)),
        n => lines.push(format!("[{n} empty lines]")),
    };
    for l in s.split('\n') {
        if l.trim().is_empty() {
            empty += 1;
            continue;
        }
        close(&mut lines, std::mem::take(&mut empty));
        let mut line = String::new();
        let mut gap = String::new();
        for c in l.chars().chain(['\0']) {
            if matches!(c, ' ' | '\t') {
                gap.push(c);
                continue;
            }
            if gap.len() > 40 {
                line.push_str(&format!("[{} spaces]", gap.len()));
                gap.clear();
            }
            line.push_str(&std::mem::take(&mut gap));
            if c != '\0' {
                line.push(c);
            }
        }
        lines.push(line);
    }
    close(&mut lines, empty);
    lines.join("\n")
}

/// Codex's reason is only a remark: it must not crowd out what it asks for.
fn cut(s: &str) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= 300 { one } else { format!("{}… (shortened)", one.chars().take(300).collect::<String>()) }
}

/// The files of a `fileChange` item. Codex names only the item when it asks, so codex_chat.rs keeps these.
pub fn changes_of(item: &Value) -> Vec<Change> {
    let s = |v: &Value| shown(v.as_str().unwrap_or_default());
    let one = |c: &Value| {
        let to = s(&c["kind"]["move_path"]);
        Change { path: if to.is_empty() { s(&c["path"]) } else { format!("{} -> {to}", s(&c["path"])) }, kind: s(&c["kind"]["type"]), diff: s(&c["diff"]) }
    };
    item["changes"].as_array().into_iter().flatten().map(one).collect()
}

/// What Codex asks, for the card. None when it can't be shown in full: then it is declined.
fn read(method: &str, p: &Value, seen: &HashMap<String, Vec<Change>>) -> Option<(&'static str, String, Vec<Change>)> {
    let text = |v: &Value| v.as_str().map(shown).filter(|t| !t.trim().is_empty());
    let (kind, text, changes) = match method {
        "item/commandExecution/requestApproval" => {
            let net = &p["networkApprovalContext"];
            if let Some(host) = text(&net["host"]) {
                ("network", format!("{} ({})", host, text(&net["protocol"]).unwrap_or_default()), vec![])
            } else {
                let kind = match p["kind"].as_str() {
                    None | Some("command") => "command",
                    Some("writeStdin") => "input",
                    _ => return None,
                };
                (kind, text(&p["command"])?, vec![])
            }
        }
        "item/fileChange/requestApproval" => {
            // A folder for the rest of the session is more than the files on the card.
            if !p["grantRoot"].is_null() {
                return None;
            }
            let c = seen.get(&item_key(p)?).filter(|c| !c.is_empty() && c.iter().all(|c| !c.path.is_empty()))?;
            ("files", String::new(), c.clone())
        }
        // A connected tool (MCP). Only a plain yes or no: a form with questions isn't supported.
        "mcpServer/elicitation/request" => {
            if p["mode"] != "form" || !p["requestedSchema"]["properties"].as_object().is_none_or(|o| o.is_empty()) {
                return None;
            }
            let mut t = text(&p["message"])?;
            if let Some(server) = text(&p["serverName"]) {
                t = format!("{server}: {t}");
            }
            if let Some(args) = p["_meta"]["tool_params"].as_object().filter(|o| !o.is_empty()) {
                t.push_str(&format!("\n\n{}", shown(&serde_json::to_string_pretty(args).unwrap_or_default())));
            }
            ("tool", t, vec![])
        }
        _ => return None,
    };
    let long = text.len() + changes.iter().map(|c| c.path.len() + c.diff.len()).sum::<usize>();
    (long <= MAX_TEXT).then_some((kind, text, changes))
}

/// The item a file question is about, as codex_chat.rs keeps its changes.
fn item_key(p: &Value) -> Option<String> {
    Some(format!("{}/{}", p["threadId"].as_str().unwrap_or_default(), p["itemId"].as_str()?))
}

/// The answer in the form each question needs.
fn answer_to(rpc: &Value, kind: &str, yes: bool) -> Value {
    let result = match kind {
        "tool" if yes => json!({"action": "accept", "content": {}}),
        "tool" => json!({"action": "decline", "content": null}),
        _ => json!({"decision": if yes { "accept" } else { "decline" }}),
    };
    json!({"id": rpc, "result": result})
}

/// Codex asks something. Returns the answer to send right away, or None when the owner has a card.
pub fn asked(chat: &str, name: &str, method: &str, rpc: &Value, p: &Value, seen: &HashMap<String, Vec<Change>>) -> Option<Value> {
    if method == "item/permissions/requestApproval" {
        // Wider rights for the rest of a turn: none. Codex can still ask for each command.
        return Some(json!({"id": rpc, "result": {"permissions": {}, "scope": "turn"}}));
    }
    let Some((kind, text, changes)) = read(method, p, seen) else {
        return Some(answer_to(rpc, if method == "mcpServer/elicitation/request" { "tool" } else { "" }, false));
    };
    let field = |k: &str| shown(p[k].as_str().unwrap_or_default());
    let ask = Ask {
        id: format!("{:016x}", getrandom::u64().unwrap_or_default()),
        chat: chat.into(),
        name: name.into(),
        kind: kind.into(),
        reason: cut(&field("reason")),
        text,
        cwd: field("cwd"),
        changes,
        rpc: rpc.clone(),
        item: item_key(p).filter(|_| kind == "files").unwrap_or_default(),
    };
    asks().push(ask);
    changed(true);
    crate::notices::codex_waiting(chat, name);
    None
}

/// Codex no longer needs the answer (it was given, or the turn moved on).
pub fn resolved(chat: &str, rpc: &Value) {
    drop_where(|a| a.chat == chat && a.rpc == *rpc);
}

/// The turn is over: nothing of this chat waits any more.
pub fn clear(chat: &str) {
    drop_where(|a| a.chat == chat);
}

fn drop_where(gone: impl Fn(&Ask) -> bool) {
    let any = {
        let mut l = asks();
        let n = l.len();
        l.retain(|a| !gone(a));
        n != l.len()
    };
    if any {
        changed(false);
    }
}

/// The files of this item changed after the question: takes its cards away and returns the no's to send.
pub fn outdated(chat: &str, item: &str) -> Vec<Value> {
    let gone: Vec<Value> = asks().iter().filter(|a| a.chat == chat && a.item == item).map(|a| answer_to(&a.rpc, &a.kind, false)).collect();
    drop_where(|a| a.chat == chat && a.item == item);
    gone
}

/// Does this chat wait for a click?
pub fn waiting(chat: &str) -> bool {
    asks().iter().any(|a| a.chat == chat)
}

#[tauri::command]
pub fn codex_asks() -> Vec<Ask> {
    asks().clone()
}

#[tauri::command]
pub fn codex_ask_answer(id: String, yes: bool) -> Result<(), String> {
    let a = {
        let mut l = asks();
        let i = l.iter().position(|a| a.id == id).ok_or("Codex isn't waiting for that any more.")?;
        l.remove(i)
    };
    changed(false);
    crate::chats::codex_chat::answer(&a.chat, answer_to(&a.rpc, &a.kind, yes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> HashMap<String, Vec<Change>> {
        HashMap::new()
    }

    #[test]
    fn a_command_waits_for_a_click_and_the_click_counts_once() {
        let chat = "test:command";
        let p = json!({"kind": "command", "itemId": "i", "command": "Get-Date x\u{202e}\r\n", "cwd": "C:\\w", "reason": "Look at the clock"});
        assert!(asked(chat, "Notes", "item/commandExecution/requestApproval", &json!(0), &p, &none()).is_none());
        assert!(waiting(chat));
        let a = codex_asks().into_iter().find(|a| a.chat == chat).unwrap();
        assert_eq!((a.kind.as_str(), a.text.as_str(), a.cwd.as_str(), a.reason.as_str()), ("command", "Get-Date x\\u{202e}\n", "C:\\w", "Look at the clock"));
        // The chat isn't running here, so the answer has nowhere to go, and it is used up.
        assert!(codex_ask_answer(a.id.clone(), true).is_err());
        assert!(!waiting(chat) && codex_ask_answer(a.id, true).unwrap_err().contains("isn't waiting"));
    }

    #[test]
    fn a_file_change_shows_what_codex_said_before_it_asked() {
        let item = json!({"type": "fileChange", "id": "f", "changes": [{"path": "D:\\out\\b.txt", "kind": {"type": "add"}, "diff": "hi\n"}, {"path": "a", "kind": {"type": "update", "move_path": "b"}, "diff": ""}]});
        let seen = HashMap::from([("/f".to_string(), changes_of(&item))]);
        let m = "item/fileChange/requestApproval";
        let (kind, _, changes) = read(m, &json!({"itemId": "f", "grantRoot": null}), &seen).unwrap();
        assert_eq!((kind, changes[0].path.as_str(), changes[0].diff.as_str(), changes[1].path.as_str()), ("files", "D:\\out\\b.txt", "hi\n", "a -> b"));
        // Unknown files, and a whole folder for the session, are never put in front of anyone.
        assert!(read(m, &json!({"itemId": "other"}), &seen).is_none());
        assert!(read(m, &json!({"itemId": "f", "grantRoot": "C:\\"}), &seen).is_none());
        let no = asked("test:files", "", m, &json!(7), &json!({"itemId": "other"}), &seen).unwrap();
        assert_eq!(no, json!({"id": 7, "result": {"decision": "decline"}}));
        assert!(!waiting("test:files"));
    }

    #[test]
    fn nothing_is_pushed_out_of_sight() {
        assert_eq!(shown(&format!("a{}b{}c", "\n".repeat(61), " ".repeat(500))), "a\n[60 empty lines]\nb[500 spaces]c");
        assert_eq!(shown("a\n\n  b  c\n"), "a\n\n  b  c\n");
        assert!(cut(&"word ".repeat(1000)).chars().count() < 330);
    }

    #[test]
    fn what_can_not_be_shown_is_declined() {
        let cmd = "item/commandExecution/requestApproval";
        for p in [json!({}), json!({"command": "  "}), json!({"command": "x", "kind": "humanCommand"}), json!({"command": "x".repeat(MAX_TEXT + 1)})] {
            assert!(read(cmd, &p, &none()).is_none(), "{:.80}", p.to_string());
        }
        assert_eq!(read(cmd, &json!({"networkApprovalContext": {"host": "example.com", "protocol": "https"}}), &none()).unwrap().1, "example.com (https)");
        assert_eq!(read(cmd, &json!({"command": "y", "kind": "writeStdin"}), &none()).unwrap().0, "input");
        assert_eq!(asked("test:p", "", "item/permissions/requestApproval", &json!(1), &json!({"permissions": {"network": {"enabled": true}}}), &none()).unwrap()["result"]["permissions"], json!({}));
    }

    #[test]
    fn a_connected_tool_gets_its_own_kind_of_answer() {
        let m = "mcpServer/elicitation/request";
        let p = json!({"mode": "form", "serverName": "mail", "message": "Send it?", "requestedSchema": {"type": "object", "properties": {}}, "_meta": {"tool_params": {"to": "a@example.com"}}});
        let (kind, text, _) = read(m, &p, &none()).unwrap();
        assert!(kind == "tool" && text.starts_with("mail: Send it?") && text.contains("a@example.com"));
        assert_eq!(answer_to(&json!(2), "tool", true)["result"]["action"], "accept");
        assert_eq!(answer_to(&json!(2), "tool", false)["result"]["action"], "decline");
        let form = json!({"mode": "form", "message": "Name?", "requestedSchema": {"type": "object", "properties": {"name": {"type": "string"}}}});
        assert_eq!(asked("test:t", "", m, &json!(3), &form, &none()).unwrap()["result"]["action"], "decline");
    }
}
