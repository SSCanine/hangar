//! Ollama conversations. Callers choose a trusted server in native code.
//! Listing models never starts one. Only a user turn may call /api/chat.
use futures_util::StreamExt;
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

pub struct Server {
    pub root: String,
    pub authorize: fn(RequestBuilder, &str) -> Result<RequestBuilder, String>,
    pub explain: fn(&str, u16, &str) -> String,
    pub pictures: bool,
}

#[derive(Deserialize)]
pub struct Message {
    role: String,
    content: String,
}

fn installed(row: &Value) -> bool {
    let Some(name) = row["name"].as_str() else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    let family = row["details"]["family"]
        .as_str()
        .unwrap_or("")
        .to_ascii_lowercase();
    !name.trim().is_empty()
        && row["size"].as_u64().unwrap_or(0) > 0
        && row["capabilities"].as_array().is_none_or(|caps| {
            caps.is_empty() || caps.iter().any(|c| c == "completion")
        })
        && row["remote_model"].is_null()
        && row["remote_host"].is_null()
        && !lower.split([':', '-', '/', '.']).any(|p| p == "cloud")
        && !lower.contains("embed")
        && !lower.contains("rerank")
        && !matches!(
            family.as_str(),
            "bert" | "nomic-bert" | "bert-bge" | "jina-bert"
        )
}

/// How a reply that is read aloud should sound.
const SPOKEN: &str = "You are in a voice conversation. Your answer is read aloud, so talk like a person: \
one to three short sentences in plain words, and the answer first. No lists, headings, tables, code, \
links, symbols or emoji. When there is more to say, give the main point and offer the rest. Go longer \
only when asked to. The user's words come from speech recognition and may contain small mistakes: go \
by what they most likely meant. You can't see their screen, files or the internet.";

fn client() -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| e.to_string())
}

impl Server {
    pub fn pc() -> Self {
        Self {
            root: "http://127.0.0.1:11434".into(),
            authorize: |r, _| Ok(r),
            explain: |_, code, text| {
                format!(
                    "Ollama {code}: {}",
                    text.chars().take(250).collect::<String>()
                )
            },
            pictures: true,
        }
    }

    async fn request(&self, api: &str, body: Option<Value>) -> Result<reqwest::Response, String> {
        let url = format!("{}/api/{api}", self.root);
        let c = client()?;
        let req = match body {
            Some(b) => c.post(&url).json(&b),
            None => c.get(&url),
        };
        let req = if api == "chat" {
            req
        } else {
            req.timeout(Duration::from_secs(8))
        };
        let resp = (self.authorize)(req, &url)?
            .send()
            .await
            .map_err(|_| "Can't reach Ollama. Check the device and try again.".to_string())?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err((self.explain)(&url, code, &body));
        }
        Ok(resp)
    }

    async fn rows(&self, api: &str) -> Result<Vec<Value>, String> {
        let v: Value = self
            .request(api, None)
            .await?
            .json()
            .await
            .map_err(|_| "Invalid model list")?;
        v["models"]
            .as_array()
            .cloned()
            .ok_or_else(|| "Missing model list".into())
    }

    pub async fn models(&self) -> Result<Vec<Value>, String> {
        let tags = self.rows("tags").await?;
        let live = self.rows("ps").await.unwrap_or_default();
        Ok(tags.iter().filter(|m| installed(m)).map(|m| {
            let loaded = live.iter().find(|r| r["name"] == m["name"]);
            json!({
                "name": m["name"], "bytes": m["size"],
                "params": m["details"]["parameter_size"], "quant": m["details"]["quantization_level"],
                "resident": loaded.and_then(|r| r["size"].as_u64()),
                "gpu": loaded.and_then(|r| r["size_vram"].as_u64())
            })
        }).collect())
    }

    // Check again at send time. A tag can change between choosing it and reopening a chat.
    async fn verify(&self, model: &str) -> Result<(), String> {
        if !self
            .rows("tags")
            .await?
            .iter()
            .any(|m| m["name"] == model && installed(m))
        {
            return Err("That local model is no longer installed on this device.".into());
        }
        Ok(())
    }

    pub async fn vision(&self, model: &str) -> Result<bool, String> {
        if !self.pictures {
            return Ok(false);
        }
        self.verify(model).await?;
        self.can(model, "vision").await
    }

    async fn can(&self, model: &str, what: &str) -> Result<bool, String> {
        let meta: Value = self
            .request("show", Some(json!({"model": model})))
            .await?
            .json()
            .await
            .map_err(|_| "Couldn't read the model capabilities")?;
        Ok(meta["capabilities"]
            .as_array()
            .is_some_and(|a| a.iter().any(|c| c == what)))
    }

    pub async fn reply(
        &self,
        model: &str,
        messages: Vec<Message>,
        picture: Option<String>,
        emit: impl FnMut(String),
    ) -> Result<(), String> {
        self.answer(model, messages, picture, false, emit).await
    }

    /// `reply`, or with `spoken` a short answer meant to be heard.
    pub async fn answer(
        &self,
        model: &str,
        messages: Vec<Message>,
        picture: Option<String>,
        spoken: bool,
        mut emit: impl FnMut(String),
    ) -> Result<(), String> {
        if messages.last().is_none_or(|m| m.role != "user")
            || messages
                .iter()
                .any(|m| !matches!(m.role.as_str(), "assistant" | "user"))
        {
            return Err("Send a user message to start a reply.".into());
        }
        let mut turns: Vec<_> = messages
            .iter()
            .map(|m| json!({"role":m.role, "content":m.content}))
            .collect();
        if let Some(image) = picture {
            if image.len() > 12 * 1024 * 1024 || !self.vision(model).await? {
                return Err("Choose a smaller picture and a local vision model on this PC.".into());
            }
            turns.last_mut().unwrap()["images"] = json!([image]);
        } else {
            self.verify(model).await?;
        }
        if spoken {
            turns.insert(0, json!({"role": "system", "content": SPOKEN}));
        }
        let mut body = json!({"model": model, "messages": turns, "stream": true, "keep_alive":"5m", "options":{"num_ctx":8192}});
        // Nobody waits in silence for a model to think. Only said to models that know the switch.
        if spoken && self.can(model, "thinking").await.unwrap_or(false) {
            body["think"] = json!(false);
        }
        let mut chunks = self.request("chat", Some(body)).await?.bytes_stream();
        let mut buf = Vec::new();
        while let Some(chunk) = chunks.next().await {
            buf.extend_from_slice(&chunk.map_err(|_| "Lost the connection to Ollama.")?);
            while let Some(i) = buf.iter().position(|b| *b == b'\n') {
                let line = buf.drain(..=i).collect::<Vec<_>>();
                if consume(&line, &mut emit)? {
                    return Ok(());
                }
            }
        }
        if consume(&buf, &mut emit)? {
            Ok(())
        } else {
            Err("Ollama stopped before the reply finished.".into())
        }
    }
}

