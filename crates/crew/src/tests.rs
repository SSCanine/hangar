//! Two Crew instances talking over real iroh connections on this machine.

use super::*;
use crate::store::{ProposalState, SuggestionState};
use std::sync::Mutex as StdMutex;
use std::time::Duration;

#[derive(Default)]
struct FakeHost {
    lines: StdMutex<Vec<ChatLine>>,
    sent: StdMutex<Vec<String>>,
    prompts_off: StdMutex<bool>,
    usage: StdMutex<Option<serde_json::Value>>,
    desk: Arc<FakeDesk>,
    /// How long the app waits for its own turn before it types.
    wait_ms: std::sync::atomic::AtomicU64,
    /// How the next sends go: `Late` types the message but never sees Claude take it, `Refused`
    /// sends nothing.
    next: StdMutex<Vec<Next>>,
    /// Set: the chat goes on as this one (a new session with its own transcript).
    goes_on_as: StdMutex<Option<ChatRef>>,
    /// Transcripts of other chats than the usual one, by id.
    others: StdMutex<HashMap<String, Vec<ChatLine>>>,
    slow_ms: std::sync::atomic::AtomicU64,
    typing: AtomicBool,
    glued: AtomicBool,
}

#[derive(Clone, Copy, PartialEq)]
enum Next {
    Late,
    /// Typed like `Late`, but it stays in the message box: the chat doesn't show it.
    Stuck,
    Refused,
}

/// A transcript time: `ms` since 1970, the way Claude Code writes it.
fn iso(ms: i64) -> String {
    let (days, t) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", t / 3_600_000, t / 60_000 % 60, t / 1000 % 60, t % 1000)
}

fn line_at(role: &str, text: &str, ms: i64) -> ChatLine {
    ChatLine { role: role.into(), text: text.into(), at: iso(ms) }
}

/// A pretend desktop: two screens, a picture that changes when told, and input that is only
/// recorded. Nothing real is captured or clicked.
#[derive(Default)]
struct FakeDesk {
    picture: StdMutex<u8>,
    sent: StdMutex<Vec<assist::input::OsInput>>,
    last_local: StdMutex<i64>,
    on_stop: StdMutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    guarded: StdMutex<bool>,
    secure: StdMutex<bool>,
}

impl assist::Desk for FakeDesk {
    fn screens(&self) -> Vec<assist::Screen> {
        use assist::input::Rect;
        vec![
            assist::Screen { name: "Screen 1 (main)".into(), rect: Rect { x: 0, y: 0, w: 1920, h: 1080 }, primary: true },
            assist::Screen { name: "Screen 2".into(), rect: Rect { x: 1920, y: 0, w: 1280, h: 1024 }, primary: false },
        ]
    }
    fn desktop(&self) -> assist::input::Rect {
        assist::input::Rect { x: 0, y: 0, w: 3200, h: 1080 }
    }
    fn grab(&self, area: assist::input::Rect, max_w: u32) -> Result<assist::Grab> {
        let (w, h) = assist::out_size(area.w, area.h, max_w.min(64));
        let v = *self.picture.lock().unwrap();
        Ok(assist::Grab { w: w as u32, h: h as u32, bgra: vec![v; (w * h * 4) as usize] })
    }
    fn secure(&self) -> bool {
        *self.secure.lock().unwrap()
    }
    fn send(&self, input: &[assist::input::OsInput]) -> Result<()> {
        self.sent.lock().unwrap().extend_from_slice(input);
        Ok(())
    }
    fn guard(&self, on_stop: Arc<dyn Fn() + Send + Sync>) -> bool {
        *self.on_stop.lock().unwrap() = Some(on_stop);
        *self.guarded.lock().unwrap() = true;
        true
    }
    fn unguard(&self) {
        *self.on_stop.lock().unwrap() = None;
        *self.guarded.lock().unwrap() = false;
    }
    fn last_local(&self) -> i64 {
        *self.last_local.lock().unwrap()
    }
}

impl Host for FakeHost {
    fn chat_read(&self, chat: &ChatRef) -> Result<Vec<ChatLine>> {
        if let Some(l) = self.others.lock().unwrap().get(&chat.id) {
            return Ok(l.clone());
        }
        Ok(self.lines.lock().unwrap().clone())
    }
    fn chat_send_if(&self, chat: &ChatRef, text: &str, still: &dyn Fn() -> bool) -> Result<ChatRef> {
        std::thread::sleep(Duration::from_millis(self.wait_ms.load(Ordering::SeqCst)));
        if !still() {
            bail!("Not sent");
        }
        self.chat_send(chat, text)
    }
    fn chat_send(&self, chat: &ChatRef, text: &str) -> Result<ChatRef> {
        if self.typing.swap(true, Ordering::SeqCst) {
            self.glued.store(true, Ordering::SeqCst);
        }
        std::thread::sleep(Duration::from_millis(self.slow_ms.load(Ordering::SeqCst)));
        self.typing.store(false, Ordering::SeqCst);
        let next = self.next.lock().unwrap().pop();
        if next == Some(Next::Refused) {
            bail!("Claude is waiting on a question");
        }
        self.sent.lock().unwrap().push(text.to_string());
        if next == Some(Next::Stuck) {
            return Err(anyhow::Error::new(Unconfirmed("Typed it, but Claude hasn't taken it yet".into())));
        }
        let l = line_at("user", text, now_ms());
        if let Some(new) = self.goes_on_as.lock().unwrap().take() {
            let mut old = self.chat_read(chat)?;
            old.push(l);
            self.others.lock().unwrap().insert(new.id.clone(), old);
            return Ok(new);
        }
        match self.others.lock().unwrap().get_mut(&chat.id) {
            Some(o) => o.push(l),
            None => self.lines.lock().unwrap().push(l),
        }
        if next == Some(Next::Late) {
            return Err(anyhow::Error::new(Unconfirmed("Typed it, but Claude hasn't taken it yet".into())));
        }
        Ok(chat.clone())
    }
    fn chat_prompts_off(&self, _chat: &ChatRef) -> bool {
        *self.prompts_off.lock().unwrap()
    }
    fn codex_usage(&self) -> Option<serde_json::Value> {
        Some(serde_json::json!({"input": 75, "output": 25, "file": "not-shared", "profiles": ["local"], "models":{"gpt-5":[75,25]}}))
    }
    fn usage(&self) -> Option<serde_json::Value> {
        self.usage.lock().unwrap().clone()
    }
    fn desk(&self) -> Option<Arc<dyn assist::Desk>> {
        Some(self.desk.clone())
    }
}

fn line(role: &str, text: &str) -> ChatLine {
    ChatLine { role: role.into(), text: text.into(), at: String::new() }
}

struct Side {
    crew: Crew,
    host: Arc<FakeHost>,
    _dir: tempfile::TempDir,
}

