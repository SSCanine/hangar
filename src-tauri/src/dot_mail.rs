//! Private, Windows-only Dot mailboxes. No mail text is interpreted as a command.
//! Only explicit Send requests can submit mail. Polling is read-only.
mod history;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Mutex;
type Result<T> = std::result::Result<T, String>;
const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const SCOPE: &str =
    "https://www.googleapis.com/auth/gmail.send https://www.googleapis.com/auth/gmail.readonly";
const MAX: usize = 12000;
const NET: &str = "Gmail did not respond. Check the connection.";
const UNKNOWN: &str =
    "Delivery unconfirmed. Check Sent in Gmail. This message will never be automatically retried.";
static LOCKS: [Mutex<()>; 2] = [Mutex::const_new(()), Mutex::const_new(())];

#[derive(Deserialize, Serialize, Default, Clone)]
struct Auth {
    client_id: String,
    client_secret: String,
    refresh: String,
}
#[derive(Deserialize, Serialize, Default)]
struct Vault {
    auth: Option<Auth>,
    view: Mailbox,
}
#[derive(Deserialize, Serialize, Default)]
pub struct Mailbox {
    owner: String,
    dot: String,
    enabled: bool,
    #[serde(default, skip_deserializing)]
    client_available: bool,
    threads: Vec<Thread>,
    // Discovery results leave the process only for the requesting window.
    #[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    choices: Vec<history::Choice>,
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    next_page: Option<String>,
}
#[derive(Deserialize, Serialize, Default, Clone)]
struct Thread {
    id: String,
    title: String,
    remote: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original_subject: Option<String>,
    messages: Vec<Message>,
    unread: bool,
    #[serde(default)]
    local: Option<String>,
    // A locally assigned source conversation. Never put this on the wire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
}
#[derive(Deserialize, Serialize, Clone)]
struct Message {
    id: String,
    body: String,
    at: u64,
    mine: bool,
    uncertain: bool,
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub enum Action {
    Read,
    Connect {
        #[serde(default)]
        configured: bool,
        dot: String,
        owner: String,
    },
    Pause,
    Resume,
    Sync,
    Discover { page: String },
    Import { remote: String, revision: String },
    Seen {
        id: String,
    },
    Link {
        id: String,
        local: String,
    },
    Send {
        id: String,
        body: String,
        expected: String,
        request: String,
        #[serde(default)]
        origin: Option<String>,
    },
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub(crate) fn random() -> Result<String> {
    let mut buf = [0; 32];
    getrandom::fill(&mut buf).map_err(|_| "Cannot generate a request ID.")?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}
fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}
const DOT_SUFFIX: &str = "@dotmail.com";
fn addresses(dot: &str, owner: &str) -> Result<()> {
    let local = dot.strip_suffix(DOT_SUFFIX).unwrap_or("");
    if local.is_empty()
        || local.len() > 30
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b".-".contains(&c))
    {
        return Err("Enter the exact personal @dotmail.com address in Contact info.".into());
    }
    if owner.len() > 254
        || owner.matches('@').count() != 1
        || owner.starts_with('@')
        || owner.ends_with('@')
        || owner == dot
        || !owner
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".@_+-".contains(&c))
    {
        return Err("Enter the Gmail address that owns this Dot.".into());
    }
    Ok(())
}
#[cfg(windows)]
pub(crate) fn protect(data: &[u8], seal: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into().map_err(|_| "Mailbox too large.")?,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: input lives through the call. DPAPI allocates the output on success.
    unsafe {
        let ok = if seal {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err("Windows could not unlock or protect Dot mail for this user.".into());
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}
#[cfg(not(windows))]
pub(crate) fn protect(_data: &[u8], _seal: bool) -> Result<Vec<u8>> {
    Err("Dot mail requires Windows secure storage.".into())
}
fn load(path: &Path) -> Result<Vault> {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&protect(&b, false)?)
            .map_err(|_| "Cannot open Dot mail. The existing file has been preserved.".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vault::default()),
        _ => Err("Cannot read the local Dot mailbox.".into()),
    }
}
fn save(path: &Path, v: &Vault) -> Result<()> {
    let b = serde_json::to_vec(v).map_err(|_| "Cannot save Dot mail.")?;
    let bytes = protect(&b, true)?;
    crate::fsx::write_atomic(path, &bytes)
        .map_err(|_| "Cannot save the encrypted mailbox. Check free disk space.".into())
}
fn http() -> Result<Client> {
    Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|_| NET.into())
}
async fn data(response: reqwest::Response) -> Result<Value> {
    if !response.status().is_success() {
        return Err(match response.status().as_u16() {
            401 => "Reconnect the Gmail account to continue.",
            403 => "Check that Gmail API is enabled and both requested permissions are granted.",
            429 => "Gmail is busy. Try later.",
            _ => "Gmail refused this request. Check your account and OAuth setup.",
        }
        .into());
    }
    if response.content_length().unwrap_or(0) > 18_000_000 {
        return Err("Email is too large.".into());
    }
    let mut r = response;
    let mut b = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|_| NET)? {
        if b.len() + chunk.len() > 18_000_000 {
            return Err("Email is too large.".into());
        }
        b.extend_from_slice(&chunk)
    }
    serde_json::from_slice(&b).map_err(|_| "Invalid Google response.".into())
}
fn field(v: &Value, key: &str) -> Result<String> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "Incomplete Google response.".into())
}
async fn access(c: &Client, a: &Auth) -> Result<String> {
    let r = c
        .post(TOKEN)
        .form(&[
            ("client_id", &*a.client_id),
            ("client_secret", &*a.client_secret),
            ("grant_type", "refresh_token"),
            ("refresh_token", &*a.refresh),
        ])
        .send()
        .await
        .map_err(|_| NET)?;
    if r.status().as_u16() == 400 {
        return Err("Gmail sign-in expired. Reconnect this account.".into());
    }
    field(&data(r).await?, "access_token")
}
fn callback(path: &str, expected: &str) -> Option<String> {
    let u = Url::parse(&format!("http://127.0.0.1{path}")).ok()?;
    if u.path() != "/" || u.host_str() != Some("127.0.0.1") {
        return None;
    }
    let mut state = None;
    let mut code = None;
    let mut denied = false;
    for (k, v) in u.query_pairs() {
        match k.as_ref() {
            "state" if state.is_none() => state = Some(v.into_owned()),
            "code" if code.is_none() => code = Some(v.into_owned()),
            "state" | "code" => return None,
            "error" => denied = true,
            _ => (),
        }
    }
    if state.as_deref() != Some(expected) {
        None
    } else if denied {
        Some(String::new())
    } else {
        code
    }
}

