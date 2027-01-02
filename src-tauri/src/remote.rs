//! Hangar Remote: a phone page for Hangar on the home network (port 3622). Off until switched
//! on in Settings. A phone pairs once with a six-digit code Hangar shows and gets its own
//! token; remote.json keeps only the token's hash, so a device can be removed on its own.
//! Every API call needs the token, and only loopback and private-network addresses get an
//! answer at all. The page drives the same Rust the desktop window calls: Claude chats,
//! tool start and stop, and the meters. Home network only: there is no internet relay.

use crate::toolproxy::ToolPath;
use crate::{chat_colors, chat_names, chat_projects, chat_thumbs, chats, inbox, levels, lock, notices, programs, push, registry, roles, sessions, sound, system, toolproxy, tools, uploads, usage};
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path as UrlPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Extension, Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::Manager;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const PORT: u16 = 3622;
const PAIR_MINUTES: u64 = 10;
const PAIR_TRIES: u32 = 5;
/// A paired phone that hasn't called Hangar for this long has to pair again.
const DEVICE_IDLE_DAYS: i64 = 30;
const OLLAMA: &str = "http://127.0.0.1:11434";

const PAGE: &str = include_str!("../remote/index.html");
const MANIFEST: &str = include_str!("../remote/manifest.webmanifest");
const ICON: &[u8] = include_bytes!("../icons/128x128@2x.png");

/// The phone page with its version stamped in, and that version (a hash of the page). The page compares
/// it with `page` in /api/overview and reloads itself when Hangar has a newer one: a Home Screen app
/// resumed from the background otherwise keeps running the page it loaded before an update.
fn page_build() -> &'static (String, String) {
    static BUILD: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    BUILD.get_or_init(|| {
        let core = include_str!("../../packages/core/composer.mjs").replacen("export function", "function", 1);
        let duet = include_str!("../../packages/core/duet.mjs").replacen("export function", "function", 1);
        let html = PAGE.replace("/* composer core */", &core).replace("/* duet core */", &duet);
        let version = hash(&html)[..12].to_string();
        (html.replace("__HANGAR_PAGE_VERSION__", &version), version)
    })
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
struct Device {
    id: String,
    name: String,
    /// sha256 of the token, hex.
    hash: String,
    created: i64,
    last_seen: i64,
    #[serde(default)]
    last_ip: String,
    /// It may look but not change anything (see `view_only_may`).
    #[serde(default)]
    view_only: bool,
    /// Alerts are on for this phone. Goes with the device when it is unpaired.
    #[serde(default)]
    alerts: Option<Alerts>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Alerts {
    sub: push::Subscription,
    /// Name the chat in the alert.
    names: bool,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
struct Config {
    enabled: bool,
    #[serde(default)]
    devices: Vec<Device>,
    /// Away from home: phones also reach Hangar over the phone link (crew::phone).
    #[serde(default)]
    away: bool,
    /// The key alerts are signed with (push.rs), made when the first phone turns them on.
    #[serde(default)]
    push_key: String,
}

/// The phone link's page, hosted with Hangar's public code. A fork can point HANGAR_PHONE_PAGE at its own copy.
const PHONE_PAGE: &str = "https://sscanine.github.io/hangar/phone/";

fn phone_page() -> String {
    std::env::var("HANGAR_PHONE_PAGE").ok().filter(|u| u.starts_with("https://")).unwrap_or_else(|| PHONE_PAGE.to_string())
}

/// The name a phone shows for this PC.
fn pc_name() -> String {
    std::env::var("COMPUTERNAME").ok().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "Hangar".into())
}

struct Pairing {
    code: String,
    until: Instant,
    expires_ms: i64,
    fails: u32,
}

/// What the server and the Settings card share.
pub struct Ctx {
    /// Hangar's app data folder (remote.json, inbox.jsonl, claude-usage.json, logs).
    dir: PathBuf,
    pair: Mutex<Option<Pairing>>,
    /// Serializes remote.json read-modify-write.
    file: Mutex<()>,
    /// remote.json as it was last read, for when it can't be read any more.
    last: Mutex<Option<Config>>,
    /// Registry file to read instead of the default (tests point this at their own file).
    registry: Option<PathBuf>,
    /// Cookie sessions for `/t/` tool pages (memory only).
    tools: toolproxy::ToolSessions,
}

impl Ctx {
    pub fn new(dir: PathBuf) -> Arc<Ctx> {
        Arc::new(Ctx { dir, pair: Mutex::new(None), file: Mutex::new(()), last: Mutex::new(None), registry: None, tools: toolproxy::ToolSessions::new() })
    }

    #[cfg(test)]
    pub(crate) fn with_registry(dir: PathBuf, registry: PathBuf) -> Arc<Ctx> {
        Arc::new(Ctx { dir, pair: Mutex::new(None), file: Mutex::new(()), last: Mutex::new(None), registry: Some(registry), tools: toolproxy::ToolSessions::new() })
    }

    fn registry(&self) -> Result<registry::Registry, String> {
        match &self.registry {
            Some(p) => registry::load_from(p),
            None => registry::load(),
        }
    }

    fn path(&self) -> PathBuf {
        self.dir.join("remote.json")
    }

    /// What remote.json says: nothing yet when there is no such file, an error when there is one
    /// that can't be read or understood.
    fn read(&self) -> Result<Config, String> {
        // Held from the read to the note, so an older version never replaces a newer one in `last`.
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let mut tries = 0;
        let bytes = loop {
            match std::fs::read(self.path()) {
                Ok(b) => break b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(last.insert(Config::default()).clone()),
                // Held by a backup or a virus scanner for a moment.
                Err(_) if tries < 5 => tries += 1,
                Err(e) => return Err(format!("Couldn't read the phone settings (remote.json): {e}")),
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let c: Config = serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes))
            .map_err(|e| format!("The phone settings are damaged ({e}). To start over, rename remote.json in Hangar's data folder; each phone then pairs again."))?;
        *last = Some(c.clone());
        Ok(c)
    }

    /// The settings to go by. While the file can't be read, the ones it held last: a locked file
    /// must not sign every phone out.
    fn load(&self) -> Config {
        self.read().unwrap_or_else(|_| self.last.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default())
    }

