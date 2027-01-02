import { test } from "node:test";
import assert from "node:assert/strict";
import type { SearchChat } from "../src/lib/chatSearchCore.ts";
import { accountFor, boardCards, cardsIn, changed, cleanSettings, duetBlocks, duetId, duetMessage, facts, matching, needsDefault, parseDuet, parseLog, pullMessage, stageOf, type DuetSettings } from "../src/lib/duetCore.ts";

const WORK = { label: "Work", email: "work@example.com" };
const HOME = { label: "Home", email: "home@example.com" };
const two: DuetSettings = { enabled: true, accounts: [WORK, HOME], default: "home@example.com" };

test("a duet block reads its title, why, account and prompt", () => {
  const t = parseDuet("title: Ask the school\nwhy: email + waiting\naccount: Work\n\nWrite to the office.\nSecond line.\n");
  assert.ok(t);
  assert.equal(t.title, "Ask the school");
  assert.equal(t.why, "email + waiting");
  assert.equal(t.account, "Work");
  assert.equal(t.prompt, "Write to the office.\nSecond line.");
});

test("no header: the title comes from the first line; empty blocks are ignored", () => {
  const t = parseDuet("## Compare three laptops\nDetails.");
  assert.equal(t?.title, "Compare three laptops");
  assert.equal(t?.account, "");
  assert.equal(parseDuet("title: only a title\n\n   "), null);
});

test("the id is stable for the same prompt and differs for another", () => {
  assert.equal(duetId("abc"), duetId("abc"));
  assert.notEqual(duetId("abc"), duetId("abd"));
  assert.match(duetId("x"), /^[0-9a-z]{6}$/);
});

test("the card's account: the one it names, else the default, else the only one", () => {
  assert.equal(accountFor(parseDuet("account: work\nx")!, two), WORK);
  assert.equal(accountFor(parseDuet("account: work@example.com\nx")!, two), WORK);
  assert.equal(accountFor(parseDuet("x")!, two), HOME);
  assert.equal(accountFor(parseDuet("account: nobody\nx")!, two), HOME);
  assert.equal(accountFor(parseDuet("x")!, { enabled: true, accounts: [WORK], default: "" }), WORK);
  assert.equal(accountFor(parseDuet("x")!, { enabled: true, accounts: [WORK, HOME], default: "" }), null);
});

test("two or more accounts with none picked asks for a default", () => {
  assert.equal(needsDefault({ ...two, default: "" }), true);
  assert.equal(needsDefault(two), false);
  assert.equal(needsDefault({ enabled: true, accounts: [WORK], default: "" }), false);
});

test("the copied message never sends, names the account, and matches the pull message's tag", () => {
  const t = parseDuet("title: Test\nDo the thing.")!;
  const tag = `[Duet ${t.id}]`;
  const m = duetMessage(t, WORK);
  assert.ok(m.startsWith("Do the thing."));
  assert.ok(m.includes("Never send email"));
  assert.ok(m.includes("Use only my Google account work@example.com (Work)"));
  assert.ok(m.includes(`"${tag} Test"`));
  assert.ok(m.includes("unsent Gmail draft in work@example.com"));
  assert.ok(!duetMessage(t, null).includes("Use only my Google account"));
  assert.ok(pullMessage(t, WORK).includes(tag));
  assert.ok(pullMessage(t, WORK).includes("work@example.com"));
  assert.ok(pullMessage(t, null).includes("Gmail drafts"));
});

test("settings are cleaned: blanks and repeats dropped, default kept only when it is listed", () => {
  const s = cleanSettings({ enabled: true, accounts: [{ label: " ", email: " a@example.com " }, { email: "A@example.com" }, { label: "B", email: "" }, { label: "C", email: "c@example.com" }], default: "zzz" });
  assert.deepEqual(s.accounts, [{ label: "a@example.com", email: "a@example.com" }, { label: "C", email: "c@example.com" }]);
  assert.equal(s.default, "");
  assert.equal(cleanSettings({ accounts: [{ email: "solo@example.com" }] }).default, "solo@example.com");
  assert.equal(cleanSettings(null).enabled, false);
});

test("the log survives bad storage, and what was found never replaces what is known", () => {
  assert.deepEqual(parseLog(null), {});
  assert.deepEqual(parseLog("not json"), {});
  const log = changed({ a: { sent: 1 } }, { a: { pulled: 2, account: "w" } });
  assert.deepEqual(log.a, { sent: 1, pulled: 2, account: "w" });
  assert.deepEqual(changed(log, { a: { pulled: null } }).a, { sent: 1, account: "w" });
  assert.deepEqual(changed(log, { a: { sent: 9, title: "T" }, b: { at: 3 } }, true), { a: { sent: 1, pulled: 2, account: "w", title: "T" }, b: { at: 3 } });
});

test("cards are read out of a message, examples inside other code blocks are not", () => {
  const text = "One:\n```duet\ntitle: A\nDo a.\n```\nHow it looks:\n````markdown\n```duet\nexample\n```\n````\n~~~duet\nDo b.\n~~~\n```duet\nnever closed";
  assert.deepEqual(duetBlocks(text), ["title: A\nDo a.", "Do b."]);
});

test("the board lists every card once, keeps cards whose chat is gone, and filters", () => {
  const chat = (session_id: string, title: string, snippet: string): SearchChat => ({
    key: session_id, session_id, title, cwd: "D:\\Work", engine: "claude", place: "open", last_at: "", total: 1, hits: [{ n: 1, role: "assistant", at: "2026-01-02T10:00:00Z", snippet }],
  });
  const card = "```duet\ntitle: Trains\nwhy: many sites\nCompare trains.\n```";
  const found = cardsIn([chat("new", "resumed", card), chat("old", "first", card)]);
  const id = duetId("Compare trains.");
  const log = changed({ [id]: { sent: 5 }, gone11: { sent: 1, pulled: 2, title: "Hotels", chat: "trip" } }, facts(found), true);
  const cards = boardCards(log, found);
  assert.deepEqual(cards.map((c) => [c.id, c.state.title, c.from?.chat.title, stageOf(c.state)]), [[id, "Trains", "resumed", "sent"], ["gone11", "Hotels", undefined, "pulled"]]);
  assert.deepEqual(matching(cards, "many TRAINS").map((c) => c.id), [id]);
  assert.deepEqual(matching(cards, "trip").map((c) => c.id), ["gone11"]);
  assert.equal(stageOf({ sent: 1, pulled: 2, done: 3 }), "done");
  assert.equal(stageOf(undefined), "ready");
});
