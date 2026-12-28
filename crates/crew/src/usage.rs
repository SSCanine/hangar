//! Comparing Claude usage with friends. Each person chooses, per friend, whether that friend may
//! see their numbers ("share my usage"). Only numbers cross: the weekly and 5-hour percentages,
//! token counts and output tokens per model. Never chat text, file names or folders.
//! What comes back from a friend is cleaned to that shape before the app sees it.

use crate::store::Peer;
use crate::wire::Request;
use crate::Crew;
use anyhow::Result;
use serde::Serialize;
use serde_json::{json, Map, Value};

/// Numbers a usage summary may carry, besides `models`.
const NUMBERS: [&str; 11] = [
    "week_pct",
    "five_hour_pct",
    "fable_pct",
    "resets_at",
    "since",
    "at",
    "output",
    "input",
    "cache_write",
    "cache_read",
    "messages",
];
const MAX_MODELS: usize = 12;

/// Keeps only the known numbers and up to 12 models (short names, a number each).
pub fn clean_usage(v: &Value) -> Value {
    let mut out = Map::new();
    for k in NUMBERS {
        if let Some(n) = v
            .get(k)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && *n >= 0.0)
        {
            out.insert(k.into(), json!(n));
        }
    }
    let mut models = Map::new();
    if let Some(m) = v.get("models").and_then(Value::as_object) {
        for (name, n) in m.iter().take(MAX_MODELS) {
            let name: String = name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || "-._[]".contains(*c))
                .take(40)
                .collect();
            if let Some(n) = n.as_f64().filter(|n| n.is_finite() && *n >= 0.0) {
                if !name.is_empty() {
                    models.insert(name, json!(n));
                }
            }
        }
    }
    out.insert("models".into(), Value::Object(models));
    Value::Object(out)
}

/// One friend's row in the comparison.
#[derive(Serialize, Clone, Debug)]
pub struct FriendUsage {
    pub peer: String,
    pub name: String,
    /// I share my usage with them.
    pub i_share: bool,
    pub i_share_models: bool,
    /// They share theirs with me (false when they don't, or can't be reached).
    pub shared: bool,
    /// Their cleaned numbers, when shared.
    pub usage: Option<Value>,
    /// Why there are no numbers: not reachable, an older app, ...
    pub error: String,
}

fn numbers(v: &Value, codex: bool) -> Value {
    if !codex {
        return clean_usage(v);
    }
    let mut out = Map::new();
    for key in ["input", "output", "since", "at"] {
        if let Some(n) = v[key].as_u64().filter(|v| *v < (1_u64 << 53)) {
            out.insert(key.to_owned(), json!(n));
        }
    }
    Value::Object(out)
}

// No profile list, account label, model timestamps or chat metadata crosses Crew.
fn codex_public(v: &Value, models: bool) -> Value {
    let mut result = numbers(v, true);
    if !models {
        return result;
    }
    let Some(by_model) = v["models"].as_object() else {
        return result;
    };
    if by_model.len() > 64 {
        return result;
    }
    let mut parts = Map::new();
    let (mut input, mut output) = (0_u64, 0_u64);
    for (key, pair) in by_model {
        if super::codex_counts::model_key(key) != key {
            return result;
        }
        let (Some(i), Some(o)) = (pair[0].as_u64(), pair[1].as_u64()) else {
            return result;
        };
        if i >= 1 << 52 || o >= 1 << 52 {
            return result;
        }
        input += i;
        output += o;
        parts.insert(key.clone(), json!([i, o]));
    }
    if result["input"] == input && result["output"] == output {
        result["models"] = Value::Object(parts);
    }
    result
}

impl Crew {
    pub fn set_share_codex_usage(&self, peer: &str, on: bool) -> Result<()> {
        self.set_codex_sharing(peer, on, false)
    }

    pub fn set_codex_sharing(&self, peer: &str, on: bool, models: bool) -> Result<()> {
        self.update(|st| {
            let p = st
                .peers
                .iter_mut()
                .find(|p| p.id == peer && p.confirmed)
                .ok_or_else(|| anyhow::anyhow!("Not paired with them"))?;
            p.share_codex_usage = on;
            p.share_codex_models = on && models;
            Ok(())
        })?;
        self.inner.host.changed(crate::Change::Peers);
        Ok(())
    }

    /// Lets `peer` see my Claude usage numbers, or stops it.
    pub fn set_share_usage(&self, peer: &str, on: bool) -> Result<()> {
        self.update(|st| {
            let p = st
                .peers
                .iter_mut()
                .find(|p| p.id == peer)
                .ok_or_else(|| anyhow::anyhow!("Not paired with them"))?;
            p.share_usage = on;
            Ok(())
        })?;
        self.inner.host.changed(crate::Change::Peers);
        Ok(())
    }

    /// Asks every confirmed friend for their numbers, all at once, 15 seconds at most each.
    pub async fn friends_usage(&self) -> Vec<FriendUsage> {
        self.friends_numbers(false).await
    }

