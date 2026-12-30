import { test } from "node:test";
import assert from "node:assert/strict";
import { chatReading, replyKey, speechQueue, type SpeechSource } from "../src/lib/speechCore.ts";

const settle = () => new Promise((r) => setImmediate(r));
const chat = (id: string): SpeechSource => ({ label: id, chat: { id, session_id: `${id}-session` } });

/** A voice that plays nothing: each line stays "playing" until `end()`. Lines are split on "|". */
function rig() {
  const said: string[] = [];
  const calls: string[] = [];
  const errors: unknown[] = [];
  let finish: (() => void) | null = null;
  const q = speechQueue<string>({
    script: (t) => t.split("|").filter(Boolean).map((text) => ({ text, pause: 0 })),
    synth: async (line) => {
      if (line === "broken") throw new Error("no voice");
      return line;
    },
    play: (line) => {
      said.push(line);
      let end = () => {};
      const done = new Promise<void>((r) => (end = r));
      finish = end;
      return { done, pause: () => calls.push(`pause ${line}`), resume: () => calls.push(`resume ${line}`), stop: () => (calls.push(`stop ${line}`), end()) };
    },
    wait: async () => {},
    ahead: 2,
    failed: (e) => errors.push(e),
  });
  const end = async () => {
    finish?.();
    await settle();
  };
  return { q, said, calls, errors, end };
}

test("a reply that finishes while another is read waits, then is read by itself", async () => {
  const { q, said, calls, end } = rig();
  q.say("a", "a1|a2", chat("a"), "next");
  await settle();
  q.say("b", "b1", chat("b"), "next");
  q.say("c", "c1", chat("c"), "next");
  await settle();
  assert.deepEqual(said, ["a1"], "the first keeps talking");
  assert.deepEqual(q.get().queue.map((w) => w.key), ["b", "c"]);
  await end();
  await end();
  await end();
  assert.deepEqual(said, ["a1", "a2", "b1", "c1"]);
  assert.deepEqual(calls, [], "nothing was cut off");
  await end();
  assert.deepEqual(q.get(), { key: null, loading: false, paused: false, source: null, queue: [] });
});

test("the same reply is never queued twice", async () => {
  const { q } = rig();
  q.say("a", "a1", null, "next");
  q.say("a", "a1", null, "next");
  q.say("b", "b1", null, "next");
  q.say("b", "b1", null, "next");
  assert.deepEqual(q.get().queue.map((w) => w.key), ["b"]);
});

test("a play button goes first, and the reply it cut in on carries on where it was", async () => {
  const { q, said, end } = rig();
  q.say("a", "a1|a2|a3", null, "next");
  await settle();
  q.say("b", "b1", null, "next");
  await end(); // a2 is playing
  q.say("c", "c1", null, "now");
  await settle();
  assert.equal(q.get().key, "c");
  assert.deepEqual(q.get().queue.map((w) => w.key), ["a", "b"]);
  await end();
  await end();
  await end();
  assert.deepEqual(said, ["a1", "a2", "c1", "a2", "a3", "b1"], "the sentence it was in is read again whole");
});

test("a play button on a waiting reply reads it now; pressed on the one being read it stops it", async () => {
  const { q, said } = rig();
  q.say("a", "a1", null, "next");
  q.say("b", "b1", null, "next");
  await settle();
  q.say("b", "b1", null, "now");
  await settle();
  assert.equal(q.get().key, "b");
  q.say("b", "b1", null, "now");
  await settle();
  assert.equal(q.get().key, "a", "on to the next");
  assert.deepEqual(q.get().queue, []);
  assert.deepEqual(said, ["a1", "b1", "a1"]);
});

test("pause holds the voice mid-sentence and resume carries on, also with replies arriving", async () => {
  const { q, said, calls, end } = rig();
  q.say("a", "a1|a2", null, "next");
  await settle();
  q.pause();
  assert.equal(q.get().paused, true);
  q.say("b", "b1", null, "next");
  await settle();
  assert.deepEqual(said, ["a1"], "a new reply does not start over a pause");
  q.resume();
  assert.deepEqual(calls, ["pause a1", "resume a1"]);
  await end();
  assert.deepEqual(said, ["a1", "a2"]);
});

test("pause while the first line is still being made holds it until resume", async () => {
  const { q, said } = rig();
  q.say("a", "a1", null, "next");
  q.pause();
  await settle();
  assert.deepEqual(said, []);
  q.resume();
  await settle();
  assert.deepEqual(said, ["a1"]);
});

test("skipping a paused reply starts the next one unpaused; stop ends everything", async () => {
  const { q, said, end } = rig();
  q.say("a", "a1", null, "next");
  q.say("b", "b1", null, "next");
  q.say("c", "c1", null, "next");
  await settle();
  q.pause();
  q.skip();
  await settle();
  assert.deepEqual([q.get().key, q.get().paused], ["b", false]);
  q.stop();
  await end();
  assert.deepEqual(q.get().queue, []);
  assert.equal(q.get().key, null);
  assert.deepEqual(said, ["a1", "b1"]);
  q.say("d", "d1", null, "next");
  await settle();
  assert.deepEqual(said, ["a1", "b1", "d1"], "it still works afterwards");
});

