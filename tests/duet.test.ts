import { test } from "node:test";
import assert from "node:assert/strict";
import { MAX_LOG, accountFor, cleanSettings, duetId, duetMessage, mark, needsDefault, parseDuet, parseLog, pullMessage, type DuetSettings } from "../src/lib/duetCore.ts";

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

test("the log survives bad storage and keeps only the newest entries", () => {
  assert.deepEqual(parseLog(null), {});
  assert.deepEqual(parseLog("not json"), {});
  let log = mark({}, "a", { sent: 1 });
  log = mark(log, "a", { pulled: 2, account: "w" });
  assert.deepEqual(log.a, { sent: 1, pulled: 2, account: "w" });
  for (let i = 0; i < MAX_LOG + 5; i++) log = mark(log, `k${i}`, { sent: 10 + i });
  assert.equal(Object.keys(log).length, MAX_LOG);
  assert.equal(log.a, undefined);
});
