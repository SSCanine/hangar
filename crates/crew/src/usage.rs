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
const NUMBERS: [&str; 11] = ["week_pct", "five_hour_pct", "fable_pct", "resets_at", "since", "at", "output", "input", "cache_write", "cache_read", "messages"];
const MAX_MODELS: usize = 12;

/// Keeps only the known numbers and up to 12 models (short names, a number each).
pub fn clean_usage(v: &Value) -> Value {
    let mut out = Map::new();
    for k in NUMBERS {
        if let Some(n) = v.get(k).and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0) {
            out.insert(k.into(), json!(n));
        }
    }
    let mut models = Map::new();
    if let Some(m) = v.get("models").and_then(Value::as_object) {
        for (name, n) in m.iter().take(MAX_MODELS) {
            let name: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || "-._[]".contains(*c)).take(40).collect();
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
    /// They share theirs with me (false when they don't, or can't be reached).
    pub shared: bool,
    /// Their cleaned numbers, when shared.
    pub usage: Option<Value>,
    /// Why there are no numbers: not reachable, an older app, ...
    pub error: String,
}

impl Crew {
    /// Lets `peer` see my Claude usage numbers, or stops it.
    pub fn set_share_usage(&self, peer: &str, on: bool) -> Result<()> {
        self.update(|st| {
            let p = st.peers.iter_mut().find(|p| p.id == peer).ok_or_else(|| anyhow::anyhow!("Not paired with them"))?;
            p.share_usage = on;
            Ok(())
        })?;
        self.inner.host.changed(crate::Change::Peers);
        Ok(())
    }

    /// Asks every confirmed friend for their numbers, all at once, 15 seconds at most each.
    pub async fn friends_usage(&self) -> Vec<FriendUsage> {
        let peers: Vec<Peer> = self.lock().peers.iter().filter(|p| p.confirmed).cloned().collect();
        let jobs: Vec<_> = peers
            .into_iter()
            .map(|p| {
                let c = self.clone();
                tokio::spawn(async move {
                let mut row = FriendUsage { peer: p.id.clone(), name: p.name.clone(), i_share: p.share_usage, shared: false, usage: None, error: String::new() };
                match tokio::time::timeout(std::time::Duration::from_secs(15), c.call(&p.id, &Request::Usage, &[])).await {
                    Err(_) => row.error = format!("{} didn't answer in time", p.name),
                    Ok(Err(e)) => {
                        let e = e.to_string();
                        row.error = if e.contains("unreadable message") { format!("{} needs a newer version of their app", p.name) } else { e };
                    }
                    Ok(Ok((v, _))) => {
                        row.shared = v["shared"].as_bool().unwrap_or(false);
                        if row.shared {
                            row.usage = Some(clean_usage(&v["usage"]));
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
        let share = self.peer(remote).map(|p| p.share_usage).unwrap_or(false);
        if !share {
            return Ok(json!({ "ok": true, "shared": false }));
        }
        let host = self.inner.host.clone();
        let usage = tokio::task::spawn_blocking(move || host.usage()).await.ok().flatten();
        Ok(match usage {
            Some(u) => json!({ "ok": true, "shared": true, "usage": clean_usage(&u) }),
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