    pub async fn friends_numbers(&self, codex: bool) -> Vec<FriendUsage> {
        let peers: Vec<Peer> = self
            .lock()
            .peers
            .iter()
            .filter(|p| p.confirmed)
            .cloned()
            .collect();
        let jobs: Vec<_> = peers
            .into_iter()
            .map(|p| {
                let c = self.clone();
                tokio::spawn(async move {
                    let mut row = FriendUsage {
                        peer: p.id.clone(),
                        name: p.name.clone(),
                        i_share_models: codex && p.share_codex_usage && p.share_codex_models,
                        i_share: if codex {
                            p.share_codex_usage
                        } else {
                            p.share_usage
                        },
                        shared: false,
                        usage: None,
                        error: String::new(),
                    };
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(15),
                        c.call(
                            &p.id,
                            if codex {
                                &Request::CodexUsage
                            } else {
                                &Request::Usage
                            },
                            &[],
                        ),
                    )
                    .await
                    {
                        Err(_) => row.error = format!("{} didn't answer in time", p.name),
                        Ok(Err(e)) => {
                            let e = e.to_string();
                            row.error = if e.contains("unreadable message") {
                                format!("{} needs a newer version of their app", p.name)
                            } else {
                                e
                            };
                        }
                        Ok(Ok((v, _))) => {
                            row.shared = v["shared"].as_bool().unwrap_or(false);
                            if row.shared {
                                row.usage = Some(if codex {
                                    codex_public(&v["usage"], true)
                                } else {
                                    clean_usage(&v["usage"])
                                });
                            }
                        }
                    }
                    row
                })
            })
            .collect();
        let mut out = Vec::new();
        for j in jobs {
            if let Ok(row) = j.await {
                out.push(row);
            }
        }
        out
    }

    /// Answers a friend's request: my numbers if I share them with this friend, else just "no".
    pub(crate) async fn serve_usage(&self, remote: &str) -> Result<Value> {
        self.serve_numbers(remote, false).await
    }

    pub(crate) async fn serve_numbers(&self, remote: &str, codex: bool) -> Result<Value> {
        let allowed = || {
            self.peer(remote).is_some_and(|p| {
                p.confirmed
                    && if codex {
                        p.share_codex_usage
                    } else {
                        p.share_usage
                    }
            })
        };
        let share = allowed();
        if !share {
            return Ok(json!({ "ok": true, "shared": false }));
        }
        let host = self.inner.host.clone();
        let usage = tokio::task::spawn_blocking(move || {
            if codex {
                host.codex_usage()
            } else {
                host.usage()
            }
        })
        .await
        .ok()
        .flatten();
        if !allowed() {
            return Ok(json!({"ok":true,"shared":false}));
        }
        let models = codex
            && self
                .peer(remote)
                .is_some_and(|p| p.confirmed && p.share_codex_usage && p.share_codex_models);
        Ok(match usage {
            Some(u) => {
                json!({ "ok": true, "shared": true, "usage": if codex {codex_public(&u,models)} else {clean_usage(&u)} })
            }
            None => json!({ "ok": true, "shared": true, "usage": {} }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_numbers_and_short_model_names_get_through() {
        let v = json!({
            "week_pct": 42.5, "output": 1200, "messages": -3, "five_hour_pct": "lots",
            "chat": "my secret plans", "path": "D:/private/notes",
            "models": { "claude-opus-5-5": 900, "<script>": 5, "x".repeat(80): 1, "fable": "many" }
        });
        let c = clean_usage(&v);
        assert_eq!(c["week_pct"], 42.5);
        assert_eq!(c["output"], 1200.0);
        assert!(c.get("messages").is_none() && c.get("five_hour_pct").is_none());
        assert!(c.get("chat").is_none() && c.get("path").is_none());
        let m = c["models"].as_object().unwrap();
        assert_eq!(m["claude-opus-5-5"], 900.0);
        assert!(m.contains_key("script"), "markup characters are dropped");
        assert!(m.keys().all(|k| k.len() <= 40));
        assert!(!m.contains_key("fable"));
    }
}

#[test]
fn codex_counts_are_numbers_only() {
    assert_eq!(
        numbers(
            &json!({"input":10,"output":1,"models":{"test":10},"path":"hidden","at":-1,"since":"invalid"}),
            true
        ),
        json!({"input":10,"output":1})
    );
}

#[test]
fn codex_wire_requires_verified_model_totals_and_explicit_opt_in() {
    let mut v =
        json!({"input":12,"output":1,"latest":"private","profiles":[1],"models":{"gpt-5":[12,1]}});
    assert_eq!(codex_public(&v, false), json!({"input":12,"output":1}));
    assert_eq!(
        codex_public(&v, true),
        json!({"input":12,"output":1,"models":{"gpt-5":[12,1]}})
    );
    v["models"] = json!({"gpt-5":[11,1]});
    assert!(codex_public(&v, true).get("models").is_none());
    v["models"] = json!({"private-name":[12,1]});
    assert!(codex_public(&v, true).get("models").is_none());
}