    /// Read-modify-write of remote.json. The new file is written aside and renamed over the old
    /// one, so a `load()` running at the same time (a burst of proxied requests) never sees half a
    /// file. Changes nothing when the file can't be read: saving would unpair every phone.
    fn edit<T>(&self, f: impl FnOnce(&mut Config) -> T) -> Result<T, String> {
        let _g = self.file.lock().unwrap_or_else(|e| e.into_inner());
        let mut c = self.read()?;
        let out = f(&mut c);
        let _ = std::fs::create_dir_all(&self.dir);
        let tmp = self.dir.join("remote.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&c).unwrap_or_default()).map_err(|e| e.to_string())?;
        // Nobody reads between the rename and the note: a phone unpaired here must not get back in
        // on the old copy when the file is locked right after.
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let mut tries = 0;
        // A reader holding the file open can make the replace fail for a moment on Windows.
        while let Err(e) = std::fs::rename(&tmp, self.path()) {
            tries += 1;
            if tries >= 5 {
                let _ = std::fs::remove_file(&tmp);
                return Err(e.to_string());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        *last = Some(c);
        Ok(out)
    }

    /// The paired device a token belongs to and whether it is view only; notes when and from where it
    /// was last seen.
    fn device_for(&self, token: &str, seen_from: &str) -> Option<(String, bool)> {
        let hash = hash(token);
        let c = self.load();
        let d = c.devices.iter().find(|d| d.hash == hash)?;
        let now = now_ms();
        // A phone not used for DEVICE_IDLE_DAYS is unpaired: a lost or forgotten phone's token stops working.
        if now - d.last_seen.max(d.created) > DEVICE_IDLE_DAYS * 86_400_000 {
            let id = d.id.clone();
            let _ = self.edit(|c| c.devices.retain(|d| d.hash != hash));
            self.tools.drop_device(&id);
            return None;
        }
        if now - d.last_seen > 60_000 || d.last_ip != seen_from {
            let _ = self.edit(|c| {
                if let Some(d) = c.devices.iter_mut().find(|d| d.hash == hash) {
                    d.last_seen = now;
                    d.last_ip = seen_from.to_string();
                }
            });
        }
        Some((d.id.clone(), d.view_only))
    }

    /// Still paired, and not view only.
    fn in_control(&self, device: &str) -> bool {
        self.load().devices.iter().any(|d| d.id == device && !d.view_only)
    }

    fn logs(&self) -> PathBuf {
        self.dir.join("logs")
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("the OS random source failed");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn random_code() -> String {
    let mut buf = [0u8; 4];
    getrandom::fill(&mut buf).expect("the OS random source failed");
    format!("{:06}", u32::from_le_bytes(buf) % 1_000_000)
}

/// Loopback and private (home network) ranges only.
pub fn allowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_loopback() || v.is_private(),
        IpAddr::V6(v) => v.is_loopback() || v.to_ipv4_mapped().is_some_and(|m| allowed_ip(IpAddr::V4(m))),
    }
}

/// This PC's home-network IPv4 addresses, 192.168.x first (a VPN adapter's 10.x comes last).
fn lan_ips() -> Vec<String> {
    let mut c = std::process::Command::new("ipconfig");
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    let text = c.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    lan_ips_in(&text)
}

fn lan_ips_in(ipconfig: &str) -> Vec<String> {
    let mut ips: Vec<std::net::Ipv4Addr> = ipconfig
        .lines()
        .filter(|l| l.contains("IPv4"))
        .filter_map(|l| l.rsplit(':').next()?.trim().trim_end_matches("(Preferred)").trim().parse().ok())
        .filter(|ip: &std::net::Ipv4Addr| ip.is_private())
        .collect();
    ips.sort_by_key(|ip| match ip.octets()[0] {
        192 => 0,
        172 => 1,
        _ => 2,
    });
    ips.dedup();
    ips.into_iter().map(|ip| ip.to_string()).collect()
}

// ---------- Errors ----------

#[derive(Debug)]
struct ApiErr(StatusCode, String);

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<String> for ApiErr {
    fn from(s: String) -> Self {
        ApiErr(StatusCode::INTERNAL_SERVER_ERROR, s)
    }
}

type ApiResult = Result<Json<Value>, ApiErr>;

#[derive(Deserialize)]
struct PlanStop {
    run_id: String,
}

async fn stop_plan(Json(body): Json<PlanStop>) -> ApiResult {
    Ok(Json(json!({ "stopped": crate::planning::stop_plan(body.run_id) })))
}

async fn chat_plan(Json(request): Json<crate::planning::PlanRequest>) -> ApiResult {
    let reply = crate::planning::chat_plan(request).await?;
    Ok(Json(json!({ "reply": reply })))
}

// ---------- Notes (the notepad, see notes.rs) ----------

async fn notes_get() -> ApiResult {
    Ok(Json(json!({ "notes": crate::notes::store()?.list()? })))
}

async fn note_add(Json(f): Json<crate::notes::Fields>) -> ApiResult {
    Ok(Json(to_json(crate::notes::store()?.add(f)?)))
}

async fn note_update(UrlPath(id): UrlPath<String>, Json(f): Json<crate::notes::Fields>) -> ApiResult {
    Ok(Json(to_json(crate::notes::store()?.update(&id, f)?)))
}

async fn note_action(UrlPath((id, action)): UrlPath<(String, String)>) -> ApiResult {
    let deleted = match action.as_str() {
        "delete" => true,
        "restore" => false,
        _ => return Err(ApiErr(StatusCode::NOT_FOUND, "Unknown action".into())),
    };
    Ok(Json(to_json(crate::notes::store()?.set_deleted(&id, deleted)?)))
}

fn to_json<T: Serialize>(v: T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

// ---------- Gate ----------

/// The paired device a request was authenticated as.
#[derive(Clone)]
struct DeviceId(String);

/// What a view-only phone may ask for. Everything else under /api/ and every tool page is refused, so
/// a new route is closed to it until someone puts it here. Reading only: nothing on this list may change
/// anything on the PC. (Watching the Terminal isn't on it: that attaches a console and sets its size.)
const VIEW_ONLY_READS: [&str; 11] = [
    "/api/me",
    "/api/overview",
    "/api/tools",
    "/api/chats",
    "/api/chat",
    "/api/chat/file",
    "/api/chat/thumb",
    "/api/sound",
    "/api/pc/lock",
    "/api/notes",
    "/api/duet",
];

/// Its own alerts are the one thing a view-only phone may set: they reach no further than that phone.
const VIEW_ONLY_OWN: [&str; 3] = ["/api/push", "/api/push/off", "/api/push/test"];

/// The path is compared as it came in: one written in another way is refused.
fn view_only_may(method: &Method, path: &str) -> bool {
    (matches!(*method, Method::GET | Method::HEAD) && VIEW_ONLY_READS.contains(&path)) || (*method == Method::POST && VIEW_ONLY_OWN.contains(&path))
}

fn view_only_refusal() -> Response {
    let text = "This phone is view only. To change that, open Hangar on the PC: Settings > Phone remote.";
    (StatusCode::FORBIDDEN, Json(json!({ "error": text, "view_only": true }))).into_response()
}

fn bearer(headers: &HeaderMap) -> String {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("")
        .trim()
        .to_string()
}

/// A 401 makes the phone forget its pairing, so not while Hangar can't tell who is paired.
fn not_paired(ctx: &Ctx) -> Response {
    match ctx.read() {
        Ok(_) => ApiErr(StatusCode::UNAUTHORIZED, "This phone isn't paired with Hangar.".into()),
        Err(e) => ApiErr(StatusCode::SERVICE_UNAVAILABLE, e),
    }
    .into_response()
}

async fn gate(State(ctx): State<Arc<Ctx>>, ConnectInfo(addr): ConnectInfo<SocketAddr>, mut req: Request, next: Next) -> Response {
    let ip = addr.ip();
    if !allowed_ip(ip) {
        return StatusCode::FORBIDDEN.into_response();
    }
    // Requests from the phone link come from this PC itself, marked by the link.
    let seen_from = if ip.is_loopback() && req.headers().contains_key(crew::phone::VIA_HEADER) { "away".to_string() } else { ip.to_string() };
    let path = req.uri().path().to_string();
    // A `/t/` request let in by its `hangar_tool` cookie: (value, the session's time left).
    let mut cookie_auth: Option<(String, Duration)> = None;
    if path.starts_with("/api/") && path != "/api/pair" {
        // The cookie never counts here: only a Bearer token opens the API.
        let token = bearer(req.headers());
        match (!token.is_empty()).then(|| ctx.device_for(&token, &seen_from)).flatten() {
            Some((_, true)) if !view_only_may(req.method(), &path) => return view_only_refusal(),
            Some((id, _)) => {
                req.extensions_mut().insert(DeviceId(id));
            }
            None => return not_paired(&ctx),
        }
    } else if path.starts_with("/t/") {
        let token = bearer(req.headers());
        let by_bearer = (!token.is_empty()).then(|| ctx.device_for(&token, &seen_from)).flatten();
        let id = match by_bearer {
            Some(id) => Some(id),
            None => toolproxy::cookie_value(req.headers(), toolproxy::TOOL_COOKIE).and_then(|c| {
                let (dev, left) = ctx.tools.check(&c, Instant::now())?;
                // The device must still be paired; an unpaired phone's cookie is dead.
                let view_only = ctx.load().devices.iter().find(|d| d.id == dev)?.view_only;
                cookie_auth = Some((c, left));
                Some((dev, view_only))
            }),
        };
        match id {
            // A tool's page can change whatever the tool can, and opening it may start the tool.
            Some((_, true)) => return view_only_refusal(),
            Some((id, _)) => {
                req.extensions_mut().insert(DeviceId(id));
            }
            None => {
                if toolproxy::is_navigation(req.method(), req.headers()) {
                    return open_redirect(&req);
                }
                return not_paired(&ctx);
            }
        }
    }
    let mut res = next.run(req).await;
    res.headers_mut().insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    res.headers_mut().insert("x-frame-options", "DENY".parse().unwrap());
    if let Some((c, left)) = cookie_auth {
        // Every proxied response re-sends the cookie so the idle window follows use;
        // its Max-Age is what the session has left (never past the 24 h cap).
        if let Ok(v) = HeaderValue::from_str(&toolproxy::tool_cookie(&c, false, left.as_secs())) {
            res.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    res
}

/// A signed-out page load of /t/{id}/... goes to the phone page, which mints a cookie and comes back.
fn open_redirect(req: &Request) -> Response {
    let rest = req.uri().path().strip_prefix("/t/").unwrap_or("");
    let (id, tail) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let mut path = tail.to_string();
    if let Some(q) = req.uri().query() {
        path.push('?');
        path.push_str(q);
    }
    let to = format!("/#open={}&path={}", pct_encode(id), pct_encode(&path));
    (StatusCode::SEE_OTHER, [(header::LOCATION, to)]).into_response()
}

pub fn router(ctx: Arc<Ctx>) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/manifest.webmanifest", get(manifest))
        .route("/icon.png", get(icon))
        .route("/api/pair", post(pair))
        .route("/api/tool-session", post(tool_session))
        .route("/api/me", get(me))
        .route("/api/overview", get(overview))
        .route("/api/tools", get(tools_list))
        .route("/api/tools/{id}/{action}", post(tool_action))
        .route("/api/chats", get(chats_list))
        .route("/api/chat", get(chat_read))
        .route("/api/chat/send", post(chat_send))
        .route("/api/chat/plan", post(chat_plan))
        .route("/api/chat/plan/stop", post(stop_plan))
        .route("/api/codex/effort", post(chat_effort))
        .route("/api/chat/new", post(chat_new))
        .route("/api/chat/stop", post(chat_stop))
        .route("/api/chat/color", post(chat_color))
        .route("/api/chat/name", post(chat_name))
        .route("/api/chat/upload", post(chat_upload).layer(DefaultBodyLimit::max(uploads::UPLOAD_MAX)))
        .route("/api/chat/file", get(chat_file))
        .route("/api/chat/thumb", get(chat_thumb))
        .route("/api/term", get(term_stream))
        .route("/api/term/write", post(term_write))
        .route("/api/term/resize", post(term_resize))
        .route("/vendor/{file}", get(vendor))
        .route("/api/gpu/free", post(gpu_free))
        .route("/api/sound", get(sound_get))
        .route("/api/sound/media", post(sound_media))
        .route("/api/sound/mute", post(sound_mute))
        .route("/api/sound/level", post(sound_level))
        .route("/api/sound/program", post(sound_program))
        .route("/api/pc/lock", get(pc_lock_get).post(pc_lock))
        .route("/api/duet", get(duet_get))
        .route("/api/push", post(push_set))
        .route("/api/push/off", post(push_off))
        .route("/api/push/test", post(push_test))
        .route("/api/notes", get(notes_get).post(note_add))
        .route("/api/notes/{id}", post(note_update))
        .route("/api/notes/{id}/{action}", post(note_action))
        .route("/t/{*rest}", any(tool_proxy))
        .layer(middleware::from_fn_with_state(ctx.clone(), gate))
        .with_state(ctx)
}

// ---------- Page ----------

async fn page() -> Response {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], page_build().0.as_str()).into_response()
}

async fn manifest() -> Response {
    ([(header::CONTENT_TYPE, "application/manifest+json")], MANIFEST).into_response()
}

async fn icon() -> Response {
    ([(header::CONTENT_TYPE, "image/png")], ICON).into_response()
}

// xterm.js for the phone's Terminal, the same build the desktop window uses (build.rs copies it
// out of node_modules). Served by Hangar itself: no CDN. Public library code, so no token needed.
const XTERM_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/xterm.js"));
const XTERM_CSS: &str = include_str!(concat!(env!("OUT_DIR"), "/xterm.css"));
const XTERM_FIT_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/addon-fit.js"));

async fn vendor(UrlPath(file): UrlPath<String>) -> Response {
    let (kind, body) = match file.as_str() {
        "xterm.js" => ("text/javascript; charset=utf-8", XTERM_JS),
        "xterm.css" => ("text/css; charset=utf-8", XTERM_CSS),
        "addon-fit.js" => ("text/javascript; charset=utf-8", XTERM_FIT_JS),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    ([(header::CONTENT_TYPE, kind)], body).into_response()
}

// ---------- Tool sessions ----------

/// Trades the paired token for a cookie that opens `/t/` pages (a browser navigation cannot send a Bearer header).
async fn tool_session(State(ctx): State<Arc<Ctx>>, Extension(DeviceId(device)): Extension<DeviceId>) -> Response {
    let value = ctx.tools.mint(&device, Instant::now());
    let cookie = toolproxy::tool_cookie(&value, false, toolproxy::TOOL_IDLE.as_secs());
    match HeaderValue::from_str(&cookie) {
        Ok(v) => ([(header::SET_COOKIE, v)], Json(json!({ "ok": true }))).into_response(),
        Err(e) => ApiErr(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

// ---------- Pairing ----------

#[derive(Deserialize)]
struct PairBody {
    code: String,
    #[serde(default)]
    name: String,
}

async fn pair(State(ctx): State<Arc<Ctx>>, Json(b): Json<PairBody>) -> ApiResult {
    let ok = {
        let mut slot = ctx.pair.lock().unwrap_or_else(|e| e.into_inner());
        match slot.as_mut() {
            None => return Err(ApiErr(StatusCode::UNAUTHORIZED, "No pairing is open. In Hangar, open Settings > Phone remote > Pair a phone.".into())),
            Some(p) if Instant::now() > p.until => {
                *slot = None;
                return Err(ApiErr(StatusCode::UNAUTHORIZED, "That code ran out. Make a new one in Hangar.".into()));
            }
            // One code pairs one phone: a photo of the QR or a forwarded link is dead once used.
            Some(p) if p.code == b.code.trim() => {
                *slot = None;
                true
            }
            Some(p) => {
                p.fails += 1;
                if p.fails >= PAIR_TRIES {
                    *slot = None;
                    return Err(ApiErr(StatusCode::UNAUTHORIZED, "Too many wrong codes. Make a new one in Hangar.".into()));
                }
                false
            }
        }
    };
    if !ok {
        return Err(ApiErr(StatusCode::UNAUTHORIZED, "Wrong code.".into()));
    }
    let token = random_hex(32);
    let name: String = b.name.trim().chars().take(40).collect();
    let device = Device {
        id: random_hex(4),
        name: if name.is_empty() { "Phone".into() } else { name },
        hash: hash(&token),
        created: now_ms(),
        last_seen: now_ms(),
        last_ip: String::new(),
        view_only: false,
        alerts: None,
    };
    let id = device.id.clone();
    ctx.edit(|c| c.devices.push(device))?;
    Ok(Json(json!({ "token": token, "device": id })))
}

async fn me(State(ctx): State<Arc<Ctx>>, headers: HeaderMap) -> ApiResult {
    let token = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
    let h = hash(token.trim());
    let c = ctx.load();
    let d = c.devices.iter().find(|d| d.hash == h);
    Ok(Json(json!({ "device": d.map(|d| d.id.clone()), "name": d.map(|d| d.name.clone()), "view_only": d.is_some_and(|d| d.view_only) })))
}

// ---------- Overview ----------

async fn overview(State(ctx): State<Arc<Ctx>>, Extension(DeviceId(device)): Extension<DeviceId>) -> ApiResult {
    let (sys, gpu) = tokio::join!(system::sys_stats(), system::gpu_stats());
    let inbox_text = std::fs::read(ctx.dir.join("inbox.jsonl")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let mut recent = inbox::parse_lines(&inbox_text, 25);
    recent.reverse();
    // Hangar's short briefs of these replies (lib/brief.ts), when it has made them.
    let briefs: Value = std::fs::read(ctx.dir.join("cache").join("inbox-briefs.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let mut recent = to_json(recent);
    if let Some(list) = recent.as_array_mut() {
        for item in list {
            let brief = item["id"].as_str().and_then(|id| briefs.get(id)).cloned();
            if let (Some(b), Some(obj)) = (brief, item.as_object_mut()) {
                obj.insert("brief".into(), b);
            }
        }
    }
    Ok(Json(json!({
        "sys": to_json(sys),
        "gpu": gpu.ok().map(to_json),
        "usage": usage::read(&ctx.dir.join("claude-usage.json")).map(to_json),
        "inbox": recent,
        "home": chats::start_dir(),
        "open_tools": ctx.registry().ok().map(|r| open_tools(&r)).unwrap_or_default(),
        "page": page_build().1,
        "view_only": !ctx.in_control(&device),
    })))
}

// ---------- Tools ----------

/// Tools the phone lists: everything except entries marked `"phone": false`.
fn on_phone(t: &registry::Tool) -> bool {
    t.extra.get("phone").and_then(Value::as_bool) != Some(false)
}

/// Tools the phone can open as pages: `phone_open` and not hidden, in registry order.
/// They are the tiles of the phone's Apps tab; `phone_icon` and `phone_color` in the tool list are optional.
fn open_tools(reg: &registry::Registry) -> Vec<Value> {
    let list: Vec<&registry::Tool> = reg.tools.iter().filter(|t| t.phone_open && on_phone(t)).collect();
    let word = |t: &registry::Tool, k: &str| t.extra.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    list.iter()
        .map(|t| json!({ "id": t.id, "name": t.name, "description": t.description, "icon": word(t, "phone_icon"), "color": word(t, "phone_color") }))
        .collect()
}

async fn tools_list(State(ctx): State<Arc<Ctx>>) -> ApiResult {
    let reg = ctx.registry()?;
    let status = tools::status_all().await?;
    let running = |id: &str| status.iter().any(|s| s.id == id && s.running);
    let list: Vec<Value> = reg
        .tools
        .iter()
        .filter(|t| on_phone(t))
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "theme": t.theme,
                "kind": t.kind,
                "description": t.description,
                "gpu": t.gpu,
                // False also when a port-mate is not safe to stop, so the phone asks first.
                "stoppable": tools::stop_needs_yes(t, &reg.tools).is_none(),
                "notes": t.notes,
                "can_start": t.start.is_some() || t.exe.is_some(),
                "can_stop": t.port.is_some(),
                "hosted_in": t.hosted_in.as_ref().map(|h| h.tool.clone()),
                "part_of": t.part_of,
                "phone_open": t.phone_open,
                "running": running(&t.id),
            })
        })
        .collect();
    Ok(Json(json!({ "themes": to_json(&reg.themes), "tools": list })))
}

#[derive(Deserialize, Default)]
struct ToolBody {
    #[serde(default)]
    confirmed: bool,
}

async fn tool_action(State(ctx): State<Arc<Ctx>>, UrlPath((id, action)): UrlPath<(String, String)>, body: Option<Json<ToolBody>>) -> ApiResult {
    let tool = registry::find(&id)?;
    if !on_phone(&tool) {
        return Err(ApiErr(StatusCode::FORBIDDEN, format!("{} is not on the phone list", tool.name)));
    }
    match action.as_str() {
        "start" => {
            // Same as the desktop: a GPU tool first frees what Ollama holds, when that's switched on.
            if tool.gpu && tool.id != "ollama" {
                let unload = roles::roles_get().map(|r| r.config["unload_on_gpu_start"] == true).unwrap_or(false);
                if unload {
                    let _ = roles::ollama_unload(OLLAMA.into()).await;
                }
            }
            tools::start_by_id(&ctx.logs(), &id).await?;
            Ok(Json(json!({ "ok": true })))
        }
        "stop" => {
            let confirmed = body.map(|b| b.0.confirmed).unwrap_or(false);
            let n = tools::tool_stop(id, Some(confirmed)).await?;
            Ok(Json(json!({ "ok": true, "stopped": n })))
        }
        _ => Err(ApiErr(StatusCode::NOT_FOUND, "Unknown action".into())),
    }
}

// ---------- Tool pages (/t/{id}/...: the phone opening a local tool's page through Hangar) ----------

const NO_PAGE: &str = "No phone page for that tool.";

fn proxy_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(60))
            .build()
            .expect("the tool proxy's HTTP client")
    })
}

async fn send_upstream(method: &Method, url: &reqwest::Url, headers: &HeaderMap, body: &Bytes) -> reqwest::Result<reqwest::Response> {
    let mut rb = proxy_client().request(method.clone(), url.clone()).headers(headers.clone());
    if !body.is_empty() {
        rb = rb.body(body.clone());
    }
    rb.send().await
}

async fn port_open(url: &reqwest::Url) -> bool {
    let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else { return false };
    let connect = tokio::net::TcpStream::connect(format!("{host}:{port}"));
    matches!(tokio::time::timeout(Duration::from_millis(500), connect).await, Ok(Ok(_)))
}

/// Buffers a small HTML page and adds the back link. A page that turns out bigger than
/// `INJECT_MAX` goes through untouched (what was read so far, then the rest of the stream).
async fn html_with_back_link(up: reqwest::Response) -> Body {
    use futures_util::StreamExt;
    let mut stream = up.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(c) => {
                buf.extend_from_slice(&c);
                if buf.len() > toolproxy::INJECT_MAX {
                    let head = futures_util::stream::once(async move { Ok::<Bytes, reqwest::Error>(Bytes::from(buf)) });
                    return Body::from_stream(head.chain(stream));
                }
            }
            // Cut the page off rather than send half of it as if it were whole.
            Err(e) => return Body::from_stream(futures_util::stream::once(async move { Err::<Bytes, reqwest::Error>(e) })),
        }
    }
    match String::from_utf8(buf) {
        Ok(text) => Body::from(toolproxy::inject_back(&text)),
        Err(e) => Body::from(e.into_bytes()),
    }
}

/// Passes `/t/{id}/...` to a `phone_open` tool on this PC and streams its answer back.
/// The gate has already checked the token or cookie; nothing secret goes on to the tool.
async fn tool_proxy(State(ctx): State<Arc<Ctx>>, req: Request) -> Response {
    let (id, rest) = match toolproxy::split_tool_path(req.uri().path()) {
        ToolPath::Ok { id, rest } => (id, rest),
        ToolPath::NeedsSlash { id } => {
            let mut to = format!("/t/{id}/");
            if let Some(q) = req.uri().query() {
                to.push('?');
                to.push_str(q);
            }
            return (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, to)]).into_response();
        }
        ToolPath::Bad => return ApiErr(StatusCode::BAD_REQUEST, "Bad path.".into()).into_response(),
        ToolPath::NotFound => return ApiErr(StatusCode::NOT_FOUND, NO_PAGE.into()).into_response(),
    };
    let reg = match ctx.registry() {
        Ok(r) => r,
        Err(e) => return ApiErr::from(e).into_response(),
    };
    let Some(tool) = reg.tools.into_iter().find(|t| t.id == id && t.phone_open && on_phone(t)) else {
        return ApiErr(StatusCode::NOT_FOUND, NO_PAGE.into()).into_response();
    };
    let base = tool.url.clone().unwrap_or_default();
    let (Ok(target), Ok(base_url)) = (toolproxy::target_url(&base, &rest, req.uri().query()), reqwest::Url::parse(&base)) else {
        return ApiErr(StatusCode::FORBIDDEN, "That tool isn't on this PC.".into()).into_response();
    };
    let (parts, body) = req.into_parts();
    let Ok(body) = axum::body::to_bytes(body, toolproxy::BODY_MAX).await else {
        return ApiErr(StatusCode::PAYLOAD_TOO_LARGE, "That's over 25 MB.".into()).into_response();
    };
    let headers = toolproxy::forward_request_headers(&parts.headers, &id);
    let document = toolproxy::is_document_request(&parts.method, &parts.headers);
    let method = parts.method;

    let mut sent = send_upstream(&method, &target, &headers, &body).await;
    if matches!(&sent, Err(e) if e.is_connect()) && (tool.start.is_some() || tool.exe.is_some()) {
        // Not running: start it like the Tools tab would, wait up to 15 s for its port, try once more.
        if tools::start_by_id(&ctx.logs(), &tool.id).await.is_ok() {
            let until = Instant::now() + Duration::from_secs(15);
            while Instant::now() < until && !port_open(&target).await {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            sent = send_upstream(&method, &target, &headers, &body).await;
        }
    }
    let up = match sent {
        Ok(r) => r,
        Err(e) if e.is_connect() => return ApiErr(StatusCode::BAD_GATEWAY, format!("{} isn't running and didn't start.", tool.name)).into_response(),
        Err(_) => return ApiErr(StatusCode::BAD_GATEWAY, format!("{} didn't answer.", tool.name)).into_response(),
    };

    let status = up.status();
    let out_headers = toolproxy::copy_response_headers(up.headers(), &base_url, &id);
    let is_html = up
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.trim_start().to_ascii_lowercase().starts_with("text/html"));
    let injectable = document
        && is_html
        && !up.headers().contains_key(header::CONTENT_ENCODING)
        && up.content_length().is_none_or(|n| n <= toolproxy::INJECT_MAX as u64)
        && method != Method::HEAD
        && (status.is_success() || status.is_client_error() || status.is_server_error())
        && !matches!(status.as_u16(), 204 | 206);
    let body = if injectable { html_with_back_link(up).await } else { Body::from_stream(up.bytes_stream()) };
    let mut res = Response::new(body);
    *res.status_mut() = status;
    *res.headers_mut() = out_headers;
    res
}

