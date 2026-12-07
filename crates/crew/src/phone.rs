//! The phone link: a phone's browser reaches this PC's phone page from anywhere, over an iroh
//! connection, with no port forwarding, account or open port.
//!
//! The phone loads a small static page (hosted with the app's public code). Its QR code carries
//! this PC's key and a link secret. The page runs iroh in the browser, connects to this PC
//! (through a public relay that only passes encrypted data along) and sends each HTTP request
//! over its own stream. This side checks the link secret and passes the request to the app's
//! phone server on this PC, which still asks for a paired phone's token as usual.
//!
//! Request:  `[u32 len][json {s, m, p, h}][u64 len][body]`
//! Response: `[u32 len][json {status, h}]` then the body, streamed, until the stream ends.

use crate::code::random_hex;
use crate::{dns, load_key_file, Net};
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use iroh::endpoint::{presets, Connection, RecvStream, SendStream};
use iroh::Endpoint;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The QUIC protocol name the phone page speaks.
pub const ALPN: &[u8] = b"hangar-phone/1";
const MAX_HEAD: usize = 64 << 10;
/// Largest request body passed on (photo and file uploads).
pub const MAX_BODY: u64 = 256 << 20;
/// Request headers passed on to the phone server; everything else is dropped.
const PASS_IN: &[&str] = &["authorization", "content-type", "accept", "range", "cache-control", "if-none-match"];
/// Response headers never passed back.
const DROP_OUT: &[&str] = &["set-cookie", "connection", "transfer-encoding", "keep-alive"];
/// Header every request passed on carries, so the phone server can tell where it came from.
pub const VIA_HEADER: &str = "x-phone-link";

#[derive(Deserialize)]
struct Head {
    /// Link secret.
    s: String,
    /// Method.
    m: String,
    /// Path and query, starting with `/`.
    p: String,
    #[serde(default)]
    h: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    secret: String,
}

/// What the QR code carries, after `#away=` in the page's address.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Ticket {
    /// This PC's key.
    pub i: String,
    /// Link secret.
    pub s: String,
    /// Name shown on the phone.
    pub n: String,
}

impl Ticket {
    pub fn encode(&self) -> String {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).unwrap_or_default())
    }

    pub fn decode(s: &str) -> Result<Ticket> {
        let b = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(s.trim())
            .context("not a phone link")?;
        serde_json::from_slice(&b).context("not a phone link")
    }
}

struct Inner {
    dir: PathBuf,
    ep: Endpoint,
    /// Where the phone server answers, e.g. `http://127.0.0.1:3622`.
    target: String,
    secret: Mutex<String>,
    http: reqwest::Client,
    online: AtomicBool,
}

/// A running phone link. Cheap to clone.
#[derive(Clone)]
pub struct PhoneLink {
    inner: Arc<Inner>,
}

