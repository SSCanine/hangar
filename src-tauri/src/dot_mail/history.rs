//! Read-only discovery. The browser can pick a thread, never a recipient or reply subject.
use super::*;

const INVALID: &str = "This conversation is no longer eligible. Check it in Gmail.";
#[derive(Serialize)]
pub(super) struct Choice {
    pub remote: String,
    title: String,
    count: usize,
    at: u64,
    revision: String,
}

fn allowed_title(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 300 && !s.chars().any(|c| {
        c.is_control()
            || matches!(c, '\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200b}'..='\u{200f}')
    })
}

pub(super) fn wire_title(s: &str) -> Result<String> {
    if !allowed_title(s) {
        return Err(INVALID.into());
    }
    if s.is_ascii() {
        return Ok(s.to_owned());
    }
    let mut rest = s;
    let mut pieces = Vec::new();
    while !rest.is_empty() {
        let mut i = rest.len().min(42);
        while !rest.is_char_boundary(i) {
            i -= 1;
        }
        pieces.push(format!("=?UTF-8?B?{}?=", STANDARD.encode(&rest[..i])));
        rest = &rest[i..];
    }
    Ok(pieces.join("\r\n "))
}
pub(super) fn label(m: &Value, key: &str) -> bool {
    m["labelIds"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|id| id == key))
}
pub(super) fn sent(m: &Value, v: &Mailbox) -> bool {
    label(m, "SENT")
        && mailbox(header(m, "From").unwrap_or(""), &v.owner)
        && mailbox(header(m, "To").unwrap_or(""), &v.dot)
        && m["payload"]["headers"].as_array().is_some_and(|headers| {
            headers.iter().all(|h| {
                h["name"].as_str().is_some_and(|n| {
                    !["Cc", "Bcc", "Resent-From", "Resent-To", "List-Id"]
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(n))
                })
            })
        })
}
pub(super) fn matches_title(mut s: &str, original: &str) -> bool {
    loop {
        if s == original {
            return true;
        }
        if !s.get(..3).is_some_and(|x| x.eq_ignore_ascii_case("re:")) {
            return false;
        }
        s = s[3..].trim_start();
    }
}
fn inspect(v: &Mailbox, remote: &str, data: &Value) -> Option<Choice> {
    if v.threads.iter().any(|t| t.remote == remote) {
        return None;
    }
    validate(v, remote, data)
}
fn validate(v: &Mailbox, remote: &str, data: &Value) -> Option<Choice> {
    if !safe_id(remote) || data["id"] != remote {
        return None;
    }
    let messages = data["messages"].as_array()?;
    let first = messages.first()?;
    let title = header(first, "Subject")?;
    if !sent(first, v) || !allowed_title(title) || messages.len() > 300 {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    let mut at = 0;
    let mut sum = Sha256::new();
    sum.update(title.as_bytes());
    for m in messages {
        let id = m["id"].as_str()?;
        if !safe_id(id)
            || !seen.insert(id)
            || m["threadId"] != remote
            || ["TRASH", "SPAM", "DRAFT"].iter().any(|x| label(m, x))
            || !(sent(m, v) || trusted(m, &v.dot, &v.owner))
            || !matches_title(header(m, "Subject")?, title)
        {
            return None;
        }
        at = at.max(m["internalDate"].as_str()?.parse::<u64>().ok()?);
        sum.update([0]);
        sum.update(id.as_bytes());
    }
    Some(Choice {
        remote: remote.into(),
        title: title.into(),
        count: messages.len(),
        at,
        revision: URL_SAFE_NO_PAD.encode(sum.finalize()),
    })
}

async fn get_thread(c: &Client, token: &str, remote: &str, format: &str) -> Result<Value> {
    if !safe_id(remote) {
        return Err(INVALID.into());
    }
    data(
        c.get(format!("{API}/threads/{remote}"))
            .query(&[("format", format)])
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| NET)?,
    )
    .await
}
fn reply_parent(v: &Mailbox, t: &Thread, data: &Value, expected: &str) -> Result<Value> {
    let row = validate(v, &t.remote, data).ok_or(INVALID)?;
    let messages = data["messages"].as_array().ok_or(INVALID)?;
    // The final local item is the pending request. All earlier items must still agree.
    let newest = messages
        .iter()
        .max_by_key(|m| {
            m["internalDate"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
        })
        .ok_or(INVALID)?;
    if Some(&row.title) != t.original_subject.as_ref()
        || newest["id"] != expected
        || messages.len() + 1 != t.messages.len()
        || !messages.iter().all(|m| {
            t.messages[..messages.len()]
                .iter()
                .any(|old| m["id"] == old.id)
        })
    {
        return Err(
            "Conversation changed. Refresh and read the latest message before replying.".into(),
        );
    }
    Ok(newest.clone())
}
pub(super) async fn reply(
    c: &Client,
    token: &str,
    v: &Mailbox,
    t: &Thread,
    expected: &str,
) -> Result<Value> {
    let data = get_thread(c, token, &t.remote, "metadata").await?;
    reply_parent(v, t, &data, expected)
}

pub(super) async fn check_owner(c: &Client, token: &str, v: &Mailbox) -> Result<()> {
    addresses(&v.dot, &v.owner)?;
    let profile = data(
        c.get(format!("{API}/profile"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| NET)?,
    )
    .await?;
    if !field(&profile, "emailAddress")?.eq_ignore_ascii_case(&v.owner) {
        return Err("Account changed. Reconnect the original mailbox.".into());
    }
    Ok(())
}
pub(super) async fn discover(c: &Client, token: &str, v: &mut Mailbox, page: String) -> Result<()> {
    let query = format!("in:sent to:{}", v.dot);
    let mut request = c
        .get(format!("{API}/threads"))
        .query(&[("q", query.as_str()), ("maxResults", "15")]);
    if !page.is_empty() {
        if page.len() > 2048 {
            return Err(INVALID.into());
        }
        request = request.query(&[("pageToken", page)]);
    }
    let list = data(request.bearer_auth(token).send().await.map_err(|_| NET)?).await?;
    for item in list["threads"].as_array().into_iter().flatten() {
        let remote = field(item, "id")?;
        if v.threads.iter().any(|t| t.remote == remote) {
            continue;
        }
        let meta = get_thread(c, token, &remote, "metadata").await?;
        if let Some(choice) = inspect(v, &remote, &meta) {
            v.choices.push(choice);
        }
    }
    v.next_page = list["nextPageToken"].as_str().map(str::to_owned);
    Ok(())
}
fn selected(v: &Mailbox, remote: &str, data: &Value, revision: &str) -> Result<Thread> {
    let row = inspect(v, remote, data).ok_or(INVALID)?;
    if row.revision != revision {
        return Err("This thread changed. Refresh the list and choose it again.".into());
    }
    let mut t = Thread {
        id: random()?,
        title: row.title.clone(),
        original_subject: Some(row.title),
        remote: remote.into(),
        ..Default::default()
    };
    for m in data["messages"].as_array().ok_or(INVALID)? {
        let mine = sent(m, v);
        let body = plain(&m["payload"], 0)
            .unwrap_or_else(|| "No readable plain text. See Gmail for this message.".into());
        t.messages.push(Message {
            id: field(m, "id")?,
            at: field(m, "internalDate")?.parse().map_err(|_| INVALID)?,
            body,
            mine,
            uncertain: false,
        });
    }
    t.messages.sort_by_key(|m| m.at);
    t.unread = t.messages.last().is_some_and(|m| !m.mine);
    Ok(t)
}
pub(super) async fn import(
    c: &Client,
    token: &str,
    v: &mut Mailbox,
    remote: String,
    revision: String,
) -> Result<()> {
    let metadata = get_thread(c, token, &remote, "metadata").await?;
    if !inspect(v, &remote, &metadata).is_some_and(|r| r.revision == revision) {
        return Err(INVALID.into());
    }
    let data = get_thread(c, token, &remote, "full").await?;
    let thread = selected(v, &remote, &data, &revision)?;
    v.threads.push(thread);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> (Mailbox, Value) {
        let v = Mailbox {
            dot: "assistant@example.org".into(),
            owner: "owner@example.com".into(),
            ..Default::default()
        };
        let mut sent = json!({"threadId":"remote","id":"one","labelIds":["SENT"],"internalDate":"10","payload":{"mimeType":"text/plain","headers":[
            {"name":"Subject","value":"Public research"},{"name":"From","value":v.owner},{"name":"To","value":v.dot}],
            "body":{"data":URL_SAFE_NO_PAD.encode("hello")}}});
        let mut reply = sent.clone();
        reply["id"] = json!("two");
        reply["internalDate"] = json!("20");
        reply["labelIds"] = json!(["INBOX"]);
        reply["payload"]["headers"] = json!([
            {"name":"Subject","value":"Re: Public research"},{"name":"From","value":v.dot},{"name":"To","value":v.owner},
            {"name":"Authentication-Results","value":"mx.google.com; dmarc=pass header.from=dotmail.com"}]);
        sent["payload"]["body"]["data"] = json!(URL_SAFE_NO_PAD.encode("question"));
        (v, json!({"id":"remote","messages":[sent,reply]}))
    }
    #[test]
    fn history_roundtrip_and_repeat_sync() {
        let (mut v, x) = example();
        let choice = inspect(&v, "remote", &x).unwrap();
        assert!(selected(&v, "remote", &x, "wrong").is_err());
        let t = selected(&v, "remote", &x, &choice.revision).unwrap();
        assert_eq!(t.messages.len(), 2);
        assert_eq!(t.messages[0].body, "question");
        assert!(t.messages[0].mine && !t.messages[1].mine && t.unread && t.origin.is_none());
        v.threads.push(t);
        assert!(inspect(&v, "remote", &x).is_none());
        assert!(!ingest(&mut v, &x["messages"][1]));
        let mut later = x["messages"][1].clone();
        later["id"] = json!("three");
        assert!(ingest(&mut v, &later));
        let mut follow = x["messages"][0].clone();
        follow["id"] = json!("four");
        follow["internalDate"] = json!("50");
        assert!(ingest(&mut v, &follow));
        assert!(v.threads[0].messages.last().unwrap().mine);
        let raw = wire_subject(
            &v.owner,
            &format!("sample{DOT_SUFFIX}"),
            "random",
            "follow up",
            Some("<test@example.org>"),
            v.threads[0].original_subject.as_deref(),
        )
        .unwrap();
        let text = String::from_utf8(URL_SAFE_NO_PAD.decode(raw).unwrap()).unwrap();
        assert!(
            text.contains("Subject: Public research\r\n")
                && text.contains("In-Reply-To: <test@example.org>")
        );
    }
    #[test]
    fn imported_replies_require_current_verified_history() {
        let (mut v, mut x) = example();
        let row = inspect(&v, "remote", &x).unwrap();
        let t = selected(&v, "remote", &x, &row.revision).unwrap();
        let id = t.id.clone();
        v.threads.push(t);
        pending(&mut v, &id, "hello", "two", "test-request-0001").unwrap();
        assert!(reply_parent(&v, &v.threads[0], &x, "two").is_ok());
        assert!(reply_parent(&v, &v.threads[0], &x, "one").is_err());
        let mut later = x["messages"][1].clone();
        later["id"] = json!("three");
        later["internalDate"] = json!("25");
        x["messages"].as_array_mut().unwrap().push(later);
        assert!(reply_parent(&v, &v.threads[0], &x, "two").is_err());
        x["messages"][1]["payload"]["headers"][1]["value"] = json!("unrelated@example.org");
        assert!(validate(&v, "remote", &x).is_none());
    }
    #[test]
    fn reject_wrong_account_mixed_or_changed_threads() {
        let (v, x) = example();
        for (pointer, value) in [
            ("/messages/0/labelIds", json!([])),
            ("/messages/1/labelIds", json!(["SPAM"])),
            (
                "/messages/0/payload/headers/1/value",
                json!("other@example.org"),
            ),
            (
                "/messages/0/payload/headers/2/value",
                json!("other@example.org"),
            ),
            ("/messages/1/payload/headers/0/value", json!("different")),
            (
                "/messages/1/payload/headers/3/value",
                json!("mx.google.com; dmarc=fail header.from=dotmail.com"),
            ),
            ("/messages/1/threadId", json!("unknown")),
            ("/messages/1/id", json!("one")),
        ] {
            let mut bad = x.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(inspect(&v, "remote", &bad).is_none(), "{pointer}");
        }
        for i in 0..2 {
            let mut bad = x.clone();
            bad["messages"][i]["payload"]["headers"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name":"Cc","value":"other@example.org"}));
            assert!(inspect(&v, "remote", &bad).is_none());
        }
        assert!(wire_title("Hi\r\nBcc: other@example.org").is_err());
        assert!(wire_title("Résumé").unwrap().is_ascii());
    }
}