/// Windows can pass the listener's nonblocking flag to accepted sockets.
/// A browser may open a connection before it writes any callback bytes.
pub(crate) fn browser_reply(stream: &std::net::TcpStream, state: &str) -> Option<String> {
    use std::io::{BufRead, BufReader, Read};
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut reader = BufReader::new(stream.take(16384));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let path = line.strip_prefix("GET ")?.split_whitespace().next()?;
    let code = callback(path, state)?;
    // Consume headers so closing the socket doesn't discard the browser response.
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        if line == "\r\n" || line == "\n" {
            return Some(code);
        }
    }
    None
}

async fn authorize(
    app: &tauri::AppHandle,
    c: &Client,
    owner: &str,
    prior: Option<&Auth>,
    configured: Option<std::path::PathBuf>,
) -> Result<Auth> {
    let mut a = if let Some(old) = prior {
        old.clone()
    } else {
        let p = if let Some(p) = configured {
            p
        } else {
            let handle = app.clone();
            let file = tauri::async_runtime::spawn_blocking(move || {
                handle
                    .dialog()
                    .file()
                    .set_title("Select a Google Desktop OAuth client JSON")
                    .add_filter("Desktop client", &["json"])
                    .blocking_pick_file()
            })
            .await
            .map_err(|_| "Cannot open the file picker.")?
            .ok_or("Connection canceled.")?;
            file.into_path()
                .map_err(|_| "Select a local OAuth client file.")?
        };
        let bad = "Choose a Google Desktop OAuth client JSON with Gmail API enabled.";
        if !p.is_file() || p.metadata().map_err(|_| bad)?.len() > 65536 {
            return Err(bad.into());
        }
        let json: Value =
            serde_json::from_slice(&std::fs::read(&p).map_err(|_| bad)?).map_err(|_| bad)?;
        let info = &json["installed"];
        let client_id = field(info, "client_id").map_err(|_| bad)?;
        if !client_id.ends_with(".apps.googleusercontent.com") {
            return Err(bad.into());
        }
        Auth {
            client_id,
            client_secret: field(info, "client_secret").map_err(|_| bad)?,
            refresh: String::new(),
        }
    };
    let verifier = random()?;
    let state = random()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
        .map_err(|_| "Cannot start the local Google sign-in callback.")?;
    let redirect = format!(
        "http://127.0.0.1:{}/",
        listener.local_addr().map_err(|_| NET)?.port()
    );
    let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").map_err(|_| NET)?;
    url.query_pairs_mut().extend_pairs([
        ("client_id", &*a.client_id),
        ("redirect_uri", &*redirect),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("state", &*state),
        ("code_challenge", &*challenge),
        ("code_challenge_method", "S256"),
        ("access_type", "offline"),
        ("prompt", "consent select_account"),
    ]);
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|_| "Cannot open Google sign-in.")?;
    let code = tauri::async_runtime::spawn_blocking(move || -> Result<String> {
        use std::io::Write;
        listener.set_nonblocking(true).map_err(|_| NET)?;
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(240) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(120));
                continue;
            };
            let Some(code) = browser_reply(&stream, &state) else {
                continue;
            };
            let _ = stream.write_all(
                concat!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n",
                    "Cache-Control: no-store\r\nConnection: close\r\n\r\n",
                    "Return to Dot chats to check the connection. You can close this tab."
                )
                .as_bytes(),
            );
            if code.is_empty() {
                return Err("Sign-in canceled.".into());
            }
            return Ok(code);
        }
        Err("Google sign-in timed out. Try again.".into())
    })
    .await
    .map_err(|_| NET)??;
    let result = data(
        c.post(TOKEN)
            .form(&[
                ("client_id", &*a.client_id),
                ("client_secret", &*a.client_secret),
                ("redirect_uri", &*redirect),
                ("grant_type", "authorization_code"),
                ("code", &*code),
                ("code_verifier", &*verifier),
            ])
            .send()
            .await
            .map_err(|_| NET)?,
    )
    .await?;
    let scopes = field(&result, "scope")?;
    if !SCOPE
        .split_whitespace()
        .all(|s| scopes.split_whitespace().any(|v| v == s))
    {
        return Err("Both Gmail permissions are needed to send and display replies.".into());
    }
    let profile = data(
        c.get(format!("{API}/profile"))
            .bearer_auth(field(&result, "access_token")?)
            .send()
            .await
            .map_err(|_| NET)?,
    )
    .await?;
    if !field(&profile, "emailAddress")?.eq_ignore_ascii_case(owner) {
        return Err(
            "Wrong Gmail account. Sign in with the exact address that owns this Dot.".into(),
        );
    }
    a.refresh = field(&result, "refresh_token")?;
    Ok(a)
}

