//! The phone side of the phone link, compiled to WebAssembly for the phone page.
//!
//! `Link.connect(ticket)` opens an iroh endpoint in the browser (relay only, which is all a browser
//! can do) and connects to the PC named in the QR code's ticket. `link.request(...)` sends one HTTP
//! request over its own stream and gives back a `Reply` whose body is read in chunks, so streamed
//! answers (a live terminal) arrive as they come. The server side is `crew::phone` in this repo.

use base64::Engine;
use iroh::endpoint::{presets, Connection, RecvStream};
use iroh::{Endpoint, EndpointId};
use js_sys::{Promise, Uint8Array};
use serde::Deserialize;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::future_to_promise;

const ALPN: &[u8] = b"hangar-phone/1";
const MAX_HEAD: usize = 64 << 10;

#[derive(Deserialize)]
struct Ticket {
    i: String,
    s: String,
    #[serde(default)]
    n: String,
}

struct Inner {
    ep: Endpoint,
    pc: EndpointId,
    secret: String,
    conn: RefCell<Option<Connection>>,
}

fn js(e: impl std::fmt::Display) -> JsValue {
    JsError::new(&e.to_string()).into()
}

impl Inner {
    async fn connection(&self, fresh: bool) -> Result<Connection, JsValue> {
        if !fresh {
            let have = self.conn.borrow().clone();
            if let Some(c) = have.filter(|c| c.close_reason().is_none()) {
                return Ok(c);
            }
        }
        let c = self.ep.connect(self.pc, ALPN).await.map_err(js)?;
        *self.conn.borrow_mut() = Some(c.clone());
        Ok(c)
    }

    async fn request(self: Rc<Self>, method: String, path: String, headers: Vec<(String, String)>, body: Vec<u8>) -> Result<Reply, JsValue> {
        let head = serde_json::to_vec(&serde_json::json!({"s": self.secret, "m": method, "p": path, "h": headers})).map_err(js)?;
        let mut last = JsValue::NULL;
        // A connection the phone dropped while asleep fails on first use: try once more on a new one.
        for fresh in [false, true] {
            let conn = match self.connection(fresh).await {
                Ok(c) => c,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            let Ok((mut send, mut recv)) = conn.open_bi().await else {
                last = js("connection lost");
                continue;
            };
            let sent: Result<(), String> = async {
                send.write_all(&(head.len() as u32).to_be_bytes()).await.map_err(|e| e.to_string())?;
                send.write_all(&head).await.map_err(|e| e.to_string())?;
                send.write_all(&(body.len() as u64).to_be_bytes()).await.map_err(|e| e.to_string())?;
                send.write_all(&body).await.map_err(|e| e.to_string())?;
                send.finish().map_err(|e| e.to_string())?;
                Ok(())
            }
            .await;
            if let Err(e) = sent {
                last = js(e);
                continue;
            }
            let mut n4 = [0u8; 4];
            if let Err(e) = recv.read_exact(&mut n4).await {
                last = js(e);
                continue;
            }
            let n = u32::from_be_bytes(n4) as usize;
            if n > MAX_HEAD {
                return Err(js("reply too large"));
            }
            let mut json = vec![0u8; n];
            recv.read_exact(&mut json).await.map_err(js)?;
            let v: serde_json::Value = serde_json::from_slice(&json).map_err(js)?;
            return Ok(Reply {
                status: v["status"].as_u64().unwrap_or(502) as u16,
                headers: v["h"].to_string(),
                recv: Rc::new(RefCell::new(Some(recv))),
            });
        }
        Err(last)
    }
}

/// A connection to one PC.
#[wasm_bindgen]
pub struct Link {
    inner: Rc<Inner>,
    name: String,
}

#[wasm_bindgen]
impl Link {
    /// Connects to the PC in `ticket` (the text after `#away=` in the QR code's address).
    pub async fn connect(ticket: String) -> Result<Link, JsValue> {
        let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(ticket.trim()).map_err(|_| js("This isn't a phone link QR code."))?;
        let t: Ticket = serde_json::from_slice(&raw).map_err(|_| js("This isn't a phone link QR code."))?;
        let pc: EndpointId = t.i.parse().map_err(|_| js("This isn't a phone link QR code."))?;
        let ep = Endpoint::builder(presets::N0).bind().await.map_err(js)?;
        let inner = Rc::new(Inner { ep, pc, secret: t.s, conn: RefCell::new(None) });
        inner.connection(true).await?;
        Ok(Link { inner, name: t.n })
    }

    /// The PC's name from the QR code.
    #[wasm_bindgen(getter)]
    pub fn name(&self) -> String {
        self.name.clone()
    }

    /// Sends one request. `headers` is an array of `[name, value]` pairs. Resolves to a `Reply`.
    /// Many requests can be in flight at once.
    pub fn request(&self, method: String, path: String, headers: JsValue, body: Option<Uint8Array>) -> Promise {
        let inner = self.inner.clone();
        let headers: Vec<(String, String)> = js_sys::Array::from(&headers)
            .iter()
            .filter_map(|pair| {
                let p = js_sys::Array::from(&pair);
                Some((p.get(0).as_string()?, p.get(1).as_string()?))
            })
            .collect();
        let body = body.map(|b| b.to_vec()).unwrap_or_default();
        future_to_promise(async move { inner.request(method, path, headers, body).await.map(JsValue::from) })
    }
}

/// The answer to one request.
#[wasm_bindgen]
pub struct Reply {
    status: u16,
    headers: String,
    recv: Rc<RefCell<Option<RecvStream>>>,
}

#[wasm_bindgen]
impl Reply {
    #[wasm_bindgen(getter)]
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The headers as JSON: `[[name, value], ...]`.
    #[wasm_bindgen(getter)]
    pub fn headers(&self) -> String {
        self.headers.clone()
    }

    /// The next piece of the body, or `undefined` at the end.
    pub fn chunk(&self) -> Promise {
        let recv = self.recv.clone();
        future_to_promise(async move {
            let taken = recv.borrow_mut().take();
            let Some(mut r) = taken else { return Ok(JsValue::UNDEFINED) };
            match r.read_chunk(64 * 1024).await {
                Ok(Some(c)) => {
                    *recv.borrow_mut() = Some(r);
                    Ok(Uint8Array::from(&c[..]).into())
                }
                Ok(None) => Ok(JsValue::UNDEFINED),
                Err(e) => Err(js(e)),
            }
        })
    }

    /// Stops reading (the page closed a stream it no longer wants).
    pub fn cancel(&self) {
        if let Some(mut r) = self.recv.borrow_mut().take() {
            let _ = r.stop(0u32.into());
        }
    }
}
