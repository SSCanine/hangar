//! Google Calendar against a made-up Google on this PC: no test reaches the real one.

use super::*;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex as Plain;

type Map = HashMap<String, String>;

#[derive(Default)]
struct Fake {
    challenge: String,
    redirect: String,
    revoked: Vec<String>,
    /// The sign-in was ended on Google's side.
    ended: bool,
    work_down: bool,
    scope: Option<String>,
    asked: Vec<Map>,
}
type Shared = Arc<Plain<Fake>>;

fn form(body: &str) -> Map {
    Url::parse(&format!("http://x/?{body}")).unwrap().query_pairs().into_owned().collect()
}

async fn token(State(s): State<Shared>, body: String) -> (StatusCode, Json<Value>) {
    let f = form(&body);
    let s = s.lock().unwrap();
    assert_eq!(f["client_id"], "made-up.apps.googleusercontent.com");
    assert_eq!(f["client_secret"], "made-up-secret");
    if f["grant_type"] == "refresh_token" {
        return if s.ended || f["refresh_token"] != "refresh-1" { (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))) } else { (StatusCode::OK, Json(json!({"access_token": "access-1"}))) };
    }
    assert_eq!(f["code"], "code-1");
    assert_eq!(f["redirect_uri"], s.redirect);
    assert_eq!(URL_SAFE_NO_PAD.encode(Sha256::digest(f["code_verifier"].as_bytes())), s.challenge);
    let scope = s.scope.clone().unwrap_or(SCOPE.into());
    (StatusCode::OK, Json(json!({"access_token": "access-1", "refresh_token": "refresh-1", "scope": scope, "refresh_token_expires_in": 604_799})))
}

fn signed_in(h: &HeaderMap) -> bool {
    h["authorization"] == "Bearer access-1"
}

async fn list(h: HeaderMap) -> Json<Value> {
    assert!(signed_in(&h));
    Json(json!({"items": [
        {"id": "team/work#1@example.com", "summary": "Work"},
        {"id": "sam@example.com", "summary": "sam@example.com", "summaryOverride": "Sam", "primary": true},
    ]}))
}

async fn events(State(s): State<Shared>, h: HeaderMap, UrlPath(id): UrlPath<String>, Query(q): Query<Map>) -> (StatusCode, Json<Value>) {
    assert!(signed_in(&h));
    let mut s = s.lock().unwrap();
    s.asked.push(q.clone());
    if id == "team/work#1@example.com" {
        return if s.work_down { (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({}))) } else { (StatusCode::OK, Json(json!({"items": [event("w1", "Standup")]}))) };
    }
    assert_eq!(id, "sam@example.com");
    let page = if q.contains_key("pageToken") {
        json!({"items": [event("yoga_20270105T170000Z", "Yoga")]})
    } else {
        json!({"nextPageToken": "two", "defaultReminders": [{"method": "popup", "minutes": 30}], "items": [event("d1", "Dentist"), {"id": "gone", "status": "cancelled"}]})
    };
    (StatusCode::OK, Json(page))
}

async fn revoke(State(s): State<Shared>, body: String) -> StatusCode {
    s.lock().unwrap().revoked.push(form(&body)["token"].clone());
    StatusCode::OK
}

fn event(id: &str, title: &str) -> Value {
    json!({"id": id, "summary": title, "start": {"dateTime": "2027-01-05T09:00:00-08:00"}, "end": {"dateTime": "2027-01-05T10:00:00-08:00"}, "reminders": {"useDefault": true}})
}

const FILE: &str = r#"{"installed":{"client_id":"made-up.apps.googleusercontent.com","project_id":"made-up-1","client_secret":"made-up-secret"}}"#;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn desk() -> (Desk, Shared, Dir) {
    let fake = Shared::default();
    let app = Router::new()
        .route("/token", post(token))
        .route("/revoke", post(revoke))
        .route("/api/users/me/calendarList", get(list))
        .route("/api/calendars/{id}/events", get(events))
        .with_state(fake.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let dir = Dir(std::env::temp_dir().join(format!("hangar-gcal-{:016x}", getrandom::u64().unwrap())));
    let google = Google { auth: format!("{base}/auth"), token: format!("{base}/token"), revoke: format!("{base}/revoke"), api: format!("{base}/api") };
    (Desk::at(dir.0.join("google.bin"), google), fake, dir)
}