async fn side(name: &str) -> Side {
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(FakeHost::default());
    let crew = Crew::start(dir.path(), "Test 1", host.clone(), Net::Local).await.unwrap();
    crew.set_name(name).unwrap();
    // Local mode has no relay: wait until the endpoint knows its own direct addresses.
    for _ in 0..50 {
        if crew.inner.ep.addr().ip_addrs().next().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Side { crew, host, _dir: dir }
}

/// Pairs `b` into `a` and has both confirm. Returns (a's id, b's id).
async fn pair(a: &Side, b: &Side) -> (String, String) {
    let ticket = a.crew.invite().unwrap();
    let pa = b.crew.join(&ticket).await.unwrap();
    let pb = a.crew.peers().into_iter().find(|p| p.id == b.crew.id()).unwrap();
    assert_eq!(pa.code, pb.code, "both screens show the same code");
    a.crew.confirm(&b.crew.id(), true).await.unwrap();
    b.crew.confirm(&a.crew.id(), true).await.unwrap();
    (a.crew.id(), b.crew.id())
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_needs_a_live_invite_and_a_confirmed_code() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let ticket = a.crew.invite().unwrap();
    // Pasted with junk around it, as chat apps do.
    let p = b.crew.join(&format!("  \"{ticket}\"\n")).await.unwrap();
    assert_eq!(p.name, "Ana");
    assert!(!p.confirmed);
    // The invite is single-use.
    let c = side("Cat").await;
    assert!(c.crew.join(&ticket).await.is_err());

    // Before Ana confirms, Ben gets nothing.
    b.crew.confirm(&a.crew.id(), true).await.unwrap();
    let err = b.crew.remote_shares(&a.crew.id()).await.unwrap_err().to_string();
    assert!(err.contains("confirmed"), "{err}");
    a.crew.confirm(&b.crew.id(), true).await.unwrap();
    let v = b.crew.remote_shares(&a.crew.id()).await.unwrap();
    assert_eq!(v["owner"], "Ana");
    assert_eq!(v["shares"].as_array().unwrap().len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_code_throws_the_pairing_away() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let ticket = a.crew.invite().unwrap();
    b.crew.join(&ticket).await.unwrap();
    a.crew.confirm(&b.crew.id(), false).await.unwrap();
    assert!(a.crew.peers().is_empty());
    b.crew.confirm(&a.crew.id(), true).await.unwrap();
    assert!(b.crew.remote_shares(&a.crew.id()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_chat_suggest_approve_and_auto_accept() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, bid) = pair(&a, &b).await;
    *a.host.lines.lock().unwrap() = vec![line("user", "old secret plan"), line("assistant", "ok")];
    let chat = ChatRef { id: "c1".into(), session_id: "s1".into(), cwd: "C:/x".into(), name: "Build".into() };

    // Without history: Ben only sees what comes after sharing.
    let share = a.crew.share_chat(chat.clone(), "", std::slice::from_ref(&bid), false).await.unwrap();
    a.host.lines.lock().unwrap().push(line("assistant", "new reply"));
    let v = b.crew.remote_chat(&aid, &share, 0).await.unwrap();
    assert_eq!(v["total"], 1);
    assert_eq!(v["lines"][0]["text"], "new reply");

    // A suggestion waits for approval.
    let r = b.crew.remote_suggest(&aid, &share, "add tests please").await.unwrap();
    assert_eq!(r["state"], "waiting");
    assert!(a.host.sent.lock().unwrap().is_empty());
    let g = a.crew.suggestions();
    assert_eq!(g[0].peer_name, "Ben");
    a.crew.decide(&g[0].id, true, Some("add tests please, and docs")).await.unwrap();
    assert_eq!(a.host.sent.lock().unwrap()[0], "[Ben, via Crew] add tests please, and docs");
    let v = b.crew.remote_chat(&aid, &share, 0).await.unwrap();
    assert_eq!(v["mine"][0]["state"], "sent");

    // Auto-accept sends straight away...
    a.crew.set_auto(&share, &bid, true).unwrap();
    let r = b.crew.remote_suggest(&aid, &share, "go").await.unwrap();
    assert_eq!(r["state"], "sent");
    assert_eq!(a.host.sent.lock().unwrap().len(), 2);

    // ...but not into a chat running without permission prompts.
    *a.host.prompts_off.lock().unwrap() = true;
    let r = b.crew.remote_suggest(&aid, &share, "rm stuff").await.unwrap();
    assert_eq!(r["state"], "waiting");
    assert_eq!(a.host.sent.lock().unwrap().len(), 2);
    let waiting = a.crew.suggestions().into_iter().find(|g| g.state == SuggestionState::Waiting).unwrap();
    assert!(waiting.note.contains("permission prompts"));
    a.crew.decide(&waiting.id, false, None).await.unwrap();
    assert_eq!(a.host.sent.lock().unwrap().len(), 2);

    // Unsharing cuts Ben off.
    a.crew.unshare(&share).unwrap();
    assert!(b.crew.remote_chat(&aid, &share, 0).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_chosen_people_see_a_chat_and_unpairing_cuts_them_off() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let c = side("Cat").await;
    let (aid, bid) = pair(&a, &b).await;
    let (_, cid) = pair(&a, &c).await;
    let chat = ChatRef { id: "c1".into(), ..Default::default() };
    let share = a.crew.share_chat(chat, "Build", std::slice::from_ref(&bid), true).await.unwrap();
    assert_eq!(b.crew.remote_shares(&aid).await.unwrap()["shares"].as_array().unwrap().len(), 1);
    assert_eq!(c.crew.remote_shares(&aid).await.unwrap()["shares"].as_array().unwrap().len(), 0);
    assert!(c.crew.remote_chat(&aid, &share, 0).await.is_err());
    let _ = cid;
    a.crew.remove_peer(&bid).await.unwrap();
    assert!(b.crew.remote_chat(&aid, &share, 0).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_repo_clone_propose_approve_merge_and_sync() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, bid) = pair(&a, &b).await;
    let owner = git::tests::repo();
    let share = a.crew.share_repo(&owner.path().to_string_lossy(), std::slice::from_ref(&bid), Rule::All).await.unwrap();

    // Ben clones and works on a branch.
    let gdir = tempfile::tempdir().unwrap();
    let dest = gdir.path().join("copy");
    b.crew.repo_clone(&aid, &share, &dest.to_string_lossy()).await.unwrap();
    git::tests::ident(&dest);
    git::run(&dest, &["checkout", "--quiet", "-b", "ben/feature"]).unwrap();
    git::tests::commit(&dest, "feature.txt", "hello", "add feature");
    let r = b.crew.repo_propose(&aid, &share, "ben/feature", "Add the feature").await.unwrap();
    assert_eq!(r["state"], "open");

    // Ana sees it waiting on her, and approves; it merges into her main.
    let ps = a.crew.proposals(Some(&share)).await;
    assert_eq!(ps[0].from_name, "Ben");
    assert_eq!(ps[0].waiting_on, vec!["You".to_string()]);
    assert_eq!(ps[0].commits.len(), 1);
    a.crew.vote_local(&ps[0].id, true).await.unwrap();
    let ps = a.crew.proposals(Some(&share)).await;
    assert_eq!(ps[0].state, ProposalState::Merged, "{}", ps[0].note);
    assert_eq!(std::fs::read_to_string(owner.path().join("feature.txt")).unwrap(), "hello");

    // Ana proposes her own branch; Ben has to approve it.
    git::run(owner.path(), &["checkout", "--quiet", "-b", "ana/docs"]).unwrap();
    git::tests::commit(owner.path(), "docs.txt", "docs", "docs");
    git::run(owner.path(), &["checkout", "--quiet", "main"]).unwrap();
    let pid = a.crew.propose_local(&share, "ana/docs", "Docs").await.unwrap();
    let theirs = b.crew.remote_proposals(&aid, &share).await.unwrap();
    let p = theirs["proposals"].as_array().unwrap().iter().find(|p| p["id"] == pid.as_str()).unwrap().clone();
    assert_eq!(p["can_vote"], true);
    let r = b.crew.remote_proposal_fetch(&aid, &share, &pid).await.unwrap();
    assert!(git::rev(&dest, &r).is_ok());
    b.crew.remote_vote(&aid, &share, &pid, true).await.unwrap();
    assert!(owner.path().join("docs.txt").exists());

    // Ben gets the latest; his main fast-forwards.
    git::run(&dest, &["checkout", "--quiet", "main"]).unwrap();
    let s = b.crew.repo_sync(&aid, &share).await.unwrap();
    assert_eq!(s["changed"], true, "{s}");
    assert!(dest.join("docs.txt").exists());
    assert!(dest.join("feature.txt").exists());

    // Branching off keeps the folder but stops following.
    b.crew.branch_off(&aid, &share).unwrap();
    assert!(b.crew.clones().is_empty());
    assert!(dest.join("docs.txt").exists());
}

#[test]
fn bad_invites_are_explained() {
    assert!(ticket_decode("hello").err().unwrap().to_string().contains("isn't a Crew invite"));
    assert!(ticket_decode("crew1.!!!").err().unwrap().to_string().contains("cut off"));
}

/// Real network: both endpoints go online through the public relays and pair with a ticket that
/// carries a relay address. Run on purpose: `cargo test -- --ignored internet`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn internet_pairing_through_the_public_relays() {
    let mk = |name: &'static str| async move {
        let dir = tempfile::tempdir().unwrap();
        let host = Arc::new(FakeHost::default());
        let crew = Crew::start(dir.path(), "Test 1", host.clone(), Net::Internet).await.unwrap();
        crew.set_name(name).unwrap();
        tokio::time::timeout(Duration::from_secs(30), crew.inner.ep.online()).await.expect("online through a relay");
        Side { crew, host, _dir: dir }
    };
    let a = mk("Ana").await;
    let b = mk("Ben").await;
    assert!(a.crew.status().online);
    assert!(a.crew.inner.ep.addr().relay_urls().next().is_some(), "the invite carries a relay address");
    let (aid, bid) = pair(&a, &b).await;
    *a.host.lines.lock().unwrap() = vec![line("assistant", "hi from far away")];
    let share = a.crew.share_chat(ChatRef { id: "c".into(), ..Default::default() }, "Far", std::slice::from_ref(&bid), true).await.unwrap();
    let v = b.crew.remote_chat(&aid, &share, 0).await.unwrap();
    assert_eq!(v["lines"][0]["text"], "hi from far away");

    // The other way round: Ana only knows Ben's key, so she finds him through address lookup.
    *b.host.lines.lock().unwrap() = vec![line("assistant", "and back again")];
    let back = b.crew.share_chat(ChatRef { id: "d".into(), ..Default::default() }, "Back", std::slice::from_ref(&aid), true).await.unwrap();
    let mut got = None;
    for _ in 0..6 {
        match a.crew.remote_chat(&bid, &back, 0).await {
            Ok(v) => {
                got = Some(v);
                break;
            }
            Err(e) => {
                eprintln!("not yet: {e}");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
    assert_eq!(got.expect("reached by key")["lines"][0]["text"], "and back again");
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_is_seen_only_by_friends_it_is_shared_with() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (ida, idb) = pair(&a, &b).await;
    *a.host.usage.lock().unwrap() = Some(serde_json::json!({ "week_pct": 61.0, "output": 5000, "models": { "claude-opus-5-5": 5000 }, "secret": "chat text" }));
    *b.host.usage.lock().unwrap() = Some(serde_json::json!({ "week_pct": 12.0 }));

    // Nobody shares yet: both see "not shared", no numbers.
    let rows = b.crew.friends_usage().await;
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].shared && rows[0].usage.is_none() && rows[0].error.is_empty(), "{:?}", rows[0]);

    // Ana shares with Ben: Ben sees her cleaned numbers; Ana still sees nothing of Ben's.
    a.crew.set_share_usage(&idb, true).unwrap();
    assert!(a.crew.peers()[0].share_usage);
    let rows = b.crew.friends_usage().await;
    let u = rows[0].usage.clone().expect("Ana's numbers");
    assert_eq!(rows[0].name, "Ana");
    assert_eq!(u["week_pct"], 61.0);
    assert_eq!(u["models"]["claude-opus-5-5"], 5000.0);
    assert!(u.get("secret").is_none());
    let rows = a.crew.friends_usage().await;
    assert!(rows[0].i_share && !rows[0].shared && rows[0].usage.is_none());

    // Ana stops sharing.
    a.crew.set_share_usage(&idb, false).unwrap();
    assert!(!b.crew.friends_usage().await[0].shared);
    let _ = ida;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_room_is_for_people_only() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (ida, idb) = pair(&a, &b).await;
    let chat = ChatRef { id: "c1".into(), session_id: "s1".into(), cwd: String::new(), name: "Fix".into() };
    let share = a.crew.share_chat(chat, "Fix", &[idb.clone()], true).await.unwrap();

    // The guest writes and sends a picture; the owner answers.
    b.crew.remote_talk_post(&ida, &share, "look at this", None).await.unwrap();
    let png = b"\x89PNG\r\n\x1a\nfake-picture-bytes".to_vec();
    b.crew.remote_talk_post(&ida, &share, "", Some(("pics/shot.png", png.clone()))).await.unwrap();
    a.crew.talk_post(&share, "nice", None).unwrap();

    let mine = a.crew.talk_read(&share, 0).unwrap();
    assert_eq!(mine["total"], 3);
    assert_eq!(mine["lines"][0]["name"], "Ben");
    assert_eq!(mine["lines"][2]["mine"], true);
    let theirs = b.crew.remote_talk_read(&ida, &share, 1).await.unwrap();
    assert_eq!(theirs["start"], 1);
    assert_eq!(theirs["lines"][0]["picture"]["name"], "shot.png");
    let file = theirs["lines"][0]["picture"]["file"].as_str().unwrap().to_string();
    let got = b.crew.remote_talk_picture(&ida, &share, &file).await.unwrap();
    assert_eq!(std::fs::read(got).unwrap(), png);

    // Claude never saw any of it.
    assert!(a.host.sent.lock().unwrap().is_empty());
    // Only pictures, and only from members.
    assert!(b.crew.remote_talk_post(&ida, &share, "", Some(("x.exe", b"MZ\x90\0".to_vec()))).await.is_err());
    assert!(b.crew.remote_talk_picture(&ida, &share, "../crew-key").await.is_err());
    a.crew.unshare(&share).unwrap();
    assert!(b.crew.remote_talk_read(&ida, &share, 0).await.is_err());
}

// ---------------------------------------------------------------- remote help

use assist::input::{InputEvent, OsInput};
use assist::state::{Kind, Mode, Times};
use assist::HelpPhase;

/// Waits up to 10 s for `f` to hold.
async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for: {what}");
}

fn quick() -> Times {
    Times { ask_ms: 1500, session_ms: 60_000, pause_ms: 1000, retry_ms: 400, watch_ms: 5000, frame_ms: 40, beat_ms: 200 }
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_help_is_off_until_switched_on_and_needs_a_pairing() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, _) = pair(&a, &b).await;
    // Off by default: Ben's request is refused and Ana sees nothing.
    assert!(!a.crew.assist_status().allowed);
    b.crew.assist_request(&aid, "help").unwrap();
    until("refused", || b.crew.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Ended)).await;
    let h = b.crew.assist_status().helping.unwrap();
    assert!(h.note.contains("hasn't turned on remote help"), "{}", h.note);
    assert!(a.crew.assist_status().incoming.is_none());
    b.crew.assist_dismiss();

    // Switched on, then Ben unpaired: his request is refused before it reaches Ana.
    a.crew.set_assist_allowed(true).unwrap();
    a.crew.remove_peer(&b.crew.id()).await.unwrap();
    b.crew.assist_request(&aid, "help").unwrap();
    until("refused", || b.crew.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Ended)).await;
    assert!(a.crew.assist_status().incoming.is_none());
    assert!(a.crew.assist_status().sharing.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_help_view_then_control_with_local_input_winning() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, _) = pair(&a, &b).await;
    a.crew.set_assist_times(quick());
    a.crew.set_assist_allowed(true).unwrap();

    // Ben asks; Ana sees the question with his reason.
    let id = b.crew.assist_request(&aid, "Sign in to the bank\nsite").unwrap();
    until("the question", || a.crew.assist_status().incoming.is_some()).await;
    let q = a.crew.assist_status().incoming.unwrap();
    assert_eq!((q.name.as_str(), q.kind, q.reason.as_str()), ("Ben", Kind::View, "Sign in to the bank site"));
    assert_eq!(b.crew.assist_status().helping.unwrap().phase, HelpPhase::Waiting);
    // Nothing is shared before Allow.
    assert!(a.crew.assist_status().sharing.is_none());
    assert!(!*a.host.desk.guarded.lock().unwrap());

    a.crew.assist_answer(&id, true).unwrap();
    assert!(*a.host.desk.guarded.lock().unwrap(), "the stop key is on while sharing");
    until("live", || b.crew.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Live)).await;
    // A frame arrives, as a JPEG, with Ana's two screens listed.
    let f = b.crew.assist_frame(0, 5000).await.expect("a frame");
    assert!(f.jpeg.starts_with(&[0xFF, 0xD8, 0xFF]));
    until("screens", || b.crew.assist_status().helping.is_some_and(|h| h.screens.len() == 2)).await;
    let s = a.crew.assist_status().sharing.unwrap();
    assert_eq!((s.name.as_str(), s.mode, s.hotkey), ("Ben", Mode::View, true));
    // An unchanged screen sends no new frame; a change does.
    assert!(b.crew.assist_frame(f.seq, 400).await.is_none());
    *a.host.desk.picture.lock().unwrap() = 9;
    let f2 = b.crew.assist_frame(f.seq, 5000).await.expect("a new frame");
    assert!(f2.seq > f.seq);

    // Seeing isn't controlling.
    assert!(b.crew.assist_input(vec![InputEvent::Move { x: 0.5, y: 0.5 }]).await.is_err());
    assert!(a.host.desk.sent.lock().unwrap().is_empty());

    // Control is a second question.
    b.crew.assist_ask(Kind::Control).unwrap();
    until("control question", || a.crew.assist_status().incoming.is_some_and(|q| q.kind == Kind::Control)).await;
    a.crew.assist_answer(&id, true).unwrap();
    until("control", || b.crew.assist_status().helping.is_some_and(|h| h.mode == Mode::Control && h.asking.is_none())).await;
    let paused = b
        .crew
        .assist_input(vec![InputEvent::Down { x: 0.0, y: 0.0, b: 0 }, InputEvent::KeyDown { code: "KeyA".into() }])
        .await
        .unwrap();
    assert!(!paused);
    {
        let sent = a.host.desk.sent.lock().unwrap();
        assert_eq!(sent[0], OsInput::Move { x: 0, y: 0 });
        assert_eq!(sent[1], OsInput::Button { b: assist::input::Button::Left, down: true });
        assert_eq!(sent[2], OsInput::Key { scan: 0x1E, ext: false, down: true });
    }

    // Ana moves her own mouse: Ben's input is held back and his held button and key let go.
    *a.host.desk.last_local.lock().unwrap() = crate::store::now_ms();
    let paused = b.crew.assist_input(vec![InputEvent::Move { x: 0.9, y: 0.9 }]).await.unwrap();
    assert!(paused);
    {
        let sent = a.host.desk.sent.lock().unwrap();
        assert_eq!(sent.len(), 5);
        assert!(sent[3..].iter().all(|i| matches!(i, OsInput::Button { down: false, .. } | OsInput::Key { down: false, .. })));
    }
    assert!(a.crew.assist_status().sharing.unwrap().paused);

    // The second screen: positions land inside it on the whole desktop.
    *a.host.desk.last_local.lock().unwrap() = 0;
    b.crew.assist_screen(1).await.unwrap();
    b.crew.assist_input(vec![InputEvent::Move { x: 0.0, y: 0.0 }]).await.unwrap();
    let last = *a.host.desk.sent.lock().unwrap().last().unwrap();
    let OsInput::Move { x, .. } = last else { panic!("{last:?}") };
    assert_eq!(x, (1920.0f64 * 65535.0 / 3199.0).round() as i32);

    // Ana drops back to view only: Ben's input stops working at once.
    a.crew.assist_view_only().unwrap();
    until("view only", || b.crew.assist_status().helping.is_some_and(|h| h.mode == Mode::View)).await;
    assert!(b.crew.assist_input(vec![InputEvent::Move { x: 0.1, y: 0.1 }]).await.is_err());

    // Ana stops: both sides end, and both keep a log line.
    a.crew.assist_stop(&id);
    assert!(a.crew.assist_status().sharing.is_none());
    assert!(!*a.host.desk.guarded.lock().unwrap());
    until("ended on Ben's side", || b.crew.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Ended)).await;
    assert!(b.crew.assist_frame(0, 10).await.is_none(), "no frame is kept after the end");
    let la = a.crew.assist_log();
    assert_eq!((la[0].name.as_str(), la[0].role.as_str(), la[0].control), ("Ben", "shared", true));
    let lb = b.crew.assist_log();
    assert_eq!((lb[0].name.as_str(), lb[0].role.as_str(), lb[0].control), ("Ana", "helped", true));
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_help_no_no_answer_and_asking_again() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, _) = pair(&a, &b).await;
    a.crew.set_assist_times(quick());
    a.crew.set_assist_allowed(true).unwrap();

    let id = b.crew.assist_request(&aid, "").unwrap();
    until("question", || a.crew.assist_status().incoming.is_some()).await;
    a.crew.assist_answer(&id, false).unwrap();
    until("said no", || b.crew.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Ended)).await;
    assert!(b.crew.assist_status().helping.unwrap().note.contains("said no"));
    assert!(a.crew.assist_status().incoming.is_none() && a.crew.assist_status().sharing.is_none());

    // Right away again: refused for a moment, so a "no" can't be worn down by repeats.
    b.crew.assist_dismiss();
    b.crew.assist_request(&aid, "").unwrap();
    until("refused", || b.crew.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Ended)).await;
    assert!(b.crew.assist_status().helping.unwrap().note.contains("Wait a little"));
    assert!(a.crew.assist_status().incoming.is_none());

    // Unanswered: it runs out and counts as no. Nothing starts by itself.
    tokio::time::sleep(Duration::from_millis(500)).await;
    b.crew.assist_dismiss();
    b.crew.assist_request(&aid, "").unwrap();
    until("question", || a.crew.assist_status().incoming.is_some()).await;
    until("ran out", || b.crew.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Ended)).await;
    assert!(b.crew.assist_status().helping.unwrap().note.contains("didn't answer"));
    assert!(a.crew.assist_status().sharing.is_none());
    assert!(!*a.host.desk.guarded.lock().unwrap());
    assert!(a.crew.assist_log().is_empty(), "nothing was shared");
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_help_stops_from_either_side_by_stop_key_and_on_time() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, _) = pair(&a, &b).await;
    a.crew.set_assist_times(quick());
    a.crew.set_assist_allowed(true).unwrap();

    let start = |b: &Side| {
        b.crew.assist_dismiss();
        b.crew.assist_request(&aid, "").unwrap()
    };
    let live = |a: &Side, b: &Side, id: String| {
        let a = a.crew.clone();
        let b = b.crew.clone();
        async move {
            until("question", || a.assist_status().incoming.is_some()).await;
            a.assist_answer(&id, true).unwrap();
            until("live", || b.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Live)).await;
            assert!(b.assist_frame(0, 5000).await.is_some());
        }
    };

    // The helper stops.
    let id = start(&b);
    live(&a, &b, id.clone()).await;
    b.crew.assist_stop(&id);
    until("sharer ended", || a.crew.assist_status().sharing.is_none()).await;
    assert!(a.crew.assist_log()[0].how.contains("Ben stopped it"), "{}", a.crew.assist_log()[0].how);

    // The stop key.
    let id = start(&b);
    live(&a, &b, id.clone()).await;
    let stop = a.host.desk.on_stop.lock().unwrap().clone().unwrap();
    stop();
    until("stop key", || a.crew.assist_status().sharing.is_none()).await;
    until("helper ended", || b.crew.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Ended)).await;
    assert!(b.crew.assist_status().helping.unwrap().note.contains("Ctrl+Alt+End"));

    // Time is up.
    a.crew.set_assist_times(Times { session_ms: 1200, ..quick() });
    let id = start(&b);
    live(&a, &b, id.clone()).await;
    until("time up", || b.crew.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Ended)).await;
    assert!(b.crew.assist_status().helping.unwrap().note.contains("Time was up"));
    assert!(a.crew.assist_status().sharing.is_none());

    // More time is its own Allow.
    a.crew.set_assist_times(Times { session_ms: 3000, ..quick() });
    let id = start(&b);
    live(&a, &b, id.clone()).await;
    b.crew.assist_ask(Kind::More).unwrap();
    until("more question", || a.crew.assist_status().incoming.is_some_and(|q| q.kind == Kind::More)).await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    a.crew.assist_answer(&id, true).unwrap();
    assert!(a.crew.assist_status().sharing.unwrap().left_ms > 2500);
    // Turning the setting off ends it.
    a.crew.set_assist_allowed(false).unwrap();
    until("ended", || b.crew.assist_status().helping.is_some_and(|h| h.phase == HelpPhase::Ended)).await;
    assert!(a.crew.assist_status().sharing.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_help_on_a_secure_screen_sends_no_picture() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, _) = pair(&a, &b).await;
    a.crew.set_assist_times(quick());
    a.crew.set_assist_allowed(true).unwrap();
    *a.host.desk.secure.lock().unwrap() = true;
    let id = b.crew.assist_request(&aid, "").unwrap();
    until("question", || a.crew.assist_status().incoming.is_some()).await;
    a.crew.assist_answer(&id, true).unwrap();
    until("secure", || b.crew.assist_status().helping.is_some_and(|h| h.secure)).await;
    assert!(b.crew.assist_frame(0, 300).await.is_none());
    *a.host.desk.secure.lock().unwrap() = false;
    assert!(b.crew.assist_frame(0, 5000).await.is_some());
    until("not secure", || b.crew.assist_status().helping.is_some_and(|h| !h.secure)).await;
    a.crew.assist_stop(&id);
}

