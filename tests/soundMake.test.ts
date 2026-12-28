// Run: npm test (Node's own test runner; Node 22.18+ runs .ts files directly).
import { test } from "node:test";
import assert from "node:assert/strict";
import { RATE, renderSound, SOUND_KINDS, toBase64, wavFile } from "../src/lib/soundMake.ts";

test("every kind of sound is audible, never too loud, and starts and ends silent", () => {
  for (const k of SOUND_KINDS) {
    for (const r of [() => 0, () => 0.5, () => 0.999, Math.random]) {
      const s = renderSound(k.make(r));
      const top = s.reduce((a, x) => Math.max(a, Math.abs(x)), 0);
      assert.ok(Math.abs(top - 0.8) < 1e-4, `${k.id} peaks at ${top}`);
      assert.ok(Math.abs(s[0]) < 0.01 && Math.abs(s[s.length - 1]) < 0.01, `${k.id} has no click`);
      assert.ok(s.length > 0.02 * RATE && s.length < 1.5 * RATE, k.id);
    }
  }
});

test("the file is a WAV that says how long it is", () => {
  const b = wavFile(new Float32Array([0, 1, -1, 2]));
  const v = new DataView(b.buffer);
  assert.equal(b.length, 52);
  assert.equal(String.fromCharCode(...b.subarray(0, 4)), "RIFF");
  assert.equal(v.getUint32(40, true), 8);
  assert.deepEqual([0, 1, 2, 3].map((i) => v.getInt16(44 + i * 2, true)), [0, 32767, -32767, 32767]);
  assert.deepEqual([...Buffer.from(toBase64(b), "base64")], [...b]);
});