test("one waiting reply can be dropped, or all of them", async () => {
  const { q, said, end } = rig();
  for (const k of ["a", "b", "c", "d"]) q.say(k, `${k}1`, null, "next");
  await settle();
  q.drop("b");
  assert.deepEqual(q.get().queue.map((w) => w.key), ["c", "d"]);
  q.clear();
  await end();
  assert.deepEqual(said, ["a1"]);
});

test("a reply that can't be read says so and the next one still plays", async () => {
  const { q, said, errors } = rig();
  q.say("a", "broken", null, "next");
  q.say("b", async () => { throw new Error("no brief"); }, null, "next");
  q.say("c", "", null, "next");
  q.say("d", "d1", null, "next");
  await settle();
  await settle();
  assert.equal(errors.length, 2);
  assert.deepEqual(said, ["d1"]);
});

test("a brief that is still being made keeps its place", async () => {
  const { q, said, end } = rig();
  let give = (_: string) => {};
  q.say("a", () => new Promise<string>((r) => (give = r)), null, "next");
  q.say("b", "b1", null, "next");
  await settle();
  assert.deepEqual([q.get().key, q.get().loading], ["a", true]);
  give("a1");
  await settle();
  await end();
  assert.deepEqual(said, ["a1", "b1"]);
});

test("a chat knows whether it is being read, held or waiting", async () => {
  const { q } = rig();
  q.say("x", "x1", chat("a"), "next");
  q.say("y", "y1", chat("b"), "next");
  q.say("z", "z1", chat("c"), "next");
  assert.equal(chatReading(q.get(), { id: "a" }), "loading");
  await settle();
  assert.equal(chatReading(q.get(), { id: "a" }), "playing");
  assert.equal(chatReading(q.get(), { id: "job9", session_id: "a-session" }), "playing", "found by its session too");
  assert.equal(chatReading(q.get(), { id: "c" }), 2);
  assert.equal(chatReading(q.get(), { id: "other", session_id: "" }), null);
  q.pause();
  assert.equal(chatReading(q.get(), { id: "a" }), "paused");
});

test("a listener hears every change until it leaves", async () => {
  const { q } = rig();
  let heard = 0;
  const off = q.on(() => heard++);
  q.say("a", "a1", null, "next");
  assert.equal(heard, 1);
  await settle();
  assert.equal(heard, 2, "its first line plays");
  off();
  q.stop();
  assert.equal(heard, 2);
});

test("a reply keeps its key when the chat grows and its place in the list moves", () => {
  // The chat view shows the newest 400 messages, tool steps included, so a reply sits at a
  // different place after every new step; the key must not move with it.
  const at = "2026-12-20T10:00:00.000Z";
  assert.equal(replyKey("c1", at, 57), replyKey("c1", at, 41));
  assert.notEqual(replyKey("c1", at, 57), replyKey("c2", at, 57));
  assert.notEqual(replyKey("c1", at, 57), replyKey("c1", "2026-12-20T10:00:05.000Z", 57));
  // No timestamp: fall back to the place.
  assert.equal(replyKey("c1", "", 3), "chat:c1:#3");
});

test("writing to a chat again drops its replies that have not started, and nothing else", async () => {
  const { q, said, end } = rig();
  q.say("inbox:1", "one", chat("a"), "next");
  await settle();
  q.say("inbox:2", "two", chat("a"), "next");
  q.say("inbox:3", "three", chat("b"), "next");
  q.say("chat:a:9", "pressed", chat("a"), "next");
  q.movedOn("a-session");
  assert.equal(q.get().key, "inbox:1", "what is speaking plays on");
  assert.deepEqual(q.get().queue.map((w) => w.key), ["inbox:3", "chat:a:9"]);
  await end();
  await end();
  assert.deepEqual(said, ["one", "three", "pressed"]);
});

test("a reply still being prepared is dropped when you write to its chat again", async () => {
  const { q, said } = rig();
  let ready = (_: string) => {};
  q.say("inbox:1", () => new Promise<string>((r) => (ready = r)), chat("a"), "next");
  q.say("inbox:2", "two", chat("b"), "next");
  q.movedOn("a");
  ready("old news");
  await settle();
  assert.deepEqual(said, ["two"]);
});

test("a reply you pressed play on is never dropped as old news", async () => {
  const { q, said } = rig();
  let ready = (_: string) => {};
  q.say("inbox:1", () => new Promise<string>((r) => (ready = r)), chat("a"), "now");
  q.movedOn("a");
  ready("pressed");
  await settle();
  assert.deepEqual(said, ["pressed"]);
});
