//! Claude plan usage for the title-bar meter. Claude Code's status line runs
//! tools/claude-usage-statusline.mjs, which writes <app data>/claude-usage.json from the
//! documented `rate_limits` stdin fields. Hangar only reads that file: it never touches
//! Claude credentials or calls a usage API. The one thing it asks Claude Code for directly is
//! the per-model weekly limits (see "Per-model weekly limits" below).

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::SystemTime;
use tauri::Manager;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UsageWindow {
    /// Percent used, 0-100.
    pub pct: f64,
    /// When the window resets, epoch seconds.
    #[serde(default)]
    pub resets_at: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct UsageFile {
    /// A missing window means unknown, never 0%.
    #[serde(default)]
    pub five_hour: Option<UsageWindow>,
    #[serde(default)]
    pub seven_day: Option<UsageWindow>,
    #[serde(default)]
    pub updated_at: Option<i64>,
    #[serde(default)]
    pub session_id: Option<String>,
}

#[derive(Serialize)]
pub struct ClaudeUsage {
    #[serde(flatten)]
    file: UsageFile,
    /// Seconds since the file was last written (by mtime).
    age_secs: u64,
}

pub fn parse(text: &str) -> Option<UsageFile> {
    serde_json::from_str(text).ok()
}

pub fn read(path: &Path) -> Option<ClaudeUsage> {
    let text = std::fs::read_to_string(path).ok()?;
    let file = parse(&text)?;
    let age_secs = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .map(|d| d.as_secs())
        .unwrap_or(u64::MAX);
    Some(ClaudeUsage { file, age_secs })
}

/// The parsed usage file plus its age, or null when it is missing or unreadable.
#[tauri::command]
pub fn claude_usage(app: tauri::AppHandle) -> Option<ClaudeUsage> {
    let dir = app.path().app_data_dir().ok()?;
    read(&dir.join("claude-usage.json"))
}

// ---------- Per-machine token counts (the panel behind the title-bar meter) ----------
//
// The % above is one number for the whole account. To show where it went, each machine counts
// the tokens in its own Claude Code transcripts since the weekly window started, with
// tools/claude-usage-scan.mjs, run through node.
// The scan also reads ~/.claude/chat-archive, so a chat marked Done keeps counting.

const SCAN: &str = include_str!("../../tools/claude-usage-scan.mjs");
const WEEK_SECS: i64 = 7 * 86400;
const FRESH_SECS: i64 = 120;

#[derive(Serialize, Clone)]
pub struct MachineUsage {
    id: String,
    name: String,
    /// The scan's own numbers (tools/claude-usage-scan.mjs), or null with `error` set.
    data: Option<serde_json::Value>,
    error: String,
}

#[derive(Serialize, Clone)]
pub struct UsageMachines {
    /// Start of the counted window, epoch seconds.
    since: i64,
    /// True when `since` is the real start of the weekly window (its reset time is known).
    exact: bool,
    /// When this was counted, epoch seconds.
    at: i64,
    machines: Vec<MachineUsage>,
    /// Logged readings of the weekly % (status line history), oldest first, last 3 weeks.
    history: Vec<UsagePoint>,
}

/// One line of claude-usage-history.jsonl: the weekly % at a moment.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UsagePoint {
    t: i64,
    pct: f64,
    resets_at: i64,
}

const HISTORY_SECS: i64 = 21 * 86400;