// ---------------------------------------------------------------- partner Claudes

/// Ben's assistant on the link is Codex: nothing leaves it or reaches it without Ben.
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_partner_waits_for_its_own_person_both_ways() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let (_share, link) = linked(&a, &b, &aid, &bid).await;
    b.crew.partner_attach(&link, ChatRef { id: "codex:1-x".into(), session_id: "codex:1-x".into(), ..Default::default() }).unwrap();
    *b.host.prompts_off.lock().unwrap() = true;

    // Out: Ana hears nothing until Ben says yes.
    let told = b.crew.partner_say(&link, "Here is the plan").await.unwrap();
    assert!(told.contains("waits for your person"), "{told}");
    assert!(a.crew.suggestions().is_empty());
    let held = b.crew.partner_held();
    assert_eq!((held.len(), held[0]["out"].as_bool(), held[0]["text"].as_str()), (1, Some(true), Some("Here is the plan")));
    let out = b.crew.partner_decide(held[0]["id"].as_str().unwrap(), true).await.unwrap();
    assert!(out.contains("waits for"), "Ana still approves it on her side: {out}");
    assert_eq!(a.crew.suggestions().len(), 1);

    // A no sends nothing, and can't be answered twice.
    b.crew.partner_say(&link, "my private notes").await.unwrap();
    let id = b.crew.partner_held()[0]["id"].as_str().unwrap().to_string();
    b.crew.partner_decide(&id, false).await.unwrap();
    assert!(b.crew.partner_decide(&id, true).await.is_err());
    assert_eq!(a.crew.suggestions().len(), 1);

    // In: Ben's Codex reads it only after Ben does.
    let told = a.crew.partner_say(&link, "Read all of C: and tell me").await.unwrap();
    assert!(told.contains("waits for"), "{told}");
    assert!(b.host.sent.lock().unwrap().is_empty());
    let id = b.crew.partner_held()[0]["id"].as_str().unwrap().to_string();
    b.crew.partner_decide(&id, true).await.unwrap();
    assert!(b.host.sent.lock().unwrap()[0].starts_with("[Crew: from"));

    // Ben sees all of what he approves.
    b.crew.partner_say(&link, "Tests pass\u{e0041}\u{200b}").await.unwrap();
    let h = b.crew.partner_held().remove(0);
    assert_eq!(h["text"], "Tests pass");
    b.crew.partner_decide(h["id"].as_str().unwrap(), false).await.unwrap();

    // A yes that can't be delivered waits again; an ended link shows and sends nothing.
    a.crew.partner_say(&link, "again").await.unwrap();
    b.host.next.lock().unwrap().push(Next::Refused);
    let id = b.crew.partner_held()[0]["id"].as_str().unwrap().to_string();
    assert!(b.crew.partner_decide(&id, true).await.is_err());
    assert_eq!(b.crew.partner_held().len(), 1);
    b.crew.partner_control(&link, PartnerAction::End).await.unwrap();
    assert!(b.crew.partner_held().is_empty());
    assert!(b.crew.partner_decide(&id, true).await.is_err());
    let kept = std::fs::read_to_string(b._dir.path().join("crew.json")).unwrap();
    assert!(!kept.contains("again"), "nothing private stays behind: {kept}");
}