// ---------- Chats ----------

async fn chats_list(State(ctx): State<Arc<Ctx>>) -> ApiResult {
    // Codex can be installed without Claude Code.
    let (claude, codex) = tokio::join!(chats::chats_list(true), chats::codex_chats_list());
    if let (Err(e), Err(_)) = (&claude, &codex) { return Err(ApiErr::from(e.clone())); }
    let mut rows = claude.unwrap_or_default();
    rows.extend(codex.unwrap_or_default());
    let mut list = to_json(rows);
    if let Some(items) = list.as_array_mut() {
        items.sort_by_key(|c| std::cmp::Reverse(c["updated"].as_i64().unwrap_or_default()));
    }
    Ok(Json(with_projects(with_colors(list, &ctx.dir), &ctx.dir, &chat_projects::all_projects())))
}

/// Adds each chat's project as Hangar last worked it out (name and group), and, for a chat with no
/// picture of its own, the picture of that project's folder.
fn with_projects(mut list: Value, dir: &std::path::Path, projects: &[chat_projects::Project]) -> Value {
    if projects.is_empty() {
        return list;
    }
    let thumbs = chat_thumbs::saved(dir);
    for c in list.as_array_mut().into_iter().flatten() {
        let (id, session, cwd) = (c["id"].as_str().unwrap_or("").to_string(), c["session_id"].as_str().unwrap_or("").to_string(), c["cwd"].as_str().unwrap_or("").to_string());
        let Some(p) = chat_projects::known(dir, projects, &id, &session, &cwd) else { continue };
        let own = thumbs.name_of(&id, &session, "").is_some();
        let thumb = (!own).then(|| thumbs.name_of("", "", &p.path).filter(|f| chat_thumbs::path_of(dir, f).is_some()).map(str::to_string)).flatten();
        let Some(obj) = c.as_object_mut() else { continue };
        obj.insert("project".into(), Value::String(p.name));
        obj.insert("project_group".into(), Value::String(p.group));
        if let Some(thumb) = thumb {
            obj.insert("thumb".into(), Value::String(thumb));
        }
    }
    list
}

/// Adds what Hangar itself keeps about each chat to the list: its color tag, and the name it was
/// given in Hangar (shown instead of Claude Code's name), both set in the Chats view or on a phone.
fn with_colors(mut list: Value, dir: &std::path::Path) -> Value {
    let colors = chat_colors::read(dir).unwrap_or_default();
    let names = chat_names::read(dir);
    let thumbs = chat_thumbs::saved(dir);
    if colors.is_empty() && names.is_empty() && thumbs.is_empty() {
        return list;
    }
    for c in list.as_array_mut().into_iter().flatten() {
        let (id, session) = (c["id"].as_str().unwrap_or("").to_string(), c["session_id"].as_str().unwrap_or("").to_string());
        let color = chat_colors::color_of(&colors, &id, &session).map(str::to_string);
        let name = chat_names::name_of(&names, &id, &session).map(str::to_string);
        // The picture given to the chat or its project folder in Hangar: the file's name, fetched from /api/chat/thumb.
        let thumb = thumbs.name_of(&id, &session, c["cwd"].as_str().unwrap_or("")).filter(|f| chat_thumbs::path_of(dir, f).is_some()).map(str::to_string);
        let Some(obj) = c.as_object_mut() else { continue };
        if let Some(thumb) = thumb {
            obj.insert("thumb".into(), Value::String(thumb));
        }
        if let Some(color) = color {
            obj.insert("color".into(), Value::String(color));
        }
        if let Some(name) = name {
            obj.insert("name".into(), Value::String(name));
            obj.insert("renamed".into(), Value::Bool(true));
        }
    }
    list
}

#[derive(Deserialize)]
struct NameBody {
    id: String,
    #[serde(default)]
    session_id: String,
    /// Empty gives the chat back the name Claude Code has for it.
    #[serde(default)]
    name: String,
}

async fn chat_name(State(ctx): State<Arc<Ctx>>, Json(b): Json<NameBody>) -> ApiResult {
    chat_names::set(&ctx.dir, &b.id, &b.session_id, &b.name).map_err(|e| ApiErr(StatusCode::BAD_REQUEST, e))?;
    Ok(Json(json!({ "ok": true, "name": chat_names::tidy(&b.name) })))
}

#[derive(Deserialize)]
struct ColorBody {
    id: String,
    #[serde(default)]
    session_id: String,
    /// One of Hangar's seven color ids; null or missing takes the color off.
    #[serde(default)]
    color: Option<String>,
}

async fn chat_color(State(ctx): State<Arc<Ctx>>, Json(b): Json<ColorBody>) -> ApiResult {
    chat_colors::set(&ctx.dir, &b.id, &b.session_id, b.color.as_deref()).map_err(|e| ApiErr(StatusCode::BAD_REQUEST, e))?;
    Ok(Json(json!({ "ok": true, "color": b.color })))
}

#[derive(Deserialize)]
struct ChatQuery {
    session_id: String,
    #[serde(default)]
    cwd: String,
    /// The stamp the page already has; unchanged = no messages sent back.
    #[serde(default)]
    known: String,
    #[serde(default)]
    limit: Option<usize>,
}

async fn chat_read(Query(q): Query<ChatQuery>) -> ApiResult {
    let codex = chats::codex_chat::valid_id(&q.session_id);
    let current = if codex { chats::codex_session_stamp(q.session_id.clone()) }
        else { sessions::session_stamp(q.session_id.clone(), q.cwd.clone()) };
    let Some((len, ms)) = current else {
        // A session that just started has no transcript yet; the page keeps polling.
        return Ok(Json(json!({ "stamp": "", "conversation": null, "missing": true })));
    };
    let stamp = format!("{len}-{ms}");
    if !q.known.is_empty() && q.known == stamp {
        return Ok(Json(json!({ "stamp": stamp, "conversation": null })));
    }
    let limit = Some(q.limit.unwrap_or(80).min(400));
    if codex {
        let conv = chats::codex_session_read(q.session_id, limit, Some(false)).await?;
        return Ok(Json(json!({ "stamp": stamp, "conversation": conv })));
    }
    let conv = sessions::session_read(q.session_id, q.cwd, limit, Some(false)).await?;
    Ok(Json(json!({ "stamp": stamp, "conversation": to_json(conv) })))
}

#[derive(Deserialize)]
struct SendBody {
    id: String,
    session_id: String,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    name: String,
    text: String,
}

async fn chat_send(Json(b): Json<SendBody>) -> Response {
    let sent = if chats::codex_chat::valid_id(&b.id) {
        if b.session_id != b.id { return send_failed("The chat changed. Reopen it.".into()); }
        chats::codex_chat_send(b.id, b.text, None).await
    } else {
        chats::chats_send(b.id, b.session_id, b.cwd, b.name, b.text).await
    };
    match sent {
        Ok(sent) => Json(to_json(sent)).into_response(),
        Err(e) => send_failed(e),
    }
}

fn send_failed(e: String) -> Response {
    if e == chats::DIALOG_OPEN {
        // A dialog is open: the page offers its Terminal instead of a dead end.
        return (StatusCode::CONFLICT, Json(json!({ "error": "Claude is asking you something. Answer it in the Terminal.", "dialog": true }))).into_response();
    }
    if chats::unconfirmed(&e) {
        // It may have arrived: the page must not offer the text for sending again.
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e, "unconfirmed": true }))).into_response();
    }
    ApiErr::from(e).into_response()
}

// ---------- Terminal (a chat's live console, shared with the desktop window) ----------

#[derive(Deserialize)]
struct TermQuery {
    id: String,
    #[serde(default)]
    cols: u16,
    #[serde(default)]
    rows: u16,
}

/// A background session `claude agents` lists, or why the phone can't open its terminal.
async fn listed_background(id: &str) -> Result<chats::ChatSession, ApiErr> {
    if !chats::valid(id) {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "Not a session id".into()));
    }
    let list = chats::chats_list(true).await?;
    let Some(c) = list.into_iter().find(|c| c.id == id) else {
        return Err(ApiErr(StatusCode::NOT_FOUND, "Hangar doesn't list that session anymore.".into()));
    };
    if c.kind != "background" {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "This chat runs in its own terminal or VS Code window, so Hangar can't open it here.".into()));
    }
    Ok(c)
}

fn sse(event: &str, data: &str) -> Bytes {
    Bytes::from(format!("event: {event}\ndata: {data}\n\n"))
}

/// Lets go of the console when the phone's stream ends (closed, switched to Chat, connection lost).
struct Leave {
    id: String,
    serial: u64,
    sub: u64,
}

impl Drop for Leave {
    fn drop(&mut self) {
        crate::pty::phone_leave(&self.id, self.serial, self.sub);
    }
}

/// Opens a chat's terminal for the phone and streams it as server-sent events:
/// `hello` {shared, cols, rows}, `replay` and `data` (base64 console output), `size` (the PC
/// window resized it), `exit`. Only `claude attach` of a background session Hangar lists, never a shell.
async fn term_stream(State(ctx): State<Arc<Ctx>>, Extension(DeviceId(device)): Extension<DeviceId>, Query(q): Query<TermQuery>) -> Result<Response, ApiErr> {
    let c = listed_background(&q.id).await?;
    let (id, cwd) = (q.id.clone(), c.cwd.clone());
    let (cols, rows) = (if q.cols == 0 { 50 } else { q.cols.min(400) }, if q.rows == 0 { 24 } else { q.rows.min(200) });
    let view = tokio::task::spawn_blocking(move || crate::pty::phone_join(&id, &cwd, cols, rows))
        .await
        .map_err(|e| ApiErr::from(e.to_string()))??;
    let b64 = |b: &[u8]| base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b);
    let first = vec![
        sse("hello", &json!({ "shared": view.shared, "cols": view.cols, "rows": view.rows }).to_string()),
        sse("replay", &b64(&view.replay)),
    ];
    let leave = Leave { id: q.id.clone(), serial: view.serial, sub: view.sub };
    let mut tick = tokio::time::interval(Duration::from_secs(15));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let state = (first.into_iter(), view.rx, leave, tick, false);
    // Unpaired or made view only while the Terminal is open: the stream ends with the next tick.
    let allowed = Arc::new(move || ctx.in_control(&device));
    let stream = futures_util::stream::unfold(state, move |(mut first, mut rx, leave, mut tick, done)| { let allowed = allowed.clone(); async move {
        if done {
            return None;
        }
        if let Some(f) = first.next() {
            return Some((Ok::<Bytes, std::convert::Infallible>(f), (first, rx, leave, tick, false)));
        }
        loop {
            tokio::select! {
                c = rx.recv() => {
                    let (frame, end) = match c {
                        Some(crate::pty::Chunk::Data(d)) => (sse("data", &b64(&d)), false),
                        Some(crate::pty::Chunk::Size(c, r)) => (sse("size", &json!({ "cols": c, "rows": r }).to_string()), false),
                        Some(crate::pty::Chunk::Exit) | None => (sse("exit", ""), true),
                    };
                    return Some((Ok(frame), (first, rx, leave, tick, end)));
                }
                // Keeps iOS from dropping a quiet stream, and notices a phone that left.
                _ = tick.tick() => {
                    if !allowed() {
                        return Some((Ok(sse("exit", "")), (first, rx, leave, tick, true)));
                    }
                    return Some((Ok(Bytes::from_static(b": k\n\n")), (first, rx, leave, tick, false)));
                }
            }
        }
    } });
    let mut res = Response::new(Body::from_stream(stream));
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    res.headers_mut().insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(res)
}

#[derive(Deserialize)]
struct TermWrite {
    id: String,
    data: String,
}

async fn term_write(Json(b): Json<TermWrite>) -> ApiResult {
    if !chats::valid(&b.id) || b.data.len() > 16 * 1024 {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "Not something to type".into()));
    }
    if let Some(wait) = crate::pty::phone_input_wait(&b.id) {
        tokio::time::sleep(wait).await;
    }
    crate::pty::phone_write(&b.id, &b.data).map_err(|e| ApiErr(StatusCode::NOT_FOUND, e))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct TermSize {
    id: String,
    cols: u16,
    rows: u16,
}

async fn term_resize(Json(b): Json<TermSize>) -> ApiResult {
    if !chats::valid(&b.id) {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "Not a session id".into()));
    }
    crate::pty::phone_resize(&b.id, b.cols.min(400), b.rows.min(200)).map_err(|e| ApiErr(StatusCode::NOT_FOUND, e))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct EffortBody {
    id: String,
    effort: String,
}