impl PhoneLink {
    /// Starts answering phones. `dir` keeps the key (`phone-key`) and secret (`phone-link.json`);
    /// `target` is the phone server's local address.
    pub async fn start(dir: &Path, target: &str, net: Net) -> Result<PhoneLink> {
        std::fs::create_dir_all(dir)?;
        let key = load_key_file(dir, "phone-key")?;
        let mut saved: Saved = std::fs::read(dir.join("phone-link.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if saved.secret.len() < 32 {
            saved.secret = random_hex(16);
            save(dir, &saved)?;
        }
        let builder = match net {
            Net::Internet => Endpoint::builder(presets::N0).dns_resolver(dns::resolver()),
            Net::Local => Endpoint::builder(presets::Minimal),
        };
        let ep = builder
            .secret_key(key)
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .map_err(|e| anyhow!("couldn't open the network: {e}"))?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .build()?;
        let link = PhoneLink {
            inner: Arc::new(Inner {
                dir: dir.to_path_buf(),
                ep,
                target: target.trim_end_matches('/').to_string(),
                secret: Mutex::new(saved.secret),
                http,
                online: AtomicBool::new(net == Net::Local),
            }),
        };
        let l = link.clone();
        tokio::spawn(async move { l.accept_loop().await });
        if net == Net::Internet {
            let l = link.clone();
            tokio::spawn(async move {
                l.inner.ep.online().await;
                l.inner.online.store(true, Ordering::SeqCst);
            });
        }
        Ok(link)
    }

    pub async fn shutdown(&self) {
        self.inner.ep.close().await;
    }

    pub fn id(&self) -> String {
        self.inner.ep.id().to_string()
    }

    /// A relay connection is up, so phones can reach this PC.
    pub fn online(&self) -> bool {
        self.inner.online.load(Ordering::SeqCst)
    }

    /// What goes after `#away=` in the phone page's address.
    pub fn ticket(&self, name: &str) -> String {
        Ticket {
            i: self.id(),
            s: self.secret(),
            n: name.to_string(),
        }
        .encode()
    }

    /// Makes a new link secret: every phone using the old QR code is cut off until it scans again.
    pub fn reset(&self) -> Result<()> {
        let s = random_hex(16);
        save(&self.inner.dir, &Saved { secret: s.clone() })?;
        *self.inner.secret.lock().unwrap() = s;
        Ok(())
    }

    /// This endpoint's own addresses, for tests that connect without relays.
    pub fn addr(&self) -> iroh::EndpointAddr {
        self.inner.ep.addr()
    }

    fn secret(&self) -> String {
        self.inner.secret.lock().unwrap().clone()
    }

    async fn accept_loop(&self) {
        while let Some(incoming) = self.inner.ep.accept().await {
            let l = self.clone();
            tokio::spawn(async move {
                let Ok(conn) = incoming.await else { return };
                l.serve(conn).await;
            });
        }
    }

    async fn serve(&self, conn: Connection) {
        while let Ok((send, recv)) = conn.accept_bi().await {
            let l = self.clone();
            let conn = conn.clone();
            tokio::spawn(async move {
                if let Err(Refuse) = l.answer(send, recv).await {
                    // A wrong link secret: an old or forged QR code. Give the reply a moment to leave.
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    conn.close(1u32.into(), b"link reset");
                }
            });
        }
    }

    async fn answer(&self, mut send: SendStream, mut recv: RecvStream) -> std::result::Result<(), Refuse> {
        let head = match read_head(&mut recv).await {
            Ok(h) => h,
            Err(e) => {
                let _ = reply_error(&mut send, 400, &e.to_string()).await;
                return Ok(());
            }
        };
        if !crate::code::same_secret(&head.s, &self.secret()) {
            let _ = reply_error(&mut send, 403, "This phone link was reset on the PC. Scan its QR code again.").await;
            return Err(Refuse);
        }
        if let Err(e) = self.forward(head, &mut send, &mut recv).await {
            let _ = reply_error(&mut send, 502, &format!("The PC couldn't answer: {e}")).await;
        }
        Ok(())
    }

    async fn forward(&self, head: Head, send: &mut SendStream, recv: &mut RecvStream) -> Result<()> {
        if !head.p.starts_with('/') || head.p.starts_with("//") || head.p.contains("://") {
            bail!("bad path");
        }
        let method = reqwest::Method::from_bytes(head.m.as_bytes()).context("bad method")?;
        let body = read_body(recv).await?;
        let mut req = self.inner.http.request(method, format!("{}{}", self.inner.target, head.p));
        for (k, v) in &head.h {
            if PASS_IN.contains(&k.to_ascii_lowercase().as_str()) {
                req = req.header(k, v);
            }
        }
        let mut res = req.header(VIA_HEADER, "1").body(body).send().await?;
        let headers: Vec<(String, String)> = res
            .headers()
            .iter()
            .filter(|(k, _)| !DROP_OUT.contains(&k.as_str()))
            .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_string())))
            .collect();
        write_head(send, &serde_json::json!({"status": res.status().as_u16(), "h": headers})).await?;
        while let Some(chunk) = res.chunk().await? {
            send.write_all(&chunk).await?;
        }
        send.finish()?;
        Ok(())
    }
}

