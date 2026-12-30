import { test } from "node:test";
import assert from "node:assert/strict";
import { detector, newReplies, stamp, wav } from "./voiceAudio.ts";

const sample = (level: number) => new Float32Array(320).fill(level);
test("speech starts once, keeps the lead-in and closes on a pause", () => {
  const listen = detector();
  let starts = 0;
  for (let i = 0; i < 120; i++) {
    const frame = listen(sample(i < 15 ? 0 : 0.09), false);
    if (frame.start) starts++;
    assert.equal(!!frame.final, false);
  }
  for (let i = 0; i < 37; i++) assert.ok(!listen(sample(0), false).final);
  const end = listen(sample(0), false);
  assert.equal(starts, 1);
  assert.ok(end.final && end.audio);
  assert.equal(end.audio.length, 154);
  assert.equal(end.audio[0][0], 0);
  assert.ok(!listen(sample(0), false).final);
});

test("soft playback leakage and brief taps do not open the mic", () => {
  const listen = detector();
  for (let i = 0; i < 50; i++) assert.ok(!listen(sample(i < 4 ? 0.1 : 0.018), true).start);
  assert.ok(Array.from({ length: 10 }, () => listen(sample(0.1), true)).some(f => f.start));
});

test("mono WAV has a matching size and clipped samples", () => {
  const bytes = Buffer.from(wav([new Float32Array([-2, 0, 2])], 16000), "base64");
  assert.equal(bytes.toString("ascii", 0, 4), "RIFF");
  assert.equal(bytes.readUInt32LE(4), bytes.length - 8);
  assert.equal(bytes.readUInt32LE(24), 16000);
  assert.equal(bytes.readUInt32LE(40), 6);
  assert.equal(bytes.readInt16LE(44), -32767);
  assert.equal(bytes.readInt16LE(48), 32767);
});

test("only new assistant text plays and a replaced transcript never replays", () => {
  const user = { role: "user", text: "hello", at: "1" };
  const next = { role: "assistant", text: "hi", at: "2" };
  const chat = [user, { ...user, role: "tool" }, next];
  assert.deepEqual(newReplies(chat, stamp(user)), [next]);
  assert.deepEqual(newReplies(chat, stamp(next)), []);
  assert.deepEqual(newReplies(chat, "missing"), []);
});
