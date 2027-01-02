import { test } from "node:test";
import assert from "node:assert/strict";
import { sentenceFeed } from "../src/lib/liveSpeech.ts";
import { liveText, speechQueue, type Clip } from "../src/lib/speechCore.ts";

/** Feeds a reply the way a model writes it, a few letters at a time. */
function spoken(reply: string, step = 3): string[][] {
  const next = sentenceFeed();
  const out: string[][] = [];
  for (let n = step; n < reply.length + step; n += step) out.push(next(reply.slice(0, n)).map((l) => l.text));
  out.push(next(reply, true).map((l) => l.text));
  return out.filter((x) => x.length);
}

test("each sentence is handed over as soon as it is complete, and only once", () => {
  for (const step of [1, 3, 7, 500]) {
    assert.deepEqual(spoken("Water it in the morning. The soil stays damp longer! Shall I go on?", step).flat().join(" "),
      "Water it in the morning. The soil stays damp longer! Shall I go on?");
  }
  assert.equal(spoken("Water it in the morning. The soil stays damp longer! Shall I go on?").length, 3);
  const next = sentenceFeed();
  assert.deepEqual(next("Water it in the morn"), []);
  assert.deepEqual(next("Water it in the morning. The").map((l) => l.text), ["Water it in the morning."]);
});

test("a full stop inside a number, a name or a list mark ends nothing", () => {
  assert.deepEqual(spoken("It is 3.5 meters. Ask Dr. Reed about it."), [["It is 3.5 meters."], ["Ask Dr. Reed about it."]]);
  const list = spoken("1. Dig a hole\n2. Plant it\n").flat();
  assert.equal(list.length, 2);
  assert.match(list[0], /Dig a hole/);
});

test("thinking and code are not read aloud", () => {
  assert.deepEqual(spoken("<think>They want a short one. Fine.</think>Yes, it does."), [["Yes, it does."]]);
  const said = spoken("Try this.\n```js\nlet a = 1. Then b.\n```\nThat prints one.").flat();
  assert.deepEqual(said, ["Try this.", "That prints one."]);
});

const tick = () => new Promise((r) => setTimeout(r, 1));

/** A queue that writes down what it makes and plays; a line plays until `next()`. */
function desk() {
  const made: string[] = [], played: string[] = [];
  let finish = () => {};
  const q = speechQueue<string>({
    script: (text) => [{ text, pause: 0 }],
    synth: async (line) => (made.push(line), line),
    play: (line): Clip => {
      played.push(line);
      const done = new Promise<void>((r) => (finish = r));
      return { done, pause() {}, resume() {}, stop: () => finish() };
    },
    wait: async () => {},
    ahead: 2,
    failed: (e) => { throw e; },
  });
  return { q, made, played, next: async () => (finish(), await tick()) };
}
const line = (text: string) => ({ text, pause: 0 });

test("a reply that is still being written is read as it comes", async () => {
  const d = desk();
  const live = liveText();
  d.q.say("a", live, null, "next");
  await tick();
  assert.equal(d.q.get().loading, true);
  live.add([line("one")]);
  await tick();
  assert.deepEqual([d.played, d.q.get().loading], [["one"], false]);
  // The next one is made while the first plays, so there is no gap.
  live.add([line("two")]);
  await tick();
  assert.deepEqual([d.made, d.played], [["one", "two"], ["one"]]);
  await d.next();
  assert.deepEqual(d.played, ["one", "two"]);
  // It has caught up with the writing: it waits, and is not over.
  await d.next();
  assert.equal(d.q.get().key, "a");
  live.end();
  await tick();
  assert.equal(d.q.get().key, null);
});

test("stopping it is final, whatever is still written, and the next reply is read", async () => {
  const d = desk();
  const live = liveText();
  d.q.say("a", live, null, "next");
  live.add([line("one"), line("two")]);
  await tick();
  d.q.skip();
  live.add([line("three")]);
  live.end();
  d.q.say("b", "another", null, "next");
  await tick();
  assert.deepEqual(d.played, ["one", "another"]);
});

test("one that was cut in on carries on where it was", async () => {
  const d = desk();
  const live = liveText();
  d.q.say("a", live, null, "next");
  live.add([line("one"), line("two")]);
  await tick();
  await d.next();
  d.q.say("b", "pressed", null, "now");
  await tick();
  live.add([line("three")]);
  live.end();
  await d.next();
  await d.next();
  await d.next();
  assert.deepEqual(d.played, ["one", "two", "pressed", "two", "three"]);
  assert.equal(d.q.get().key, null);
});