/// The person in the browser: checks what Google would be asked, then comes back with `reply`.
fn browser(fake: &Shared, reply: &'static str) -> impl Fn(&str) -> Result<(), String> {
    let fake = fake.clone();
    move |url| {
        let q: Map = Url::parse(url).unwrap().query_pairs().into_owned().collect();
        assert_eq!(q["scope"], SCOPE);
        assert_eq!((&*q["code_challenge_method"], &*q["access_type"]), ("S256", "offline"));
        assert!(q["redirect_uri"].starts_with("http://127.0.0.1:"));
        assert!(!url.contains("made-up-secret"));
        {
            let mut f = fake.lock().unwrap();
            f.challenge = q["code_challenge"].clone();
            f.redirect = q["redirect_uri"].clone();
        }
        let back = format!("{}?{reply}&state={}", q["redirect_uri"], q["state"]);
        std::thread::spawn(move || {
            let u = Url::parse(&back).unwrap();
            let mut s = std::net::TcpStream::connect(("127.0.0.1", u.port().unwrap())).unwrap();
            use std::io::{Read, Write};
            // A stray request without the right state is ignored.
            let mut stray = std::net::TcpStream::connect(("127.0.0.1", u.port().unwrap())).unwrap();
            stray.write_all(b"GET /?code=evil&state=wrong HTTP/1.1\r\n\r\n").unwrap();
            write!(s, "GET /?{} HTTP/1.1\r\nHost: x\r\n\r\n", u.query().unwrap()).unwrap();
            let _ = s.read_to_string(&mut String::new());
        });
        Ok(())
    }
}

async fn connected() -> (Desk, Shared, Dir) {
    let (d, fake, dir) = desk().await;
    d.set_client(FILE).await.unwrap();
    d.connect(browser(&fake, "code=code-1")).await.unwrap();
    d.sync().await.unwrap();
    (d, fake, dir)
}

fn titles(s: &Status) -> Vec<&str> {
    s.events.iter().map(|e| e.title.as_str()).collect()
}

#[tokio::test]
async fn connect_pull_and_disconnect() {
    let (d, fake, _dir) = connected().await;
    let s = d.status().await;
    assert!(s.ready && s.connected && s.alerts && !s.connecting && !s.again && s.error.is_empty());
    assert_eq!((&*s.account, &*s.project), ("sam@example.com", "made-up-1"));
    assert!(s.ends.unwrap() > now() + 6 * DAY_MS);
    // The main calendar is on, others wait for a tick. Both pages arrived; the canceled one is out.
    assert_eq!(s.calendars.iter().map(|c| (&*c.name, c.on)).collect::<Vec<_>>(), [("Sam", true), ("Work", false)]);
    assert_eq!(titles(&s), ["Dentist", "Yoga"]);
    assert_eq!((s.events[0].remind, &*s.events[0].start), (Some(30), "2027-01-05T09:00:00-08:00"));
    for q in &fake.lock().unwrap().asked {
        assert_eq!((&*q["singleEvents"], &*q["maxAttendees"]), ("true", "1"));
        assert!(q["timeMin"] < q["timeMax"] && q["timeMin"].ends_with('Z'));
    }
    // Nothing readable on disk, and nothing secret in what the page gets.
    let raw = String::from_utf8_lossy(&std::fs::read(&d.path).unwrap()).into_owned();
    let shown = serde_json::to_string(&s).unwrap();
    for secret in ["refresh-1", "made-up-secret", "access-1"] {
        assert!(!raw.contains(secret) && !shown.contains(secret));
    }
    assert!(!raw.contains("Dentist"));

    assert_eq!(d.disconnect(false).await.unwrap(), "");
    assert_eq!(fake.lock().unwrap().revoked, ["refresh-1"]);
    let s = d.status().await;
    assert!(s.ready && !s.connected && s.events.is_empty() && s.calendars.is_empty() && s.account.is_empty());
    d.disconnect(true).await.unwrap();
    assert!(!d.path.exists() && !d.status().await.ready);
}

#[tokio::test]
async fn ticking_calendars_and_one_that_fails() {
    let (d, fake, _dir) = connected().await;
    let both = ["sam@example.com".to_string(), "team/work#1@example.com".to_string()];
    d.set(&both, true).await.unwrap();
    d.sync().await.unwrap();
    assert_eq!(titles(&d.status().await), ["Dentist", "Yoga", "Standup"]);
    // One calendar that fails keeps its old events and doesn't hold up the other.
    fake.lock().unwrap().work_down = true;
    d.sync().await.unwrap();
    let s = d.status().await;
    assert_eq!(titles(&s), ["Dentist", "Yoga", "Standup"]);
    assert!(s.error.starts_with("Work: ") && !s.again);
    // Unticked: its copies go at once.
    d.set(&both[1..], false).await.unwrap();
    let s = d.status().await;
    assert_eq!(titles(&s), ["Standup"]);
    assert!(!s.alerts);
}