/// The readings from the last three weeks; broken lines (a write cut short) are skipped.
pub fn parse_history(text: &str, now: i64) -> Vec<UsagePoint> {
    let mut out: Vec<UsagePoint> = text.lines().filter_map(|l| serde_json::from_str::<UsagePoint>(l.trim()).ok()).filter(|p| p.t > now - HISTORY_SECS && p.t <= now + 60).collect();
    out.sort_by_key(|p| p.t);
    out.dedup();
    out
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The weekly window's start: a week before its reset, or the last 7 days when that is unknown.
pub fn window_start(file: Option<&UsageFile>, now: i64) -> (i64, bool) {
    match file.and_then(|f| f.seven_day.as_ref()).and_then(|w| w.resets_at) {
        Some(reset) if reset > now => (reset - WEEK_SECS, true),
        _ => (now - WEEK_SECS, false),
    }
}

/// The scan prints one `HANGARUSAGE {json}` line; a shell may print other things around it.
pub fn parse_scan(out: &str) -> Option<serde_json::Value> {
    out.lines().rev().find_map(|l| l.trim().strip_prefix("HANGARUSAGE ")).and_then(|j| serde_json::from_str(j).ok())
}

fn scan_here(since: i64, buckets_since: Option<i64>) -> Result<serde_json::Value, String> {
    use std::io::Write;
    let mut c = std::process::Command::new("node");
    c.args(["--input-type=module", "-", "--since", &since.to_string()]);
    if let Some(b) = buckets_since {
        c.args(["--buckets-since", &b.to_string()]);
    }
    c
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = c.spawn().map_err(|e| format!("Couldn't run node to count tokens: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(SCAN.as_bytes()).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    parse_scan(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| {
        let err = String::from_utf8_lossy(&out.stderr);
        format!("The token count didn't finish. {}", err.lines().last().unwrap_or("").trim())
    })
}

static MACHINES: std::sync::Mutex<Option<UsageMachines>> = std::sync::Mutex::new(None);

/// Tokens each machine's Claude Code sessions used in the current weekly window. Counted at
/// most every two minutes unless `force` (the panel's Count again).
#[tauri::command]
pub async fn claude_usage_machines(app: tauri::AppHandle, force: bool) -> Result<UsageMachines, String> {
    let now = now_secs();
    let dir = app.path().app_data_dir().ok();
    let file = dir.as_ref().and_then(|d| std::fs::read_to_string(d.join("claude-usage.json")).ok()).and_then(|t| parse(&t));
    let history = dir.as_ref().and_then(|d| std::fs::read_to_string(d.join("claude-usage-history.jsonl")).ok()).map(|t| parse_history(&t, now)).unwrap_or_default();
    // This PC's cost per model family per 10 minutes, from the first logged reading on, to compare with the readings.
    let buckets_since = history.first().map(|p| p.t - 600);
    let (since, exact) = window_start(file.as_ref(), now);
    if !force {
        if let Some(c) = MACHINES.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if c.since == since && now - c.at < FRESH_SECS {
                return Ok(c.clone());
            }
        }
    }
    let here = tauri::async_runtime::spawn_blocking(move || scan_here(since, buckets_since));
    let here = here.await.map_err(|e| e.to_string()).and_then(|r| r);
    let row = |id: &str, name: &str, r: Result<serde_json::Value, String>| match r {
        Ok(data) => MachineUsage { id: id.into(), name: name.into(), data: Some(data), error: String::new() },
        Err(error) => MachineUsage { id: id.into(), name: name.into(), data: None, error },
    };
    let out = UsageMachines { since, exact, at: now_secs(), machines: vec![row("pc", "This PC", here)], history };
    *MACHINES.lock().unwrap_or_else(|e| e.into_inner()) = Some(out.clone());
    Ok(out)
}

/// This PC's numbers for the Crew friends it is shared with: the account's percentages and this
/// PC's tokens this week. Numbers only; Crew drops anything else before it leaves (crew::clean_usage).
/// Uses the last count when it is under 15 minutes old, else counts now (blocking: call off the runtime).
pub fn share_summary(dir: &Path) -> Option<serde_json::Value> {
    let now = now_secs();
    let file = std::fs::read_to_string(dir.join("claude-usage.json")).ok().and_then(|t| parse(&t));
    let (since, _) = window_start(file.as_ref(), now);
    let cached = MACHINES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|c| c.since == since && now - c.at < 15 * 60)
        .and_then(|c| c.machines.iter().find(|m| m.id == "pc").and_then(|m| m.data.clone()));
    let data = cached.or_else(|| scan_here(since, None).ok());
    let mut out = serde_json::json!({ "since": since, "at": now });
    if let Some(f) = &file {
        if let Some(w) = &f.seven_day {
            out["week_pct"] = serde_json::json!(w.pct);
            if let Some(r) = w.resets_at {
                out["resets_at"] = serde_json::json!(r);
            }
        }
        if let Some(w) = &f.five_hour {
            out["five_hour_pct"] = serde_json::json!(w.pct);
        }
    }
    if let Some(d) = data {
        for k in ["output", "input", "cache_write", "cache_read", "messages"] {
            if let Some(n) = d.get(k) {
                out[k] = n.clone();
            }
        }
        let models: serde_json::Map<String, serde_json::Value> = d["models"]
            .as_object()
            .map(|m| m.iter().filter_map(|(k, v)| v.get("output").map(|o| (k.clone(), o.clone()))).collect())
            .unwrap_or_default();
        out["models"] = serde_json::Value::Object(models);
    }
    Some(out)
}

