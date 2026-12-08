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
}

impl Host for FakeHost {
    fn chat_read(&self, _chat: &ChatRef) -> Result<Vec<ChatLine>> {
        Ok(self.lines.lock().unwrap().clone())
    }
    fn chat_send(&self, chat: &ChatRef, text: &str) -> Result<ChatRef> {
        self.sent.lock().unwrap().push(text.to_string());
        self.lines.lock().unwrap().push(ChatLine { role: "user".into(), text: text.into(), at: String::new() });
        Ok(chat.clone())
    }
    fn chat_prompts_off(&self, _chat: &ChatRef) -> bool {
        *self.prompts_off.lock().unwrap()
    }
    fn usage(&self) -> Option<serde_json::Value> {
        self.usage.lock().unwrap().clone()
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

#[tokio::test]
async fn a_guest_can_leave_a_shared_chat() {
    let a = side("Ana").await;
    let b = side("Ben").await;
    let (ida, idb) = pair(&a, &b).await;
    let chat = ChatRef { id: "c1".into(), session_id: "s1".into(), cwd: String::new(), name: "Fix".into() };
    let share = a.crew.share_chat(chat, "Fix", &[idb.clone()], true).await.unwrap();
    b.crew.remote_suggest(&ida, &share, "try this").await.unwrap();
    assert_eq!(b.crew.remote_shares(&ida).await.unwrap()["shares"].as_array().unwrap().len(), 1);

    b.crew.leave(&ida, &share).await.unwrap();
    // Gone from their list and closed to them; their waiting message is dropped; the share stays mine.
    assert!(b.crew.remote_shares(&ida).await.unwrap()["shares"].as_array().unwrap().is_empty());
    assert!(b.crew.remote_chat(&ida, &share, 0).await.is_err());
    assert!(a.crew.suggestions().iter().all(|g| g.peer != idb));
    assert!(a.crew.shares().iter().any(|s| s.id == share && s.members.is_empty()));
    // Leaving twice, or a share that isn't theirs, is an error.
    assert!(b.crew.leave(&ida, &share).await.is_err());
}