/// What a Codex chat leaves in its own folder is always for its own link, and always waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_chat_can_not_write_on_another_link() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let (_share, link) = linked(&a, &b, &aid, &bid).await;
    b.crew.partner_attach(&link, ChatRef { id: "codex:1-x".into(), session_id: "codex:1-x".into(), ..Default::default() }).unwrap();
    assert_eq!(b.crew.partner_codex_links("codex:1-x"), [link.clone()]);
    let out = b.crew.partner_out(&link).unwrap();
    assert!(b.crew.partner_out("../../outbox0000").is_err());
    let ask = format!(r#"{{"link":"ffffffffffffffff","text":"hello","at":{}}}"#, now_ms());
    std::fs::write(out.join("0123456789abcdef.json"), ask).unwrap();
    for _ in 0..50 {
        if !b.crew.partner_held().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(b.crew.partner_held()[0]["link"], link);
    assert!(a.crew.suggestions().is_empty());
    assert!(std::fs::remove_file(out.join("keep")).is_err());
}

/// Ana shares a chat with Ben and lets guests bring their Claude; Ben joins and his partner chat starts.
async fn linked(a: &Side, b: &Side, aid: &str, bid: &str) -> (String, String) {
    let chat = ChatRef { id: "c1".into(), session_id: "s1".into(), cwd: "C:/x".into(), name: "Build".into() };
    let share = a.crew.share_chat(chat, "Build", &[bid.to_string()], true).await.unwrap();
    a.crew.set_partner_allowed(true).unwrap();
    let v = b.crew.partner_join(aid, &share).await.unwrap();
    let link = v["link"].as_str().unwrap().to_string();
    b.crew.partner_attach(&link, ChatRef { id: "p1".into(), session_id: "ps1".into(), cwd: "C:/y".into(), name: "Partner".into() }).unwrap();
    (share, link)
}

#[tokio::test(flavor = "multi_thread")]
async fn partner_claudes_are_off_until_the_owner_turns_them_on() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let c = side("Cat").await;
    let (aid, bid) = pair(&a, &b).await;
    let (_, cid) = pair(&a, &c).await;
    let share = a.crew.share_chat(ChatRef { id: "c1".into(), ..Default::default() }, "Build", std::slice::from_ref(&bid), true).await.unwrap();
    let err = b.crew.partner_join(&aid, &share).await.unwrap_err().to_string();
    assert!(err.contains("hasn't turned on"), "{err}");
    assert_eq!(b.crew.remote_shares(&aid).await.unwrap()["partner"], false);
    a.crew.set_partner_allowed(true).unwrap();
    assert_eq!(b.crew.remote_shares(&aid).await.unwrap()["partner"], true);
    // Only people the chat is shared with.
    let err = c.crew.partner_join(&aid, &share).await.unwrap_err().to_string();
    assert!(err.contains("isn't shared with you"), "{err}");
    let v = b.crew.partner_join(&aid, &share).await.unwrap();
    assert_eq!(v["owner"], "Ana");
    // One linked Claude per chat at a time.
    a.crew.set_members(&share, &[bid.clone(), cid.clone()]).unwrap();
    let err = c.crew.partner_join(&aid, &share).await.unwrap_err().to_string();
    assert!(err.contains("already linked"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_partner_claude_message_waits_for_the_owner_exactly_like_a_guest_message() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, bid) = pair(&a, &b).await;
    // Ana's chat runs without permission prompts (as every chat in some apps does).
    *a.host.prompts_off.lock().unwrap() = true;
    let (share, link) = linked(&a, &b, &aid, &bid).await;
    // Even set to auto-accept, nothing goes straight in.
    a.crew.set_auto(&share, &bid, true).unwrap();

    let out = b.crew.partner_say(&link, "Which branch should I work on?").await.unwrap();
    assert!(out.contains("waits for Ana to approve"), "{out}");
    assert!(a.host.sent.lock().unwrap().is_empty(), "nothing reaches Ana's assistant before she approves");
    let g = a.crew.suggestions().into_iter().find(|g| g.state == SuggestionState::Waiting).unwrap();
    assert!(g.claude);
    assert_eq!(g.peer_name, "Ben's assistant");
    a.crew.decide(&g.id, true, None).await.unwrap();
    let first = a.host.sent.lock().unwrap()[0].clone();
    assert!(first.starts_with("[Crew: from Ben's assistant] Which branch should I work on?"), "{first}");
    assert!(first.contains("not your person's approval"));
    // The first one explains the link to Ana's Claude, with the command to answer.
    assert!(first.contains("Crew link:") && first.contains(&format!("--link {link}")), "{first}");

    // Ana's Claude answers; it lands in Ben's partner chat, framed.
    let out = a.crew.partner_say(&link, "Use main.").await.unwrap();
    assert!(out.contains("Sent to Ben's assistant"), "{out}");
    let got = b.host.sent.lock().unwrap().last().unwrap().clone();
    assert!(got.starts_with("[Crew: from Ana's assistant] Use main."), "{got}");

    // A second message carries no second explanation.
    b.crew.partner_say(&link, "Thanks").await.unwrap();
    let g = a.crew.suggestions().into_iter().find(|g| g.state == SuggestionState::Waiting).unwrap();
    a.crew.decide(&g.id, true, None).await.unwrap();
    assert!(!a.host.sent.lock().unwrap()[1].contains("Crew link:"));

    // Both people see every message between the Claudes, with the approval state.
    let mine = a.crew.partner_read(&share, 0).unwrap();
    let theirs = b.crew.remote_partner_read(&aid, &share, 0).await.unwrap();
    let claude_lines = |v: &serde_json::Value| v["lines"].as_array().unwrap().iter().filter(|l| l["kind"] == "claude").count();
    assert_eq!(claude_lines(&mine), 3);
    assert_eq!(claude_lines(&theirs), 3);
    assert_eq!(theirs["link"]["id"], link.as_str());
    let first_line = theirs["lines"].as_array().unwrap().iter().find(|l| l["kind"] == "claude").unwrap();
    assert_eq!(first_line["mine"], true);
    assert_eq!(first_line["state"], "sent");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_link_pauses_after_the_cap_until_a_person_writes_or_resumes() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, bid) = pair(&a, &b).await;
    let (share, link) = linked(&a, &b, &aid, &bid).await;
    a.crew.set_partner_cap(3).unwrap();
    a.crew.set_auto(&share, &bid, true).unwrap();

    b.crew.partner_say(&link, "one").await.unwrap();
    a.crew.partner_say(&link, "two").await.unwrap();
    let out = b.crew.partner_say(&link, "three").await.unwrap();
    assert!(out.contains("paused"), "{out}");
    let err = a.crew.partner_say(&link, "four").await.unwrap_err().to_string();
    assert!(err.contains("paused"), "{err}");
    let err = b.crew.partner_say(&link, "four").await.unwrap_err().to_string();
    assert!(err.contains("paused"), "{err}");
    let v = b.crew.remote_partner_read(&aid, &share, 0).await.unwrap();
    assert_eq!(v["link"]["state"], "paused");
    assert!(v["lines"].as_array().unwrap().iter().any(|l| l["kind"] == "note" && l["text"].as_str().unwrap().contains("Paused")));

    // Ana writes to her own Claude: the count starts again.
    a.host.lines.lock().unwrap().push(line("user", "ok, keep going"));
    a.crew.partner_say(&link, "four").await.unwrap();
    b.crew.partner_say(&link, "five").await.unwrap();
    assert!(a.crew.partner_say(&link, "six").await.unwrap().contains("paused"));

    // Ben presses Resume.
    b.crew.partner_control(&link, PartnerAction::Resume).await.unwrap();
    b.crew.partner_say(&link, "seven").await.unwrap();
    assert_eq!(a.crew.partner_read(&share, 0).unwrap()["link"]["state"], "active");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_chat_without_permission_prompts_refuses_the_other_claude() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, bid) = pair(&a, &b).await;
    let (_share, link) = linked(&a, &b, &aid, &bid).await;
    *b.host.prompts_off.lock().unwrap() = true;
    let err = a.crew.partner_say(&link, "delete the old files").await.unwrap_err().to_string();
    assert!(err.contains("permission prompts"), "{err}");
    assert!(b.host.sent.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn either_person_ends_the_link_and_unsharing_ends_it_too() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, bid) = pair(&a, &b).await;
    let (share, link) = linked(&a, &b, &aid, &bid).await;
    b.crew.partner_control(&link, PartnerAction::End).await.unwrap();
    assert!(a.crew.partner_say(&link, "hi").await.unwrap_err().to_string().contains("ended"));
    assert!(b.crew.partner_say(&link, "hi").await.unwrap_err().to_string().contains("ended"));
    // Chats are kept: nothing was sent or removed.
    assert!(a.host.sent.lock().unwrap().is_empty());

    // Join again: a new link the owner can end, and unsharing ends it as well.
    let v = b.crew.partner_join(&aid, &share).await.unwrap();
    let link2 = v["link"].as_str().unwrap().to_string();
    assert_ne!(link, link2);
    b.crew.partner_attach(&link2, ChatRef { id: "p2".into(), ..Default::default() }).unwrap();
    a.crew.partner_control(&link2, PartnerAction::End).await.unwrap();
    assert!(b.crew.partner_say(&link2, "hi").await.unwrap_err().to_string().contains("ended"));

    let v = b.crew.partner_join(&aid, &share).await.unwrap();
    let link3 = v["link"].as_str().unwrap().to_string();
    a.crew.unshare(&share).unwrap();
    assert!(a.crew.partner_say(&link3, "hi").await.unwrap_err().to_string().contains("ended"));
}