// ---------- Per-model weekly limits (Fable) ----------
//
// The status line only carries the all-models windows. Claude also keeps a weekly count per
// model (Fable), which Claude Code shows in /usage. Hangar asks Claude Code itself for that: a
// headless `claude -p` answers the `get_usage` control request (made for usage meters) and is
// stopped right after. No prompt is sent, so it costs no tokens, and Hangar still never reads
// Claude credentials: Claude Code does the asking with its own sign-in.

/// One model's own weekly window.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ModelLimit {
    /// The server's label, e.g. "Fable".
    name: String,
    pct: f64,
    #[serde(default)]
    resets_at: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct UsageLimits {
    /// When Claude Code answered, epoch seconds.
    at: i64,
    /// The all-models windows from the same answer (fresher than the status line's file).
    #[serde(default)]
    five_hour: Option<UsageWindow>,
    #[serde(default)]
    seven_day: Option<UsageWindow>,
    #[serde(default)]
    models: Vec<ModelLimit>,
}

const LIMITS_FILE: &str = "claude-usage-limits.json";
const LIMITS_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

fn iso_secs(v: &serde_json::Value) -> Option<i64> {
    match v {
        serde_json::Value::Number(n) => n.as_i64(),
        serde_json::Value::String(s) => crate::chats::parse_iso_ms(s).map(|ms| ms / 1000),
        _ => None,
    }
}

/// Reads the `get_usage` answer. None when it carries no plan limits (API key sign-in, or the
/// usage service didn't answer).
pub fn parse_limits(answer: &serde_json::Value, at: i64) -> Option<UsageLimits> {
    let rl = answer.get("rate_limits").filter(|v| v.is_object())?;
    let window = |key: &str| {
        let w = rl.get(key)?;
        Some(UsageWindow { pct: w.get("utilization")?.as_f64()?, resets_at: w.get("resets_at").and_then(iso_secs) })
    };
    let mut models: Vec<ModelLimit> = Vec::new();
    let mut add = |name: Option<&str>, pct: Option<f64>, resets: Option<&serde_json::Value>| {
        if let (Some(name), Some(pct)) = (name.map(str::trim).filter(|n| !n.is_empty()), pct) {
            if !models.iter().any(|m| m.name.eq_ignore_ascii_case(name)) {
                models.push(ModelLimit { name: name.to_string(), pct, resets_at: resets.and_then(iso_secs) });
            }
        }
    };
    for m in rl.get("model_scoped").and_then(|v| v.as_array()).into_iter().flatten() {
        add(m.get("display_name").and_then(|v| v.as_str()), m.get("utilization").and_then(|v| v.as_f64()), m.get("resets_at"));
    }
    // The same rows as the usage service lists them, in case `model_scoped` is left out.
    for l in rl.get("limits").and_then(|v| v.as_array()).into_iter().flatten() {
        if l.get("kind").and_then(|v| v.as_str()) == Some("weekly_scoped") {
            add(l.pointer("/scope/model/display_name").and_then(|v| v.as_str()), l.get("percent").and_then(|v| v.as_f64()), l.get("resets_at"));
        }
    }
    Some(UsageLimits { at, five_hour: window("five_hour"), seven_day: window("seven_day"), models })
}

/// The answer inside one line of Claude Code's stream-json output, when that line is the reply
/// to our request: Ok(answer), or Err(why Claude Code refused).
pub fn control_answer(line: &str, request_id: &str) -> Option<Result<serde_json::Value, String>> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    if v.get("type").and_then(|t| t.as_str()) != Some("control_response") {
        return None;
    }
    let r = v.get("response")?;
    if r.get("request_id").and_then(|t| t.as_str()) != Some(request_id) {
        return None;
    }
    if r.get("subtype").and_then(|t| t.as_str()) == Some("success") {
        return Some(Ok(r.get("response").cloned().unwrap_or(serde_json::Value::Null)));
    }
    let why = r.get("error").and_then(|e| e.as_str()).unwrap_or("Claude Code didn't answer the usage request");
    Some(Err(why.chars().take(200).collect()))
}

