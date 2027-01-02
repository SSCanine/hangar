//! "Tell garden planner to ..." and "to garden planner: ...": a spoken message that names its chat.
//!
//! Strict on purpose, because a message in the wrong chat is worse than one that stays where it always
//! went. Everything here answers None unless the sentence can hardly be meant another way:
//! - It starts with "tell" or "to", then the whole name of a chat.
//! - After "tell <name>" comes a pause or a word that begins a message ("to", "that", "we", ...), so
//!   "tell shop visitors we moved" is not for the chat "Shop".
//! - After "to <name>" comes a colon. A comma isn't enough: "To fix the cart, ..." is how people talk.
//! - "the" counts only together with "chat": "tell the login page to ..." is about a login page,
//!   "tell the login page chat to ..." is for a chat.
//! - Exactly one chat fits, and no other chat's name is close to it.

/// What was found: which of the names, and the message without the address.
#[derive(Debug, PartialEq)]
pub struct Hit {
    pub index: usize,
    pub message: String,
}

/// A name longer than this many spoken words isn't looked for.
const MAX_WORDS: usize = 10;

/// People and things one tells something without meaning a chat.
const NOT_NAMES: &[&str] = &[
    "anybody", "anyone", "chat", "claude", "codex", "customers", "everybody", "everyone", "friends", "hangar", "her", "him", "it", "me", "members",
    "mom", "dad", "myself", "nobody", "others", "people", "readers", "somebody", "someone", "them", "themselves", "this", "that", "these", "those",
    "us", "user", "users", "visitors", "you", "yourself",
];

/// "To summarize: ..." is a sentence, also when a chat is called "Summarize".
const AFTER_TO: &[&str] = &[
    "add", "answer", "ask", "be", "begin", "build", "change", "check", "clarify", "clean", "close", "compare", "conclude", "confirm", "continue",
    "create", "debug", "delete", "deploy", "do", "explain", "find", "finish", "fix", "get", "give", "go", "have", "help", "improve", "install", "keep",
    "make", "move", "open", "plan", "play", "put", "read", "recap", "remove", "rename", "repeat", "review", "run", "say", "see", "send", "set", "show",
    "sort", "start", "stop", "sum", "summarize", "summarise", "switch", "take", "talk", "test", "try", "turn", "update", "use", "wrap", "write",
];

/// Words that begin what is said to someone, straight after their name.
const BEGINS: &[&str] = &[
    "i", "i'm", "i've", "i'll", "i'd", "we", "we're", "we've", "we'll", "we'd", "it", "it's", "it'll", "he", "he's", "she", "she's", "they", "they're",
    "they've", "there", "there's", "you", "you're", "please", "about",
];

struct Word<'a> {
    raw: &'a str,
    at: usize,
    /// Letters and digits only, lower case. Empty for a lone dash.
    key: String,
    /// A pause follows it.
    pause: bool,
    colon: bool,
}

/// The way names are compared: "Shop-Coupons 2" and "shop coupons two" are the same.
fn key(word: &str) -> String {
    let k: String = word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    match k.as_str() {
        "" if word == "&" => "and".into(),
        "zero" => "0".into(),
        "one" => "1".into(),
        "two" => "2".into(),
        "three" => "3".into(),
        "four" => "4".into(),
        "five" => "5".into(),
        "six" => "6".into(),
        "seven" => "7".into(),
        "eight" => "8".into(),
        "nine" => "9".into(),
        "ten" => "10".into(),
        _ => k,
    }
}

fn words(text: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut from = 0;
    for raw in text.split_whitespace() {
        let at = from + text[from..].find(raw).unwrap_or(0);
        from = at + raw.len();
        let tail = raw.trim_end_matches(['"', '\'', '\u{201d}', '\u{2019}', ')']);
        let key = key(raw);
        let lone = key.is_empty();
        out.push(Word { raw, at, pause: lone || tail.ends_with([',', ':', ';', '.', '!', '?', '\u{2026}', '\u{2014}', '\u{2013}']), colon: tail.ends_with(':'), key });
    }
    out
}

