//! Read limit snapshots and recognized plan labels from local Codex CLI sessions.
//! No credential files, network calls, command output or transcript text reach the UI.
use serde::Serialize;
use serde_json::Value;
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug, Serialize, serde::Deserialize)]
pub struct Window {
    pct: f64,
    minutes: u64,
    resets_at: i64,
}

#[derive(Debug, Serialize, serde::Deserialize)]
pub struct Usage {
    at: i64,
    windows: Vec<Window>,
    #[serde(default)]
    plan: Option<String>,
}

fn window(raw: &Value) -> Option<Window> {
    let pct = raw.get("used_percent")?.as_f64()?;
    let minutes = raw.get("window_minutes")?.as_u64()?;
    let resets_at = raw.get("resets_at")?.as_i64()?;
    if !(0.0..=100.0).contains(&pct) || !(1..=525_600).contains(&minutes) || resets_at <= 0 {
        return None;
    }
    Some(Window {
        pct,
        minutes,
        resets_at,
    })
}

fn event(line: &[u8]) -> Option<Usage> {
    if line.len() > 32 * 1024 || !line.windows(13).any(|s| s == br#""rate_limits""#) {
        return None;
    }
    let obj: Value = serde_json::from_slice(line).ok()?;
    let payload = obj.get("payload")?;
    if obj.get("type")? != "event_msg" || payload.get("type")? != "token_count" {
        return None;
    }
    let limits = payload.get("rate_limits")?;
    // Model-specific buckets aren't the main account limit.
    if let Some(id) = limits.get("limit_id").and_then(Value::as_str) {
        if id != "codex" {
            return None;
        }
    }
    let stamp = obj.get("timestamp")?.as_str()?;
    if stamp.len() < 19
        || !stamp.is_ascii()
        || stamp.as_bytes()[4] != b'-'
        || stamp.as_bytes()[7] != b'-'
        || stamp.as_bytes()[10] != b'T'
    {
        return None;
    }
    let at = crate::chats::parse_iso_ms(stamp)? / 1000;
    let mut windows: Vec<_> = ["primary", "secondary"]
        .iter()
        .filter_map(|key| limits.get(*key).and_then(window))
        .collect();
    windows.sort_by_key(|w| std::cmp::Reverse(w.minutes));
    let plan = match limits["plan_type"].as_str() {
        Some("plus") => Some("Plus"),
        Some("prolite" | "pro_lite" | "pro-lite") => Some("Pro Lite"),
        Some("pro") => Some("Pro"),
        Some("free") => Some("Free"),
        _ => None,
    }.map(str::to_owned);
    (!windows.is_empty()).then_some(Usage { at, windows, plan })
}

fn latest(path: &Path) -> Option<Usage> {
    let mut file = fs::File::open(path).ok()?;
    const BYTES: u64 = 256 * 1024;
    let start = file.metadata().ok()?.len().saturating_sub(BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.take(BYTES).read_to_end(&mut buf).ok()?;
    buf.rsplit(|b| *b == b'\n').find_map(event)
}

// Codex stores sessions as year/month/day/rollout-*.jsonl. Visit only recent date
// directories and a fixed number of tails, ignoring links and unrelated files.
fn folders(parent: &Path, digits: usize) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.len() == digits
                && name.bytes().all(|c| c.is_ascii_digit())
                && entry.file_type().is_ok_and(|t| t.is_dir())
        })
        .map(|entry| entry.path())
        .collect();
    paths.sort_unstable_by(|a, b| b.cmp(a));
    paths
}

fn saved(home: &Path) -> Option<Usage> {
    serde_json::from_slice(&fs::read(home.join("last-closed-usage.json")).ok()?).ok()
}

/// Keep the latest limits and recognized plan label without storing the original event.
pub(crate) fn preserve(home: &Path, transcript: &Path) -> Result<(), String> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(usage) = latest(transcript) else { return Ok(()) };
    if saved(home).is_some_and(|old| old.at >= usage.at) { return Ok(()) }
    let bytes = serde_json::to_vec(&usage).map_err(|e| e.to_string())?;
    crate::fsx::write_atomic(&home.join("last-closed-usage.json"), &bytes).map_err(|_| "Could not keep the usage reading.".into())
}

fn read_local(profile: u8) -> Option<Usage> {
    let home = crate::accounts::codex_home(profile).ok()?;
    let days = folders(&home.join("sessions"), 4)
        .into_iter()
        .take(2)
        .flat_map(|year| folders(&year, 2))
        .flat_map(|month| folders(&month, 2))
        .take(8);
    let mut files = Vec::new();
    for day in days {
        for file in fs::read_dir(day).into_iter().flatten().flatten() {
            let name = file.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("rollout-")
                || !name.ends_with(".jsonl")
                || !file.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            if let Ok(at) = file.metadata().and_then(|m| m.modified()) {
                files.push((at, file.path()));
            }
        }
    }
    files.sort_unstable_by_key(|(at, _)| std::cmp::Reverse(*at));
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    files
        .into_iter()
        .take(8)
        .filter_map(|(_, path)| latest(&path))
        .chain(saved(&home))
        .filter(|u| u.at <= now + 60 && u.at > now - 7 * 86_400)
        .max_by_key(|u| u.at)
}

#[tauri::command]
pub async fn codex_usage(profile: u8) -> Option<Usage> {
    tauri::async_runtime::spawn_blocking(move || read_local(profile))
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_numeric_windows_from_main_limit_events() {
        let mut row = json!({
            "type": "event_msg", "timestamp": "2026-01-01T00:00:00.123Z",
            "payload": {"type": "token_count", "rate_limits": {
                "limit_id": "codex", "ignored": "not for display",
                "primary": {"used_percent": 12.5, "window_minutes": 300, "resets_at": 1767240000},
                "secondary": {"used_percent": 43, "window_minutes": 10080, "resets_at": 1767830400}
            }}
        });
        let parse = |v: &Value| event(v.to_string().as_bytes());
        let home = std::env::temp_dir().join(format!("window-test-{:016x}", getrandom::u64().unwrap()));
        fs::create_dir(&home).unwrap();
        let transcript = home.join("sample.jsonl");
        fs::write(&transcript, row.to_string()).unwrap();
        preserve(&home, &transcript).unwrap();
        let reading = saved(&home).unwrap();
        assert_eq!(reading.windows.len(), 2);
        let kept = fs::read_to_string(home.join("last-closed-usage.json")).unwrap();
        assert!(!kept.contains("not for display"));
        let answer = parse(&row).unwrap();
        assert_eq!(answer.at, 1767225600);
        assert_eq!(answer.plan, None);
        row["payload"]["rate_limits"]["plan_type"] = json!("pro_lite");
        assert_eq!(parse(&row).unwrap().plan.as_deref(), Some("Pro Lite"));
        row["payload"]["rate_limits"]["plan_type"] = json!("unrecognized");
        assert_eq!(parse(&row).unwrap().plan, None);
        assert_eq!(answer.windows[0].minutes, 10080);
        assert_eq!(answer.windows[1].pct, 12.5);
        assert!(!serde_json::to_string(&answer)
            .unwrap()
            .contains("not for display"));
        row["payload"]["rate_limits"]["limit_id"] = json!("another-model");
        assert!(parse(&row).is_none());
        row["payload"]["rate_limits"]["limit_id"] = Value::Null;
        row["payload"]["rate_limits"]["primary"]["used_percent"] = json!(-1);
        assert_eq!(parse(&row).unwrap().windows.len(), 1);
        row["payload"]["type"] = json!("user_message");
        assert!(parse(&row).is_none());
        assert!(event(b"{").is_none());
    }
}
