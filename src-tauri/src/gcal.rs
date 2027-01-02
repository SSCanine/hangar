//! Google Calendar on the Calendar page, read only (the page side is src/lib/gcal.ts and
//! src/components/GoogleCalendar.tsx).
//!
//! Each person brings their own Google "Desktop app" client; Hangar ships none. The sign-in asks
//! for `calendar.readonly` and nothing else, so nothing in Google can be changed from here. The
//! client, the sign-in and the copied events are one file, sealed for this Windows user
//! (`calendar\google.bin` in the local app data folder). Access tokens are never saved.
//!
//! Google expands repeating events itself (`singleEvents`), so every row is one occurrence. Times
//! are kept as Google wrote them, offset included, and the page shows them in the PC's time zone.

use crate::dot_mail::{browser_reply, protect, random};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::{Client as Http, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Mutex;

const SCOPE: &str = "https://www.googleapis.com/auth/calendar.readonly";
const DAY_MS: i64 = 86_400_000;
const BACK: i64 = 60 * DAY_MS;
const AHEAD: i64 = 400 * DAY_MS;
const MAX_PAGES: usize = 10;
const MAX_ANSWER: usize = 24_000_000;
const SIGN_IN_WAIT: Duration = Duration::from_secs(300);
/// Only what a row needs is asked for. Other guests are never fetched (see `maxAttendees`).
const FIELDS: &str = "nextPageToken,defaultReminders,items(id,status,eventType,summary,description,location,htmlLink,start,end,reminders,attendees(self,responseStatus))";
const NET: &str = "Couldn't reach Google. Check the internet connection.";
const AGAIN: &str = "Google ended this sign-in. Press Sign in again.";
const BAD_CLIENT: &str = "That isn't a Google Desktop app file. It should start with {\"installed\": and come from Download JSON.";

/// Where Google answers. The tests put a made-up Google here.
#[derive(Clone)]
struct Google {
    auth: String,
    token: String,
    revoke: String,
    api: String,
}

impl Google {
    fn real() -> Self {
        Google {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            api: "https://www.googleapis.com/calendar/v3".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct Client {
    id: String,
    /// Google's own pages call it optional for desktop apps.
    secret: String,
    project: String,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct Cal {
    id: String,
    name: String,
    on: bool,
    primary: bool,
    /// When it was turned on (ms): events that began before that never remind.
    since: i64,
}

/// One event, or one day of a repeating one.
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct Row {
    id: String,
    calendar: String,
    title: String,
    notes: String,
    place: String,
    link: String,
    /// An RFC 3339 time, or YYYY-MM-DD for an all-day event.
    start: String,
    /// Exclusive, like Google's: the day after the last one for an all-day event.
    end: String,
    all_day: bool,
    /// Minutes before the start, from Google's own pop-up reminder.
    remind: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct Vault {
    client: Option<Client>,
    refresh: String,
    /// When Google said this sign-in ends (ms), if it did.
    ends: Option<i64>,
    account: String,
    calendars: Vec<Cal>,
    alerts: bool,
    synced: i64,
    error: String,
    /// Only a new sign-in helps.
    again: bool,
    events: Vec<Row>,
}

#[derive(Serialize, Debug, Default)]
pub struct Status {
    /// A Google client was added.
    ready: bool,
    project: String,
    connected: bool,
    connecting: bool,
    account: String,
    ends: Option<i64>,
    calendars: Vec<Cal>,
    alerts: bool,
    synced: i64,
    error: String,
    again: bool,
    /// The saved file can't be opened: only starting over helps.
    broken: bool,
    events: Vec<Row>,
}

enum Fail {
    Again,
    Other(String),
}

impl From<Fail> for String {
    fn from(f: Fail) -> String {
        match f {
            Fail::Again => AGAIN.into(),
            Fail::Other(s) => s,
        }
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64
}

/// Plain text only: no control characters (line breaks stay when `lines`), at most `max` long.
fn clean(s: &str, max: usize, lines: bool) -> String {
    s.chars().filter(|c| !c.is_control() || (lines && *c == '\n')).take(max).collect::<String>().trim().to_string()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

/// The downloaded client file. A "Web application" client can't sign in from a PC, so it is refused.
fn read_client(raw: &str) -> Result<Client, String> {
    if raw.len() > 65_536 {
        return Err(BAD_CLIENT.into());
    }
    let v: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}').trim()).map_err(|_| BAD_CLIENT)?;
    if v["web"].is_object() {
        return Err("That is a Web application client. Make one with the type Desktop app.".into());
    }
    let c = &v["installed"];
    let id = text(c, "client_id").trim();
    if !id.ends_with(".apps.googleusercontent.com") || id.len() > 300 {
        return Err(BAD_CLIENT.into());
    }
    let project = text(c, "project_id");
    let plain = project.len() <= 100 && project.chars().all(|c| c.is_ascii_alphanumeric() || "-.:".contains(c));
    Ok(Client { id: id.into(), secret: text(c, "client_secret").trim().into(), project: if plain { project.into() } else { String::new() } })
}

/// A description (Google sends HTML) as plain text: tags go, the ones that end a line become a
/// line break, and the usual entities are read.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        let Some(end) = rest.find('>').filter(|_| tag) else {
            out.push('<');
            rest = &rest[1..];
            continue;
        };
        let name = rest[1..end].to_ascii_lowercase();
        if name.starts_with("br") || ["/p", "/div", "/li", "/ul", "/ol", "/h"].iter().any(|t| name.starts_with(t)) {
            out.push('\n');
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    for (from, to) in [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")] {
        out = out.replace(from, to);
    }
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    out
}

/// The pop-up closest to the start, in a list of reminders (email ones are Google's to send).
fn popup(list: &Value) -> Option<i64> {
    let minutes = list.as_array()?.iter().filter(|r| text(r, "method") == "popup").filter_map(|r| r["minutes"].as_i64());
    minutes.filter(|m| (0..=40_320).contains(m)).min()
}

/// One of Google's events as a row, or None for one that isn't shown: canceled, declined, or a
/// note of where someone works.
fn row(e: &Value, calendar: &str, defaults: &Value) -> Option<Row> {
    let declined = e["attendees"].as_array().into_iter().flatten().any(|a| a["self"] == true && a["responseStatus"] == "declined");
    if declined || e["status"] == "cancelled" || e["eventType"] == "workingLocation" {
        return None;
    }
    let all_day = e["start"]["date"].is_string();
    let key = if all_day { "date" } else { "dateTime" };
    let (start, end) = (text(&e["start"], key), text(&e["end"], key));
    if start.is_empty() || start.len() > 40 || end.len() > 40 || text(e, "id").is_empty() {
        return None;
    }
    // The calendar's default reminder is for events with a time.
    let remind = if e["reminders"]["useDefault"] == true { popup(defaults).filter(|_| !all_day) } else { popup(&e["reminders"]["overrides"]) };
    let title = clean(text(e, "summary"), 300, false);
    Some(Row {
        id: text(e, "id").chars().take(1100).collect(),
        calendar: calendar.into(),
        title: if title.is_empty() { "(No title)".into() } else { title },
        notes: clean(&plain(text(e, "description")), 4000, true),
        place: clean(text(e, "location"), 500, false),
        link: clean(text(e, "htmlLink"), 2000, false),
        start: start.into(),
        end: if end.is_empty() { start.into() } else { end.into() },
        all_day,
        remind,
    })
}

/// The account's calendars. What was on stays on; a new one starts off, except the main one.
fn calendars(items: &[Value], old: &[Cal], at: i64) -> Vec<Cal> {
    let mut out: Vec<Cal> = items
        .iter()
        .filter(|c| !text(c, "id").is_empty())
        .map(|c| {
            let id = text(c, "id").to_string();
            let primary = c["primary"] == true;
            let before = old.iter().find(|o| o.id == id);
            let name = clean(c["summaryOverride"].as_str().unwrap_or(text(c, "summary")), 120, false);
            Cal { name: if name.is_empty() { id.clone() } else { name }, on: before.map_or(primary, |o| o.on), since: before.map_or(at, |o| o.since), primary, id }
        })
        .collect();
    out.sort_by_key(|c| (!c.primary, c.name.to_lowercase()));
    out
}

fn http() -> Result<Http, String> {
    let mut b = Http::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(30)).https_only(!cfg!(test));
    if cfg!(test) {
        b = b.no_proxy();
    }
    b.build().map_err(|_| NET.into())
}

/// Google's answer. Its error texts are turned into ours; nothing of a secret is ever repeated.
async fn answer(r: reqwest::RequestBuilder) -> Result<Value, Fail> {
    let net = |_| Fail::Other(NET.into());
    let mut r = r.send().await.map_err(net)?;
    let code = r.status().as_u16();
    let mut b = Vec::new();
    while let Some(part) = r.chunk().await.map_err(net)? {
        if b.len() + part.len() > MAX_ANSWER {
            return Err(Fail::Other("Google sent more than Hangar can read at once.".into()));
        }
        b.extend_from_slice(&part);
    }
    let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
    if (200..300).contains(&code) {
        return if v.is_object() { Ok(v) } else { Err(Fail::Other("Google's answer couldn't be read.".into())) };
    }
    let oauth = text(&v, "error");
    let off = v["error"]["errors"][0]["reason"] == "accessNotConfigured" || text(&v["error"], "message").contains("has not been used");
    Err(match code {
        _ if oauth == "invalid_grant" => Fail::Again,
        _ if oauth == "invalid_client" || oauth == "deleted_client" => Fail::Other("Google doesn't accept this client any more. Disconnect, remove the Google client, and add a new one.".into()),
        401 => Fail::Again,
        403 if off => Fail::Other("The Google Calendar API is off in your Google project. Turn it on, wait a minute, then try again.".into()),
        403 | 429 => Fail::Other(format!("Google refused for now ({code}). Hangar tries again in a few minutes.")),
        _ => Fail::Other(format!("Google answered with an error ({code}).")),
    })
}

/// What one pull brought.
struct Pulled {
    calendars: Vec<Cal>,
    events: Vec<Row>,
    /// Calendars that couldn't be read this time: their old rows stay.
    missed: Vec<String>,
    note: String,
}

pub struct Desk {
    path: PathBuf,
    google: Google,
    /// Held for every read-change-save of the file, never during a call to Google.
    file: Mutex<()>,
    pulling: Mutex<()>,
    /// The sign-in being waited for. A newer one, Cancel or Disconnect moves it on.
    attempt: Arc<AtomicU64>,
    connecting: AtomicBool,
}

impl Desk {
    pub fn new(local_data: &Path) -> Self {
        Self::at(local_data.join("calendar").join("google.bin"), Google::real())
    }

    fn at(path: PathBuf, google: Google) -> Self {
        Desk { path, google, file: Mutex::new(()), pulling: Mutex::new(()), attempt: Arc::default(), connecting: AtomicBool::new(false) }
    }

    fn load(&self) -> Result<Vault, String> {
        match std::fs::read(&self.path) {
            Ok(b) => protect(&b, false)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .ok_or_else(|| "The saved Google sign-in can't be opened on this PC. Start over to set it up again.".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vault { alerts: true, ..Default::default() }),
            Err(_) => Err("Couldn't read the saved Google sign-in. Try again in a moment.".into()),
        }
    }

    fn save(&self, v: &Vault) -> Result<(), String> {
        let b = serde_json::to_vec(v).map_err(|e| e.to_string())?;
        let b = protect(&b, true).map_err(|_| "Windows couldn't encrypt the Google sign-in, so nothing was saved.")?;
        crate::fsx::write_atomic(&self.path, &b).map_err(|_| "Couldn't save the Google sign-in. Check free disk space.".into())
    }

    async fn read(&self) -> Result<Vault, String> {
        let _held = self.file.lock().await;
        self.load()
    }

    async fn change(&self, f: impl FnOnce(&mut Vault) -> Result<(), String>) -> Result<(), String> {
        let _held = self.file.lock().await;
        let mut v = self.load()?;
        f(&mut v)?;
        self.save(&v)
    }

    async fn status(&self) -> Status {
        let connecting = self.connecting.load(Ordering::SeqCst);
        match self.read().await {
            Err(error) => Status { broken: true, error, connecting, ..Default::default() },
            Ok(v) => Status {
                ready: v.client.is_some(),
                project: v.client.map(|c| c.project).unwrap_or_default(),
                connected: !v.refresh.is_empty(),
                connecting,
                account: v.account,
                ends: v.ends,
                calendars: v.calendars,
                alerts: v.alerts,
                synced: v.synced,
                error: v.error,
                again: v.again,
                broken: false,
                events: v.events,
            },
        }
    }

    async fn set_client(&self, raw: &str) -> Result<(), String> {
        let c = read_client(raw)?;
        self.change(|v| {
            if !v.refresh.is_empty() {
                return Err("Disconnect Google Calendar first.".into());
            }
            v.client = Some(c);
            v.error.clear();
            Ok(())
        })
        .await
    }

    async fn set(&self, on: &[String], alerts: bool) -> Result<(), String> {
        self.change(|v| {
            let at = now();
            for c in &mut v.calendars {
                let want = on.contains(&c.id);
                if want && (!c.on || (alerts && !v.alerts)) {
                    c.since = at;
                }
                c.on = want;
            }
            v.alerts = alerts;
            let cals = &v.calendars;
            v.events.retain(|e| cals.iter().any(|c| c.on && c.id == e.calendar));
            Ok(())
        })
        .await
    }

    fn cancel(&self) {
        self.attempt.fetch_add(1, Ordering::SeqCst);
        self.connecting.store(false, Ordering::SeqCst);
    }

    /// Signs in through the browser, then keeps the sign-in. Waits until the person is done there.
    async fn connect(&self, open: impl Fn(&str) -> Result<(), String>) -> Result<(), String> {
        let mine = self.attempt.fetch_add(1, Ordering::SeqCst) + 1;
        self.connecting.store(true, Ordering::SeqCst);
        let done = self.sign_in(mine, open).await;
        // When a newer sign-in is waiting by now, it is still connecting.
        if self.attempt.load(Ordering::SeqCst) == mine {
            self.connecting.store(false, Ordering::SeqCst);
        }
        done
    }

    async fn sign_in(&self, mine: u64, open: impl Fn(&str) -> Result<(), String>) -> Result<(), String> {
        let before = self.read().await?;
        let client = before.client.clone().ok_or("Add your Google client first.")?;
        let (verifier, state) = (random()?, random()?);
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|_| "Couldn't start waiting for Google's answer.")?;
        let redirect = format!("http://127.0.0.1:{}/", listener.local_addr().map_err(|e| e.to_string())?.port());
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let mut url = Url::parse(&self.google.auth).map_err(|e| e.to_string())?;
        url.query_pairs_mut().extend_pairs([
            ("client_id", &*client.id),
            ("redirect_uri", &*redirect),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("state", &*state),
            ("code_challenge", &*challenge),
            ("code_challenge_method", "S256"),
            ("access_type", "offline"),
            ("prompt", "consent select_account"),
        ]);
        open(url.as_str())?;
        let attempt = self.attempt.clone();
        let code = tauri::async_runtime::spawn_blocking(move || wait(listener, &state, || attempt.load(Ordering::SeqCst) == mine))
            .await
            .map_err(|e| e.to_string())??;

        let http = http()?;
        let mut form = vec![("client_id", &*client.id), ("redirect_uri", &*redirect), ("grant_type", "authorization_code"), ("code", &*code), ("code_verifier", &*verifier)];
        if !client.secret.is_empty() {
            form.push(("client_secret", &*client.secret));
        }
        let got = answer(http.post(&self.google.token).form(&form)).await?;
        let (access, refresh) = (text(&got, "access_token"), text(&got, "refresh_token").to_string());
        if !text(&got, "scope").split_whitespace().any(|s| s == SCOPE) {
            return Err("Google signed in without the calendar permission. Connect again and tick the box that lets it see your calendars.".into());
        }
        if access.is_empty() || refresh.is_empty() {
            return Err("Google's answer was incomplete. Connect again.".into());
        }
        let list = self.list(&http, access).await?;
        let account = list.iter().find(|c| c["primary"] == true).map(|c| clean(text(c, "id"), 254, false)).unwrap_or_default();
        let at = now();
        let ends = got["refresh_token_expires_in"].as_i64().filter(|s| *s > 0).map(|s| at.saturating_add(s.saturating_mul(1000)));
        self.change(|v| {
            // Canceled, disconnected or started again while Google answered.
            if self.attempt.load(Ordering::SeqCst) != mine {
                return Err("Sign-in canceled.".into());
            }
            if v.account != account {
                v.calendars.clear();
                v.events.clear();
            }
            v.calendars = calendars(&list, &v.calendars, at);
            (v.refresh, v.account, v.ends, v.again, v.synced) = (refresh, account.clone(), ends, false, 0);
            v.error.clear();
            Ok(())
        })
        .await?;
        if !before.refresh.is_empty() && before.account != account {
            let _ = self.revoke(&before.refresh).await;
        }
        Ok(())
    }

    async fn list(&self, http: &Http, access: &str) -> Result<Vec<Value>, Fail> {
        let mut all = vec![];
        let mut page = String::new();
        for _ in 0..MAX_PAGES {
            let mut q = vec![("maxResults", "250")];
            if !page.is_empty() {
                q.push(("pageToken", &page));
            }
            let v = answer(http.get(format!("{}/users/me/calendarList", self.google.api)).query(&q).bearer_auth(access)).await?;
            all.extend(v["items"].as_array().into_iter().flatten().cloned());
            page = text(&v, "nextPageToken").to_string();
            if page.is_empty() {
                break;
            }
        }
        Ok(all)
    }

    /// One calendar's rows, and whether there were more than Hangar reads.
    async fn events(&self, http: &Http, access: &str, id: &str, at: i64) -> Result<(Vec<Row>, bool), Fail> {
        let mut url = Url::parse(&self.google.api).map_err(|e| Fail::Other(e.to_string()))?;
        // Pushed as one piece, so a calendar's id can't change the address.
        url.path_segments_mut().map_err(|_| Fail::Other(NET.into()))?.extend(["calendars", id, "events"]);
        let (from, to) = (crate::notes::iso_utc(at - BACK), crate::notes::iso_utc(at + AHEAD));
        let mut rows = vec![];
        let mut page = String::new();
        for _ in 0..MAX_PAGES {
            let mut q = vec![
                ("singleEvents", "true"),
                ("orderBy", "startTime"),
                ("maxResults", "2500"),
                ("maxAttendees", "1"),
                ("timeMin", &*from),
                ("timeMax", &*to),
                ("fields", FIELDS),
            ];
            if !page.is_empty() {
                q.push(("pageToken", &page));
            }
            let v = answer(http.get(url.clone()).query(&q).bearer_auth(access)).await?;
            rows.extend(v["items"].as_array().into_iter().flatten().filter_map(|e| row(e, id, &v["defaultReminders"])));
            page = text(&v, "nextPageToken").to_string();
            if page.is_empty() {
                return Ok((rows, false));
            }
        }
        Ok((rows, true))
    }

    async fn pull(&self, v: &Vault, at: i64) -> Result<Pulled, Fail> {
        let client = v.client.as_ref().ok_or_else(|| Fail::Other("Add your Google client first.".into()))?;
        let http = http().map_err(Fail::Other)?;
        let mut form = vec![("client_id", &*client.id), ("grant_type", "refresh_token"), ("refresh_token", &*v.refresh)];
        if !client.secret.is_empty() {
            form.push(("client_secret", &*client.secret));
        }
        let got = answer(http.post(&self.google.token).form(&form)).await?;
        let access = text(&got, "access_token");
        let calendars = calendars(&self.list(&http, access).await?, &v.calendars, at);
        let (mut events, mut missed, mut note) = (vec![], vec![], String::new());
        for c in calendars.iter().filter(|c| c.on) {
            match self.events(&http, access, &c.id, at).await {
                Ok((rows, more)) => {
                    events.extend(rows);
                    if more {
                        note = format!("{} has more events than Hangar shows.", c.name);
                    }
                }
                Err(Fail::Again) => return Err(Fail::Again),
                // One calendar that can't be read doesn't hold up the others.
                Err(Fail::Other(why)) => {
                    missed.push(c.id.clone());
                    note = format!("{}: {why}", c.name);
                }
            }
        }
        Ok(Pulled { calendars, events, missed, note })
    }

    /// Brings the copies up to date. What went wrong is kept with them and shown on the page.
    async fn sync(&self) -> Result<(), String> {
        let _one = self.pulling.lock().await;
        let before = self.read().await?;
        if before.refresh.is_empty() || before.again {
            return Ok(());
        }
        let at = now();
        let got = self.pull(&before, at).await;
        let _held = self.file.lock().await;
        let mut v = self.load()?;
        // Disconnected, or signed in anew, while Google answered: this pull is no longer wanted.
        if v.refresh != before.refresh {
            return Ok(());
        }
        match got {
            Ok(p) => {
                // The calendars may have been ticked or unticked meanwhile.
                let mut cals = p.calendars;
                for c in &mut cals {
                    if let Some(o) = v.calendars.iter().find(|o| o.id == c.id) {
                        (c.on, c.since) = (o.on, o.since);
                    }
                }
                let kept: Vec<Row> = v.events.drain(..).filter(|e| p.missed.contains(&e.calendar)).collect();
                v.events = p.events.into_iter().chain(kept).filter(|e| cals.iter().any(|c| c.on && c.id == e.calendar)).collect();
                (v.calendars, v.error, v.synced) = (cals, p.note, at);
            }
            Err(f) => {
                v.again = matches!(f, Fail::Again);
                v.error = f.into();
            }
        }
        self.save(&v)
    }

    async fn revoke(&self, token: &str) -> Result<(), String> {
        let r = http()?.post(&self.google.revoke).form(&[("token", token)]).send().await.map_err(|_| NET)?;
        // 400: Google had already ended it.
        if r.status().is_success() || r.status().as_u16() == 400 {
            Ok(())
        } else {
            Err(NET.into())
        }
    }

    /// Forgets the sign-in and the copied events on this PC first, then tells Google. `all` also
    /// forgets the client. Returns what to tell the person when Google couldn't be told.
    async fn disconnect(&self, all: bool) -> Result<String, String> {
        self.cancel();
        let token = {
            let _held = self.file.lock().await;
            if std::fs::read(&self.path).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound) {
                return Err("Couldn't read the saved Google sign-in. Try again in a moment.".into());
            }
            // A sign-in that can't be opened can't be ended at Google from here either.
            let (old, lost) = self.load().map_or_else(|_| (Vault::default(), true), |v| (v, false));
            // The sign-in is a key, not the person's work: it goes for good, never to the Recycle Bin.
            match old.client.filter(|_| !all) {
                Some(client) => self.save(&Vault { client: Some(client), alerts: true, ..Default::default() })?,
                None => match std::fs::remove_file(&self.path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err("Couldn't remove the saved Google sign-in. Try again in a moment.".into()),
                    _ => {}
                },
            }
            (!lost).then_some(old.refresh)
        };
        let Some(token) = token else { return Ok(NOT_TOLD.into()) };
        if token.is_empty() || self.revoke(&token).await.is_ok() {
            return Ok(String::new());
        }
        Ok(NOT_TOLD.into())
    }
}

const NOT_TOLD: &str = "Removed from this PC, but Google couldn't be told. Remove the access at myaccount.google.com/connections.";

/// Waits for the browser to come back with Google's one-time code.
fn wait(listener: std::net::TcpListener, state: &str, wanted: impl Fn() -> bool) -> Result<String, String> {
    use std::io::Write;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let start = Instant::now();
    while start.elapsed() < SIGN_IN_WAIT {
        if !wanted() {
            return Err("Sign-in canceled.".into());
        }
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let Some(code) = browser_reply(&stream, state) else { continue };
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nGo back to Hangar to see your calendar. You can close this tab.",
        );
        if code.is_empty() {
            return Err("Google didn't give access, so nothing was connected.".into());
        }
        return Ok(code);
    }
    Err("The Google sign-in wasn't finished in 5 minutes. Press Connect to try again.".into())
}

type Held<'a> = tauri::State<'a, Desk>;

#[tauri::command]
pub async fn gcal_status(desk: Held<'_>) -> Result<Status, String> {
    Ok(desk.status().await)
}

#[tauri::command]
pub async fn gcal_client(desk: Held<'_>, text: String) -> Result<Status, String> {
    desk.set_client(&text).await?;
    Ok(desk.status().await)
}

#[tauri::command]
pub async fn gcal_connect(app: tauri::AppHandle, desk: Held<'_>) -> Result<Status, String> {
    desk.connect(|url| app.opener().open_url(url, None::<&str>).map_err(|_| "Couldn't open your browser.".into())).await?;
    desk.sync().await?;
    Ok(desk.status().await)
}

#[tauri::command]
pub fn gcal_cancel(desk: Held<'_>) {
    desk.cancel();
}

#[tauri::command]
pub async fn gcal_sync(desk: Held<'_>) -> Result<Status, String> {
    desk.sync().await?;
    Ok(desk.status().await)
}

#[tauri::command]
pub async fn gcal_set(desk: Held<'_>, on: Vec<String>, alerts: bool) -> Result<Status, String> {
    desk.set(&on, alerts).await?;
    Ok(desk.status().await)
}

#[tauri::command]
pub async fn gcal_disconnect(desk: Held<'_>, all: bool) -> Result<String, String> {
    desk.disconnect(all).await
}

#[cfg(all(test, windows))]
#[path = "gcal_tests.rs"]
mod tests;