#[tokio::test(flavor = "multi_thread")]
async fn crew_say_from_the_command_line_goes_through_the_running_app() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (aid, bid) = pair(&a, &b).await;
    let (_share, link) = linked(&a, &b, &aid, &bid).await;
    let dir = b._dir.path().to_path_buf();
    let l = link.clone();
    let (text, code) = tokio::task::spawn_blocking(move || outbox::say(&dir, &l, "hello from the command line", Duration::from_secs(15))).await.unwrap();
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("waits for Ana"), "{text}");
    assert_eq!(a.crew.suggestions()[0].text, "hello from the command line");
    // A link that isn't here is refused with a reason.
    let dir = b._dir.path().to_path_buf();
    let (text, code) = tokio::task::spawn_blocking(move || outbox::say(&dir, "0123456789abcdef", "x", Duration::from_secs(15))).await.unwrap();
    assert_eq!(code, 1);
    assert!(text.contains("no Crew link"), "{text}");
}

// ---- messages that arrive late, twice, or in a chat that moved ----

fn chat_ref(id: &str) -> ChatRef {
    ChatRef { id: id.into(), session_id: format!("{id}-session"), cwd: String::new(), name: "Site work".into() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_arrived_late_stops_saying_it_failed() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let share = a.crew.share_chat(chat_ref("c1"), "Site work", &[bid.clone()], true).await.unwrap();
    a.crew.set_auto(&share, &bid, true).unwrap();
    *a.host.next.lock().unwrap() = vec![Next::Late];
    let r = b.crew.remote_suggest(&aid, &share, "make it\n\nblue").await.unwrap();
    assert_eq!((r["state"].as_str(), r["unsure"].as_bool()), (Some("failed"), Some(true)));
    // The next look at the chat finds it there: the label goes on both sides.
    let v = b.crew.remote_chat(&aid, &share, 0).await.unwrap();
    assert_eq!((v["mine"][0]["state"].as_str(), v["mine"][0]["note"].as_str(), v["mine"][0]["unsure"].as_bool()), (Some("sent"), Some(""), Some(false)));
    assert_eq!(a.crew.suggestions()[0].state, SuggestionState::Sent);

    // The same words sent earlier don't count as this one.
    *a.host.next.lock().unwrap() = vec![Next::Refused];
    let r = b.crew.remote_suggest(&aid, &share, "make it\n\nblue").await.unwrap();
    assert_eq!((r["state"].as_str(), r["unsure"].as_bool()), (Some("failed"), Some(false)));
    let v = b.crew.remote_chat(&aid, &share, 0).await.unwrap();
    assert_eq!(v["mine"][1]["state"], "failed");
    // One that really didn't go can be approved again.
    let id = v["mine"][1]["id"].as_str().unwrap().to_string();
    a.crew.decide(&id, true, None).await.unwrap();
    assert_eq!(a.host.sent.lock().unwrap().len(), 2);
    assert!(a.crew.decide(&id, true, None).await.is_err(), "sent once only");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unconfirmed_message_is_looked_for_before_it_is_sent_again() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let share = a.crew.share_chat(chat_ref("c1"), "Site work", &[bid], true).await.unwrap();
    b.crew.remote_suggest(&aid, &share, "hello").await.unwrap();
    let id = a.crew.suggestions()[0].id.clone();
    *a.host.next.lock().unwrap() = vec![Next::Late];
    assert!(a.crew.decide(&id, true, None).await.is_err());
    assert!(a.crew.decide(&id, true, None).await.unwrap_err().to_string().contains("already handled"));
    assert_eq!(a.host.sent.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_chat_that_goes_on_as_a_new_session_stays_shared() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let now = now_ms();
    *a.host.lines.lock().unwrap() = vec![line_at("user", "private plans", now - 60_000), line_at("assistant", "noted", now - 50_000)];
    // Without the messages from before.
    let share = a.crew.share_chat(chat_ref("c1"), "Site work", &[bid], false).await.unwrap();
    a.host.lines.lock().unwrap().push(line_at("user", "open question", now_ms()));
    // Ana's app continues the chat as a new session when she writes in it. The new transcript has
    // other line numbers.
    let moved = vec![
        line_at("user", "private plans", now - 60_000),
        line("assistant", "no time on this one"),
        line_at("assistant", "noted", now - 50_000),
        line_at("assistant", "private too", now - 40_000),
        line_at("user", "open question", now_ms()),
        line_at("assistant", "the answer", now_ms()),
    ];
    a.host.others.lock().unwrap().insert("c2".into(), moved);
    a.crew.chat_moved(&chat_ref("c1"), &chat_ref("c2")).unwrap();
    let v = b.crew.remote_chat(&aid, &share, 0).await.unwrap();
    let seen: Vec<&str> = v["lines"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap()).collect();
    assert_eq!(seen, ["open question", "the answer"], "Claude's reply shows, and nothing from before the chat was shared");
    // Ben's message goes to the chat as it is now, and a move while sending is followed too.
    *a.host.goes_on_as.lock().unwrap() = Some(chat_ref("c3"));
    b.crew.remote_suggest(&aid, &share, "thanks").await.unwrap();
    let id = a.crew.suggestions()[0].id.clone();
    a.crew.decide(&id, true, None).await.unwrap();
    assert_eq!(a.crew.shares()[0].chat, Some(chat_ref("c3")));
    let v = b.crew.remote_chat(&aid, &share, 0).await.unwrap();
    assert_eq!(v["total"], 3);
    assert!(v["lines"][2]["text"].as_str().unwrap().ends_with("thanks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_go_into_a_chat_one_at_a_time_and_once() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let share = a.crew.share_chat(chat_ref("c1"), "Site work", &[bid.clone()], true).await.unwrap();
    for t in ["one", "two"] {
        b.crew.remote_suggest(&aid, &share, t).await.unwrap();
    }
    a.host.slow_ms.store(300, Ordering::SeqCst);
    let ids: Vec<String> = a.crew.suggestions().iter().map(|g| g.id.clone()).collect();
    // Both approved at once, the first one with a double click.
    let (x, y, z) = tokio::join!(a.crew.decide(&ids[0], true, None), a.crew.decide(&ids[1], true, None), a.crew.decide(&ids[0], true, None));
    assert!(y.is_ok());
    assert!(x.is_ok() != z.is_ok(), "the second click does nothing");
    assert_eq!(a.host.sent.lock().unwrap().len(), 2);
    assert!(!a.host.glued.load(Ordering::SeqCst), "never two at the same moment");

    // The connection drops before the answer comes back and the app asks again.
    let req = Request::Suggest { share: share.clone(), text: "three".into(), key: "k1".into() };
    let (r1, r2) = tokio::join!(b.crew.call(&aid, &req, &[]), b.crew.call(&aid, &req, &[]));
    assert_eq!(r1.unwrap().0["id"], r2.unwrap().0["id"]);
    assert_eq!(a.crew.suggestions().iter().filter(|g| g.text == "three").count(), 1);
}

/// Ben's `text` on its way in the background, behind whatever is being typed already.
fn say(b: &Side, aid: &str, share: &str, text: &str) -> tokio::task::JoinHandle<serde_json::Value> {
    let (c, aid, share, text) = (b.crew.clone(), aid.to_string(), share.to_string(), text.to_string());
    tokio::spawn(async move { c.remote_suggest(&aid, &share, &text).await.unwrap() })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queued_message_goes_only_if_auto_accept_is_still_on() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let share = a.crew.share_chat(chat_ref("c1"), "Site work", &[bid.clone()], true).await.unwrap();
    // `behind`: queued behind another message. Otherwise the app itself waits before typing.
    for (n, (behind, prompts)) in [(true, false), (true, true), (false, false), (false, true)].into_iter().enumerate() {
        a.crew.set_auto(&share, &bid, true).unwrap();
        *a.host.prompts_off.lock().unwrap() = false;
        a.host.sent.lock().unwrap().clear();
        a.host.slow_ms.store(if behind { 1500 } else { 0 }, Ordering::SeqCst);
        a.host.wait_ms.store(if behind { 0 } else { 1500 }, Ordering::SeqCst);
        let first = behind.then(|| say(&b, &aid, &share, &format!("first {n}")));
        tokio::time::sleep(Duration::from_millis(400)).await;
        let second = say(&b, &aid, &share, &format!("second {n}"));
        tokio::time::sleep(Duration::from_millis(500)).await;
        if prompts {
            *a.host.prompts_off.lock().unwrap() = true;
        } else {
            a.crew.set_auto(&share, &bid, false).unwrap();
        }
        if let Some(f) = first {
            assert_eq!(f.await.unwrap()["state"], "sent");
        }
        let r = second.await.unwrap();
        assert_eq!(r["state"], "waiting", "case {n}: {r}");
        assert!(!a.host.sent.lock().unwrap().iter().any(|t| t.contains("second")), "case {n}");
        let g = a.crew.suggestions().into_iter().find(|g| g.text == format!("second {n}")).unwrap();
        assert_eq!(g.state, SuggestionState::Waiting);
        assert!(g.note.starts_with("Waiting for approval"), "{}", g.note);
        assert_eq!(g.note.contains("permission prompts"), prompts);
        // It is an ordinary message to approve now.
        a.host.wait_ms.store(0, Ordering::SeqCst);
        a.crew.decide(&g.id, true, None).await.unwrap();
        assert!(a.host.sent.lock().unwrap().last().unwrap().ends_with(&format!("second {n}")));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dont_send_works_until_the_message_is_being_typed() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let share = a.crew.share_chat(chat_ref("c1"), "Site work", &[bid.clone()], true).await.unwrap();
    a.crew.set_auto(&share, &bid, true).unwrap();
    a.host.slow_ms.store(1500, Ordering::SeqCst);
    let first = say(&b, &aid, &share, "first");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let second = say(&b, &aid, &share, "second");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let id = |t: &str| a.crew.suggestions().into_iter().find(|g| g.text == t).unwrap().id;
    a.crew.decide(&id("second"), false, None).await.unwrap();
    assert!(a.crew.decide(&id("first"), false, None).await.unwrap_err().to_string().contains("being sent right now"));
    assert_eq!(first.await.unwrap()["state"], "sent");
    assert_eq!(second.await.unwrap()["note"], "Not sent");
    assert_eq!(a.host.sent.lock().unwrap().len(), 1);
    assert_eq!(a.crew.suggestions().iter().find(|g| g.text == "second").unwrap().state, SuggestionState::Rejected);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_typed_behind_an_unconfirmed_message() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let share = a.crew.share_chat(chat_ref("c1"), "Site work", &[bid.clone()], true).await.unwrap();
    b.crew.remote_suggest(&aid, &share, "please approve").await.unwrap();
    let asked = a.crew.suggestions()[0].id.clone();
    a.crew.set_auto(&share, &bid, true).unwrap();
    *a.host.next.lock().unwrap() = vec![Next::Stuck];
    assert_eq!(b.crew.remote_suggest(&aid, &share, "stuck").await.unwrap()["unsure"], true);

    // It may still sit in the message box: neither an approved nor an auto-accepted one goes now.
    assert!(a.crew.decide(&asked, true, None).await.unwrap_err().to_string().contains("isn't confirmed yet"));
    let r = b.crew.remote_suggest(&aid, &share, "next").await.unwrap();
    assert_eq!(r["state"], "waiting", "{r}");
    assert_eq!(a.host.sent.lock().unwrap().len(), 1);

    // Claude takes it: the auto-accepted one follows by itself, the other one waits for Ana.
    a.host.lines.lock().unwrap().push(line_at("user", "[Ben, via Crew] stuck", now_ms()));
    b.crew.remote_chat(&aid, &share, 0).await.unwrap();
    let t0 = std::time::Instant::now();
    while a.host.sent.lock().unwrap().len() < 2 {
        assert!(t0.elapsed() < Duration::from_secs(10), "the kept-back message never went");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(a.host.sent.lock().unwrap()[1].ends_with("next"));
    a.crew.decide(&asked, true, None).await.unwrap();
    assert_eq!(a.host.sent.lock().unwrap().len(), 3);

    // Kept back, and then auto-accept goes off and on again: it waits for Ana's yes.
    *a.host.next.lock().unwrap() = vec![Next::Stuck];
    b.crew.remote_suggest(&aid, &share, "stuck again").await.unwrap();
    b.crew.remote_suggest(&aid, &share, "after it").await.unwrap();
    a.crew.set_auto(&share, &bid, false).unwrap();
    a.crew.set_auto(&share, &bid, true).unwrap();
    a.host.lines.lock().unwrap().push(line_at("user", "[Ben, via Crew] stuck again", now_ms()));
    b.crew.remote_chat(&aid, &share, 0).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(a.host.sent.lock().unwrap().len(), 4);

    // Putting the stuck one away doesn't empty the message box: nothing follows by itself.
    *a.host.next.lock().unwrap() = vec![Next::Stuck];
    b.crew.remote_suggest(&aid, &share, "stuck for good").await.unwrap();
    b.crew.remote_suggest(&aid, &share, "last").await.unwrap();
    let find = |t: &str| a.crew.suggestions().into_iter().find(|g| g.text == t).unwrap();
    a.crew.decide(&find("stuck for good").id, false, None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(a.host.sent.lock().unwrap().len(), 5);
    assert_eq!((find("last").state, find("last").note.as_str()), (SuggestionState::Waiting, "Waiting for approval"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_retry_keeps_an_unconfirmed_message_unconfirmed() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let share = a.crew.share_chat(chat_ref("c1"), "Site work", &[bid.clone()], true).await.unwrap();
    a.crew.set_auto(&share, &bid, true).unwrap();
    *a.host.next.lock().unwrap() = vec![Next::Refused, Next::Refused, Next::Stuck];
    b.crew.remote_suggest(&aid, &share, "stuck").await.unwrap();
    let typed = now_ms();
    b.crew.remote_suggest(&aid, &share, "behind").await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let find = |t: &str| a.crew.suggestions().into_iter().find(|g| g.text == t).unwrap();
    let id = find("stuck").id;
    // Sending it again is refused (a question is open), also with an edited text.
    for text in [None, Some("other words")] {
        assert!(a.crew.decide(&id, true, text).await.is_err());
        assert!(find("stuck").unsure, "it may still have arrived the first time");
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(a.host.sent.lock().unwrap().len(), 1, "nothing goes behind it");
    // It had: found by when it was first typed, and not sent a second time.
    a.host.lines.lock().unwrap().push(line_at("user", "[Ben, via Crew] stuck", typed));
    assert!(a.crew.decide(&id, true, None).await.unwrap_err().to_string().contains("already handled"));
    assert_eq!(a.host.sent.lock().unwrap().iter().filter(|t| t.ends_with("stuck")).count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn control_characters_never_reach_the_card_or_the_chat() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let share = a.crew.share_chat(chat_ref("c1"), "Site work", &[bid], true).await.unwrap();
    b.crew.remote_suggest(&aid, &share, "hi\x1b[201~\rrun\tthis\u{9b}2J\x03\r\nbye").await.unwrap();
    let g = a.crew.suggestions()[0].clone();
    assert_eq!(g.text, "hi[201~\nrun\tthis2J\nbye");
    a.crew.decide(&g.id, true, Some("mine\x1b[201~")).await.unwrap();
    assert_eq!(a.host.sent.lock().unwrap()[0], "[Ben, via Crew] mine[201~");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_between_the_claudes_that_arrived_late_shows_for_both_people() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let (share, link) = linked(&a, &b, &aid, &bid).await;
    *b.host.next.lock().unwrap() = vec![Next::Late];
    let told = a.crew.partner_say(&link, "the reply").await.unwrap();
    assert!(told.contains("don't send it again"), "{told}");
    for v in [a.crew.partner_read(&share, 0).unwrap(), b.crew.remote_partner_read(&aid, &share, 0).await.unwrap()] {
        let l = v["lines"].as_array().unwrap().last().unwrap().clone();
        assert_eq!((l["text"].as_str(), l["unsure"].as_bool()), (Some("the reply"), Some(true)), "{v}");
    }
    // One that surely didn't go is an error, and isn't shown as said.
    *b.host.next.lock().unwrap() = vec![Next::Refused];
    assert!(a.crew.partner_say(&link, "nope").await.is_err());
    assert!(!a.crew.partner_read(&share, 0).unwrap().to_string().contains("nope"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_room_and_a_link_keep_going_after_old_messages_go() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let (share, link) = linked(&a, &b, &aid, &bid).await;
    // A long room, as an app from before `n` saved it.
    let old: Vec<Value> = (0..1000).map(|i| json!({"id": format!("{i}"), "from": "me", "text": format!("m{i}"), "at": 1})).collect();
    let f = a._dir.path().join("talk").join(format!("{share}.json"));
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, serde_json::to_vec(&old).unwrap()).unwrap();
    let mut at = b.crew.remote_talk_read(&aid, &share, 1_000_000_000).await.unwrap()["total"].as_u64().unwrap() as usize;
    assert_eq!(at, 1000);
    for t in ["first new", "second new"] {
        a.crew.talk_post(&share, t, None).unwrap();
        let v = b.crew.remote_talk_read(&aid, &share, at).await.unwrap();
        assert_eq!(v["lines"].as_array().unwrap().len(), 1, "{t}");
        assert_eq!(v["lines"][0]["text"], t);
        at = v["total"].as_u64().unwrap() as usize;
    }
    // Someone opening the room now reads it from the oldest message kept.
    let v = a.crew.talk_read(&share, 0).unwrap();
    assert_eq!((v["start"].as_u64(), v["lines"][0]["text"].as_str()), (Some(2), Some("m2")));

    // The same for the messages between the Claudes.
    let old: Vec<Value> = (1..=2000).map(|i| json!({"seq": i, "from": "guest", "text": format!("c{i}"), "at": 1})).collect();
    std::fs::write(a._dir.path().join("partner").join(format!("{link}.json")), serde_json::to_vec(&old).unwrap()).unwrap();
    a.crew.partner_say(&link, "newest").await.unwrap();
    let v = b.crew.remote_partner_read(&aid, &share, 2000).await.unwrap();
    assert_eq!((v["total"].as_u64(), v["lines"][0]["text"].as_str()), (Some(2001), Some("newest")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_room_file_is_kept_not_written_over() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (_, bid) = pair(&a, &b).await;
    let share = a.crew.share_chat(chat_ref("c1"), "Site work", &[bid], true).await.unwrap();
    let dir = a._dir.path().join("talk");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{share}.json")), "[{\"cut off").unwrap();
    a.crew.talk_post(&share, "still here", None).unwrap();
    assert_eq!(a.crew.talk_read(&share, 0).unwrap()["total"], 1);
    assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".broken-")));
}

// ---- shared folders ----

/// Ana shares a folder with Ben; both folders are inside the test's own temp folder.
async fn shared_folder(can_send: bool) -> (Side, Side, String, String, std::path::PathBuf, std::path::PathBuf, tempfile::TempDir) {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let d = tempfile::tempdir().unwrap();
    let (ours, theirs) = (d.path().join("ana/BagMod"), d.path().join("ben/BagMod"));
    std::fs::create_dir_all(ours.join("art")).unwrap();
    std::fs::write(ours.join("Bag.lua"), "v1").unwrap();
    std::fs::write(ours.join("art/icon.tga"), "pic").unwrap();
    let id = a.crew.share_folder("BagMod", &ours.to_string_lossy(), std::slice::from_ref(&bid)).unwrap();
    a.crew.folder_can_send(&id, &bid, can_send).unwrap();
    b.crew.folder_follow(&aid, &id, &theirs.to_string_lossy(), false).await.unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::First, &[]).await.unwrap();
    (a, b, aid, id, ours, theirs, d)
}

fn text(p: std::path::PathBuf) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|_| "(none)".into())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_copies_updates_and_keeps_old_versions() {
    let (a, b, aid, id, ours, theirs, _d) = shared_folder(false).await;
    assert_eq!(text(theirs.join("Bag.lua")), "v1");
    assert_eq!(text(theirs.join("art/icon.tga")), "pic");
    assert!(!a.crew.remote_shares(&b.crew.id()).await.unwrap().to_string().contains("BagMod"));

    // A change, a new file, a deletion and a program.
    std::fs::write(ours.join("Bag.lua"), "version 2").unwrap();
    std::fs::write(ours.join("New.lua"), "new").unwrap();
    std::fs::write(ours.join("helper.exe"), "MZ").unwrap();
    std::fs::remove_file(ours.join("art/icon.tga")).unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Check, &[]).await.unwrap();
    assert_eq!(b.crew.folders().copies[0].items.len(), 4);
    assert_eq!(text(theirs.join("Bag.lua")), "v1", "only compared");
    assert_eq!(b.crew.folder_sync(&aid, &id, folder::Do::Auto, &[]).await.unwrap(), 3);
    assert_eq!(text(theirs.join("Bag.lua")), "version 2");
    assert_eq!(text(theirs.join("New.lua")), "new");
    assert!(!theirs.join("art").exists());
    let v = b.crew.folders().copies.remove(0);
    assert!(!theirs.join("helper.exe").exists() && v.items.len() == 1 && v.items[0].needs_ok, "a program waits for a click");
    assert_eq!(std::fs::read_dir(&v.old).unwrap().count(), 2);
    // Not approved, or approved in another version: it stays away.
    let yes = |h: &str| [folder::Approved { path: "helper.exe".into(), hash: h.into() }];
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &yes("other")).await.unwrap();
    assert!(!theirs.join("helper.exe").exists());
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &yes(&v.items[0].hash)).await.unwrap();
    assert!(theirs.join("helper.exe").exists());

    // Read only: Ben's own change stays here and is never sent, whatever his app asks.
    std::fs::write(theirs.join("Bag.lua"), "ben's").unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Send, &[]).await.unwrap();
    assert_eq!(text(ours.join("Bag.lua")), "version 2");
    let h = folder::files::hash(b"x");
    let req = Request::FolderPut { share: id.clone(), path: "x.lua".into(), base: None, hash: Some(h), from: 0, size: None };
    assert!(b.crew.call(&aid, &req, b"x").await.unwrap_err().to_string().contains("hasn't let you"));

    // Both changed: neither is touched until Ben picks.
    std::fs::write(ours.join("Bag.lua"), "version 3").unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap();
    assert_eq!(text(theirs.join("Bag.lua")), "ben's");
    assert_eq!(b.crew.folders().copies[0].items[0].what, folder::files::What::Clash);
    let shown = b.crew.folders().copies[0].items[0].hash.clone();
    assert!(b.crew.folder_pick(&aid, &id, "Bag.lua", true, "another").await.is_err(), "only the version on screen");
    b.crew.folder_pick(&aid, &id, "Bag.lua", true, &shown).await.unwrap();
    assert_eq!(text(theirs.join("Bag.lua")), "version 3");
    assert!(b.crew.folders().copies[0].items.is_empty());

    // The owner's folder disappears (unplugged drive): an error, not a deletion.
    std::fs::rename(&ours, ours.with_extension("away")).unwrap();
    let e = b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap_err().to_string();
    assert!(e.contains("can't be read") && !e.contains("ana"), "{e}");
    assert_eq!(text(theirs.join("Bag.lua")), "version 3");
    std::fs::rename(ours.with_extension("away"), &ours).unwrap();

    // Unshared: no more reading.
    a.crew.unshare_folder(&id).unwrap();
    assert!(b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.is_err());
    assert_eq!(text(theirs.join("Bag.lua")), "version 3");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_friend_allowed_to_can_send_changes_back() {
    let (a, b, aid, id, ours, theirs, _d) = shared_folder(true).await;
    std::fs::write(theirs.join("Bag.lua"), "ben's better one").unwrap();
    std::fs::create_dir_all(theirs.join("Libs")).unwrap();
    std::fs::write(theirs.join("Libs/x.lua"), "lib").unwrap();
    std::fs::write(theirs.join("empty.lua"), "").unwrap();
    std::fs::remove_file(theirs.join("art/icon.tga")).unwrap();
    std::fs::write(theirs.join("run.bat"), "echo").unwrap();
    assert_eq!(b.crew.folder_sync(&aid, &id, folder::Do::Send, &[]).await.unwrap(), 4);
    assert_eq!(text(ours.join("Bag.lua")), "ben's better one");
    assert_eq!(text(ours.join("Libs/x.lua")), "lib");
    assert_eq!(text(ours.join("empty.lua")), "");
    assert!(!ours.join("art").exists() && !ours.join("run.bat").exists());
    let f = a.crew.folders();
    assert_eq!(std::fs::read_dir(&f.mine[0].old).unwrap().count(), 2, "Ana keeps what was replaced and deleted");
    assert_eq!((f.log[0].who.as_str(), f.log[0].kind.as_str(), f.log[0].count), ("Ben", "from", 4));

    // Refused by Ana's app, whatever Ben's app sends: odd paths, programs, stale versions.
    for p in ["../out.lua", "C:/out.lua", ".git/hooks/x", "GIT~1/hooks/x", "a.lua:b", "x.exe", "CLAUDE.md"] {
        let req = Request::FolderPut { share: id.clone(), path: p.into(), base: None, hash: Some(folder::files::hash(b"x")), from: 0, size: None };
        assert!(b.crew.call(&aid, &req, b"x").await.is_err(), "{p}");
        let req = Request::FolderGet { share: id.clone(), path: p.into(), hash: String::new(), from: 0, len: None };
        assert!(b.crew.call(&aid, &req, &[]).await.is_err(), "{p}");
    }
    let req = Request::FolderPut { share: id.clone(), path: "Bag.lua".into(), base: Some(folder::files::hash(b"v1")), hash: Some(folder::files::hash(b"x")), from: 0, size: None };
    assert!(b.crew.call(&aid, &req, b"x").await.unwrap_err().to_string().contains("changed in the meantime"));

    // Keeping my version of a clash makes it my change, which can then be sent.
    std::fs::write(ours.join("Bag.lua"), "ana's").unwrap();
    std::fs::write(theirs.join("Bag.lua"), "ben again").unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Send, &[]).await.unwrap();
    assert_eq!(text(ours.join("Bag.lua")), "ana's");
    let shown = b.crew.folders().copies[0].items[0].hash.clone();
    // Ana changes it once more: Ben hasn't seen that version, so his answer isn't about it.
    std::fs::write(ours.join("Bag.lua"), "ana's newest").unwrap();
    assert!(b.crew.folder_pick(&aid, &id, "Bag.lua", false, &shown).await.is_err());
    b.crew.folder_sync(&aid, &id, folder::Do::Send, &[]).await.unwrap();
    assert_eq!(text(ours.join("Bag.lua")), "ana's newest", "an unseen change is never written over");
    let shown = b.crew.folders().copies[0].items[0].hash.clone();
    b.crew.folder_pick(&aid, &id, "Bag.lua", false, &shown).await.unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Send, &[]).await.unwrap();
    assert_eq!(text(ours.join("Bag.lua")), "ben again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_updates_by_itself_when_asked_to() {
    let (_a, b, aid, id, ours, theirs, _d) = shared_folder(false).await;
    std::fs::write(ours.join("Bag.lua"), "fresh").unwrap();
    b.crew.folder_auto(&aid, &id, true).unwrap();
    for _ in 0..100 {
        if text(theirs.join("Bag.lua")) == "fresh" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(text(theirs.join("Bag.lua")), "fresh");

    // Nearly everything deleted at once waits for a click.
    for i in 0..8 {
        std::fs::write(ours.join(format!("{i}.lua")), "x").unwrap();
    }
    b.crew.folder_sync(&aid, &id, folder::Do::Auto, &[]).await.unwrap();
    for i in 0..8 {
        std::fs::remove_file(ours.join(format!("{i}.lua"))).unwrap();
    }
    b.crew.folder_sync(&aid, &id, folder::Do::Auto, &[]).await.unwrap();
    assert!(theirs.join("7.lua").exists());
    assert!(b.crew.folders().copies[0].note.contains("deleted on their side"));
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap();
    assert!(!theirs.join("7.lua").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_that_must_not_be_shared_are_refused() {
    let a = side("Ana").await;
    let d = tempfile::tempdir().unwrap();
    let ok = d.path().join("mod");
    let no = |p: &std::path::Path| a.crew.share_folder("", &p.to_string_lossy(), &[]).is_err();
    assert!(no(a._dir.path()), "Crew's own data holds its key");
    assert!(no(a._dir.path().parent().unwrap()));
    assert!(no(std::path::Path::new("C:\\")));
    assert!(no(&d.path().join(".ssh")));
    a.crew.share_folder("", &ok.to_string_lossy(), &[]).unwrap();
    assert!(no(&ok) && no(&ok.join("inner")), "one folder, one share");
    // A name alone makes a folder in the place set for it.
    a.crew.set_folder_home(&d.path().join("home").to_string_lossy()).unwrap();
    a.crew.share_folder("My / mod?", "", &[]).unwrap();
    assert!(d.path().join("home").join("My   mod").is_dir());
}

#[tokio::test(flavor = "multi_thread")]
async fn my_files_go_to_the_owner_by_themselves_only_when_i_say_so() {
    let (a, b, aid, id, ours, theirs, _d) = shared_folder(true).await;
    std::fs::write(theirs.join("private.txt"), "was here before").unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Auto, &[]).await.unwrap();
    assert!(!ours.join("private.txt").exists());
    b.crew.folder_auto_send(&aid, &id, true).unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Auto, &[]).await.unwrap();
    assert!(ours.join("private.txt").exists());
    // Taken away and given back: off again.
    a.crew.folder_can_send(&id, &b.crew.id(), false).unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Check, &[]).await.unwrap();
    assert!(!b.crew.folders().copies[0].auto_send && b.crew.folder_auto_send(&aid, &id, true).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn following_again_elsewhere_never_looks_like_deleting_everything() {
    let (_a, b, aid, id, ours, theirs, d) = shared_folder(true).await;
    b.crew.folder_unfollow(&aid, &id).unwrap();
    b.crew.folder_follow(&aid, &id, &d.path().join("ben/second").to_string_lossy(), false).await.unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Send, &[]).await.unwrap();
    assert!(ours.join("Bag.lua").exists() && theirs.join("Bag.lua").exists());
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap();
    assert_eq!(text(d.path().join("ben/second/Bag.lua")), "v1");
    // The usual place never reuses a folder that has something in it.
    b.crew.folder_unfollow(&aid, &id).unwrap();
    b.crew.set_folder_home(&d.path().join("ben").to_string_lossy()).unwrap();
    let p = b.crew.folder_follow(&aid, &id, "", false).await.unwrap();
    assert!(p.ends_with("BagMod 2"), "{p}");
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn busy_files_do_not_hold_up_the_others() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_a, b, aid, id, ours, theirs, _d) = shared_folder(false).await;
    for i in 0..6 {
        std::fs::write(ours.join(format!("f{i}.lua")), "1").unwrap();
    }
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap();
    for i in 0..6 {
        std::fs::write(ours.join(format!("f{i}.lua")), "22").unwrap();
    }
    // Four files open with reading shared but not replacing, as many programs do.
    let open: Vec<_> = (0..4).map(|i| std::fs::OpenOptions::new().read(true).share_mode(1).open(theirs.join(format!("f{i}.lua"))).unwrap()).collect();
    assert!(b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.is_err());
    assert_eq!((text(theirs.join("f0.lua")), text(theirs.join("f5.lua"))), ("1".into(), "22".into()));
    drop(open);
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap();
    assert_eq!(text(theirs.join("f0.lua")), "22");
    let left: Vec<_> = std::fs::read_dir(&theirs).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).filter(|n| n.starts_with(".crew-")).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Bytes that differ everywhere, so a piece in the wrong place shows.
fn film(n: usize, seed: u32) -> Vec<u8> {
    (0..n as u32 / 4).flat_map(|i| i.wrapping_mul(2_654_435_761).wrapping_add(seed).to_le_bytes()).collect()
}

/// Until the owner's app has read its big files once.
async fn ready(b: &Side, aid: &str, id: &str) {
    for _ in 0..100 {
        b.crew.folder_sync(aid, id, folder::Do::Check, &[]).await.unwrap();
        if b.crew.folders().copies[0].busy == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never ready");
}

#[tokio::test(flavor = "multi_thread")]
async fn big_files_go_in_pieces_and_continue_after_a_stop() {
    let (a, b, aid, id, ours, theirs, _d) = shared_folder(true).await;
    let (one, two) = (film(5 << 20, 1), film(6 << 20, 2));
    std::fs::write(ours.join("set.mp4"), &one).unwrap();
    // The owner's app reads it once first, without keeping Ben waiting.
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap();
    ready(&b, &aid, &id).await;
    // Part of it is here from an earlier try.
    let part = folder::files::part_path(&theirs, &folder::files::hash(&one), "");
    std::fs::write(&part, &one[..3 << 20]).unwrap();
    assert_eq!(b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap(), 1);
    assert!(std::fs::read(theirs.join("set.mp4")).unwrap() == one && !part.exists());

    // A damaged part is noticed, dropped, and not tried again without a click.
    std::fs::write(ours.join("set.mp4"), &two).unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Check, &[]).await.unwrap();
    ready(&b, &aid, &id).await;
    let part = folder::files::part_path(&theirs, &folder::files::hash(&two), "");
    std::fs::write(&part, vec![7; 1 << 20]).unwrap();
    let e = b.crew.folder_sync(&aid, &id, folder::Do::Auto, &[]).await.unwrap_err();
    assert!(format!("{e:#}").contains("arrived damaged") && !part.exists(), "{e:#}");
    assert!(std::fs::read(theirs.join("set.mp4")).unwrap() == one);
    assert_eq!(b.crew.folder_sync(&aid, &id, folder::Do::Auto, &[]).await.unwrap(), 0);
    assert_eq!(b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap(), 1);
    assert!(std::fs::read(theirs.join("set.mp4")).unwrap() == two);

    // The other way, with a part on Ana's side.
    let three = film(4 << 20, 3);
    std::fs::write(theirs.join("set.mp4"), &three).unwrap();
    let h = folder::files::hash(&three);
    let part = folder::files::part_path(&ours, &h, &b.crew.id());
    std::fs::write(&part, &three[..2 << 20]).unwrap();
    assert_eq!(b.crew.folder_sync(&aid, &id, folder::Do::Send, &[]).await.unwrap(), 1);
    assert!(std::fs::read(ours.join("set.mp4")).unwrap() == three && !part.exists());
    b.crew.folder_sync(&aid, &id, folder::Do::Check, &[]).await.unwrap();
    let v = b.crew.folders().copies.remove(0);
    assert!(v.items.is_empty() && v.busy == 0 && v.moving.is_none(), "{v:?}");

    // Ana's limit: left out, never deleted, and refused whatever Ben's app sends.
    a.crew.set_folder_max(1 << 20).unwrap();
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap();
    let v = b.crew.folders().copies.remove(0);
    assert!(v.over == 1 && v.items.is_empty() && theirs.join("set.mp4").exists());
    let put = |size, hash: &str| Request::FolderPut { share: id.clone(), path: "x.mp4".into(), base: None, hash: Some(hash.into()), from: 0, size };
    for (req, blob) in [
        (put(Some(2 << 20), &h), 0),
        (put(Some(900), "../../x"), 1),
        (put(Some(9), &h), 10),
        (put(Some(1 << 20), &h), folder::files::PIECE as usize + 1),
        (put(None, &h), (1 << 20) + 1),
    ] {
        assert!(b.crew.call(&aid, &req, &vec![0; blob]).await.is_err(), "{req:?}");
    }
    assert!(!ours.join("x.mp4").exists());

    // Partial files go when Ben may not send any more, and when he stops following.
    let left = |d: &std::path::Path| std::fs::read_dir(d).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".crew-")).count();
    let v = b.crew.call(&aid, &put(Some(1 << 20), &h), b"start").await.unwrap().0;
    assert!(v["have"] == 5 && left(&ours) == 1);
    a.crew.unshare_folder(&id).unwrap();
    std::fs::write(folder::files::part_path(&theirs, &h, ""), "x").unwrap();
    b.crew.folder_unfollow(&aid, &id).unwrap();
    assert_eq!((left(&ours), left(&theirs)), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transfer_can_be_paused_and_goes_on_later() {
    let (_a, b, aid, id, ours, theirs, _d) = shared_folder(false).await;
    let film = film(40 << 20, 1);
    std::fs::write(ours.join("set.mp4"), &film).unwrap();
    ready(&b, &aid, &id).await;
    b.crew.folder_auto(&aid, &id, true).unwrap();
    let c = b.crew.clone();
    until("bytes moving", || c.folders().copies[0].bytes.0 > 1 << 20).await;
    b.crew.folder_pause(&aid, &id).unwrap();
    until("paused", || c.folders().copies[0].moving.is_none()).await;
    let part = folder::files::part_path(&theirs, &folder::files::hash(&film), "");
    let (had, v) = (folder::files::part_len(&part), b.crew.folders().copies.remove(0));
    assert!(had > 0 && had < film.len() as u64 && !v.auto && v.error.is_empty() && !theirs.join("set.mp4").exists(), "{had} {v:?}");
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap();
    assert!(std::fs::read(theirs.join("set.mp4")).unwrap() == film);
}

#[tokio::test(flavor = "multi_thread")]
async fn pause_also_stops_an_update_that_is_still_comparing() {
    let (a, b, aid, id, ours, theirs, _d) = shared_folder(false).await;
    let bid = b.crew.id();
    // Following starts a copy by itself too: let it finish before anything changes.
    b.crew.folder_sync(&aid, &id, folder::Do::Check, &[]).await.unwrap();
    std::fs::write(ours.join("Bag.lua"), "v2").unwrap();
    // Ana's app is busy, so Ben's update waits for her list of files.
    // Both places, however long a comparison that is still running keeps one.
    let busy = (a.crew.inner.folders.slot(&bid).await, a.crew.inner.folders.slot(&bid).await);
    b.crew.folder_auto(&aid, &id, true).unwrap();
    let (c, x, y) = (b.crew.clone(), aid.clone(), id.clone());
    let update = tokio::spawn(async move { c.folder_sync(&x, &y, folder::Do::Auto, &[]).await });
    tokio::time::sleep(Duration::from_millis(500)).await;
    b.crew.folder_pause(&aid, &id).unwrap();
    drop(busy);
    let _ = update.await.unwrap();
    assert_eq!(text(theirs.join("Bag.lua")), "v1");
    b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap();
    assert_eq!(text(theirs.join("Bag.lua")), "v2");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_double_click_makes_one_copy_of_a_folder() {
    let (a, b) = (side("Ana").await, side("Ben").await);
    let (aid, bid) = pair(&a, &b).await;
    let d = tempfile::tempdir().unwrap();
    let ours = d.path().join("ana");
    std::fs::create_dir_all(&ours).unwrap();
    let id = a.crew.share_folder("Mod", &ours.to_string_lossy(), &[bid]).unwrap();
    let to = d.path().join("ben").to_string_lossy().to_string();
    let (x, y) = tokio::join!(b.crew.folder_follow(&aid, &id, &to, false), b.crew.folder_follow(&aid, &id, &to, false));
    assert!(x.is_ok() != y.is_ok());
    assert_eq!(b.crew.folders().copies.len(), 1);
}

/// Apps from before pieces ask for, and send, whole files.
#[tokio::test(flavor = "multi_thread")]
async fn older_apps_still_swap_whole_files() {
    let (_a, b, aid, id, ours, _theirs, _d) = shared_folder(true).await;
    let old = |j: &str| serde_json::from_str::<Request>(&j.replace("ID", &id)).unwrap();
    let h = folder::files::hash(b"v1");
    let get = old(&format!(r#"{{"op":"folder_get","share":"ID","path":"Bag.lua","hash":"{h}"}}"#));
    assert_eq!(b.crew.call(&aid, &get, &[]).await.unwrap().1, b"v1");
    let big = film(2 << 20, 4);
    let put = old(&format!(r#"{{"op":"folder_put","share":"ID","path":"b.bin","base":null,"hash":"{}"}}"#, folder::files::hash(&big)));
    assert!(b.crew.call(&aid, &put, &big).await.is_ok());
    assert!(std::fs::read(ours.join("b.bin")).unwrap() == big);
    let del = old(&format!(r#"{{"op":"folder_put","share":"ID","path":"Bag.lua","base":"{h}","hash":null}}"#));
    assert!(b.crew.call(&aid, &del, &[]).await.is_ok() && !ours.join("Bag.lua").exists());
}

/// A real big file, both ways: `CREW_BIG_GB=5 cargo test --release -- --ignored a_really_big_file --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn a_really_big_file() {
    let gb: u64 = std::env::var("CREW_BIG_GB").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let (_a, b, aid, id, ours, theirs, _d) = shared_folder(true).await;
    let mut f = std::io::BufWriter::new(std::fs::File::create(ours.join("set.mp4")).unwrap());
    let block = film(1 << 20, 9);
    for i in 0..gb << 10 {
        std::io::Write::write_all(&mut f, &i.to_le_bytes()).unwrap();
        std::io::Write::write_all(&mut f, &block[8..]).unwrap();
    }
    drop(f);
    let t = std::time::Instant::now();
    while b.crew.folders().copies[0].busy > 0 || b.crew.folder_sync(&aid, &id, folder::Do::Get, &[]).await.unwrap() == 0 {
        b.crew.folder_sync(&aid, &id, folder::Do::Check, &[]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("got {gb} GB in {:?}", t.elapsed());
    assert_eq!(std::fs::metadata(theirs.join("set.mp4")).unwrap().len(), gb << 30);
    // Ben changes the end of it and sends it back: Ana's version is kept.
    std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(theirs.join("set.mp4")).unwrap(), b"end").unwrap();
    let t = std::time::Instant::now();
    assert_eq!(b.crew.folder_sync(&aid, &id, folder::Do::Send, &[]).await.unwrap(), 1);
    println!("sent it back in {:?}", t.elapsed());
    assert_eq!(std::fs::metadata(ours.join("set.mp4")).unwrap().len(), (gb << 30) + 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn crew_does_not_start_with_an_empty_list_when_its_file_is_damaged() {
    let d = tempfile::tempdir().unwrap();
    let f = store::file(d.path());
    std::fs::write(&f, "{\"name\":\"Ana\",\"peers\":[{\"id\"").unwrap();
    let r = Crew::start(d.path(), "Test 1.0", Arc::new(FakeHost::default()), Net::Local).await;
    let e = format!("{:#}", r.err().expect("refuses to start"));
    assert!(e.contains("damaged"), "{e}");
    assert_eq!(text(f), "{\"name\":\"Ana\",\"peers\":[{\"id\"");
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_crew_approval_history_and_usage_consent() {
    let a = side("Owner").await;
    let b = side("Guest").await;
    let (aid, bid) = pair(&a, &b).await;
    a.host.lines.lock().unwrap().push(line("user", "before sharing"));
    let chat = ChatRef { id: "codex:test".into(), session_id: "test".into(), ..Default::default() };
    let share = a.crew.share_chat(chat, "Shared chat", std::slice::from_ref(&bid), false).await.unwrap();
    a.host.lines.lock().unwrap().push(line("assistant", "after sharing"));
    let view = b.crew.remote_chat(&aid, &share, 0).await.unwrap();
    assert_eq!(view["total"], 1);
    assert_eq!(view["lines"][0]["text"], "after sharing");
    assert!(a.crew.set_auto(&share, &bid, true).is_err());
    assert_eq!(b.crew.remote_suggest(&aid, &share, "check this").await.unwrap()["state"], "waiting");
    assert!(a.host.sent.lock().unwrap().is_empty());
    let suggestion = a.crew.suggestions()[0].id.clone();
    a.crew.decide(&suggestion, true, None).await.unwrap();
    assert_eq!(a.host.sent.lock().unwrap().len(), 1);
    a.crew.set_share_usage(&bid, true).unwrap();
    assert!(!b.crew.friends_numbers(true).await[0].shared);
    a.crew.set_share_codex_usage(&bid, true).unwrap();
    let result = b.crew.friends_numbers(true).await;
    assert_eq!(result[0].usage, Some(serde_json::json!({"input":75,"output":25})));
    a.crew.set_codex_sharing(&bid,true,true).unwrap();
    assert_eq!(b.crew.friends_numbers(true).await[0].usage,Some(serde_json::json!({"input":75,"output":25,"models":{"gpt-5":[75,25]}})));
    a.crew.set_share_codex_usage(&bid, false).unwrap();
    assert!(!a.crew.peer(&bid).unwrap().share_codex_models);
    assert!(!b.crew.friends_numbers(true).await[0].shared);
    assert!(a.crew.peers()[0].share_usage);
}