fn header<'a>(m: &'a Value, key: &str) -> Option<&'a str> {
    let mut vals = m["payload"]["headers"].as_array()?.iter().filter(|h| {
        h["name"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(key))
    });
    let first = vals.next()?["value"].as_str()?;
    if vals.next().is_some() {
        None
    } else {
        Some(first.trim())
    }
}
fn mailbox(s: &str, expected: &str) -> bool {
    if s.contains([',', ';', '\r', '\n']) || s.matches('@').count() != 1 {
        return false;
    }
    let mail = if let Some((_, right)) = s.rsplit_once('<') {
        right.strip_suffix('>').unwrap_or("")
    } else {
        s
    };
    mail.eq_ignore_ascii_case(expected)
}
fn trusted(m: &Value, dot: &str, owner: &str) -> bool {
    if !mailbox(header(m, "From").unwrap_or(""), dot)
        || !mailbox(header(m, "To").unwrap_or(""), owner)
    {
        return false;
    }
    let Some(headers) = m["payload"]["headers"].as_array() else {
        return false;
    };
    if headers.iter().any(|h| {
        h["name"].as_str().is_some_and(|n| {
            ["Cc", "Bcc", "Resent-From", "List-Id"]
                .iter()
                .any(|k| n.eq_ignore_ascii_case(k))
        })
    }) {
        return false;
    }
    let Some(s) = header(m, "Authentication-Results") else {
        return false;
    };
    let s = s.to_ascii_lowercase();
    let mut parts = s.split(';');
    parts.next().is_some_and(|p| p.trim() == "mx.google.com")
        && parts.any(|part| {
            let words: Vec<_> = part.split_whitespace().collect();
            words.first() == Some(&"dmarc=pass") && words.contains(&"header.from=dotmail.com")
        })
}
fn plain(p: &Value, depth: usize) -> Option<String> {
    if depth > 10 || p["filename"].as_str().is_some_and(|s| !s.is_empty()) {
        return None;
    }
    match p["mimeType"].as_str()? {
        "text/plain" => {
            let encoded = p["body"]["data"].as_str()?.trim_end_matches('=');
            let text = String::from_utf8(URL_SAFE_NO_PAD.decode(encoded).ok()?).ok()?;
            let text: String = text
                .chars()
                .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
                .take(32001)
                .collect();
            if text.chars().count() > 32000 {
                return Some(format!(
                    "{}\n[Truncated. See Gmail for the full message.]",
                    text.chars().take(32000).collect::<String>()
                ));
            }
            Some(text.trim().to_owned()).filter(|s| !s.is_empty())
        }
        "multipart/alternative" | "multipart/mixed" | "multipart/related" => p["parts"]
            .as_array()?
            .iter()
            .find_map(|x| plain(x, depth + 1)),
        _ => None,
    }
}
fn subject(id: &str) -> String {
    format!("Dot conversation {id}")
}
fn parent_id(s: &str) -> bool {
    s.len() < 400
        && s.starts_with('<')
        && s.ends_with('>')
        && s.contains('@')
        && s.bytes().all(|c| c.is_ascii_graphic())
        && !s[1..s.len() - 1].contains(['<', '>'])
}
#[cfg(test)]
fn wire(owner: &str, dot: &str, id: &str, body: &str, parent: Option<&str>) -> Result<String> {
    wire_subject(owner, dot, id, body, parent, None)
}
fn wire_subject(owner: &str, dot: &str, id: &str, body: &str, parent: Option<&str>, original: Option<&str>) -> Result<String> {
    addresses(dot, owner)?;
    if !safe_id(id) || body.trim().is_empty() || body.chars().count() > MAX {
        return Err("Enter a message up to 12,000 characters.".into());
    }
    let title = match original {
        Some(s) if parent.is_some() => history::wire_title(s)?,
        Some(_) => return Err("Missing reply reference.".into()),
        None => subject(id),
    };
    let reply = match parent {
        None => String::new(),
        Some(s) if parent_id(s) => format!("In-Reply-To: {s}\r\nReferences: {s}\r\n"),
        _ => return Err("No valid reply reference. Check Gmail.".into()),
    };
    let encoded = STANDARD.encode(body.as_bytes());
    let lines = encoded
        .as_bytes()
        .chunks(76)
        .map(|b| std::str::from_utf8(b).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\r\n");
    Ok(URL_SAFE_NO_PAD.encode(format!("From: {owner}\r\nTo: {dot}\r\nSubject: {}\r\n{reply}MIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{lines}\r\n",title)))
}

fn ingest(view: &mut Mailbox, m: &Value) -> bool {
    let (Ok(id), Ok(remote)) = (field(m, "id"), field(m, "threadId")) else {
        return false;
    };
    let mine = history::sent(m, view);
    if !safe_id(&id) || !safe_id(&remote) || !(mine || trusted(m, &view.dot, &view.owner)) {
        return false;
    }
    let Some(t) = view.threads.iter_mut().find(|t| t.remote == remote) else {
        return false;
    };
    if t.messages.iter().any(|x| x.id == id) {
        return false;
    }
    let sub = header(m, "Subject").unwrap_or("").trim();
    let title = t.original_subject.clone().unwrap_or_else(|| subject(&t.id));
    if (mine && t.original_subject.is_none()) || !history::matches_title(sub, &title) {
        return false;
    }
    let at = m["internalDate"]
        .as_str()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(now);
    let body = plain(&m["payload"], 0).unwrap_or_else(|| {
        "This reply has no readable plain text. Open Gmail to review it.".to_owned()
    });
    let msg = Message {
        id,
        body,
        at,
        mine,
        uncertain: false,
    };
    let pos = t.messages.partition_point(|x| x.at <= at);
    t.messages.insert(pos, msg);
    if !mine { t.unread = true; }
    true
}
async fn read_message(c: &Client, token: &str, id: &str, format: &str) -> Result<Value> {
    if !safe_id(id) {
        return Err("Invalid Gmail ID.".into());
    }
    data(
        c.get(format!("{API}/messages/{id}"))
            .query(&[("format", format)])
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| NET)?,
    )
    .await
}
async fn sync(c: &Client, token: &str, v: &mut Mailbox) -> Result<bool> {
    let Some(start) = v
        .threads
        .iter()
        .filter_map(|t| t.messages.first().map(|m| m.at))
        .min()
    else {
        return Ok(false);
    };
    let mut changed = false;
    let query = format!(
        "{{from:{} to:{}}} after:{}",
        v.dot, v.dot,
        (start / 1000).saturating_sub(86400)
    );
    let mut page = String::new();
    // Fetch bodies only when the account and a previously sent Gmail thread match.
    for _ in 0..5 {
        let mut req = c
            .get(format!("{API}/messages"))
            .query(&[("q", &*query), ("maxResults", "100")]);
        if !page.is_empty() {
            req = req.query(&[("pageToken", &page)])
        }
        let list = data(req.bearer_auth(token).send().await.map_err(|_| NET)?).await?;
        for item in list["messages"].as_array().into_iter().flatten() {
            let id = field(item, "id")?;
            let remote = field(item, "threadId")?;
            if !v
                .threads
                .iter()
                .any(|t| t.remote == remote && !t.messages.iter().any(|m| m.id == id))
            {
                continue;
            }
            let msg = read_message(c, token, &id, "full").await?;
            if msg["id"] == id && msg["threadId"] == remote {
                if !["DRAFT", "SPAM", "TRASH"].iter().any(|tag| history::label(&msg, tag)) {
                    changed |= ingest(v, &msg)
                }
            }
        }
        let Some(next) = list["nextPageToken"].as_str() else {
            break;
        };
        page = next.to_owned();
    }
    Ok(changed)
}
fn pending(v: &mut Mailbox, id: &str, body: &str, expected: &str, request: &str) -> Result<usize> {
    if !safe_id(request)
        || request.len() < 16
        || v.threads
            .iter()
            .any(|t| t.id == request || t.messages.iter().any(|m| m.id == request))
    {
        return Err("Request already submitted or invalid.".into());
    }
    let idx = if id.is_empty() {
        if !expected.is_empty() {
            return Err("Unexpected thread reference.".into());
        }
        v.threads.push(Thread {
            id: request.to_owned(),
            title: body
                .lines()
                .next()
                .unwrap_or("New task")
                .chars()
                .take(54)
                .collect(),
            ..Default::default()
        });
        v.threads.len() - 1
    } else {
        let idx = v
            .threads
            .iter()
            .position(|t| t.id == id)
            .ok_or("Chat not found.")?;
        let t = &v.threads[idx];
        if t.messages.iter().any(|m| m.uncertain) {
            return Err(UNKNOWN.into());
        }
        if t.messages.last().map(|m| m.id.as_str()) != Some(expected) {
            return Err(
                "This chat changed. Refresh and review the last message before sending.".into(),
            );
        }
        idx
    };
    v.threads[idx].messages.push(Message {
        id: request.to_owned(),
        body: body.to_owned(),
        at: now(),
        mine: true,
        uncertain: true,
    });
    v.threads[idx].unread = false;
    Ok(idx)
}
fn set_origin(t: &mut Thread, new_thread: bool, origin: Option<String>) -> Result<()> {
    if let Some(id) = origin {
        if !new_thread
            || t.origin.is_some()
            || id.trim().is_empty()
            || id.len() > 200
            || id.chars().any(char::is_control)
        {
            return Err("Invalid research source chat.".into());
        }
        t.origin = Some(id);
    }
    Ok(())
}