async fn chat_effort(Json(b): Json<EffortBody>) -> ApiResult {
    chats::codex_chat_effort(b.id, b.effort).await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct NewBody {
    #[serde(default)]
    profile: Option<u8>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    prompt: String,
}

async fn chat_new(Json(b): Json<NewBody>) -> Response {
    let cwd = if b.cwd.trim().is_empty() { chats::start_dir() } else { b.cwd };
    let result = if let Some(profile) = b.profile {
        chats::codex_chat_new(cwd, b.name, b.prompt, profile, b.effort).await
    } else {
        chats::chats_new(cwd, b.name, b.prompt).await
    };
    match result {
        Ok(id) => Json(json!({ "id": id })).into_response(),
        Err(e) => send_failed(e),
    }
}

#[derive(Deserialize)]
struct StopBody {
    id: String,
}

async fn chat_stop(Json(b): Json<StopBody>) -> ApiResult {
    if chats::codex_chat::valid_id(&b.id) { chats::codex_chat_stop(b.id)?; }
    else { chats::chats_stop(b.id).await?; }
    Ok(Json(json!({ "ok": true })))
}

// ---------- GPU ----------

async fn gpu_free() -> ApiResult {
    let gone = roles::ollama_unload(OLLAMA.into()).await?;
    Ok(Json(json!({ "unloaded": to_json(gone) })))
}

// ---------- Sound (what is playing, each output's mute switch and level) ----------

/// Windows' sound calls block, and a stuck audio service must not hang the phone: give up after a while.
async fn sound_call<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, ApiErr> {
    match tokio::time::timeout(Duration::from_secs(12), tokio::task::spawn_blocking(f)).await {
        Ok(Ok(Ok(v))) => Ok(v),
        Ok(Ok(Err(e))) => Err(ApiErr(StatusCode::CONFLICT, e)),
        Ok(Err(e)) => Err(ApiErr::from(e.to_string())),
        Err(_) => Err(ApiErr(StatusCode::GATEWAY_TIMEOUT, "Windows sound isn't answering.".into())),
    }
}

/// Without the programs: a tap on a mute switch shouldn't wait for that list.
async fn sound_state(ctx: &Ctx) -> ApiResult {
    let dir = ctx.dir.clone();
    Ok(Json(to_json(sound_call(move || sound::state_blocking(&dir, false)).await?)))
}

#[derive(Deserialize)]
struct SoundQuery {
    /// 1 while the page has its Programs section open.
    #[serde(default)]
    programs: u8,
}

async fn sound_get(State(ctx): State<Arc<Ctx>>, Query(q): Query<SoundQuery>) -> ApiResult {
    let dir = ctx.dir.clone();
    Ok(Json(to_json(sound_call(move || sound::state_blocking(&dir, q.programs == 1)).await?)))
}

#[derive(Deserialize)]
struct SoundMediaBody {
    /// The media session, as /api/sound listed it. Not needed for `pause_all`.
    #[serde(default)]
    id: String,
    /// play, pause, toggle, next, prev or pause_all.
    action: String,
}

async fn sound_media(State(ctx): State<Arc<Ctx>>, Json(b): Json<SoundMediaBody>) -> ApiResult {
    if b.action == "pause_all" {
        sound_call(sound::pause_all_blocking).await?;
    } else {
        let Some(action) = sound::MediaAction::parse(&b.action) else {
            return Err(ApiErr(StatusCode::BAD_REQUEST, "Unknown action".into()));
        };
        sound_call(move || sound::media_blocking(&b.id, action)).await?;
    }
    // Apps take a moment to report their new state.
    tokio::time::sleep(Duration::from_millis(350)).await;
    sound_state(&ctx).await
}

#[derive(Deserialize)]
struct SoundMuteBody {
    /// One output. Left out: every output ("Mute everything" / "Bring sound back").
    #[serde(default)]
    id: Option<String>,
    muted: bool,
}

async fn sound_mute(State(ctx): State<Arc<Ctx>>, Json(b): Json<SoundMuteBody>) -> ApiResult {
    let dir = ctx.dir.clone();
    match (b.id, b.muted) {
        (Some(id), muted) => sound_call(move || sound::mute_one_blocking(&dir, &id, muted)).await?,
        (None, true) => sound_call(move || sound::mute_all_blocking(&dir).map(|_| ())).await?,
        (None, false) => sound_call(move || sound::restore_blocking(&dir).map(|_| ())).await?,
    }
    sound_state(&ctx).await
}

#[derive(Deserialize)]
struct SoundLevelBody {
    /// The output or the program, as /api/sound listed it.
    id: String,
    /// take (hold of the slider; gives the ticket and the true level), level, usual, make_usual or
    /// mute (programs).
    #[serde(rename = "do")]
    what: String,
    /// 0-100: where to, or the number the button (`usual`) or the question (`make_usual`) named.
    level: Option<u8>,
    /// For `mute`.
    muted: Option<bool>,
    /// Which hold on the slider, and which change in it: the newest one wins (levels.rs).
    #[serde(default)]
    ticket: u64,
    #[serde(default)]
    n: u64,
    /// Milliseconds between the ticket's arrival at the phone and this change, by the phone's clock.
    sent: Option<u64>,
}

fn level_want(b: &SoundLevelBody) -> Option<levels::Want> {
    Some(match (b.what.as_str(), b.level.filter(|l| *l <= 100)) {
        ("take", _) => levels::Want::Take,
        ("level", Some(l)) => levels::Want::Level(l),
        ("usual", Some(l)) => levels::Want::Usual(l),
        ("make_usual", Some(l)) => levels::Want::MakeUsual(l),
        _ => return None,
    })
}

/// The time limit starts here, so a change that had to wait can't land after the phone gave up.
fn level_turn(b: &SoundLevelBody) -> levels::Turn {
    levels::Turn { ticket: b.ticket, n: b.n, until: Instant::now() + levels::LIMIT, sent: b.sent.map(Duration::from_millis) }
}

/// The same for a program's own level in the mixer, and its mute switch.
async fn sound_program(State(ctx): State<Arc<Ctx>>, Json(b): Json<SoundLevelBody>) -> ApiResult {
    let want = match (b.what.as_str(), b.muted) {
        ("mute", Some(m)) => Some(levels::Want::Mute(m)),
        _ => level_want(&b),
    };
    let want = want.ok_or(ApiErr(StatusCode::BAD_REQUEST, "Unknown change".into()))?;
    let turn = level_turn(&b);
    let dir = ctx.dir.clone();
    Ok(Json(to_json(sound_call(move || programs::change_blocking(&dir, &b.id, turn, want)).await?)))
}

/// A slider. Answers with that one level only: a phone sends several of these a second.
async fn sound_level(State(ctx): State<Arc<Ctx>>, Json(b): Json<SoundLevelBody>) -> ApiResult {
    let want = level_want(&b).ok_or(ApiErr(StatusCode::BAD_REQUEST, "Unknown change".into()))?;
    let turn = level_turn(&b);
    let dir = ctx.dir.clone();
    Ok(Json(to_json(sound_call(move || levels::output_blocking(&dir, &b.id, turn, want)).await?)))
}

// ---------- Lock PC ----------

async fn pc_lock_get() -> ApiResult {
    let locked = tokio::task::spawn_blocking(|| lock::pc().locked()).await.map_err(|e| e.to_string())?;
    Ok(Json(json!({ "locked": locked })))
}

#[derive(Deserialize)]
struct LockBody {
    /// The phone was asked about what suffers and said yes.
    #[serde(default)]
    anyway: bool,
}

/// Locks the PC. When something runs that a locked PC can't show, `ask` says what and nothing is
/// locked until the phone asks again with `anyway`.
async fn pc_lock(Json(b): Json<LockBody>) -> ApiResult {
    let answer = tokio::task::spawn_blocking(move || {
        let pc = lock::pc();
        let locked = pc.locked();
        if locked != Some(true) && !b.anyway {
            let ask = lock::suffers(pc);
            if !ask.is_empty() {
                return Ok(json!({ "locked": locked, "ask": ask }));
            }
        }
        lock::lock_blocking(pc).map(|locked| json!({ "locked": locked }))
    });
    Ok(Json(answer.await.map_err(|e| e.to_string())??))
}

// ---------- Duet cards (read and copied on the phone) ----------

/// Settings > Claude Duet, and the account picked on single cards, for the text a card copies.
async fn duet_get(State(ctx): State<Arc<Ctx>>) -> ApiResult {
    let log = crate::duet_log::read(&ctx.dir)?;
    let picked: serde_json::Map<String, Value> = log.iter().filter_map(|(id, c)| Some((id.clone(), c.get("account")?.clone()))).collect();
    Ok(Json(json!({ "settings": chats::chat_duet_get(), "picked": picked })))
}

// ---------- Alerts (push.rs: a chat finished or needs you) ----------

#[derive(Deserialize)]
struct PushBody {
    /// Left out: nothing changes, the phone only asks.
    #[serde(default)]
    sub: Option<push::Subscription>,
    #[serde(default)]
    names: Option<bool>,
}

/// Turns alerts on for the phone that asks, changes them, or just says how they stand. `key` is what
/// its browser needs to subscribe.
async fn push_set(State(ctx): State<Arc<Ctx>>, Extension(DeviceId(id)): Extension<DeviceId>, Json(b): Json<PushBody>) -> ApiResult {
    if let Some(sub) = &b.sub {
        sub.check().map_err(|e| ApiErr(StatusCode::BAD_REQUEST, e))?;
    }
    let key = push_key(&ctx)?.public();
    let alerts = if b.sub.is_some() || b.names.is_some() {
        ctx.edit(|c| {
            let d = c.devices.iter_mut().find(|d| d.id == id)?;
            if let Some(sub) = b.sub {
                d.alerts = Some(Alerts { sub, names: d.alerts.as_ref().is_some_and(|a| a.names) });
            }
            if let (Some(a), Some(names)) = (d.alerts.as_mut(), b.names) {
                a.names = names;
            }
            d.alerts.clone()
        })?
    } else {
        ctx.load().devices.into_iter().find(|d| d.id == id).and_then(|d| d.alerts)
    };
    Ok(Json(json!({ "key": key, "on": alerts.is_some(), "names": alerts.is_some_and(|a| a.names) })))
}

async fn push_off(State(ctx): State<Arc<Ctx>>, Extension(DeviceId(id)): Extension<DeviceId>) -> ApiResult {
    ctx.edit(|c| c.devices.iter_mut().filter(|d| d.id == id).for_each(|d| d.alerts = None))?;
    Ok(Json(json!({ "on": false })))
}

/// Shows one at once, also during quiet hours: someone is holding the phone and asked for it.
async fn push_test(State(ctx): State<Arc<Ctx>>, Extension(DeviceId(id)): Extension<DeviceId>) -> ApiResult {
    let Some(a) = ctx.load().devices.into_iter().find(|d| d.id == id).and_then(|d| d.alerts) else {
        return Err(ApiErr(StatusCode::CONFLICT, "Alerts aren't on for this phone.".into()));
    };
    match push::send(&push_key(&ctx)?, &a.sub, &phone_page(), br#"{"kind":"test"}"#, now_ms() / 1000).await {
        Ok(push::Sent::Yes) => Ok(Json(json!({ "ok": true }))),
        Ok(push::Sent::Gone) => {
            forget_alerts(&ctx, &id, &a.sub);
            Err(ApiErr(StatusCode::CONFLICT, "This phone stopped taking alerts. Turn them on again.".into()))
        }
        Err(e) => Err(ApiErr(StatusCode::BAD_GATEWAY, e)),
    }
}

fn push_key(ctx: &Ctx) -> Result<push::Key, String> {
    if let Some(k) = push::Key::read(&ctx.load().push_key) {
        return Ok(k);
    }
    let fresh = push::Key::make()?;
    let kept = ctx.edit(|c| {
        if push::Key::read(&c.push_key).is_none() {
            c.push_key = fresh;
        }
        c.push_key.clone()
    })?;
    push::Key::read(&kept).ok_or_else(|| "Couldn't make a key for alerts.".into())
}

/// Unless the phone has made a new subscription meanwhile.
fn forget_alerts(ctx: &Ctx, id: &str, sub: &push::Subscription) {
    let _ = ctx.edit(|c| c.devices.iter_mut().filter(|d| d.id == id && d.alerts.as_ref().is_some_and(|a| a.sub == *sub)).for_each(|d| d.alerts = None));
}

/// Something to tell the phones.
#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub kind: notices::PhoneKind,
    /// What opens the chat: Claude's session id, or the id of a Codex chat.
    pub chat: String,
    pub name: String,
}

/// What goes to one phone. Never anything that was said; the chat's name only where that is on.
fn alert_text(a: &Alert, names: bool) -> Vec<u8> {
    let mut v = json!({ "kind": if a.kind.waiting() { "waiting" } else { "done" }, "who": if a.kind.codex() { "Codex" } else { "Claude" }, "chat": a.chat });
    if names && !a.name.trim().is_empty() {
        v["name"] = Value::String(a.name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect());
    }
    v.to_string().into_bytes()
}

/// The phones that want alerts now. None while Phone remote or Away from home is off (a tap on the
/// alert couldn't open anything), during quiet hours, or when this kind is off for phones.
fn alert_phones(ctx: &Ctx, kind: notices::PhoneKind) -> Vec<(String, Alerts)> {
    let c = ctx.load();
    if !c.enabled || !c.away || !notices::phone_wants(&ctx.dir, kind) {
        return Vec::new();
    }
    let oldest = now_ms() - DEVICE_IDLE_DAYS * 86_400_000;
    c.devices.into_iter().filter(|d| d.last_seen.max(d.created) > oldest).filter_map(|d| Some((d.id, d.alerts?))).collect()
}

async fn alert_all(ctx: &Ctx, a: &Alert) {
    let phones = alert_phones(ctx, a.kind);
    let Some(key) = (!phones.is_empty()).then(|| push_key(ctx).ok()).flatten() else { return };
    let page = phone_page();
    let now = now_ms() / 1000;
    let sends = phones.iter().map(|(id, p)| {
        let (key, page) = (&key, &page);
        async move {
            if let Ok(push::Sent::Gone) = push::send(key, &p.sub, page, &alert_text(a, p.names), now).await {
                forget_alerts(ctx, id, &p.sub);
            }
        }
    });
    futures_util::future::join_all(sends).await;
}

/// For Codex chats (notices.rs).
#[cfg_attr(test, allow(dead_code))]
pub fn alert(app: &tauri::AppHandle, a: Alert) {
    let Some(st) = app.try_state::<RemoteState>() else { return };
    let ctx = st.ctx.clone();
    tauri::async_runtime::spawn(async move { alert_all(&ctx, &a).await });
}

/// Claude's replies and waits that weren't in the inbox at the last look. `seen` is then what is in it now.
fn new_replies(dir: &std::path::Path, text: &str, seen: &mut std::collections::HashSet<String>) -> Vec<Alert> {
    let items = inbox::parse_lines(text, usize::MAX);
    let names = chat_names::read(dir);
    let fresh = items.iter().filter(|i| !seen.contains(&i.id)).filter_map(|i| {
        let kind = match i.kind.as_str() {
            "done" => notices::PhoneKind::ClaudeDone,
            "waiting" => notices::PhoneKind::ClaudeWaiting,
            _ => return None,
        };
        let name = chat_names::name_of(&names, "", &i.session_id).map(str::to_string);
        let name = name.or_else(|| [&i.title, &i.project].into_iter().find(|s| !s.trim().is_empty()).cloned()).unwrap_or_default();
        Some(Alert { kind, chat: i.session_id.clone(), name })
    });
    let out = fresh.collect();
    *seen = items.into_iter().map(|i| i.id).collect();
    out
}

/// Follows the inbox the hook writes while Hangar runs. What is in it at the start is old news.
pub fn watch_replies(app: &tauri::AppHandle) {
    let ctx = app.state::<RemoteState>().ctx.clone();
    tauri::async_runtime::spawn(async move {
        let path = ctx.dir.join("inbox.jsonl");
        let sign = || std::fs::metadata(&path).ok().map(|m| (m.len(), m.modified().ok()));
        let read = || std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned());
        let mut seen = std::collections::HashSet::new();
        // Read for sure before anything counts as new, or a file that is held right now would make
        // everything in it new later.
        let (mut last, old) = loop {
            let at = sign();
            match read() {
                Ok(t) => break (at, t),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break (at, String::new()),
                Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
            }
        };
        new_replies(&ctx.dir, &old, &mut seen);
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let now = sign();
            if now == last {
                continue;
            }
            let text = match read() {
                Ok(t) => t,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(_) => continue, // held for a moment: looked at again
            };
            last = now;
            for a in new_replies(&ctx.dir, &text, &mut seen) {
                let ctx = ctx.clone();
                tauri::async_runtime::spawn(async move { alert_all(&ctx, &a).await });
            }
        }
    });
}

fn pct_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Deserialize)]
struct UploadQuery {
    #[serde(default)]
    name: String,
}

/// Raw body upload; the route's DefaultBodyLimit answers 413 for anything over 25 MiB.
async fn chat_upload(State(ctx): State<Arc<Ctx>>, Query(q): Query<UploadQuery>, body: Bytes) -> ApiResult {
    if body.is_empty() {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "Empty file.".into()));
    }
    let name = uploads::sanitize_name(&q.name);
    if !uploads::allowed_ext(&name) {
        return Err(ApiErr(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Hangar takes photos, PDFs, text and Office files.".into()));
    }
    let path = uploads::save_upload(&ctx.dir, &name, &body)?;
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(Json(json!({ "path": path.to_string_lossy(), "name": file, "size": body.len() })))
}


#[derive(Deserialize)]
struct ThumbQuery {
    #[serde(default)]
    f: String,
}

/// A chat's picture (set in Hangar's Chats view), by the file name /api/chats gave. Only Hangar's
/// own copies in `chat-thumbs/` (see `chat_thumbs::path_of`); the gate has checked the token.
async fn chat_thumb(State(ctx): State<Arc<Ctx>>, Query(q): Query<ThumbQuery>) -> Response {
    let gone = || ApiErr(StatusCode::NOT_FOUND, "That picture isn't there anymore.".into()).into_response();
    let Some(path) = chat_thumbs::path_of(&ctx.dir, &q.f) else {
        return gone();
    };
    let kind = if q.f.ends_with(".png") { "image/png" } else { "image/jpeg" };
    match tokio::fs::read(&path).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, kind)], bytes).into_response(),
        Err(_) => gone(),
    }
}