fn ask_claude_code() -> Result<serde_json::Value, String> {
    use std::io::{BufRead, Write};
    const ID: &str = "hangar-usage";
    let mut c = crate::chats::claude_cmd();
    // No hooks and no MCP servers: this is a meter reading, not a session.
    c.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--no-session-persistence"])
        .args(["--settings", r#"{"disableAllHooks":true}"#, "--strict-mcp-config", "--mcp-config", r#"{"mcpServers":{}}"#])
        .current_dir(std::env::temp_dir())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    // Started from inside a Claude session (tests, a dev run), these would tie it to that session.
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().to_ascii_uppercase().starts_with("CLAUDE") {
            c.env_remove(&k);
        }
    }
    let mut child = c.spawn().map_err(|e| format!("Couldn't start Claude Code to read the limits: {e}"))?;
    let mut stdin = child.stdin.take();
    let request = serde_json::json!({ "type": "control_request", "request_id": ID, "request": { "subtype": "get_usage", "skip_behaviors": true } });
    let sent = stdin.as_mut().map(|s| writeln!(s, "{request}").and_then(|_| s.flush()));
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(a) = control_answer(&line, ID) {
                    let _ = tx.send(a);
                    return;
                }
            }
        });
    }
    let got = match sent {
        Some(Ok(())) => rx.recv_timeout(LIMITS_WAIT).map_err(|e| match e {
            std::sync::mpsc::RecvTimeoutError::Timeout => "Claude Code took too long to report the limits".to_string(),
            _ => "Claude Code closed before reporting the limits (is it signed in?)".to_string(),
        }),
        _ => Err("Couldn't send the usage request to Claude Code".to_string()),
    };
    // It would wait for a prompt forever: stop it. Stdin stays open until here so it doesn't exit early.
    let _ = child.kill();
    let _ = child.wait();
    drop(stdin);
    got.and_then(|r| r)
}

static LIMITS: std::sync::Mutex<Option<UsageLimits>> = std::sync::Mutex::new(None);

/// The limits from the last time Claude Code was asked (kept across restarts), or null. Lets the
/// panel show the last known numbers while a fresh reading is on its way.
#[tauri::command]
pub fn claude_usage_limits_saved(app: tauri::AppHandle) -> Option<UsageLimits> {
    if let Some(c) = LIMITS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return Some(c.clone());
    }
    let dir = app.path().app_data_dir().ok()?;
    serde_json::from_str(&std::fs::read_to_string(dir.join(LIMITS_FILE)).ok()?).ok()
}