async fn send(
    c: &Client,
    token: &str,
    path: &Path,
    v: &mut Vault,
    id: String,
    body: String,
    expected: String,
    request: String,
    origin: Option<String>,
) -> Result<()> {
    let body = body.trim();
    if body.is_empty() || body.chars().count() > MAX {
        return Err("Use 1 to 12,000 characters.".into());
    }
    let i = pending(&mut v.view, &id, body, &expected, &request)?;
    set_origin(&mut v.view.threads[i], id.is_empty(), origin)?;
    let t = &v.view.threads[i];
    let mut mail = json!({});
    let parent = if !id.is_empty() {
        let m = if t.original_subject.is_some() {
            history::reply(c, token, &v.view, t, &expected).await?
        } else {
            read_message(c, token, &expected, "metadata").await?
        };
        if m["threadId"] != t.remote || m["id"] != expected {
            return Err("Reply target changed. Check Gmail.".into());
        }
        mail["threadId"] = json!(t.remote);
        Some(
            header(&m, "Message-ID")
                .ok_or("Gmail has no message reference yet.")?
                .to_owned(),
        )
    } else {
        None
    };
    mail["raw"] = json!(wire_subject(
        &v.view.owner,
        &v.view.dot,
        &t.id,
        body,
        parent.as_deref(),
        t.original_subject.as_deref()
    )?);
    // Persist before submitting. If the connection drops, the record blocks a duplicate send.
    save(path, v)?;
    let r = c
        .post(format!("{API}/messages/send"))
        .bearer_auth(token)
        .json(&mail)
        .send()
        .await
        .map_err(|_| UNKNOWN)?;
    if r.status().is_client_error() && r.status().as_u16() != 408 {
        let error = data(r).await.err().unwrap_or_else(|| NET.into());
        if id.is_empty() {
            v.view.threads.pop();
        } else {
            v.view.threads[i].messages.pop();
        }
        save(path, v).map_err(|_| UNKNOWN)?;
        return Err(error);
    }
    let result = data(r).await.map_err(|_| UNKNOWN)?;
    let remote = field(&result, "threadId").map_err(|_| UNKNOWN)?;
    let mid = field(&result, "id").map_err(|_| UNKNOWN)?;
    let t = &mut v.view.threads[i];
    if !safe_id(&mid) || !safe_id(&remote) || (!t.remote.is_empty() && t.remote != remote) {
        return Err(UNKNOWN.into());
    }
    t.remote = remote;
    let msg = t.messages.last_mut().ok_or(UNKNOWN)?;
    msg.id = mid;
    msg.uncertain = false;
    save(path, v).map_err(|_| UNKNOWN.to_owned())
}