/// A name as it is compared, without the "the" it may start with, and how many words it has.
fn name_key(name: &str) -> (String, usize) {
    let mut w: Vec<String> = name.split_whitespace().map(key).filter(|k| !k.is_empty()).collect();
    if w.len() > 1 && w[0] == "the" {
        w.remove(0);
    }
    (w.concat(), w.len())
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// How many letters have to change to make one the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (corner + usize::from(x != *y)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// Whether a message may start with a name at all, so the chats are only looked up when it can matter.
pub fn starts(text: &str) -> bool {
    let w = words(text);
    w.len() > 2 && matches!(w[0].key.as_str(), "tell" | "to") && !w[0].pause
}

/// The one chat `text` is addressed to, and the message for it. `names` are all current chats, also
/// those that can't take a message: two that are alike make it unclear either way.
pub fn find(text: &str, names: &[String]) -> Option<Hit> {
    if !starts(text) {
        return None;
    }
    let w = words(text);
    let to = w[0].key == "to";
    let the = w[1].key == "the";
    let first = if the { 2 } else { 1 };
    let keys: Vec<(String, usize)> = names.iter().map(|n| name_key(n)).collect();
    let mut found: Option<Hit> = None;
    let mut said = String::new();
    for end in first..w.len().min(first + MAX_WORDS) {
        said.push_str(&w[end].key);
        let message = (!w[end].key.is_empty()).then(|| message(text, &w, to, the, first, end)).flatten();
        if let Some(message) = message {
            let fits = |k: &str| k == said || (k.chars().count() >= 8 && said.chars().count() >= 8 && k.chars().next() == said.chars().next() && digits(k) == digits(&said) && distance(k, &said) == 1);
            for (index, (k, _)) in keys.iter().enumerate().filter(|(_, (k, _))| fits(k)) {
                if k.chars().count() < 3 || NOT_NAMES.contains(&k.as_str()) {
                    continue;
                }
                // Another chat that sounds like it, or the same one found with another ending.
                if found.as_ref().is_some_and(|f| f.index != index) || keys.iter().enumerate().any(|(i, (o, _))| i != index && close(o, k, &w, end)) {
                    return None;
                }
                found.get_or_insert(Hit { index, message: message.clone() });
            }
        }
        // A name is said in one go.
        if w[end].pause {
            break;
        }
    }
    found
}

/// Whether the name `other` could have been meant where `k` was heard.
fn close(other: &str, k: &str, w: &[Word], end: usize) -> bool {
    let near = if k.chars().count() >= 8 { 2 } else { 1 };
    // "Garden planner" and "Garden planner 2": "two" and "to" sound the same.
    let two = *other == format!("{k}2") && w.get(end + 1).is_some_and(|n| matches!(n.key.as_str(), "to" | "too" | "2"));
    two || (digits(other) == digits(k) && distance(other, k) <= near)
}

/// The message after a name that ends at word `end`, when what follows shows that it was an address.
fn message(text: &str, w: &[Word], to: bool, the: bool, first: usize, end: usize) -> Option<String> {
    let mut i = end;
    let chat = !w[i].pause && w.get(i + 1).is_some_and(|n| n.key == "chat");
    if chat {
        i += 1;
    }
    let (mut pause, mut colon) = (w[i].pause, w[i].colon);
    i += 1;
    // Said out loud, or a dash on its own.
    while let Some(n) = w.get(i).filter(|n| n.key.is_empty() || (!pause && n.key == "colon")) {
        (pause, colon) = (true, colon || n.key == "colon" || n.colon);
        i += 1;
    }
    if the && !chat {
        return None;
    }
    if to {
        let clear = if chat { pause } else { colon && !AFTER_TO.contains(&w[first].key.as_str()) };
        if !clear {
            return None;
        }
        return rest(text, w, i, "");
    }
    let next = w.get(i)?;
    let after = w.len() - i - 1;
    match next.key.as_str() {
        "not" if w.get(i + 1).is_some_and(|n| n.key == "to") && !next.pause => rest(text, w, i + 2, "Do not "),
        "to" if !next.pause => rest(text, w, i + 1, ""),
        "that" if after >= 2 && !next.pause && !pause => rest(text, w, i + 1, ""),
        _ if pause => rest(text, w, i, ""),
        _ => {
            let plain = next.raw.to_lowercase().replace('\u{2019}', "'");
            let plain = plain.trim_end_matches([',', '.', ':', ';', '!', '?']);
            (BEGINS.contains(&plain) && after >= 1).then(|| rest(text, w, i, "")).flatten()
        }
    }
}

/// Everything from word `i` on, as a sentence of its own.
fn rest(text: &str, w: &[Word], i: usize, before: &str) -> Option<String> {
    let text = text[w.get(i)?.at..].trim();
    if !text.chars().any(char::is_alphanumeric) {
        return None;
    }
    if !before.is_empty() {
        return Some(format!("{before}{text}"));
    }
    let mut c = text.chars();
    let head = c.next()?;
    Some(head.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHATS: &[&str] = &["Garden planner", "Atlas", "shop-coupons", "Login page", "The reading list", "Phase 2", "Website", "Fix checkout", "Summarize", "Mia's recipes"];

    fn names(of: &[&str]) -> Vec<String> {
        of.iter().map(|n| n.to_string()).collect()
    }

    fn among(text: &str, chats: &[&str]) -> Option<(String, String)> {
        find(text, &names(chats)).map(|h| (chats[h.index].to_string(), h.message))
    }

    #[track_caller]
    fn goes(text: &str, chat: &str, message: &str) {
        assert_eq!(among(text, CHATS), Some((chat.to_string(), message.to_string())), "{text}");
    }

    #[test]
    fn tell_a_chat_something() {
        goes("Tell garden planner to add a watering day.", "Garden planner", "Add a watering day.");
        goes("tell Garden Planner, add a watering day", "Garden planner", "Add a watering day");
        goes("Tell Garden Planner. Add a watering day.", "Garden planner", "Add a watering day.");
        goes("Tell garden planner: use metric units", "Garden planner", "Use metric units");
        goes("Tell garden planner \u{2014} use metric units", "Garden planner", "Use metric units");
        goes("Tell garden planner that the frost is over", "Garden planner", "The frost is over");
        goes("Tell garden planner we need two more beds", "Garden planner", "We need two more beds");
        goes("Tell garden planner I\u{2019}m happy with the plan.", "Garden planner", "I\u{2019}m happy with the plan.");
        goes("Tell garden planner about the late frost", "Garden planner", "About the late frost");
        goes("Tell Atlas to run the tests again", "Atlas", "Run the tests again");
        goes("Tell Atlas chat to run the tests again", "Atlas", "Run the tests again");
        goes("Tell Atlas to tell me when it is done", "Atlas", "Tell me when it is done");
    }

    #[test]
    fn not_to_stays_a_no() {
        goes("Tell Atlas not to delete the old files", "Atlas", "Do not delete the old files");
    }

    #[test]
    fn to_a_chat_with_a_colon() {
        goes("To garden planner: add a watering day", "Garden planner", "Add a watering day");
        goes("to garden planner colon add a watering day", "Garden planner", "Add a watering day");
        goes("To Atlas: to be safe, run the tests", "Atlas", "To be safe, run the tests");
        goes("To the garden planner chat, add a watering day", "Garden planner", "Add a watering day");
        goes("To the fix checkout chat: try it with two items", "Fix checkout", "Try it with two items");
    }

    #[test]
    fn names_are_heard_in_many_spellings() {
        goes("Tell shop coupons to round up", "shop-coupons", "Round up");
        goes("Tell ShopCoupons to round up", "shop-coupons", "Round up");
        goes("Tell phase two to start", "Phase 2", "Start");
        goes("Tell phase 2, start with the docs", "Phase 2", "Start with the docs");
        goes("Tell Mias recipes to add a soup", "Mia's recipes", "Add a soup");
        goes("Tell the reading list chat to drop the last one", "The reading list", "Drop the last one");
        goes("Tell reading list to drop the last one", "The reading list", "Drop the last one");
        // One letter off in a long name.
        goes("Tell garden planer to add a bench", "Garden planner", "Add a bench");
    }

    #[test]
    fn ordinary_sentences_are_not_addresses() {
        for t in [
            "Tell me what changed in the garden planner",
            "Tell me to stop when the garden planner is done",
            "Tell us more about Atlas",
            "Tell the user to log in again",
            "Tell users that the website is down",
            "Tell everyone we moved",
            "Tell it to try again",
            "Tell them, please",
            "Tell Claude to keep it short",
            "Tell website visitors that we moved",
            "Tell website owners to check their links",
            "Tell the website to load faster",
            "Tell the login page to remember the email",
            "Tell the login page, it should remember the email",
            "Tell garden planner users to update",
            "Tell garden planner stories to the kids",
            "Tell a story about Atlas",
            "Tell Atlas",
            "Tell Atlas.",
            "Tell Atlas to",
            "Tell Atlas apart from the other one",
            "Tell Atlases to run",
            "Tell my garden planner to add a day",
            "Tell a garden planner to check the beds",
            "To garden planner add a watering day",
            "To garden planner, add a watering day",
            "To fix checkout, look at the totals first",
            "To fix checkout: look at the totals first",
            "To summarize: it works",
            "To summarize, it works",
            "To the website, add a footer",
            "To the website: add a footer",
            "To the garden planner chat I added nothing",
            "To do: buy soil",
            "To be clear, Atlas is fine",
            "To me it looks fine",
            "To Atlas",
            "To Atlas:",
            "Today Atlas: run the tests",
            "Telling Atlas to stop is hard",
            "Can you tell Atlas to stop",
            "Please tell Atlas to stop",
            "Okay, tell Atlas to stop",
            "Don't tell Atlas to stop",
            "Garden planner: add a watering day",
            "Atlas, run the tests",
            "Add a watering day to garden planner: Tuesday",
            "Tell, garden planner, add a day",
            "Tell garden. Planner to add a day",
            "Tell phase one to start",
            "Tell phase to start",
            "tell",
            "to",
            "",
            "...",
        ] {
            assert_eq!(among(t, CHATS), None, "{t}");
        }
    }

    #[test]
    fn two_chats_that_are_alike_get_nothing() {
        for (text, chats) in [
            ("Tell Atlas to start", &["Atlas", "Atlas"][..]),
            ("Tell Atlas to start", &["Atlas", "atlas!"]),
            ("Tell Atlas to start", &["Atlas", "Atlast"]),
            ("Tell shop coupons to start", &["Shop coupons", "Shop coupon"]),
            ("Tell shop coupon to start", &["Shop coupons", "Shop coupony"]),
            // "Two" or "to"?
            ("Tell garden planner to add a day", &["Garden planner", "Garden planner 2"]),
            ("Tell garden planner to to add a day", &["Garden planner", "Garden planner 2"]),
            // Both read as an address.
            ("Tell family chat to start", &["Family", "Family chat"]),
            ("Tell garden to do to start", &["Garden", "Garden to do"]),
            // Only part of a name.
            ("Tell garden planner to start", &["Garden planner spring", "Garden planner autumn"]),
        ] {
            assert_eq!(among(text, chats), None, "{text} {chats:?}");
        }
        // Different enough, or only the number differs and it was said.
        assert_eq!(among("Tell garden planner two to start", &["Garden planner", "Garden planner 2"]).unwrap().0, "Garden planner 2");
        assert_eq!(among("Tell garden planner, start", &["Garden planner", "Garden planner 2"]).unwrap().0, "Garden planner");
        assert_eq!(among("Tell phase one to start", &["Phase 1", "Phase 2"]).unwrap().0, "Phase 1");
        assert_eq!(among("Tell garden planner to start", &["Garden", "Garden planner"]).unwrap().0, "Garden planner");
    }

    #[test]
    fn names_that_are_no_names_are_never_found() {
        for n in ["me", "Claude", "user", "AI", "", "!!", "the", "it"] {
            for t in [format!("Tell {n} to start now"), format!("To {n}: start now"), format!("Tell {n}, start now")] {
                assert_eq!(among(&t, &[n]), None, "{t}");
            }
        }
        // Other writing systems neither match by accident nor break anything.
        assert_eq!(among("Tell café müller to start", &["Café Müller"]).unwrap().1, "Start");
        assert_eq!(among("Tell \u{5ead} to start", &["\u{5ead}\u{5712}"]), None);
    }
}