#[derive(Deserialize)]
struct FileQuery {
    #[serde(default)]
    path: String,
}

/// A picture attached to a chat message, so the phone can show it. Only files under
/// Hangar's own `uploads/<date>/` (see `uploads::find_image`); the gate has checked the token.
async fn chat_file(State(ctx): State<Arc<Ctx>>, Query(q): Query<FileQuery>) -> Response {
    let gone = || ApiErr(StatusCode::NOT_FOUND, "That picture isn't on the PC anymore.".into()).into_response();
    let Some((path, kind)) = uploads::find_image(&ctx.dir, &q.path) else {
        return gone();
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, kind)], bytes).into_response(),
        Err(_) => gone(),
    }
}

// ---------- Server lifecycle + Settings commands ----------

pub struct RemoteState {
    ctx: Arc<Ctx>,
    server: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    error: Mutex<String>,
    /// The phone link while Away from home is on.
    link: Mutex<Option<crew::phone::PhoneLink>>,
}

impl RemoteState {
    pub fn new(dir: PathBuf) -> Self {
        RemoteState { ctx: Ctx::new(dir), server: Mutex::new(None), error: Mutex::new(String::new()), link: Mutex::new(None) }
    }

    fn set_error(&self, msg: &str) {
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = msg.to_string();
    }

    fn running(&self) -> bool {
        self.server.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|tx| !tx.is_closed())
    }

    fn start(&self) -> Result<(), String> {
        if self.running() {
            return Ok(());
        }
        let tx = serve(self.ctx.clone(), PORT).map_err(|e| {
            let msg = format!("Couldn't open port {PORT}: {e}");
            self.set_error(&msg);
            msg
        })?;
        self.set_error("");
        *self.server.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        Ok(())
    }

    fn link(&self) -> Option<crew::phone::PhoneLink> {
        self.link.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Opens the phone link (Away from home). Needs the phone server running.
    async fn start_away(&self) -> Result<(), String> {
        if self.link().is_some() {
            return Ok(());
        }
        let link = crew::phone::PhoneLink::start(&self.ctx.dir.join("phone-link"), &format!("http://127.0.0.1:{PORT}"), crew::Net::Internet)
            .await
            .map_err(|e| format!("Couldn't start Away from home: {e}"))?;
        *self.link.lock().unwrap_or_else(|e| e.into_inner()) = Some(link);
        Ok(())
    }

    fn stop_away(&self) {
        if let Some(link) = self.link.lock().unwrap_or_else(|e| e.into_inner()).take() {
            tauri::async_runtime::spawn(async move { link.shutdown().await });
        }
    }

    fn stop(&self) {
        self.stop_away();
        if let Some(tx) = self.server.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(());
        }
        *self.ctx.pair.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.ctx.tools.clear();
    }
}

/// Binds now (so a busy port is reported right away) and serves until the sender fires.
pub fn serve(ctx: Arc<Ctx>, port: u16) -> std::io::Result<tokio::sync::oneshot::Sender<()>> {
    let listener = std::net::TcpListener::bind(("0.0.0.0", port))?;
    listener.set_nonblocking(true)?;
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tauri::async_runtime::spawn(async move {
        let Ok(listener) = tokio::net::TcpListener::from_std(listener) else { return };
        let app = router(ctx).into_make_service_with_connect_info::<SocketAddr>();
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
    });
    Ok(tx)
}

/// Turns the server on at Hangar's start when it was left on.
pub fn autostart(app: &tauri::AppHandle) {
    let st = app.state::<RemoteState>();
    let c = st.ctx.load();
    if c.enabled && st.start().is_ok() && c.away {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let st = app.state::<RemoteState>();
            if let Err(e) = st.start_away().await {
                st.set_error(&e);
            }
        });
    }
}

/// Hangar is closing: stop serving (the server dies with the process anyway).
pub fn shutdown(app: &tauri::AppHandle) {
    if let Some(st) = app.try_state::<RemoteState>() {
        st.stop();
    }
}

#[derive(Serialize)]
pub struct DeviceView {
    id: String,
    name: String,
    created: i64,
    last_seen: i64,
    last_ip: String,
    view_only: bool,
    alerts: bool,
}

#[derive(Serialize)]
pub struct PairView {
    code: String,
    /// What the QR code opens: the phone link page when Away from home is on, else the home address.
    url: String,
    qr: String,
    expires: i64,
    /// The QR code works away from home too.
    away: bool,
}

#[derive(Serialize)]
pub struct RemoteView {
    enabled: bool,
    running: bool,
    port: u16,
    urls: Vec<String>,
    devices: Vec<DeviceView>,
    error: String,
    pairing: Option<PairView>,
    /// Away from home is switched on.
    away: bool,
    /// The phone link is running.
    away_running: bool,
    /// The phone link reaches the internet (a relay connection is up).
    away_online: bool,
}

fn pair_view(code: &str, expires: i64, base: &str) -> PairView {
    pair_view_url(code, expires, format!("{base}/#pair={code}"), false)
}

/// The phone link page with this PC's ticket and the pairing code: one scan connects and pairs.
fn away_pair_view(code: &str, expires: i64, link: &crew::phone::PhoneLink) -> PairView {
    let url = format!("{}#away={}&pair={code}", phone_page(), link.ticket(&pc_name()));
    pair_view_url(code, expires, url, true)
}

fn pair_view_url(code: &str, expires: i64, url: String, away: bool) -> PairView {
    let qr = qrcode::QrCode::new(url.as_bytes())
        .map(|q| {
            q.render::<qrcode::render::svg::Color>()
                .min_dimensions(220, 220)
                .dark_color(qrcode::render::svg::Color("#161a2e"))
                .light_color(qrcode::render::svg::Color("#ffffff"))
                .build()
        })
        .unwrap_or_default();
    PairView { code: code.into(), url, qr, expires, away }
}

fn view(st: &RemoteState) -> RemoteView {
    let c = st.ctx.load();
    let urls: Vec<String> = lan_ips().into_iter().map(|ip| format!("http://{ip}:{PORT}")).collect();
    let pair_base = urls.first().cloned().unwrap_or_else(|| format!("http://127.0.0.1:{PORT}"));
    let link = st.link();
    let pairing = {
        let slot = st.ctx.pair.lock().unwrap_or_else(|e| e.into_inner());
        slot.as_ref().filter(|p| Instant::now() < p.until).map(|p| match &link {
            Some(l) => away_pair_view(&p.code, p.expires_ms, l),
            None => pair_view(&p.code, p.expires_ms, &pair_base),
        })
    };
    RemoteView {
        enabled: c.enabled,
        running: st.running(),
        port: PORT,
        urls,
        devices: c
            .devices
            .into_iter()
            .map(|d| DeviceView {
                id: d.id,
                name: d.name,
                created: d.created,
                last_seen: d.last_seen,
                last_ip: d.last_ip,
                view_only: d.view_only,
                alerts: d.alerts.is_some(),
            })
            .collect(),
        error: st.ctx.read().err().unwrap_or_else(|| st.error.lock().unwrap_or_else(|e| e.into_inner()).clone()),
        pairing,
        away: c.away,
        away_running: link.is_some(),
        away_online: link.as_ref().is_some_and(|l| l.online()),
    }
}

#[tauri::command]
pub fn remote_status(st: tauri::State<'_, RemoteState>) -> RemoteView {
    view(&st)
}

#[tauri::command]
pub fn remote_set(st: tauri::State<'_, RemoteState>, enabled: bool) -> Result<RemoteView, String> {
    st.ctx.edit(|c| c.enabled = enabled)?;
    if enabled {
        st.start()?;
    } else {
        st.stop();
    }
    Ok(view(&st))
}

/// Opens a ten-minute pairing window with a fresh six-digit code.
#[tauri::command]
pub fn remote_pair(st: tauri::State<'_, RemoteState>) -> Result<RemoteView, String> {
    if !st.running() {
        return Err("Turn Phone remote on first.".into());
    }
    let mins = Duration::from_secs(PAIR_MINUTES * 60);
    *st.ctx.pair.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(Pairing { code: random_code(), until: Instant::now() + mins, expires_ms: now_ms() + mins.as_millis() as i64, fails: 0 });
    Ok(view(&st))
}

#[tauri::command]
pub fn remote_pair_cancel(st: tauri::State<'_, RemoteState>) -> RemoteView {
    *st.ctx.pair.lock().unwrap_or_else(|e| e.into_inner()) = None;
    view(&st)
}

/// Switches Away from home on or off: phones reach Hangar over the phone link from anywhere.
#[tauri::command]
pub async fn remote_away(st: tauri::State<'_, RemoteState>, on: bool) -> Result<RemoteView, String> {
    if on && !st.running() {
        return Err("Turn Phone remote on first.".into());
    }
    st.ctx.edit(|c| c.away = on)?;
    if on {
        st.start_away().await?;
    } else {
        st.stop_away();
    }
    Ok(view(&st))
}

/// Makes a new phone link secret. Phones using Hangar away from home must scan a new QR code;
/// at home they keep working.
#[tauri::command]
pub fn remote_away_reset(st: tauri::State<'_, RemoteState>) -> Result<RemoteView, String> {
    let link = st.link().ok_or("Away from home is off.")?;
    link.reset().map_err(|e| e.to_string())?;
    end_alerts(&st.ctx)?;
    Ok(view(&st))
}

/// No phone gets alerts until it turns them on again: after a reset, a lost one must hear nothing more.
fn end_alerts(ctx: &Ctx) -> Result<(), String> {
    ctx.edit(|c| c.devices.iter_mut().for_each(|d| d.alerts = None)).map(|_| ())
}

/// Lets one phone only look, or gives it control back. Counts from its next request.
#[tauri::command]
pub fn remote_view_only(st: tauri::State<'_, RemoteState>, id: String, on: bool) -> Result<RemoteView, String> {
    set_view_only(&st.ctx, &id, on)?;
    Ok(view(&st))
}

fn set_view_only(ctx: &Ctx, id: &str, on: bool) -> Result<(), String> {
    let found = ctx.edit(|c| c.devices.iter_mut().find(|d| d.id == id).map(|d| d.view_only = on).is_some())?;
    if on {
        ctx.tools.drop_device(id);
    }
    found.then_some(()).ok_or_else(|| "That phone isn't paired anymore.".into())
}