#[tauri::command]
pub async fn dot_mail(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    slot: u8,
    op: Action,
) -> Result<Mailbox> {
    if window.label() != "main" {
        return Err("Open Dot chats in the main window.".into());
    }
    if !matches!(slot, 1 | 2) {
        return Err("Choose a Dot profile.".into());
    }
    let path = app
        .path()
        .app_local_data_dir()
        .map_err(|_| "No local app data directory.")?
        .join("dot-mail")
        .join(format!("{slot}.bin"));
    let _guard = LOCKS[slot as usize - 1].lock().await;
    let mut v = load(&path)?;
    // Only reuse the desktop application's public configuration, never calendar grants.
    let client_path = app
        .path()
        .app_data_dir()
        .ok()
        .map(|root| root.join("calendar").join("google-client.json"))
        .filter(|file| file.is_file());
    v.view.client_available = client_path.is_some();
    match op {
        Action::Read => {}
        Action::Link { id, local } => {
            if local.is_empty() || local.len() > 200 || local.chars().any(char::is_control) {
                return Err("Invalid local chat ID.".into());
            }
            let t = v
                .view
                .threads
                .iter_mut()
                .find(|t| t.id == id)
                .ok_or("Chat not found.")?;
            t.local = Some(local);
            save(&path, &v)?
        }
        Action::Seen { id } => {
            if let Some(t) = v.view.threads.iter_mut().find(|t| t.id == id && t.unread) {
                t.unread = false;
                save(&path, &v)?
            }
        }
        Action::Pause => {
            v.view.enabled = false;
            save(&path, &v)?
        }
        Action::Resume => {
            if v.auth.is_none() {
                return Err("Connect Gmail first.".into());
            }
            v.view.enabled = true;
            save(&path, &v)?
        }
        Action::Connect {
            owner,
            dot,
            configured,
        } => {
            if !cfg!(windows) {
                return Err("Dot mail requires Windows secure storage.".into());
            }
            let owner = owner.trim().to_ascii_lowercase();
            let dot = dot.trim().to_ascii_lowercase();
            addresses(&dot, &owner)?;
            if !v.view.threads.is_empty() && (v.view.dot != dot || v.view.owner != owner) {
                return Err("This profile is bound to another address. Existing chats cannot be reassigned.".into());
            }
            let prior = if v.view.owner == owner && v.view.dot == dot {
                v.auth.as_ref()
            } else {
                None
            };
            v.auth = Some(
                authorize(
                    &app,
                    &http()?,
                    &owner,
                    prior,
                    if configured { client_path } else { None },
                )
                .await?,
            );
            v.view.owner = owner;
            v.view.dot = dot;
            v.view.enabled = true;
            save(&path, &v)?
        }
        action => {
            if !v.view.enabled {
                return Err("Connect or resume this Dot mailbox first.".into());
            }
            if matches!(action, Action::Sync) && v.view.threads.is_empty() {
                return Ok(v.view);
            }
            let c = http()?;
            let token = access(&c, v.auth.as_ref().ok_or("Reconnect this mailbox.")?).await?;
            match action {
                Action::Discover { page } => {
                    history::check_owner(&c, &token, &v.view).await?;
                    history::discover(&c, &token, &mut v.view, page).await?;
                }
                Action::Import { remote, revision } => {
                    history::check_owner(&c, &token, &v.view).await?;
                    history::import(&c, &token, &mut v.view, remote, revision).await?;
                    save(&path, &v)?;
                }
                Action::Sync => {
                    if sync(&c, &token, &mut v.view).await? {
                        save(&path, &v)?
                    }
                }
                Action::Send {
                    id,
                    body,
                    expected,
                    request,
                    origin,
                } => {
                    history::check_owner(&c, &token, &v.view).await?;
                    send(
                        &c, &token, &path, &mut v, id, body, expected, request, origin,
                    )
                    .await?
                }
                _ => unreachable!(),
            }
        }
    }
    Ok(v.view)
}

