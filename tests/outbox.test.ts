import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { UNCONFIRMED_TEXTS, isUnconfirmed, nextToSend, releases, resumes, retryOne, settleOutbox } from "../src/lib/outbox.ts";

const out = (key: number, state: string, text = `m${key}`, seen = 0) => ({ key, state, text, seen, error: state === "failed" || state === "unconfirmed" ? "why" : undefined });

test("the unconfirmed texts are the ones the Rust side sends", () => {
  const rs = readFileSync(new URL("../src-tauri/src/chats.rs", import.meta.url), "utf8");
  const texts = [...rs.matchAll(/const (?:CODEX_UNCONFIRMED|TYPED_NOT_TAKEN|STARTED_NO_ID|CONTINUED_NO_ID|CONTINUED_NOT_LISTED): &str = "([^"]+)";/g)].map((m) => m[1]);
  assert.deepEqual([...UNCONFIRMED_TEXTS].sort(), texts.sort());
  assert.ok(isUnconfirmed("Started, but couldn't read its id: garbled"));
  assert.ok(!isUnconfirmed("The session wasn't ready within 90 seconds."));
});

test("a message that did arrive loses its label, even when nothing confirmed it in time", () => {
  const box = [out(1, "unconfirmed"), out(2, "sent"), out(3, "queued")];
  assert.deepEqual(settleOutbox(box, () => 1), []);
  assert.deepEqual(settleOutbox(box, () => 0).map((x) => x.key), [1, 2, 3], "not in the transcript yet");
});

test("messages that never went stay, and each copy clears one message", () => {
  const box = [out(1, "sent", "same"), out(2, "sent", "same"), out(3, "failed", "same"), out(4, "waiting", "same")];
  assert.deepEqual(settleOutbox(box, () => 1).map((x) => x.key), [2, 3, 4]);
  // The copy that cleared the first one doesn't clear the second at the next reading.
  assert.deepEqual(settleOutbox(settleOutbox(box, () => 1), () => 1).map((x) => x.key), [2, 3, 4]);
  assert.deepEqual(settleOutbox(settleOutbox(box, () => 1), () => 2).map((x) => x.key), [3, 4]);
});

test("nothing is typed behind an unconfirmed message until it is settled", () => {
  const box = [out(1, "unconfirmed"), out(2, "waiting")];
  assert.equal(nextToSend(box), undefined);
  const after = settleOutbox(box, (t) => (t === "m1" ? 1 : 0));
  assert.ok(releases(box, after));
  assert.equal(nextToSend(after)?.key, 2);
});

test("retry sends one failed message, never an unconfirmed one", () => {
  const box = [out(1, "unconfirmed"), out(2, "failed"), out(3, "failed")];
  assert.deepEqual(retryOne(box, 2).map((x) => x.state), ["unconfirmed", "waiting", "failed"]);
  assert.deepEqual(retryOne(box, 1), box);
});

test("a waiting message behind a failed one stays until you act", () => {
  assert.ok(!resumes([out(1, "failed"), out(2, "waiting")]));
  assert.ok(resumes([out(1, "sent"), out(2, "waiting"), out(3, "failed")]));
  assert.ok(!releases([out(1, "unconfirmed"), out(2, "failed"), out(3, "waiting")], [out(2, "failed"), out(3, "waiting")]));
});

test("steer messages pass an explicit next-turn queue without changing the latter's order", () => {
  const queue = [{...out(1,"waiting"),idleOnly:true}, {...out(2,"waiting"),idleOnly:true}];
  assert.equal(nextToSend([...queue,out(3,"waiting")])?.key, 3);
  assert.equal(nextToSend(queue)?.key, 1);
  assert.equal(nextToSend([...queue,out(3,"unconfirmed")]), undefined);
  assert.ok(isUnconfirmed("Codex delivery was not confirmed. Check the conversation before sending again."));
});
