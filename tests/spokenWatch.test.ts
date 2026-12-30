import { test } from "node:test";
import assert from "node:assert/strict";
import { spokenWatch } from "../src/lib/spokenWatch.ts";

const never = async () => false;
/** The check, for a reply that came after these messages. */
const after = (...said: string[]) => async (s: string) => said.includes(s);

test("what you say to a quiet chat gets its next reply, once", async () => {
  const w = spokenWatch(1000);
  w.said("a", null, 0);
  w.said("", null, 0);
  assert.equal(w.waiting("a", 10), true);
  assert.equal(await w.take("b", 10, never), false);
  assert.equal(await w.take("a", 10, never), true);
  assert.equal(await w.take("a", 20, never), false);
  w.said("a", null, 0);
  assert.equal(await w.take("a", 1001, never), false, "too late");
});

test("two messages in line behind a running turn each get their own answer", async () => {
  const w = spokenWatch(1000);
  w.said("a", "first", 0);
  w.said("a", "second", 1);
  assert.equal(await w.take("a", 10, after()), false, "the reply to the turn before them");
  assert.equal(await w.take("a", 20, after("first")), true);
  assert.equal(await w.take("a", 30, after("first", "second")), true);
  assert.equal(await w.take("a", 40, after("first", "second")), false);
});

test("one reply to both is read once, and one that never seems to come is not waited for forever", async () => {
  const w = spokenWatch(1000);
  w.said("a", "first", 0);
  w.said("a", "second", 1);
  assert.equal(await w.take("a", 10, after("first", "second")), true);
  assert.equal(w.waiting("a", 10), false);
  w.said("a", "lost", 0);
  const heard = [];
  for (let i = 0; i < 7; i++) heard.push(await w.take("a", 10, never));
  assert.deepEqual(heard, [false, false, false, false, false, true, false]);
});

test("words said while a reply is being checked are kept", async () => {
  const w = spokenWatch(1000);
  w.said("a", "first", 0);
  const read = await w.take("a", 10, async () => (w.said("a", "second", 5), true));
  assert.equal(read, true);
  assert.equal(w.waiting("a", 10), true);
});