#[cfg(test)]
mod tests {
    use super::*;
    const DOT: &str = "sample@example.com";
    const OWNER: &str = "person@example.org";
    const KEY: &str = "test-thread-000001";
    fn empty() -> Mailbox {
        Mailbox {
            owner: OWNER.into(),
            dot: DOT.into(),
            enabled: true,
            ..Default::default()
        }
    }
    fn mailbox_fixture() -> Mailbox {
        let mut v = empty();
        let i = pending(&mut v, "", "One", "", "test-thread-000001").unwrap();
        let t = &mut v.threads[i];
        t.remote = "gmail-thread".into();
        t.messages[0].uncertain = false;
        t.messages[0].at = 3;
        v
    }
    fn reply() -> Value {
        json!({"id":"reply","threadId":"gmail-thread","internalDate":"42","payload":{"mimeType":"multipart/alternative",
 "headers":[{"name":"From","value":format!("Sample <{DOT}>")},{"name":"To","value":OWNER},{"name":"Authentication-Results","value":"mx.google.com; dkim=pass; dmarc=pass (p=REJECT) header.from=dotmail.com"},{"name":"Subject","value":format!("Re: {}",subject(KEY))}],
 "parts":[{"mimeType":"text/html","body":{"data":"AAAA"}},{"mimeType":"text/plain","body":{"data":URL_SAFE_NO_PAD.encode("Email only. <img>")}}]}})
    }
    #[test]
    fn research_origin_is_local_durable_and_cannot_be_reassigned() {
        let mut t: Thread =
            serde_json::from_value(serde_json::to_value(&mailbox_fixture().threads[0]).unwrap())
                .unwrap();
        assert!(t.origin.is_none());
        assert!(set_origin(&mut t, false, Some("another".into())).is_err());
        assert!(set_origin(&mut t, true, Some("bad\nid".into())).is_err());
        set_origin(&mut t, true, Some("codex:local-only".into())).unwrap();
        assert!(set_origin(&mut t, true, Some("another".into())).is_err());
        set_origin(&mut t, false, None).unwrap();
        let restored: Thread = serde_json::from_slice(&serde_json::to_vec(&t).unwrap()).unwrap();
        assert_eq!(restored.origin.as_deref(), Some("codex:local-only"));
        let raw = wire(OWNER, &format!("fixture{DOT_SUFFIX}"), KEY, "public", None).unwrap();
        assert!(!String::from_utf8(URL_SAFE_NO_PAD.decode(raw).unwrap())
            .unwrap()
            .contains("local-only"));
    }
    #[test]
    fn wire_has_only_one_recipient_and_an_encoded_body() {
        let recipient = format!("fixture{DOT_SUFFIX}");
        let raw = wire(
            OWNER,
            &recipient,
            KEY,
            "hello\r\nBcc: other@example.org",
            Some("<parent@example.org>"),
        )
        .unwrap();
        let decoded = String::from_utf8(URL_SAFE_NO_PAD.decode(raw).unwrap()).unwrap();
        assert!(decoded.contains(&format!("\r\nTo: {recipient}\r\n")));
        assert!(decoded
            .contains("In-Reply-To: <parent@example.org>\r\nReferences: <parent@example.org>"));
        assert!(!decoded.contains("Bcc:"));
        for invalid in [
            "evil@example.org",
            &format!("a..b{DOT_SUFFIX}"),
            &format!("test{DOT_SUFFIX}\r\nTo: another{DOT_SUFFIX}"),
            "@dotmail.com",
        ] {
            assert!(addresses(invalid, OWNER).is_err())
        }
        assert!(wire(OWNER, &recipient, "bad\n", "hi", None).is_err());
        assert!(wire(OWNER, &recipient, KEY, "hi", Some("<x@y>\r\nCc: x")).is_err());
        assert!(addresses(&recipient, "other@example.org\r\n").is_err())
    }
    #[test]
    fn callback_waits_for_browser_after_windows_accept() {
        use std::io::Write;
        use std::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (socket, _) = listener.accept().unwrap();
        socket.set_nonblocking(true).unwrap();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            client
                .write_all(b"GET /?code=fixture&state=local HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .unwrap();
        });
        assert_eq!(browser_reply(&socket, "local").as_deref(), Some("fixture"));
        writer.join().unwrap();
    }
    #[test]
    fn callback_checks_origin_path_and_state() {
        assert_eq!(
            callback("/?code=hello%20world&state=abc", "abc").as_deref(),
            Some("hello world")
        );
        for path in [
            "/?code=ok",
            "/?state=bad&code=ok",
            "/?state=abc&state=abc&code=ok",
            "/other?state=abc&code=ok",
        ] {
            assert!(callback(path, "abc").is_none())
        }
    }
    #[test]
    fn authenticated_plain_reply_is_deduplicated_and_not_executed() {
        let mut v = mailbox_fixture();
        let msg = reply();
        assert!(ingest(&mut v, &msg));
        assert!(!ingest(&mut v, &msg));
        let t = &v.threads[0];
        assert!(t.unread);
        assert_eq!(t.messages.len(), 2);
        assert_eq!(t.messages[1].body, "Email only. <img>");
        assert!(!t.messages[1].mine);
        assert!(t.local.is_none());
        assert!(pending(&mut v, KEY, "follow up", KEY, "test-request-0002").is_err());
        assert!(pending(&mut v, KEY, "follow up", "reply", "test-request-0002").is_ok())
    }
    #[test]
    fn wrong_slot_forged_sender_and_thread_collisions_fail_closed() {
        let mut v = mailbox_fixture();
        let mut other = reply();
        other["threadId"] = json!("other");
        assert!(!ingest(&mut v, &other));
        for (idx, bad) in [
            (0, "sample@example.com <other@example.org>"),
            (1, "other@example.org"),
            (2, "mx.google.com; dmarc=fail header.from=dotmail.com"),
            (2, "mx.google.com; dmarc=pass header.from=dotmail.com.evil"),
            (2, "elsewhere; dmarc=pass header.from=dotmail.com"),
            (3, "Re: unrelated"),
        ] {
            let mut m = reply();
            m["payload"]["headers"][idx]["value"] = json!(bad);
            assert!(!ingest(&mut v, &m));
        }
        for key in ["Cc", "From", "Bcc", "Authentication-Results"] {
            let mut m = reply();
            m["payload"]["headers"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name":key,"value":"other"}));
            assert!(!ingest(&mut v, &m));
        }
        assert_eq!(v.threads[0].messages.len(), 1);
    }
    #[test]
    fn restart_after_unconfirmed_submission_never_replays() {
        let mut state = Vault {
            view: empty(),
            auth: Some(Auth {
                refresh: "synthetic-auth-value".into(),
                ..Default::default()
            }),
        };
        pending(&mut state.view, "", "Hello", "", KEY).unwrap();
        let bytes = serde_json::to_vec(&state).unwrap();
        let mut restored: Vault = serde_json::from_slice(&bytes).unwrap();
        assert!(pending(&mut restored.view, KEY, "again", KEY, "test-request-0002").is_err());
        assert!(pending(&mut restored.view, "", "again", "", KEY).is_err());
        assert!(!serde_json::to_string(&restored.view)
            .unwrap()
            .contains("synthetic-auth-value"));
        assert!(serde_json::from_value::<Action>(json!({"action":"send","body":"text","to":"other@example.org","expected":"","id":"","request":KEY})).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn secrets_roundtrip_through_windows_storage_in_memory() {
        let fixture = b"example-only";
        let encrypted = protect(fixture, true).unwrap();
        assert_ne!(encrypted, fixture);
        assert_eq!(protect(&encrypted, false).unwrap(), fixture);
    }
    #[test]
    fn continuity_guidance_preserves_approval_rules() {
        assert!(crate::dots::CONTINUE_WORK.contains("standing approval"));
        assert!(crate::dots::CONTINUE_WORK.contains("verifying the result"));
    }
}
