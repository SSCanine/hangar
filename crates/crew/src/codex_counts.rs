//! Local Codex token counts, independent from shared account rate limits.
use crate::ChatLine;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant, UNIX_EPOCH},
};

const DAY: i64 = 86_400_000;
static CACHE: Mutex<Option<(Instant, Vec<PathBuf>, Value)>> = Mutex::new(None);

#[derive(Default)]
struct Breakdown {
    input: u64,
    output: u64,
    models: BTreeMap<String, (u64, u64)>,
    latest: Option<(i64, String)>,
}

impl Breakdown {
    fn add(&mut self, at: i64, model: &str, input: u64, output: u64) {
        self.input = self.input.saturating_add(input);
        self.output = self.output.saturating_add(output);
        let pair = self.models.entry(model.to_owned()).or_default();
        pair.0 = pair.0.saturating_add(input);
        pair.1 = pair.1.saturating_add(output);
        if self.latest.as_ref().is_none_or(|(t, _)| at > *t) {
            self.latest = Some((at, model.to_owned()));
        }
    }

    fn summary(&self) -> Value {
        let Some((t, name)) = &self.latest else {
            return json!({});
        };
        json!({"input":self.input,"output":self.output,"models":self.models,"latest":name,"last_at":t})
    }
}

// Avoid arbitrary provider names, paths or private deployment identifiers on the wire.
pub(crate) fn model_key(name: &str) -> &str {
    if name == "unknown" {
        return name;
    }
    let base = name.split('-').next().unwrap_or_default();
    if name.len() <= 48
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
        && matches!(base, "gpt" | "codex" | "o1" | "o3" | "o4")
        && name.split('-').skip(1).all(|part| {
            !part.is_empty()
                && (matches!(
                    part,
                    "mini"
                        | "nano"
                        | "pro"
                        | "codex"
                        | "max"
                        | "spark"
                        | "chat"
                        | "latest"
                        | "preview"
                        | "high"
                        | "medium"
                        | "low"
                        | "turbo"
                        | "thinking"
                        | "instant"
                        | "astra"
                        | "auto"
                        | "fast"
                        | "oss"
                        | "4o"
                ) || (part.len() <= 6 && part.bytes().all(|b| b.is_ascii_digit() || b == b'.')))
        })
    {
        name
    } else {
        "unknown"
    }
}

#[derive(Default)]
struct Counts {
    device: Breakdown,
    profile: Breakdown,
    seen: HashSet<(i64, u64, u64, u64)>,
}

impl Counts {
    fn scan(&mut self, source: impl BufRead, at: i64) {
        let mut previous = None;
        let mut model = String::from("unknown");
        for line in source.split(b'\n').map_while(Result::ok) {
            if !std::str::from_utf8(&line).is_ok_and(|text| {
                text.contains("\"token_count\"")
                    || text.contains("\"turn_context\"")
                    || text.contains("\"model_reroute\"")
            }) {
                continue;
            }
            let Ok(event) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            let p = &event["payload"];
            if event["type"] == "turn_context" {
                model = model_key(p["model"].as_str().unwrap_or("unknown")).to_owned();
                continue;
            }
            if event["type"] == "event_msg" && p["type"] == "model_reroute" {
                model = model_key(p["to_model"].as_str().unwrap_or("unknown")).to_owned();
                continue;
            }
            if event["type"] != "event_msg" || p["type"] != "token_count" {
                continue;
            }
            let info = &p["info"];
            let Some(total) = info["total_token_usage"]["total_tokens"].as_u64() else {
                continue;
            };
            if previous == Some(total) {
                continue;
            }
            let Some(stamp) = event["timestamp"].as_str().filter(|s| {
                s.len() <= 32 && s.starts_with("20") && s.as_bytes().get(4) == Some(&b'-')
            }) else {
                continue;
            };
            let Some(ms) = (ChatLine {
                at: stamp.into(),
                role: String::new(),
                text: String::new(),
            })
            .at_ms() else {
                continue;
            };
            let last = &info["last_token_usage"];
            let (Some(i), Some(o)) = (
                last["input_tokens"].as_u64(),
                last["output_tokens"].as_u64(),
            ) else {
                continue;
            };
            previous = Some(total);
            if !(at - DAY..=at).contains(&ms) {
                continue;
            }
            let used = info["model"]
                .as_str()
                .or_else(|| p["model"].as_str())
                .map(model_key)
                .unwrap_or(&model);
            // Cached input and reasoning are already included. Ignore duplicate snapshots and forked history.
            if self.seen.insert((ms, total, i, o)) {
                self.device.add(ms, used, i, o);
                self.profile.add(ms, used, i, o);
            }
        }
    }
    fn visit(&mut self, dir: &Path, depth: u8, at: i64) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let n = e.file_name();
            let n = n.to_string_lossy();
            if depth > 0 && kind.is_dir() && n.len() <= 4 && n.bytes().all(|b| b.is_ascii_digit()) {
                self.visit(&e.path(), depth - 1, at);
            } else if depth == 0
                && kind.is_file()
                && n.starts_with("rollout-")
                && n.ends_with(".jsonl")
            {
                if e.metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .is_some_and(|t| t.as_millis() < (at - DAY) as u128)
                {
                    continue;
                }
                if let Ok(f) = fs::File::open(e.path()) {
                    self.scan(BufReader::new(f), at)
                }
            }
        }
    }
}