/// Unpairs one device; its token stops working on its next request.
#[tauri::command]
pub fn remote_revoke(st: tauri::State<'_, RemoteState>, id: String) -> Result<RemoteView, String> {
    st.ctx.edit(|c| c.devices.retain(|d| d.id != id))?;
    st.ctx.tools.drop_device(&id);
    Ok(view(&st))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_home_addresses_pass() {
        for ip in ["127.0.0.1", "192.168.0.20", "10.0.0.5", "172.20.1.1", "::1", "::ffff:192.168.0.5"] {
            assert!(allowed_ip(ip.parse().unwrap()), "{ip} should pass");
        }
        for ip in ["8.8.8.8", "100.101.102.103", "100.128.0.1", "172.32.0.1", "2001:4860::1", "::ffff:1.1.1.1"] {
            assert!(!allowed_ip(ip.parse().unwrap()), "{ip} should be refused");
        }
    }

    #[test]
    fn page_carries_its_version() {
        let (page, version) = page_build();
        assert_eq!(version.len(), 12);
        assert!(page.contains("function composerCore()"));
        assert!(page.contains("function duetCore()"));
        assert!(!page.contains("export function"));
        assert!(!page.contains("__HANGAR_PAGE_VERSION__"));
        assert!(page.contains(&format!("const PAGE_VERSION = \"{version}\";")));
    }

    #[test]
    fn lan_ips_put_home_network_first() {
        let text = "   IPv4 Address. . . . . . . . . . . : 10.8.0.2\r\n\
                    \x20  IPv4 Address. . . . . . . . . . . : 192.168.0.20(Preferred)\r\n\
                    \x20  IPv4 Address. . . . . . . . . . . : 8.8.4.4\r\n";
        assert_eq!(lan_ips_in(text), vec!["192.168.0.20", "10.8.0.2"]);
    }

    #[test]
    fn codes_are_six_digits_and_tokens_hash_stably() {
        for _ in 0..50 {
            let c = random_code();
            assert!(c.len() == 6 && c.chars().all(|ch| ch.is_ascii_digit()));
        }
        assert_eq!(hash("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_ne!(random_hex(32), random_hex(32));
    }

    #[test]
    fn pair_qr_is_svg_with_code_in_link() {
        let p = pair_view("123456", 0, "http://192.168.0.20:3622");
        assert_eq!(p.url, "http://192.168.0.20:3622/#pair=123456");
        assert!(p.qr.contains("<svg"));
    }

    #[test]
    fn chats_carry_their_color_tags_and_names() {
        let ctx = test_ctx("colors");
        let list = json!([{ "id": "job1", "session_id": "sess-1" }, { "id": "job2", "session_id": "" }, { "id": "job3", "session_id": "sess-3" }]);
        assert_eq!(with_colors(list.clone(), &ctx.dir), list, "nothing saved: the list is untouched");
        chat_colors::set(&ctx.dir, "job1", "sess-1", Some("purple")).unwrap();
        chat_colors::set(&ctx.dir, "job2", "", Some("red")).unwrap();
        let out = with_colors(list, &ctx.dir);
        assert_eq!(out[0]["color"], "purple");
        assert_eq!(out[1]["color"], "red");
        assert!(out[2].get("color").is_none());
        chat_names::set(&ctx.dir, "job3", "sess-3", "My name for it").unwrap();
        let list = json!([{ "id": "job1", "session_id": "sess-1", "name": "claude's" }, { "id": "job3", "session_id": "sess-3", "name": "claude's" }]);
        let out = with_colors(list, &ctx.dir);
        assert_eq!(out[0]["name"], "claude's");
        assert!(out[0].get("renamed").is_none());
        assert_eq!(out[1]["name"], "My name for it");
        assert_eq!(out[1]["renamed"], true);
        let _ = std::fs::remove_dir_all(&ctx.dir);
    }

    fn test_ctx(tag: &str) -> Arc<Ctx> {
        let dir = std::env::temp_dir().join(format!("hangar-remote-{tag}-{}-{}", std::process::id(), random_hex(3)));
        // Its own empty tool list: tests never read or create the repo's registry/tools.json.
        let reg = write_test_registry(&dir, json!([]));
        Ctx::with_registry(dir, reg)
    }

    /// The phone server behind a real phone link, for a browser test of the away page:
    /// `AWAY_HOLD_SECS=600 cargo test --lib away_live -- --ignored --nocapture` prints the ticket and
    /// a pairing code (open docs/phone/ with `#away=<ticket>&pair=<code>`), then checks that a phone
    /// paired over the link is marked as away.
    #[test]
    #[ignore]
    fn away_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        tauri::async_runtime::set(rt.handle().clone());
        rt.block_on(async {
            let dir = std::env::temp_dir().join(format!("hangar-away-test-{}", std::process::id()));
            let ctx = Ctx::new(dir.clone());
            let port: u16 = std::env::var("REMOTE_TEST_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(3627);
            let _tx = serve(ctx.clone(), port).unwrap();
            let link = crew::phone::PhoneLink::start(&dir.join("phone-link"), &format!("http://127.0.0.1:{port}"), crew::Net::Internet).await.unwrap();
            for _ in 0..60 {
                if link.online() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            assert!(link.online(), "the phone link reached a relay");
            let secs: u64 = std::env::var("AWAY_HOLD_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
            let code = random_code();
            *ctx.pair.lock().unwrap() = Some(Pairing { code: code.clone(), until: Instant::now() + Duration::from_secs(secs.max(60)), expires_ms: 0, fails: 0 });
            println!("AWAY {} CODE {code}", link.ticket("Test PC"));
            let deadline = Instant::now() + Duration::from_secs(secs);
            while Instant::now() < deadline && ctx.load().devices.iter().all(|d| d.last_ip != "away") {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            if secs > 0 {
                let d = ctx.load().devices;
                assert!(d.iter().any(|d| d.last_ip == "away"), "a phone paired and used Hangar over the link: {d:?}");
                println!("PAIRED OVER THE LINK: {:?}", d.iter().map(|d| (&d.name, &d.last_ip)).collect::<Vec<_>>());
                // Leave the browser a moment to load the rest of the page.
                tokio::time::sleep(Duration::from_secs(std::env::var("AWAY_AFTER_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(20))).await;
            }
            link.shutdown().await;
        });
    }

    /// End to end over real HTTP: refuses without a token, pairs with the code, wrong codes
    /// burn out, revoked tokens stop working. Read-only calls only (tools status, chats list).
    /// `REMOTE_HOLD_SECS=600 cargo test remote_live -- --ignored --nocapture` keeps it up for a browser.
    #[test]
    #[ignore]
    fn remote_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        tauri::async_runtime::set(rt.handle().clone());
        rt.block_on(async {
            let dir = std::env::temp_dir().join(format!("hangar-remote-test-{}", std::process::id()));
            crate::notes::init(dir.clone());
            let ctx = Ctx::new(dir.clone());
            let port: u16 = std::env::var("REMOTE_TEST_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(3629);
            let _tx = serve(ctx.clone(), port).unwrap();
            let base = format!("http://127.0.0.1:{port}");
            let c = reqwest::Client::builder().no_proxy().build().unwrap();

            assert_eq!(c.get(format!("{base}/api/tools")).send().await.unwrap().status(), 401);
            let r = c.post(format!("{base}/api/pair")).json(&json!({"code":"000000"})).send().await.unwrap();
            assert_eq!(r.status(), 401, "no pairing open yet");

            *ctx.pair.lock().unwrap() = Some(Pairing { code: "424242".into(), until: Instant::now() + Duration::from_secs(600), expires_ms: 0, fails: 0 });
            let r = c.post(format!("{base}/api/pair")).json(&json!({"code":"111111"})).send().await.unwrap();
            assert_eq!(r.status(), 401);
            let r: Value = c.post(format!("{base}/api/pair")).json(&json!({"code":"424242","name":"Test phone"})).send().await.unwrap().json().await.unwrap();
            let token = r["token"].as_str().unwrap().to_string();
            let auth = format!("Bearer {token}");

            let page = c.get(&base).send().await.unwrap().text().await.unwrap();
            assert!(page.contains("Hangar"));
            let tools: Value = c.get(format!("{base}/api/tools")).header("Authorization", &auth).send().await.unwrap().json().await.unwrap();
            let list = tools["tools"].as_array().unwrap();
            assert!(!list.is_empty(), "registry tools listed");
            let ov: Value = c.get(format!("{base}/api/overview")).header("Authorization", &auth).send().await.unwrap().json().await.unwrap();
            assert!(ov["sys"]["mem_total"].as_u64().unwrap() > 0);
            let chats = c.get(format!("{base}/api/chats")).header("Authorization", &auth).send().await.unwrap();
            assert_eq!(chats.status(), 200);

            if let Some(secs) = std::env::var("REMOTE_HOLD_SECS").ok().and_then(|s| s.parse::<u64>().ok()) {
                let code = random_code();
                *ctx.pair.lock().unwrap() = Some(Pairing { code: code.clone(), until: Instant::now() + Duration::from_secs(secs), expires_ms: 0, fails: 0 });
                println!("holding {base} for {secs}s, pair code {code}, token {token}");
                tokio::time::sleep(Duration::from_secs(secs)).await;
            }

            let id = ctx.load().devices[0].id.clone();
            ctx.edit(|c| c.devices.retain(|d| d.id != id)).unwrap();
            assert_eq!(c.get(format!("{base}/api/tools")).header("Authorization", &auth).send().await.unwrap().status(), 401);
            println!("test data left in {}", dir.display());
        });
    }

    async fn serve_test(ctx: Arc<Ctx>) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(l, router(ctx).into_make_service_with_connect_info::<SocketAddr>()).await;
        });
        format!("http://127.0.0.1:{port}")
    }

    fn pair_test_device(ctx: &Ctx, id: &str) -> String {
        let token = random_hex(16);
        let h = hash(&token);
        let id = id.to_string();
        ctx.edit(|c| c.devices.push(Device { id, name: "Test phone".into(), hash: h, created: now_ms(), last_seen: now_ms(), ..Default::default() })).unwrap();
        token
    }

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().unwrap()
    }

    /// The slider's route over real HTTP, on the made-up outputs every test build has.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_phone_moves_an_outputs_level() {
        let ctx = test_ctx("level");
        std::fs::create_dir_all(&ctx.dir).unwrap();
        let base = serve_test(ctx.clone()).await;
        let c = test_client();
        let auth = format!("Bearer {}", pair_test_device(&ctx, "p1"));
        let world = levels::tests::shared();
        world.put("route-out", vec![levels::tests::Made { level: 0.85, ..Default::default() }]);
        let send = |body: Value| c.post(format!("{base}/api/sound/level")).header("Authorization", &auth).json(&body).send();
        let t: Value = send(json!({"id":"route-out","do":"take"})).await.unwrap().json().await.unwrap();
        assert_eq!((t["volume"].as_u64(), t["usual"].as_u64()), (Some(85), None));
        let ticket = t["ticket"].as_u64().unwrap();
        let r: Value = send(json!({"id":"route-out","do":"level","level":40,"ticket":ticket,"n":2})).await.unwrap().json().await.unwrap();
        assert_eq!(r, json!({"volume":40,"usual":85,"superseded":false,"changed":false}));
        let late: Value = send(json!({"id":"route-out","do":"level","level":90,"ticket":ticket,"n":1})).await.unwrap().json().await.unwrap();
        assert_eq!((late["superseded"].as_bool(), late["volume"].as_u64()), (Some(true), Some(40)));
        for bad in [json!({"id":"route-out","do":"level","level":101,"ticket":ticket,"n":3}), json!({"id":"route-out","do":"level","ticket":ticket,"n":3}), json!({"id":"route-out","do":"dance"}), json!({"id":"route-out","do":"usual","ticket":ticket,"n":3})] {
            assert_eq!(send(bad).await.unwrap().status(), 400);
        }
        assert_eq!(send(json!({"id":"not-an-output","do":"take"})).await.unwrap().status(), 409);
        assert_eq!(c.post(format!("{base}/api/sound/level")).json(&json!({"id":"route-out","do":"take"})).send().await.unwrap().status(), 401);
        assert_eq!(world.see("route-out").level, 0.4);

        // A program: the same, with its mute switch.
        world.put("route-prog", vec![levels::tests::Made { level: 0.7, ..Default::default() }]);
        let send = |body: Value| c.post(format!("{base}/api/sound/program")).header("Authorization", &auth).json(&body).send();
        let t: Value = send(json!({"id":"route-prog","do":"take"})).await.unwrap().json().await.unwrap();
        let ticket = t["ticket"].as_u64().unwrap();
        let r: Value = send(json!({"id":"route-prog","do":"mute","muted":true,"ticket":ticket,"n":1})).await.unwrap().json().await.unwrap();
        assert_eq!(r, json!({"volume":70,"superseded":false,"changed":false}));
        assert!(world.see("route-prog").muted);
        let r: Value = send(json!({"id":"route-prog","do":"make_usual","level":60,"ticket":ticket,"n":2})).await.unwrap().json().await.unwrap();
        assert_eq!(r, json!({"volume":70,"superseded":false,"changed":true}));
        let _ = std::fs::remove_dir_all(&ctx.dir);
    }

    /// "Lock PC" over real HTTP, on the stand-in every test build has: it counts instead of locking.
    /// Strangers and web pages get nowhere: only a paired phone's token in the header counts.
    #[tokio::test(flavor = "multi_thread")]
    async fn only_a_paired_phone_locks_the_pc_and_is_asked_first() {
        let ctx = test_ctx("lock");
        let base = serve_test(ctx.clone()).await;
        let c = test_client();
        let auth = format!("Bearer {}", pair_test_device(&ctx, "p1"));
        let pc = || lock::tests::SHARED.0.lock().unwrap();
        pc().running = vec!["obs64.exe".into()];
        let send = |body: Value| c.post(format!("{base}/api/pc/lock")).header("Authorization", &auth).json(&body).send();
        let see = || c.get(format!("{base}/api/pc/lock")).header("Authorization", &auth).send();
        assert_eq!(see().await.unwrap().json::<Value>().await.unwrap(), json!({"locked":false}));
        // No token, a wrong one, and a signed-in browser's cookie (what another website could make it send).
        let cookie = format!("{}={}", toolproxy::TOOL_COOKIE, ctx.tools.mint("p1", Instant::now()));
        for (name, value) in [("x-nothing", "1".to_string()), ("Authorization", "Bearer wrong".into()), ("Cookie", cookie)] {
            for (path, body) in [("/api/pc/lock", json!({"anyway":true})), ("/api/sound/level", json!({"id":"x","do":"take"})), ("/api/sound/program", json!({"id":"x","do":"take"})), ("/api/sound/mute", json!({"id":"x","muted":true})), ("/api/sound/media", json!({"id":"x","action":"none"}))] {
                let r = c.post(format!("{base}{path}")).header(name, &value).header("Origin", "https://example.com").json(&body).send().await.unwrap();
                assert_eq!(r.status(), 401, "{path} with {name}");
                assert!(r.headers().get("access-control-allow-origin").is_none());
            }
        }
        assert_eq!(pc().locks, 0);
        assert_eq!(send(json!({})).await.unwrap().json::<Value>().await.unwrap(), json!({"locked":false,"ask":["OBS is open"]}));
        assert_eq!(pc().locks, 0, "asked, not locked");
        assert_eq!(send(json!({"anyway":true})).await.unwrap().json::<Value>().await.unwrap(), json!({"locked":true}));
        // Locked already: no question, no second lock.
        assert_eq!(send(json!({})).await.unwrap().json::<Value>().await.unwrap(), json!({"locked":true}));
        assert_eq!(pc().locks, 1);
        let _ = std::fs::remove_dir_all(&ctx.dir);
    }

    /// Every route in `router`, read from this file, so a route added later is in the test by itself.
    fn all_routes() -> Vec<String> {
        let source = include_str!("remote.rs").replace("\r\n", "\n");
        let body = source.split("pub fn router(").nth(1).unwrap().split("\n}\n").next().unwrap();
        let found: Vec<String> = body.split(".route(\"").skip(1).map(|r| r.split('"').next().unwrap().to_string()).collect();
        assert_eq!(found.len(), body.matches(".route(").count(), "every route is written as .route(\"/path\"");
        assert!(found.len() > 30 && !body.contains(".nest") && !body.contains(".merge"));
        found
    }

    /// A view-only phone gets the reads on the list and is refused everything else, at home and over
    /// the phone link, with its token and with a tool cookie from before.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_view_only_phone_changes_nothing_on_any_route() {
        let ctx = test_ctx("viewonly");
        let token = pair_test_device(&ctx, "p1");
        let base = serve_test(ctx.clone()).await;
        let c = test_client();
        let cookie = mint_cookie(&c, &base, &token).await;
        set_view_only(&ctx, "p1", true).unwrap();
        // Made after the switch, as if it slipped through at the same moment.
        let late = format!("{}={}", toolproxy::TOOL_COOKIE, ctx.tools.mint("p1", Instant::now()));

        let (mut open, mut refused) = (Vec::new(), 0);
        for route in all_routes() {
            let path = route.replace("{id}", "x1").replace("{action}", "start").replace("{file}", "xterm.js").replace("{*rest}", "x1/");
            if !(path.starts_with("/api/") && path != "/api/pair" || path.starts_with("/t/")) {
                continue; // the page itself, its files and pairing: no token, nothing of yours
            }
            for method in [Method::GET, Method::HEAD, Method::POST, Method::PUT, Method::PATCH, Method::DELETE, Method::OPTIONS] {
                if view_only_may(&method, &path) {
                    open.push(format!("{method} {path}"));
                    continue;
                }
                for away in [false, true] {
                    let mut r = c.request(method.clone(), format!("{base}{path}")).header("Authorization", bearer_of(&token)).header("content-type", "application/json").body("{}");
                    if away {
                        r = r.header(crew::phone::VIA_HEADER, "1");
                    }
                    let r = r.send().await.unwrap();
                    assert_eq!(r.status(), 403, "{method} {path}");
                    if method != Method::HEAD {
                        assert_eq!(r.json::<Value>().await.unwrap()["view_only"], true, "{method} {path}");
                    }
                    refused += 1;
                }
            }
        }
        // Written out again on purpose: opening one more to view-only phones takes a decision in two places.
        let reads = ["/api/me", "/api/overview", "/api/tools", "/api/chats", "/api/chat", "/api/chat/file", "/api/chat/thumb", "/api/sound", "/api/pc/lock", "/api/notes", "/api/duet"];
        open.sort();
        let mut want: Vec<String> = reads.iter().flat_map(|p| [format!("GET {p}"), format!("HEAD {p}")]).collect();
        // Its own alerts.
        want.extend(["POST /api/push", "POST /api/push/off", "POST /api/push/test"].map(String::from));
        want.sort();
        assert_eq!(open, want);
        assert!(refused > 300, "{refused}");

        // Other ways to write a path get nowhere.
        for path in ["/api/me/", "//api/me", "/api//me", "/api/%6de", "/API/me", "/api/notes/../me", "/api/chat/thumb/x"] {
            assert!(!view_only_may(&Method::GET, path), "{path}");
        }
        assert_eq!(c.get(format!("{base}/t/x1/")).header("Cookie", cookie).send().await.unwrap().status(), 401, "signed out of tool pages");
        assert_eq!(c.get(format!("{base}/t/x1/")).header("Cookie", late).send().await.unwrap().status(), 403);

        let me = || async { c.get(format!("{base}/api/me")).header("Authorization", bearer_of(&token)).send().await.unwrap().json::<Value>().await.unwrap()["view_only"].clone() };
        assert_eq!(me().await, true);
        set_view_only(&ctx, "p1", false).unwrap();
        assert_eq!(me().await, false);
        assert_eq!(c.post(format!("{base}/api/tool-session")).header("Authorization", bearer_of(&token)).send().await.unwrap().status(), 200);
        assert!(set_view_only(&ctx, "nobody", true).is_err());
        let _ = std::fs::remove_dir_all(&ctx.dir);
    }

    /// A phone turns alerts on for itself only, also when it is view only, and they go with it.
    #[tokio::test(flavor = "multi_thread")]
    async fn alerts_are_per_phone_and_leave_with_it() {
        let ctx = test_ctx("alerts");
        let (one, two) = (pair_test_device(&ctx, "p1"), pair_test_device(&ctx, "p2"));
        set_view_only(&ctx, "p1", true).unwrap();
        let base = serve_test(ctx.clone()).await;
        let c = test_client();
        let ask = |token: &str, path: &str, body: Value| c.post(format!("{base}{path}")).header("Authorization", bearer_of(token)).json(&body).send();
        let sub = push::tests::Phone::new("https://web.push.apple.com/abc").sub;
        assert_eq!(c.post(format!("{base}/api/push")).json(&json!({ "sub": sub })).send().await.unwrap().status(), 401);

        let first: Value = ask(&one, "/api/push", json!({})).await.unwrap().json().await.unwrap();
        assert_eq!((&first["on"], &first["names"], first["key"].as_str().unwrap().len()), (&json!(false), &json!(false), 87));
        assert_eq!(ask(&one, "/api/push/test", json!({})).await.unwrap().status(), 409);
        let on: Value = ask(&one, "/api/push", json!({ "sub": sub })).await.unwrap().json().await.unwrap();
        assert_eq!(on, json!({ "key": first["key"], "on": true, "names": false }), "the key stays, and no names unless asked");
        let other: Value = ask(&two, "/api/push", json!({ "names": true })).await.unwrap().json().await.unwrap();
        assert_eq!(other["on"], false);
        let mut odd = sub.clone();
        odd.endpoint = "https://192.168.0.1/".into();
        assert_eq!(ask(&two, "/api/push", json!({ "sub": odd })).await.unwrap().status(), 400);

        let wanted = |k| alert_phones(&ctx, k).into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        let done = notices::PhoneKind::ClaudeDone;
        assert!(wanted(done).is_empty(), "Away from home is off");
        ctx.edit(|c| (c.enabled, c.away) = (true, true)).unwrap();
        assert_eq!(wanted(done), ["p1"]);
        std::fs::write(ctx.dir.join("notify.json"), r#"{"phone":{"claude-done":false}}"#).unwrap();
        assert!(wanted(done).is_empty() && wanted(notices::PhoneKind::CodexWaiting) == ["p1"]);

        // The push service says it is gone: forgotten, unless the phone has a newer one.
        forget_alerts(&ctx, "p1", &odd);
        assert_eq!(wanted(notices::PhoneKind::CodexDone), ["p1"]);
        forget_alerts(&ctx, "p1", &sub);
        assert!(wanted(notices::PhoneKind::CodexDone).is_empty());
        // A reset of the away link ends them for every phone, a lost one too.
        ask(&one, "/api/push", json!({ "sub": sub })).await.unwrap();
        assert_eq!(wanted(notices::PhoneKind::CodexDone), ["p1"]);
        end_alerts(&ctx).unwrap();
        assert!(wanted(notices::PhoneKind::CodexDone).is_empty());
        ask(&one, "/api/push", json!({ "sub": sub })).await.unwrap();
        assert_eq!(ask(&one, "/api/push/off", json!({})).await.unwrap().status(), 200);
        assert!(ctx.load().devices.iter().all(|d| d.alerts.is_none()));
        let _ = std::fs::remove_dir_all(&ctx.dir);
    }

    #[test]
    fn an_alert_never_carries_what_was_said() {
        let ctx = test_ctx("alerttext");
        let line = |id: &str, kind: &str, title: &str| json!({ "id": id, "at": 1.0, "kind": kind, "session_id": format!("s-{id}"), "project": "garden", "title": title, "text": "the secret plan" }).to_string() + "\n";
        let mut seen = std::collections::HashSet::new();
        let old = line("a", "done", "Old");
        assert_eq!(new_replies(&ctx.dir, &old, &mut seen).len(), 1);
        chat_names::set(&ctx.dir, "job-c", "s-c", "My name for it").unwrap();
        let text = format!("{old}{}{}{}", line("b", "waiting", ""), line("c", "done", "Pond"), line("d", "other", ""));
        let fresh = new_replies(&ctx.dir, &text, &mut seen);
        assert_eq!(fresh.iter().map(|a| (a.chat.as_str(), a.name.as_str(), a.kind.waiting())).collect::<Vec<_>>(), [("s-b", "garden", true), ("s-c", "My name for it", false)]);
        // Cut to its newest lines, or emptied: nothing old is news again.
        assert!(new_replies(&ctx.dir, &line("c", "done", "Pond"), &mut seen).is_empty());
        assert!(new_replies(&ctx.dir, "", &mut seen).is_empty());

        let said = |names| String::from_utf8(alert_text(&fresh[1], names)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&said(false)).unwrap(), json!({ "kind": "done", "who": "Claude", "chat": "s-c" }));
        assert_eq!(serde_json::from_str::<Value>(&said(true)).unwrap()["name"], "My name for it");
        assert!(!said(true).contains("secret"));
        let _ = std::fs::remove_dir_all(&ctx.dir);
    }

    #[test]
    fn phones_paired_before_view_only_keep_control() {
        let d: Device = serde_json::from_str(r#"{"id":"a","name":"Phone","hash":"h","created":1,"last_seen":1}"#).unwrap();
        assert!(!d.view_only);
    }

    fn write_test_registry(dir: &std::path::Path, tools: Value) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let p = dir.join("tools.json");
        std::fs::write(&p, serde_json::to_string(&json!({"version":1,"themes":[],"tools":tools})).unwrap()).unwrap();
        p
    }

    async fn mint_cookie(c: &reqwest::Client, base: &str, token: &str) -> String {
        let r = c.post(format!("{base}/api/tool-session")).header("Authorization", format!("Bearer {token}")).send().await.unwrap();
        let sc = r.headers()[header::SET_COOKIE].to_str().unwrap().to_string();
        sc.split(';').next().unwrap().to_string() // hangar_tool=<value>
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn tool_session_endpoint_sets_cookie() {
        let ctx = test_ctx("toolsess");
        let token = pair_test_device(&ctx, "d1");
        let base = serve_test(ctx.clone()).await;
        let c = test_client();
        let url = format!("{base}/api/tool-session");
        assert_eq!(c.post(&url).send().await.unwrap().status(), 401);
        let r = c.post(&url).header("Authorization", format!("Bearer {token}")).send().await.unwrap();
        assert_eq!(r.status(), 200);
        let sc = r.headers()[header::SET_COOKIE].to_str().unwrap().to_string();
        assert!(sc.starts_with("hangar_tool="), "{sc}");
        for f in ["HttpOnly", "SameSite=Strict", "Path=/t/"] {
            assert!(sc.contains(f), "{sc}");
        }
        assert!(!sc.contains("Secure"), "{sc}");
        assert_eq!(r.json::<Value>().await.unwrap(), json!({"ok": true}));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pair_code_works_once() {
        let ctx = test_ctx("paironce");
        let base = serve_test(ctx.clone()).await;
        let c = test_client();
        *ctx.pair.lock().unwrap() = Some(Pairing { code: "424242".into(), until: Instant::now() + Duration::from_secs(600), expires_ms: 0, fails: 0 });
        let r = c.post(format!("{base}/api/pair")).json(&json!({"code":"424242","name":"First"})).send().await.unwrap();
        assert_eq!(r.status(), 200);
        assert!(ctx.pair.lock().unwrap().is_none(), "the pairing window closes once a phone pairs");
        let r = c.post(format!("{base}/api/pair")).json(&json!({"code":"424242","name":"Second"})).send().await.unwrap();
        assert_eq!(r.status(), 401, "the same code can't pair a second phone");
        assert_eq!(ctx.load().devices.len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_damaged_remote_json_unpairs_nobody() {
        let ctx = test_ctx("damaged");
        let token = pair_test_device(&ctx, "d1");
        let base = serve_test(ctx.clone()).await;
        let c = test_client();
        let ask = || c.post(format!("{base}/api/tool-session")).header("Authorization", format!("Bearer {token}")).send();
        assert_eq!(ask().await.unwrap().status(), 200);
        let good = std::fs::read(ctx.path()).unwrap();
        let half = &good[..good.len() / 2];
        std::fs::write(ctx.path(), half).unwrap();
        assert!(ctx.edit(|c| c.enabled = true).unwrap_err().contains("damaged"));
        assert_eq!(std::fs::read(ctx.path()).unwrap(), half, "never saved over");
        assert_eq!(ask().await.unwrap().status(), 200, "a phone that was paired stays so");
        // Hangar started with the damaged file: it can't tell who is paired. A 401 would make the
        // phone forget its pairing.
        *ctx.last.lock().unwrap() = None;
        assert_eq!(ask().await.unwrap().status(), 503);
        std::fs::write(ctx.path(), &good).unwrap();
        assert_eq!(ask().await.unwrap().status(), 200);
        // Unpaired, and the file can't be read right after: still unpaired.
        ctx.edit(|c| c.devices.clear()).unwrap();
        std::fs::write(ctx.path(), half).unwrap();
        assert!(ctx.load().devices.is_empty());
        std::fs::write(ctx.path(), &good).unwrap();
        assert_eq!(ask().await.unwrap().status(), 200);
        // No file at all is a fresh start.
        std::fs::remove_file(ctx.path()).unwrap();
        assert_eq!(ask().await.unwrap().status(), 401);
        std::fs::write(ctx.path(), half).unwrap();
        assert!(ctx.load().devices.is_empty(), "not the phones from before the fresh start");
        std::fs::remove_file(ctx.path()).unwrap();
        ctx.edit(|c| c.enabled = true).unwrap();
    }

    #[tokio::test]
    async fn an_unconfirmed_send_says_so() {
        let said = |e: &str| {
            let r = send_failed(e.to_string());
            async move { serde_json::from_slice::<Value>(&axum::body::to_bytes(r.into_body(), 10_000).await.unwrap()).unwrap() }
        };
        assert_eq!(said("Started, but couldn't read its id").await["unconfirmed"], true);
        assert_eq!(said("The terminal closed before the message was sent.").await["unconfirmed"], Value::Null);
        assert_eq!(said(chats::DIALOG_OPEN).await["dialog"], true);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn idle_device_is_unpaired() {
        let ctx = test_ctx("idle");
        let fresh = pair_test_device(&ctx, "fresh");
        let old = pair_test_device(&ctx, "old");
        let long_ago = now_ms() - (DEVICE_IDLE_DAYS + 1) * 86_400_000;
        ctx.edit(|c| {
            let d = c.devices.iter_mut().find(|d| d.id == "old").unwrap();
            d.created = long_ago;
            d.last_seen = long_ago;
        })
        .unwrap();
        let base = serve_test(ctx.clone()).await;
        let c = test_client();
        assert_eq!(c.post(format!("{base}/api/tool-session")).header("Authorization", format!("Bearer {fresh}")).send().await.unwrap().status(), 200);
        assert_eq!(c.post(format!("{base}/api/tool-session")).header("Authorization", format!("Bearer {old}")).send().await.unwrap().status(), 401);
        let ids: Vec<String> = ctx.load().devices.into_iter().map(|d| d.id).collect();
        assert_eq!(ids, vec!["fresh".to_string()], "the idle phone is removed from the list");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cookie_passes_gate_for_t_paths() {
        let ctx = test_ctx("toolgate");
        let token = pair_test_device(&ctx, "d1");
        let base = serve_test(ctx.clone()).await;
        let c = test_client();
        let cookie = mint_cookie(&c, &base, &token).await;

        assert_eq!(c.get(format!("{base}/t/x/")).send().await.unwrap().status(), 401);
        let r = c.get(format!("{base}/t/x/")).header("Cookie", &cookie).send().await.unwrap();
        assert_eq!(r.status(), 404, "gate passed; no tool x");
        let refreshed = r.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(refreshed.starts_with(&cookie) && refreshed.contains("Max-Age=7200"), "{refreshed}");
        assert_eq!(c.get(format!("{base}/t/x/")).header("Authorization", format!("Bearer {token}")).send().await.unwrap().status(), 404);

        let r = c.get(format!("{base}/t/x/")).header("sec-fetch-mode", "navigate").send().await.unwrap();
        assert_eq!(r.status(), 303);
        assert_eq!(r.headers()[header::LOCATION], "/#open=x&path=%2F");
        let r = c.get(format!("{base}/t/x/a%20b?q=1")).header("sec-fetch-mode", "navigate").send().await.unwrap();
        assert_eq!(r.headers()[header::LOCATION], "/#open=x&path=%2Fa%2520b%3Fq%3D1");

        assert_eq!(c.get(format!("{base}/api/tools")).header("Cookie", &cookie).send().await.unwrap().status(), 401, "never on /api/");
        assert_eq!(c.get(format!("{base}/t/x/")).header("Cookie", "hangar_tool=deadbeef").send().await.unwrap().status(), 401);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn revoked_device_cookie_refused() {
        let ctx = test_ctx("toolrevoke");
        let token = pair_test_device(&ctx, "d1");
        let base = serve_test(ctx.clone()).await;
        let c = test_client();
        let cookie = mint_cookie(&c, &base, &token).await;
        assert_eq!(c.get(format!("{base}/t/x/")).header("Cookie", &cookie).send().await.unwrap().status(), 404);
        ctx.edit(|c| c.devices.retain(|d| d.id != "d1")).unwrap();
        assert_eq!(c.get(format!("{base}/t/x/")).header("Cookie", &cookie).send().await.unwrap().status(), 401);
    }


    /// remote.json is replaced whole: a reader racing a burst of writes never sees half a file
    /// (which `load()` would turn into "no devices" and a 401).
    #[test]
    fn remote_json_never_read_half_written() {
        let ctx = test_ctx("atomic");
        pair_test_device(&ctx, "d1");
        let writer = {
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                for i in 0..300 {
                    ctx.edit(|c| c.devices[0].last_seen = i).unwrap();
                }
            })
        };
        let (mut reads, mut bad) = (0, Vec::new());
        while !writer.is_finished() {
            reads += 1;
            match std::fs::read_to_string(ctx.path()) {
                Ok(t) if serde_json::from_str::<Config>(&t).is_ok_and(|c| c.devices.len() == 1) => {}
                Ok(t) => bad.push(format!("parse: {:?}", t.chars().take(40).collect::<String>())),
                Err(e) => bad.push(format!("read: {e}")),
            }
        }
        writer.join().unwrap();
        assert!(bad.is_empty(), "{} of {reads} reads were bad, first: {}", bad.len(), bad[0]);
        assert_eq!(ctx.load().devices[0].last_seen, 299);
    }

    /// A stand-in tool on 127.0.0.1:0. Unknown paths echo the request back as JSON.
    async fn fake_tool() -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let app = Router::new()
            .route("/page", get(|| async { ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], "<html><body>hi</body></html>") }))
            .route("/redir-root", get(|| async { (StatusCode::FOUND, [(header::LOCATION, "/inside".to_string())]) }))
            .route("/redir-abs", get(move || async move { (StatusCode::FOUND, [(header::LOCATION, format!("http://127.0.0.1:{port}/abs"))]) }))
            .route("/redir-rel", get(|| async { (StatusCode::FOUND, [(header::LOCATION, "next".to_string())]) }))
            .route("/set-cookie", get(|| async { ([(header::SET_COOKIE, "s=1")], "ok") }))
            .fallback(|req: Request| async move {
                let (parts, body) = req.into_parts();
                let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
                let headers: serde_json::Map<String, Value> = parts.headers.iter().map(|(k, v)| (k.to_string(), json!(v.to_str().unwrap_or("")))).collect();
                Json(json!({
                    "method": parts.method.as_str(),
                    "path": parts.uri.path(),
                    "query": parts.uri.query(),
                    "body_len": body.len(),
                    "headers": headers,
                }))
            });
        tokio::spawn(async move {
            let _ = axum::serve(l, app).await;
        });
        port
    }

    /// A port nothing listens on.
    fn closed_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    fn proxy_ctx(port: u16, down_port: u16) -> Arc<Ctx> {
        let dir = std::env::temp_dir().join(format!("hangar-proxy-{}-{}", std::process::id(), random_hex(3)));
        let tool = |id: &str, name: &str, url: String, extra: Value| {
            let mut v = json!({ "id": id, "name": name, "theme": "utility", "kind": "web", "url": url });
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v
        };
        let reg = write_test_registry(
            &dir,
            json!([
                tool("nt", "Notes", format!("http://127.0.0.1:{port}/"), json!({ "phone_open": true })),
                tool("plain", "Plain", format!("http://127.0.0.1:{port}/"), json!({})),
                tool("hidden", "Hidden", format!("http://127.0.0.1:{port}/"), json!({ "phone_open": true, "phone": false })),
                tool("remote-ish", "Remote-ish", "http://example.com/".into(), json!({ "phone_open": true })),
                tool("down", "Down Tool", format!("http://127.0.0.1:{down_port}/"), json!({ "phone_open": true })),
            ]),
        );
        Ctx::with_registry(dir, reg)
    }

    /// (base, bearer token) for a proxy test server with one paired phone.
    async fn proxy_setup() -> (Arc<Ctx>, String, String) {
        let ctx = proxy_ctx(fake_tool().await, closed_port());
        let token = pair_test_device(&ctx, "d1");
        let base = serve_test(ctx.clone()).await;
        (ctx, base, token)
    }

    fn bearer_of(token: &str) -> String {
        format!("Bearer {token}")
    }

    /// Status of a GET sent byte for byte (reqwest would tidy `%2e%2e` and `\` away before sending).
    async fn raw_get_status(base: &str, path: &str, token: &str) -> u16 {
        use std::io::{Read, Write};
        let addr = base.strip_prefix("http://").unwrap().to_string();
        let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n");
        tokio::task::spawn_blocking(move || {
            let mut s = std::net::TcpStream::connect(&addr).unwrap();
            s.write_all(req.as_bytes()).unwrap();
            let mut out = Vec::new();
            let _ = s.read_to_end(&mut out);
            String::from_utf8_lossy(&out)[9..12].parse().unwrap()
        })
        .await
        .unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_requires_auth() {
        let (_ctx, base, _token) = proxy_setup().await;
        let c = test_client();
        assert_eq!(c.get(format!("{base}/t/nt/x")).send().await.unwrap().status(), 401);
        let r = c.get(format!("{base}/t/nt/page?a=1")).header("sec-fetch-mode", "navigate").send().await.unwrap();
        assert_eq!(r.status(), 303);
        assert_eq!(r.headers()[header::LOCATION], "/#open=nt&path=%2Fpage%3Fa%3D1");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_forwards_with_bearer_and_cookie() {
        let (_ctx, base, token) = proxy_setup().await;
        let c = test_client();
        let r = c.get(format!("{base}/t/nt/api/echo")).header("Authorization", bearer_of(&token)).send().await.unwrap();
        assert_eq!(r.status(), 200);
        assert!(r.headers().get(header::SET_COOKIE).is_none(), "a Bearer request gets no cookie");
        assert_eq!(r.json::<Value>().await.unwrap()["path"], "/api/echo");

        let cookie = mint_cookie(&c, &base, &token).await;
        let r = c.get(format!("{base}/t/nt/api/echo")).header("Cookie", &cookie).send().await.unwrap();
        assert_eq!(r.status(), 200);
        let sc = r.headers()[header::SET_COOKIE].to_str().unwrap().to_string();
        assert!(sc.starts_with(&cookie) && sc.contains("Max-Age=7200") && !sc.contains("Secure"), "{sc}");
        assert_eq!(r.json::<Value>().await.unwrap()["path"], "/api/echo");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_strips_secrets_from_upstream_request() {
        let (_ctx, base, token) = proxy_setup().await;
        let c = test_client();
        let cookie = mint_cookie(&c, &base, &token).await;
        let r = c
            .post(format!("{base}/t/nt/api/echo?x=1&y=two"))
            .header("Authorization", bearer_of(&token))
            .header("Cookie", format!("{cookie}; other=1"))
            .header("content-type", "text/plain")
            .body("abc")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let echo: Value = r.json().await.unwrap();
        assert_eq!(echo["method"], "POST");
        assert_eq!(echo["query"], "x=1&y=two");
        assert_eq!(echo["body_len"], 3);
        let h = &echo["headers"];
        assert_eq!(h["content-type"], "text/plain");
        for k in ["authorization", "cookie"] {
            assert!(h.get(k).is_none(), "{k} reached the tool: {h}");
        }
        assert_eq!(h["x-forwarded-prefix"], "/t/nt");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_rewrites_redirects() {
        let (_ctx, base, token) = proxy_setup().await;
        let c = test_client();
        for (path, want) in [("redir-root", "/t/nt/inside"), ("redir-abs", "/t/nt/abs"), ("redir-rel", "next")] {
            let r = c.get(format!("{base}/t/nt/{path}")).header("Authorization", bearer_of(&token)).send().await.unwrap();
            assert_eq!(r.status(), 302, "{path}");
            assert_eq!(r.headers()[header::LOCATION], want, "{path}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_adds_trailing_slash() {
        let (_ctx, base, token) = proxy_setup().await;
        let r = test_client().get(format!("{base}/t/nt")).header("Authorization", bearer_of(&token)).send().await.unwrap();
        assert_eq!(r.status(), 308);
        assert_eq!(r.headers()[header::LOCATION], "/t/nt/");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_refuses_unlisted_tools() {
        let (_ctx, base, token) = proxy_setup().await;
        let c = test_client();
        for id in ["plain", "hidden", "nope"] {
            let r = c.get(format!("{base}/t/{id}/")).header("Authorization", bearer_of(&token)).send().await.unwrap();
            assert_eq!(r.status(), 404, "{id}");
            assert_eq!(r.json::<Value>().await.unwrap(), json!({"error": "No phone page for that tool."}));
        }
        let r = c.get(format!("{base}/t/remote-ish/")).header("Authorization", bearer_of(&token)).send().await.unwrap();
        assert_eq!(r.status(), 403);
        assert_eq!(r.json::<Value>().await.unwrap(), json!({"error": "That tool isn't on this PC."}));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_rejects_path_tricks() {
        let (_ctx, base, token) = proxy_setup().await;
        for path in ["/t/nt/%2e%2e/x", "/t/nt/a/%2E%2e/x", "/t/nt/a%2Fb", "/t/nt/a%5cb", "/t/nt//evil.com/x"] {
            assert_eq!(raw_get_status(&base, path, &token).await, 400, "{path}");
        }
        let r = test_client().get(format!("{base}/t/nt/@example.com/x")).header("Authorization", bearer_of(&token)).send().await.unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.json::<Value>().await.unwrap()["path"], "/@example.com/x");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_body_limit_413() {
        let (_ctx, base, token) = proxy_setup().await;
        let big = vec![b'x'; toolproxy::BODY_MAX + 1];
        let r = test_client().post(format!("{base}/t/nt/api/echo")).header("Authorization", bearer_of(&token)).body(big).send().await.unwrap();
        assert_eq!(r.status(), 413);
        assert_eq!(r.json::<Value>().await.unwrap(), json!({"error": "That's over 25 MB."}));
        let ok = vec![b'x'; toolproxy::BODY_MAX];
        let r = test_client().post(format!("{base}/t/nt/api/echo")).header("Authorization", bearer_of(&token)).body(ok).send().await.unwrap();
        assert_eq!(r.json::<Value>().await.unwrap()["body_len"], toolproxy::BODY_MAX);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_upstream_down_502() {
        let (_ctx, base, token) = proxy_setup().await;
        let r = test_client().get(format!("{base}/t/down/")).header("Authorization", bearer_of(&token)).send().await.unwrap();
        assert_eq!(r.status(), 502);
        assert_eq!(r.json::<Value>().await.unwrap(), json!({"error": "Down Tool isn't running and didn't start."}));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_drops_upstream_set_cookie() {
        let (_ctx, base, token) = proxy_setup().await;
        let r = test_client().get(format!("{base}/t/nt/set-cookie")).header("Authorization", bearer_of(&token)).send().await.unwrap();
        assert_eq!(r.status(), 200);
        assert!(r.headers().get(header::SET_COOKIE).is_none());
        assert_eq!(r.text().await.unwrap(), "ok");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_injects_back_link_in_html() {
        let (_ctx, base, token) = proxy_setup().await;
        let c = test_client();
        let get = |dest: Option<&'static str>, accept: &'static str| {
            let mut r = c.get(format!("{base}/t/nt/page")).header("Authorization", bearer_of(&token)).header("accept", accept);
            if let Some(d) = dest {
                r = r.header("sec-fetch-dest", d);
            }
            r
        };
        // A document load (Fetch Metadata, or an older browser asking for HTML) gets the link.
        for req in [get(Some("document"), "*/*"), get(None, "text/html,application/xhtml+xml")] {
            let page = req.send().await.unwrap().text().await.unwrap();
            let (link, end) = (page.find(r#"id="hangar-back""#).expect("back link"), page.find("</body>").unwrap());
            assert!(link < end && page.starts_with("<html><body>hi<style>"), "{page}");
        }
        let echo = c.get(format!("{base}/t/nt/api/echo")).header("Authorization", bearer_of(&token)).send().await.unwrap().text().await.unwrap();
        assert!(!echo.contains("hangar-back"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn proxy_no_back_link_for_fetched_html() {
        let (_ctx, base, token) = proxy_setup().await;
        let c = test_client();
        // A tool's own fetch/XHR of an HTML fragment must come back exactly as the tool sent it.
        for (dest, mode, accept) in [("empty", "cors", "text/html"), ("iframe", "navigate", "text/html"), ("", "", "*/*")] {
            let mut r = c.get(format!("{base}/t/nt/page")).header("Authorization", bearer_of(&token)).header("accept", accept);
            if !dest.is_empty() {
                r = r.header("sec-fetch-dest", dest).header("sec-fetch-mode", mode);
            }
            let res = r.send().await.unwrap();
            assert_eq!(res.status(), 200);
            assert_eq!(res.text().await.unwrap(), "<html><body>hi</body></html>", "dest {dest:?}");
        }
    }

    #[test]
    fn open_tools_lists_only_phone_open() {
        let tool = |id: &str, extra: &str| -> registry::Tool {
            serde_json::from_str(&format!(
                r#"{{"id":"{id}","name":"{id}","theme":"utility","kind":"web","url":"http://127.0.0.1:1/"{extra}}}"#
            ))
            .unwrap()
        };
        let reg = registry::Registry {
            version: 1,
            themes: vec![],
            tools: vec![
                tool("other", r#","phone_open":true"#),
                tool("notes", r##","phone_open":true,"phone_icon":"book","phone_color":"#aabbcc""##),
                tool("plain", ""),
                tool("hidden", r#","phone_open":true,"phone":false"#),
            ],
        };
        let ids: Vec<_> = open_tools(&reg).iter().map(|v| v["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(ids, vec!["other", "notes"]);
        let looks: Vec<_> = open_tools(&reg).iter().map(|v| (v["icon"].clone(), v["color"].clone())).collect();
        assert_eq!(looks, vec![(json!(""), json!("")), (json!("book"), json!("#aabbcc"))]);
    }

    async fn upload_post(base: &str, token: Option<&str>, query: &str, body: Vec<u8>) -> reqwest::Response {
        let mut r = test_client().post(format!("{base}/api/chat/upload{query}")).body(body);
        if let Some(t) = token {
            r = r.header("Authorization", format!("Bearer {t}"));
        }
        r.send().await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_needs_token() {
        let base = serve_test(test_ctx("upauth")).await;
        assert_eq!(upload_post(&base, None, "?name=a.jpg", vec![1]).await.status(), 401);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_accepts_heic_and_sanitizes() {
        let ctx = test_ctx("upok");
        let token = pair_test_device(&ctx, "d1");
        let base = serve_test(ctx.clone()).await;
        let r = upload_post(&base, Some(&token), "?name=..%2F..%2FIMG%200042.HEIC", vec![7; 10]).await;
        assert_eq!(r.status(), 200);
        let v: Value = r.json().await.unwrap();
        let p = PathBuf::from(v["path"].as_str().unwrap());
        assert!(p.is_absolute());
        assert_eq!(p.parent().unwrap(), ctx.dir.join("uploads").join(uploads::local_date()));
        assert!(p.to_str().unwrap().ends_with("-IMG_0042.HEIC"));
        assert_eq!(v["size"], 10);
        assert_eq!(v["name"], p.file_name().unwrap().to_str().unwrap());
        assert_eq!(std::fs::read(&p).unwrap(), vec![7; 10]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn chat_list_names_pictures_and_thumb_serves_them() {
        let ctx = test_ctx("thumbget");
        let token = pair_test_device(&ctx, "d1");
        let jpg = [0xFFu8, 0xD8, 0xFF, 0xE0, 5, 6];
        chat_thumbs::set(&ctx.dir, "project", "D:/Work/Game", Some(&jpg)).unwrap();
        let list = json!([{ "id": "job1", "session_id": "sess-1", "cwd": "D:\\Work\\Game", "name": "a" }, { "id": "job2", "session_id": "sess-2", "cwd": "D:\\Other", "name": "b" }]);
        let out = with_colors(list, &ctx.dir);
        let name = out[0]["thumb"].as_str().expect("the project's picture").to_string();
        assert!(out[1].get("thumb").is_none());
        let base = serve_test(ctx.clone()).await;
        let get = |f: &str, auth: bool| {
            let mut r = test_client().get(format!("{base}/api/chat/thumb")).query(&[("f", f)]);
            if auth {
                r = r.header("Authorization", format!("Bearer {token}"));
            }
            r.send()
        };
        assert_eq!(get(&name, false).await.unwrap().status(), 401);
        let r = get(&name, true).await.unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(r.bytes().await.unwrap().to_vec(), jpg);
        for bad in ["../chat-thumbs.json", "../remote.json", "ffffffff.jpg", ""] {
            assert_eq!(get(bad, true).await.unwrap().status(), 404, "{bad}");
        }
    }

    #[test]
    fn chat_list_names_the_project_and_uses_its_picture() {
        let ctx = test_ctx("projlist");
        let projects = vec![chat_projects::Project { name: "Game".into(), group: "Games".into(), path: "D:\\Work\\Game".into() }];
        let jpg = [0xFFu8, 0xD8, 0xFF, 0xE0, 5, 6];
        chat_thumbs::set(&ctx.dir, "project", "D:/Work/Game", Some(&jpg)).unwrap();
        chat_thumbs::set(&ctx.dir, "chat", "sess-2", Some(&jpg)).unwrap();
        chat_projects::set(&ctx.dir, "sess-1", Some("Game")).unwrap();
        chat_projects::set(&ctx.dir, "sess-2", Some("Game")).unwrap();
        let list = json!([
            { "id": "job1", "session_id": "sess-1", "cwd": "D:\\Work", "name": "a" },
            { "id": "job2", "session_id": "sess-2", "cwd": "D:\\Work", "name": "b" },
            { "id": "job3", "session_id": "sess-3", "cwd": "D:\\Work", "name": "c" }
        ]);
        let out = with_projects(with_colors(list, &ctx.dir), &ctx.dir, &projects);
        assert_eq!(out[0]["project"], "Game");
        assert_eq!(out[0]["project_group"], "Games");
        let project_pic = out[0]["thumb"].as_str().expect("the project's picture").to_string();
        assert_ne!(out[1]["thumb"], project_pic, "a chat's own picture is kept");
        assert!(out[1]["thumb"].is_string());
        assert!(out[2].get("project").is_none() && out[2].get("thumb").is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn file_serves_uploaded_pictures_only() {
        let ctx = test_ctx("fileget");
        let token = pair_test_device(&ctx, "d1");
        let base = serve_test(ctx.clone()).await;
        let up: Value = upload_post(&base, Some(&token), "?name=shot.jpg", vec![9; 20]).await.json().await.unwrap();
        let path = up["path"].as_str().unwrap().to_string();
        let get = |p: String, t: Option<&str>| {
            let mut r = test_client().get(format!("{base}/api/chat/file")).query(&[("path", p)]);
            if let Some(t) = t {
                r = r.header("Authorization", format!("Bearer {t}"));
            }
            r.send()
        };
        assert_eq!(get(path.clone(), None).await.unwrap().status(), 401);
        let r = get(path.clone(), Some(&token)).await.unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(r.bytes().await.unwrap().to_vec(), vec![9; 20]);
        // Anything that is not a picture in uploads/<date>/ is refused.
        std::fs::write(ctx.dir.join("remote.png"), b"x").unwrap();
        let doc: Value = upload_post(&base, Some(&token), "?name=a.pdf", vec![1]).await.json().await.unwrap();
        let outside = ctx.dir.join("remote.png").to_string_lossy().into_owned();
        for bad in [outside, doc["path"].as_str().unwrap().to_string(), r"C:\Windows\win.ini".to_string(), String::new()] {
            assert_eq!(get(bad.clone(), Some(&token)).await.unwrap().status(), 404, "{bad}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_refuses_bad_type() {
        let ctx = test_ctx("upbad");
        let token = pair_test_device(&ctx, "d1");
        let base = serve_test(ctx).await;
        assert_eq!(upload_post(&base, Some(&token), "?name=x.exe", vec![1]).await.status(), 415);
        assert_eq!(upload_post(&base, Some(&token), "?name=noext", vec![1]).await.status(), 415);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_empty_400() {
        let ctx = test_ctx("upempty");
        let token = pair_test_device(&ctx, "d1");
        let base = serve_test(ctx).await;
        assert_eq!(upload_post(&base, Some(&token), "?name=a.jpg", vec![]).await.status(), 400);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_too_big_413() {
        let ctx = test_ctx("upbig");
        let token = pair_test_device(&ctx, "d1");
        let base = serve_test(ctx).await;
        assert_eq!(upload_post(&base, Some(&token), "?name=a.jpg", vec![0; uploads::UPLOAD_MAX + 1]).await.status(), 413);
    }


}