struct Refuse;

fn save(dir: &Path, s: &Saved) -> Result<()> {
    let tmp = dir.join("phone-link.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(s)?)?;
    std::fs::rename(&tmp, dir.join("phone-link.json"))?;
    Ok(())
}

async fn read_head(recv: &mut RecvStream) -> Result<Head> {
    let mut n4 = [0u8; 4];
    recv.read_exact(&mut n4).await.context("reading a request")?;
    let n = u32::from_be_bytes(n4) as usize;
    if n > MAX_HEAD {
        bail!("request too large");
    }
    let mut json = vec![0u8; n];
    recv.read_exact(&mut json).await.context("reading a request")?;
    serde_json::from_slice(&json).context("unreadable request")
}

async fn read_body(recv: &mut RecvStream) -> Result<Vec<u8>> {
    let mut n8 = [0u8; 8];
    recv.read_exact(&mut n8).await.context("reading a request")?;
    let n = u64::from_be_bytes(n8);
    if n > MAX_BODY {
        bail!("upload too large");
    }
    let mut body = Vec::with_capacity((n as usize).min(1 << 20));
    let mut chunk = vec![0u8; 64 * 1024];
    while (body.len() as u64) < n {
        let want = ((n - body.len() as u64) as usize).min(chunk.len());
        recv.read_exact(&mut chunk[..want]).await.context("reading an upload")?;
        body.extend_from_slice(&chunk[..want]);
    }
    Ok(body)
}

async fn write_head(send: &mut SendStream, v: &serde_json::Value) -> Result<()> {
    let json = serde_json::to_vec(v)?;
    send.write_all(&(json.len() as u32).to_be_bytes()).await?;
    send.write_all(&json).await?;
    Ok(())
}

async fn reply_error(send: &mut SendStream, status: u16, text: &str) -> Result<()> {
    write_head(
        send,
        &serde_json::json!({"status": status, "h": [["content-type", "application/json"]]}),
    )
    .await?;
    send.write_all(serde_json::json!({ "error": text }).to_string().as_bytes()).await?;
    send.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tickets_round_trip_and_reject_junk() {
        let t = Ticket {
            i: "abc".into(),
            s: "s3cret".into(),
            n: "Sam's PC".into(),
        };
        assert_eq!(Ticket::decode(&t.encode()).unwrap(), t);
        assert!(Ticket::decode("not a ticket!").is_err());
    }

    /// A tiny HTTP server: answers `/hello` and echoes a POST's body and Authorization header.
    async fn fake_server() -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let (head, body) = loop {
                        let n = s.read(&mut tmp).await.unwrap();
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..i]).to_string();
                            let len: usize = head
                                .lines()
                                .find_map(|l| {
                                    l.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .map(|v| v.trim().parse().unwrap())
                                })
                                .unwrap_or(0);
                            while buf.len() < i + 4 + len {
                                let n = s.read(&mut tmp).await.unwrap();
                                buf.extend_from_slice(&tmp[..n]);
                            }
                            break (head, buf[i + 4..i + 4 + len].to_vec());
                        }
                    };
                    let auth = head
                        .lines()
                        .find_map(|l| l.strip_prefix("authorization: "))
                        .unwrap_or("")
                        .to_string();
                    let via = head.to_ascii_lowercase().contains("x-phone-link: 1");
                    let text = if head.starts_with("GET /hello") {
                        "hi there".to_string()
                    } else {
                        format!("{auth}|{via}|{}", String::from_utf8_lossy(&body))
                    };
                    let r = format!("HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\nset-cookie: x=1\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
                    s.write_all(r.as_bytes()).await.unwrap();
                });
            }
        });
        url
    }

    /// One request the way the phone page sends it.
    async fn ask(
        conn: &Connection,
        secret: &str,
        m: &str,
        p: &str,
        h: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<(String, String)>, String)> {
        let (mut send, mut recv) = conn.open_bi().await?;
        let head = serde_json::to_vec(&serde_json::json!({"s": secret, "m": m, "p": p, "h": h}))?;
        send.write_all(&(head.len() as u32).to_be_bytes()).await?;
        send.write_all(&head).await?;
        send.write_all(&(body.len() as u64).to_be_bytes()).await?;
        send.write_all(body).await?;
        send.finish()?;
        let mut n4 = [0u8; 4];
        recv.read_exact(&mut n4).await?;
        let mut j = vec![0u8; u32::from_be_bytes(n4) as usize];
        recv.read_exact(&mut j).await?;
        let v: serde_json::Value = serde_json::from_slice(&j)?;
        let h: Vec<(String, String)> = serde_json::from_value(v["h"].clone())?;
        let rest = recv.read_to_end(1 << 20).await?;
        Ok((v["status"].as_u64().unwrap() as u16, h, String::from_utf8_lossy(&rest).to_string()))
    }

    #[tokio::test]
    async fn a_phone_with_the_link_secret_reaches_the_server_and_others_are_cut_off() {
        let url = fake_server().await;
        let dir = tempfile::tempdir().unwrap();
        let link = PhoneLink::start(dir.path(), &url, Net::Local).await.unwrap();
        let ticket = Ticket::decode(&link.ticket("Test PC")).unwrap();
        assert_eq!(ticket.i, link.id());
        let phone = Endpoint::builder(presets::Minimal).bind().await.unwrap();
        // Wait until the link has its own addresses.
        let mut addr = link.addr();
        for _ in 0..50 {
            if !addr.addrs.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            addr = link.addr();
        }
        let conn = phone.connect(addr.clone(), ALPN).await.unwrap();

        let (st, h, body) = ask(&conn, &ticket.s, "GET", "/hello", &[], b"").await.unwrap();
        assert_eq!((st, body.as_str()), (200, "hi there"));
        assert!(h.iter().any(|(k, _)| k == "content-type") && !h.iter().any(|(k, _)| k == "set-cookie"));

        // Allowed headers and the body go through; the server can tell the request came by the link.
        let (st, _, body) = ask(
            &conn,
            &ticket.s,
            "POST",
            "/echo",
            &[("Authorization", "Bearer tok"), ("Cookie", "no")],
            b"payload",
        )
        .await
        .unwrap();
        assert_eq!((st, body.as_str()), (200, "Bearer tok|true|payload"));

        // Paths that would leave the phone server are refused.
        let (st, _, _) = ask(&conn, &ticket.s, "GET", "//evil.example/x", &[], b"").await.unwrap();
        assert_eq!(st, 502);

        // A reset cuts the old QR code off: 403, then the connection closes.
        link.reset().unwrap();
        let (st, _, body) = ask(&conn, &ticket.s, "GET", "/hello", &[], b"").await.unwrap();
        assert_eq!(st, 403);
        assert!(body.contains("Scan"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(conn.close_reason().is_some());

        // The new ticket works on a fresh connection.
        let fresh = Ticket::decode(&link.ticket("Test PC")).unwrap();
        assert_ne!(fresh.s, ticket.s);
        let conn = phone.connect(addr, ALPN).await.unwrap();
        let (st, _, _) = ask(&conn, &fresh.s, "GET", "/hello", &[], b"").await.unwrap();
        assert_eq!(st, 200);
        // The key survives a restart; the secret too.
        link.shutdown().await;
        let again = PhoneLink::start(dir.path(), &url, Net::Local).await.unwrap();
        assert_eq!(again.id(), fresh.i);
        assert_eq!(Ticket::decode(&again.ticket("x")).unwrap().s, fresh.s);
    }
}
