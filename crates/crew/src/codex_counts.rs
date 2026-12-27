//! Local Codex token counts, independent from shared account rate limits.
use crate::ChatLine;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant, UNIX_EPOCH},
};

const DAY: i64 = 86_400_000;
static CACHE: Mutex<Option<(Instant, Vec<PathBuf>, Value)>> = Mutex::new(None);

#[derive(Default)]
struct Counts {
    input: u64,
    output: u64,
    seen: HashSet<(i64, u64, u64, u64)>,
}

impl Counts {
    fn scan(&mut self, source: impl BufRead, at: i64) {
        let mut previous = None;
        for line in source.split(b'\n').map_while(Result::ok) {
            if !std::str::from_utf8(&line).is_ok_and(|text| text.contains("\"token_count\"")) {
                continue;
            }
            let Ok(event) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            let p = &event["payload"];
            if event["type"] != "event_msg" || p["type"] != "token_count" {
                continue;
            }
            let info = &p["info"];
            let Some(total) = info["total_token_usage"]["total_tokens"].as_u64() else {
                continue;
            };
            if previous.replace(total) == Some(total) {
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
            if !(at - DAY..=at).contains(&ms) {
                continue;
            }
            let last = &info["last_token_usage"];
            let (Some(i), Some(o)) = (
                last["input_tokens"].as_u64(),
                last["output_tokens"].as_u64(),
            ) else {
                continue;
            };
            // Cached input and reasoning are already included. Ignore duplicate snapshots and forked history.
            if self.seen.insert((ms, total, i, o)) {
                self.input = self.input.saturating_add(i);
                self.output = self.output.saturating_add(o);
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
    for root in &homes {
        c.visit(&root.join("sessions"), 3, at)
    }
    let result = if c.seen.is_empty() {
        json!({"since":at-DAY,"at":at})
    } else {
        json!({"input":c.input,"output":c.output,"since":at-DAY,"at":at})
    };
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
    assert_eq!((c.input, c.output), (40, 10));
}