/// The account's limits straight from Claude Code, with each model's own weekly window (Fable).
/// Asked at most every two minutes unless `force`.
#[tauri::command]
pub async fn claude_usage_limits(app: tauri::AppHandle, force: bool) -> Result<UsageLimits, String> {
    if !force {
        if let Some(c) = LIMITS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if now_secs() - c.at < FRESH_SECS {
                return Ok(c.clone());
            }
        }
    }
    let answer = tauri::async_runtime::spawn_blocking(ask_claude_code).await.map_err(|e| e.to_string())??;
    let out = parse_limits(&answer, now_secs()).ok_or("Claude Code has no plan limits to report right now")?;
    *LIMITS.lock().unwrap_or_else(|e| e.into_inner()) = Some(out.clone());
    if let Ok(dir) = app.path().app_data_dir() {
        let _ = std::fs::write(dir.join(LIMITS_FILE), serde_json::to_string(&out).unwrap_or_default());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_answer_gives_each_models_weekly_window() {
        let answer: serde_json::Value = serde_json::from_str(
            r#"{"subscription_type":"max","rate_limits":{"five_hour":null,
              "seven_day":{"utilization":55,"resets_at":"2026-11-30T09:59:59.817460+00:00"},
              "limits":[{"kind":"weekly_all","percent":55,"scope":null},
                {"kind":"weekly_scoped","percent":51,"resets_at":"2026-11-30T09:59:59.817374+00:00","scope":{"model":{"id":null,"display_name":"Fable"},"surface":null}},
                {"kind":"weekly_scoped","percent":7,"resets_at":null,"scope":{"model":{"display_name":"Opus"}}}],
              "model_scoped":[{"display_name":"Fable","utilization":53,"resets_at":"2026-11-30T10:00:00.409960+00:00"}]}}"#,
        )
        .unwrap();
        let l = parse_limits(&answer, 100).unwrap();
        assert_eq!(l.seven_day, Some(UsageWindow { pct: 55.0, resets_at: Some(1796032799) }));
        assert!(l.five_hour.is_none());
        // `model_scoped` wins over the same model in `limits`; a model only in `limits` is kept.
        assert_eq!(l.models.len(), 2);
        assert_eq!(l.models[0], ModelLimit { name: "Fable".into(), pct: 53.0, resets_at: Some(1796032800) });
        assert_eq!(l.models[1], ModelLimit { name: "Opus".into(), pct: 7.0, resets_at: None });
        // Signed in with an API key: no plan limits at all.
        assert!(parse_limits(&serde_json::json!({ "rate_limits": null }), 1).is_none());
        // What the file holds reads back the same.
        assert_eq!(serde_json::from_str::<UsageLimits>(&serde_json::to_string(&l).unwrap()).unwrap(), l);
    }

    #[test]
    fn control_answer_picks_only_our_reply() {
        let ok = r#"{"type":"control_response","response":{"subtype":"success","request_id":"hangar-usage","response":{"rate_limits":null}}}"#;
        assert_eq!(control_answer(ok, "hangar-usage"), Some(Ok(serde_json::json!({ "rate_limits": null }))));
        assert!(control_answer(ok, "someone-else").is_none());
        assert!(control_answer(r#"{"type":"system","subtype":"hook_started"}"#, "hangar-usage").is_none());
        assert!(control_answer("not json", "hangar-usage").is_none());
        let refused = r#"{"type":"control_response","response":{"subtype":"error","request_id":"hangar-usage","error":"Unsupported control request"}}"#;
        assert_eq!(control_answer(refused, "hangar-usage"), Some(Err("Unsupported control request".into())));
    }

    /// Asks the real Claude Code on this machine (about 5 s, no tokens). Needs a signed-in claude.
    #[test]
    #[ignore]
    fn live_limits() {
        let answer = ask_claude_code().expect("Claude Code answers");
        let l = parse_limits(&answer, now_secs()).expect("plan limits");
        println!("{l:?}");
        assert!(l.seven_day.is_some());
    }

    #[test]
    fn weekly_window_starts_a_week_before_its_reset() {
        let f = parse(r#"{"seven_day":{"pct":78,"resets_at":1795428000}}"#).unwrap();
        assert_eq!(window_start(Some(&f), 1795392000), (1795428000 - 7 * 86400, true));
        // Reset time already passed, or no file: the last 7 days, marked as not exact.
        assert_eq!(window_start(Some(&f), 1795500000), (1795500000 - 7 * 86400, false));
        assert_eq!(window_start(None, 1000000), (1000000 - 7 * 86400, false));
    }

    #[test]
    fn history_keeps_recent_good_lines_in_order() {
        let now = 1_795_400_000;
        let text = format!(
            "{{\"t\":{},\"pct\":80,\"resets_at\":1795428000}}\nnot json\n{{\"t\":{},\"pct\":79,\"resets_at\":1795428000}}\n{{\"t\":{},\"pct\":79,\"resets_at\":1795428000}}\n{{\"t\":{},\"pct\":50,\"resets_at\":1}}\n{{\"t\":17954",
            now - 10,
            now - 500,
            now - 500,
            now - 40 * 86400
        );
        let h = parse_history(&text, now);
        assert_eq!(h.len(), 2, "duplicate, old, broken and cut-off lines are dropped");
        assert_eq!((h[0].pct, h[1].pct), (79.0, 80.0));
    }

    #[test]
    fn scan_line_is_found_among_other_output() {
        let out = "zsh: something\nHANGARUSAGE {\"host\":\"mac\",\"output\":12}\n";
        assert_eq!(parse_scan(out).unwrap()["output"], 12);
        assert!(parse_scan("node: command not found\n").is_none());
        assert!(parse_scan("HANGARUSAGE not json").is_none());
    }

    /// The shipped scan script counts each reply once and only inside the window. Needs node.
    #[test]
    fn scan_script_counts_a_transcript() {
        let dir = std::env::temp_dir().join(format!("hangar-usage-scan-{}", std::process::id()));
        let proj = dir.join("proj").join("sub");
        std::fs::create_dir_all(&proj).unwrap();
        let line = |id: &str, ts: &str, out: u32| {
            format!(r#"{{"type":"assistant","timestamp":"{ts}","sessionId":"s1","message":{{"id":"{id}","model":"claude-x","usage":{{"input_tokens":1,"output_tokens":{out},"cache_creation_input_tokens":10,"cache_read_input_tokens":100}}}}}}"#)
        };
        let text = [
            line("m1", "2026-11-20T00:00:00Z", 5),
            line("m1", "2026-11-20T00:00:01Z", 5), // same reply, second content block
            line("m2", "2026-11-21T00:00:00Z", 7),
            line("old", "2020-01-01T00:00:00Z", 999), // before the window
            r#"{"type":"user","message":{"content":"mentions \"usage\" and \"assistant\""}}"#.to_string(),
        ]
        .join("\n");
        std::fs::write(proj.join("a.jsonl"), &text).unwrap();
        std::fs::write(dir.join("proj").join("resumed.jsonl"), line("m2", "2026-11-21T00:00:00Z", 7)).unwrap(); // copied on resume
        let since = 1795000000i64; // 2026-11-18
        let out = std::process::Command::new("node")
            .args(["--input-type=module", "-", "--since", &since.to_string(), "--root", dir.to_str().unwrap(), "--buckets-since", "1500000000"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut c| {
                use std::io::Write;
                c.stdin.take().unwrap().write_all(SCAN.as_bytes())?;
                c.wait_with_output()
            })
            .expect("node runs");
        let v = parse_scan(&String::from_utf8_lossy(&out.stdout)).expect("a HANGARUSAGE line");
        assert_eq!(v["messages"], 2);
        assert_eq!(v["output"], 12);
        assert_eq!(v["cache_read"], 200);
        assert_eq!(v["sessions"], 1);
        assert_eq!(v["models"]["claude-x"]["output"], 12);
        // Cost in dollars at list price. "claude-x" is no model the scan knows, so it counts as
        // the top family at the top price: per million tokens input 10, output 50, a cache
        // write 12.5, a cache read 1. (2 x 10 + 12 x 50 + 20 x 12.5 + 200 x 1) / 1e6 = 0.00107.
        assert_eq!(v["weight"].as_f64(), Some(0.0)); // whole cents
        assert_eq!(v["families"]["fable"].as_f64(), Some(0.0011));
        // Buckets are per model family and reach back before the window: the 2020 reply is in
        // them, but not in the totals.
        let buckets = v["buckets"]["fable"].as_object().unwrap();
        assert_eq!(buckets.len(), 3);
        // (1 x 10 + 999 x 50 + 10 x 12.5 + 100 x 1) / 1e6 = 0.050185
        assert_eq!(buckets["1577836800"].as_f64(), Some(0.0502));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_full_file() {
        let f = parse(r#"{"five_hour":{"pct":5,"resets_at":1792365600},"seven_day":{"pct":87,"resets_at":1792404000},"updated_at":1792350115,"session_id":"abc"}"#).unwrap();
        assert_eq!(f.five_hour, Some(UsageWindow { pct: 5.0, resets_at: Some(1792365600) }));
        assert_eq!(f.seven_day.unwrap().pct, 87.0);
        assert_eq!(f.updated_at, Some(1792350115));
    }

    #[test]
    fn missing_or_null_windows_stay_unknown() {
        let f = parse(r#"{"five_hour":null,"updated_at":1}"#).unwrap();
        assert!(f.five_hour.is_none() && f.seven_day.is_none());
        assert!(parse("not json").is_none());
    }

    #[test]
    fn read_reports_age() {
        let p = std::env::temp_dir().join(format!("hangar-usage-test-{}.json", std::process::id()));
        std::fs::write(&p, r#"{"seven_day":{"pct":42.5}}"#).unwrap();
        let u = read(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(u.file.seven_day.unwrap().pct, 42.5);
        assert!(u.age_secs < 60);
        assert!(read(&std::env::temp_dir().join("hangar-usage-missing.json")).is_none());
    }
}