fn consume(line: &[u8], emit: &mut impl FnMut(String)) -> Result<bool, String> {
    if line.iter().all(u8::is_ascii_whitespace) {
        return Ok(false);
    }
    let v: Value = serde_json::from_slice(line).map_err(|_| "Unreadable response from Ollama.")?;
    if let Some(e) = v["error"].as_str() {
        return Err(e.into());
    }
    if let Some(text) = v["message"]["content"].as_str().filter(|s| !s.is_empty()) {
        emit(text.into());
    }
    Ok(v["done"] == true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_chat_models_only() {
        let mut m = json!({"name":"small:latest","size":1200});
        assert!(installed(&m));
        m["capabilities"] = json!(["embedding"]);
        assert!(!installed(&m));
        m["capabilities"] = json!(["completion"]);
        assert!(installed(&m));
        for name in [
            "x:cloud",
            "x:9b-cloud",
            "x:cloud-q4",
            "text-embed:latest",
            "reranker",
        ] {
            m["name"] = json!(name);
            assert!(!installed(&m));
        }
        m["name"] = json!("alias:latest");
        m["remote_host"] = json!("remote");
        assert!(!installed(&m));
    }

    /// A made-up Ollama on a free port. Hands back what /api/chat was sent.
    fn fake(capabilities: Value) -> (String, std::thread::JoinHandle<Value>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let root = format!("http://{}", server.local_addr().unwrap());
        let seen = std::thread::spawn(move || loop {
            let (mut c, _) = server.accept().unwrap();
            let mut r = BufReader::new(c.try_clone().unwrap());
            let (mut head, mut len) = (String::new(), 0);
            r.read_line(&mut head).unwrap();
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            let chat = head.contains("/api/chat");
            let answer = if chat {
                "{\"message\":{\"content\":\"Hi.\"}}\n{\"done\":true}\n".to_string()
            } else if head.contains("/api/show") {
                json!({"capabilities": capabilities}).to_string()
            } else {
                json!({"models": [{"name": "sample:small", "size": 1200}]}).to_string()
            };
            write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
            if chat {
                return serde_json::from_slice(&body).unwrap();
            }
        });
        (root, seen)
    }

    fn ask(capabilities: Value, spoken: bool) -> Value {
        let (root, seen) = fake(capabilities);
        let hello = vec![Message { role: "user".into(), content: "Hello".into() }];
        let mut said = String::new();
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let server = Server { root, ..Server::pc() };
            server.answer("sample:small", hello, None, spoken, |t| said.push_str(&t)).await.unwrap();
        });
        assert_eq!(said, "Hi.");
        seen.join().unwrap()
    }

    #[test]
    fn a_spoken_answer_is_asked_to_be_short_and_not_to_think() {
        let typed = ask(json!(["completion", "thinking"]), false);
        assert_eq!(typed["messages"].as_array().unwrap().len(), 1);
        assert!(typed["think"].is_null());

        let spoken = ask(json!(["completion", "thinking"]), true);
        assert_eq!(spoken["messages"][0]["role"], "system");
        assert_eq!(spoken["messages"][1]["content"], "Hello");
        assert_eq!(spoken["think"], false);
        // The same size of memory as when typing, or the model would load again.
        assert_eq!(spoken["options"], typed["options"]);
        // A model without the switch may refuse the whole request over it.
        assert!(ask(json!(["completion"]), true)["think"].is_null());
    }

    #[test]
    fn only_answer_text_is_emitted() {
        let mut out = String::new();
        let mut append = |s: String| out.push_str(&s);
        assert!(!consume(br#"{"message":{"thinking":"skip"}}"#, &mut append).unwrap());
        assert!(consume(br#"{"message":{"content":"ok"},"done":true}"#, &mut append).unwrap());
        assert!(consume(br#"{"error":"offline"}"#, &mut append).is_err());
        assert_eq!(out, "ok");
    }
}
#[cfg(feature = "desktop")]
pub mod commands;