/// Only reads the local session directories supplied by the host app.
pub fn codex_counts(homes: Vec<PathBuf>) -> Value {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((time, roots, value)) = &*cache {
        if time.elapsed() < Duration::from_secs(60) && roots == &homes {
            return value.clone();
        }
    }
    let at = crate::now_ms();
    let mut c = Counts::default();
    let mut profiles = Vec::new();
    for root in &homes {
        c.profile = Breakdown::default();
        c.visit(&root.join("sessions"), 3, at);
        profiles.push(c.profile.summary());
    }
    let mut result = c.device.summary();
    result["profiles"] = json!(profiles);
    result["at"] = json!(at);
    result["since"] = json!(at - DAY);
    *cache = Some((Instant::now(), homes, result.clone()));
    result
}

#[test]
fn token_snapshots_are_not_added_twice() {
    let make = |total: i64, stamp: &str| {
        json!({"timestamp":stamp,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":total},"last_token_usage":{"input_tokens":20,"cached_input_tokens":10,"output_tokens":5,"reasoning_output_tokens":3}}}}).to_string()
    };
    let a = make(100, "2026-01-03T00:00:00.000Z");
    let b = make(125, "2026-01-03T00:00:03.000Z");
    let old = make(75, "2026-01-01T00:00:03.000Z");
    let mut c = Counts::default();
    for _ in 0..2 {
        c.scan(
            format!("{old}\n{a}\n{a}\n{b}\ninvalid").as_bytes(),
            1767398410000,
        )
    }
    assert_eq!((c.device.input, c.device.output), (40, 10));
}

#[test]
fn codex_profile_model_and_reroute_totals() {
    let context = json!({"type":"turn_context","payload":{"model":"gpt-5.4"}}).to_string();
    let event = |n| {
        json!({"type":"event_msg","timestamp":"2026-01-03T00:00:01.000Z","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":n},"last_token_usage":{"input_tokens":11,"output_tokens":2}}}}).to_string()
    };
    let reroute =
        json!({"type":"event_msg","payload":{"type":"model_reroute","to_model":"gpt-5-mini"}})
            .to_string();
    let mut c = Counts::default();
    c.scan(
        format!(
            "{context}\n{}\n{reroute}\n{}\n{}",
            event(13),
            event(13),
            event(26)
        )
        .as_bytes(),
        1767398410000,
    );
    assert_eq!(c.profile.summary()["models"]["gpt-5-mini"], json!([11, 2]));
    c.profile = Breakdown::default();
    c.scan(
        format!("{}\n{}", event(26), event(39)).as_bytes(),
        1767398410000,
    );
    assert_eq!(c.device.input, 33);
    assert_eq!(c.profile.input, 11);
    assert_eq!(c.profile.summary()["latest"], "unknown");
    assert_eq!(model_key("gpt-private-account"), "unknown");
}