#[tokio::test]
async fn a_sign_in_google_ended_asks_for_a_new_one_and_keeps_the_events() {
    let (d, fake, _dir) = connected().await;
    fake.lock().unwrap().ended = true;
    d.sync().await.unwrap();
    let s = d.status().await;
    assert!(s.again && s.connected && s.error == AGAIN);
    assert_eq!(s.events.len(), 2);
    // It isn't asked again and again.
    let asked = fake.lock().unwrap().asked.len();
    d.sync().await.unwrap();
    assert_eq!(fake.lock().unwrap().asked.len(), asked);
    fake.lock().unwrap().ended = false;
    d.connect(browser(&fake, "code=code-1")).await.unwrap();
    d.sync().await.unwrap();
    assert!(!d.status().await.again);
    assert!(fake.lock().unwrap().revoked.is_empty());
}

#[tokio::test]
async fn refusals_and_cancel_keep_nothing() {
    let (d, fake, _dir) = desk().await;
    assert!(d.connect(|_| panic!("no client yet")).await.is_err());
    d.set_client(FILE).await.unwrap();
    assert!(d.connect(browser(&fake, "error=access_denied")).await.unwrap_err().contains("didn't give access"));
    fake.lock().unwrap().scope = Some("openid".into());
    assert!(d.connect(browser(&fake, "code=code-1")).await.unwrap_err().contains("calendar permission"));
    let (got, _) = tokio::join!(d.connect(|_| Ok(())), async {
        tokio::time::sleep(Duration::from_millis(250)).await;
        d.cancel();
    });
    assert_eq!(got.unwrap_err(), "Sign-in canceled.");
    let s = d.status().await;
    assert!(!s.connected && !s.connecting);
}

#[tokio::test]
async fn a_file_that_cannot_be_opened_is_kept_until_starting_over() {
    let (d, _fake, _dir) = desk().await;
    std::fs::create_dir_all(d.path.parent().unwrap()).unwrap();
    std::fs::write(&d.path, b"not sealed here").unwrap();
    assert!(d.status().await.broken);
    assert!(d.set_client(FILE).await.is_err() && d.sync().await.is_err());
    assert_eq!(std::fs::read(&d.path).unwrap(), b"not sealed here");
    d.disconnect(true).await.unwrap();
    assert!(!d.status().await.broken);
}

#[test]
fn only_a_desktop_client_is_taken() {
    let c = read_client(&format!("\u{feff}{FILE}\n")).unwrap();
    assert_eq!((&*c.secret, &*c.project), ("made-up-secret", "made-up-1"));
    assert!(read_client(&FILE.replace("installed", "web")).err().unwrap().contains("Web application"));
    for bad in ["", "{}", "[1]", r#"{"installed":{"client_id":"made-up.example.com"}}"#] {
        assert!(read_client(bad).is_err(), "{bad}");
    }
    assert_eq!(read_client(&FILE.replace("made-up-1", "x&y=z")).unwrap().project, "");
}

#[test]
fn rows_from_google() {
    let none = Value::Null;
    let base = event("a", "Lunch");
    let with = |k: &str, v: Value| {
        let mut e = base.clone();
        e[k] = v;
        row(&e, "c", &none)
    };
    assert!(with("status", json!("cancelled")).is_none());
    assert!(with("eventType", json!("workingLocation")).is_none());
    assert!(with("attendees", json!([{"self": true, "responseStatus": "declined"}])).is_none());
    assert!(with("attendees", json!([{"responseStatus": "declined"}])).is_some());
    assert_eq!(with("summary", none.clone()).unwrap().title, "(No title)");
    // The pop-up closest to the start, never an email one.
    let r = json!({"useDefault": false, "overrides": [{"method": "email", "minutes": 5}, {"method": "popup", "minutes": 60}, {"method": "popup", "minutes": 10}]});
    assert_eq!(with("reminders", r).unwrap().remind, Some(10));
    let trip = json!({"id": "t", "summary": "Trip", "start": {"date": "2027-03-13"}, "end": {"date": "2027-03-16"}, "reminders": {"useDefault": true}});
    let t = row(&trip, "c", &json!([{"method": "popup", "minutes": 30}])).unwrap();
    assert_eq!((t.all_day, &*t.start, &*t.end, t.remind), (true, "2027-03-13", "2027-03-16", None));
}

#[test]
fn descriptions_become_plain_text() {
    assert_eq!(plain("<b>Bring</b> snacks<br>1 &lt; 2 &amp; <a href=\"x\">map</a><p>Bye</p>"), "Bring snacks\n1 < 2 & mapBye\n");
    assert_eq!(plain("a < b, 3 <4, <unclosed"), "a < b, 3 <4, <unclosed");
    assert_eq!(plain("&amp;lt;"), "&lt;");
}
