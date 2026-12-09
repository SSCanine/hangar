import assert from "node:assert/strict";
import { test } from "node:test";
import { HeldKeys, InputQueue, clock, fitRect, lasted, parseFrame, sendableKey, toFraction, wheelUnits } from "../src/lib/assistCore.ts";

test("their screen fits the viewer without stretching", () => {
  // A wide screen in a tall box: full width, centered vertically.
  assert.deepEqual(fitRect(800, 800, 1600, 900), { x: 0, y: 175, w: 800, h: 450 });
  // A tall box the other way: full height, centered across.
  assert.deepEqual(fitRect(1000, 450, 1600, 900), { x: 100, y: 0, w: 800, h: 450 });
  assert.deepEqual(fitRect(0, 450, 1600, 900), { x: 0, y: 0, w: 0, h: 0 });
});

test("a pointer over the picture becomes fractions of their screen", () => {
  const r = { left: 100, top: 50, width: 800, height: 450 };
  assert.deepEqual(toFraction(100, 50, r), { x: 0, y: 0 });
  assert.deepEqual(toFraction(900, 500, r), { x: 1, y: 1 });
  assert.deepEqual(toFraction(500, 275, r), { x: 0.5, y: 0.5 });
  // Off the picture is held at its edge.
  assert.deepEqual(toFraction(0, 9999, r), { x: 0, y: 1 });
  assert.equal(toFraction(1, 1, { left: 0, top: 0, width: 0, height: 10 }), null);
});

test("the wheel turns into Windows notches the right way round", () => {
  assert.equal(wheelUnits(100, 0), -120, "scrolling down in the browser is a negative Windows delta");
  assert.equal(wheelUnits(-100, 0), 120);
  assert.equal(wheelUnits(3, 1), -120, "three lines is one notch");
  assert.equal(wheelUnits(1e6, 0), -1200, "clamped");
});

test("only keys that exist on a keyboard are sent", () => {
  assert.ok(sendableKey("KeyA"));
  assert.ok(sendableKey("ArrowLeft"));
  assert.ok(!sendableKey(""));
  assert.ok(!sendableKey("Unidentified"));
  assert.ok(!sendableKey("LaunchMail"));
  assert.ok(!sendableKey("MediaPlayPause"));
});

test("mouse moves collapse, clicks and keys keep their order", () => {
  const q = new InputQueue();
  q.push({ t: "move", x: 0.1, y: 0.1 });
  q.push({ t: "move", x: 0.2, y: 0.2 });
  q.push({ t: "down", x: 0.2, y: 0.2, b: 0 });
  q.push({ t: "move", x: 0.3, y: 0.3 });
  q.push({ t: "move", x: 0.4, y: 0.4 });
  q.push({ t: "key_down", code: "KeyA" });
  assert.deepEqual(q.take(), [
    { t: "move", x: 0.2, y: 0.2 },
    { t: "down", x: 0.2, y: 0.2, b: 0 },
    { t: "move", x: 0.4, y: 0.4 },
    { t: "key_down", code: "KeyA" },
  ]);
  assert.equal(q.size, 0);
  for (let i = 0; i < 1000; i++) q.push({ t: "key_down", code: "KeyB" });
  assert.equal(q.size, 400, "a stalled link doesn't grow the queue forever");
  assert.equal(q.take(150).length, 150);
});

test("held keys are let go when the viewer loses focus", () => {
  const h = new HeldKeys();
  h.down("ShiftLeft");
  h.down("KeyA");
  assert.ok(h.up("KeyA"));
  assert.ok(!h.up("KeyA"));
  assert.deepEqual(h.releaseAll(), [{ t: "key_up", code: "ShiftLeft" }]);
  assert.deepEqual(h.releaseAll(), []);
});

test("frame bytes read back, and 'nothing new' is null", () => {
  const head = new TextEncoder().encode(JSON.stringify({ seq: 7, w: 1600, h: 900 }));
  const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 1, 2]);
  const buf = new Uint8Array(4 + head.length + jpeg.length);
  new DataView(buf.buffer).setUint32(0, head.length, false);
  buf.set(head, 4);
  buf.set(jpeg, 4 + head.length);
  const f = parseFrame(buf.buffer);
  assert.ok(f);
  assert.equal(f.seq, 7);
  assert.equal(f.w, 1600);
  assert.deepEqual([...f.jpeg], [...jpeg]);
  assert.equal(parseFrame(new ArrayBuffer(4)), null);
  assert.equal(parseFrame(new ArrayBuffer(2)), null);
  const bad = new Uint8Array(8);
  new DataView(bad.buffer).setUint32(0, 999, false);
  assert.equal(parseFrame(bad.buffer), null, "a header longer than the bytes is rejected");
});

test("time left and session length read plainly", () => {
  assert.equal(clock(15 * 60e3), "15:00");
  assert.equal(clock(65_001), "1:06");
  assert.equal(clock(-5), "0:00");
  assert.equal(lasted(45_000), "45 s");
  assert.equal(lasted(7 * 60e3 + 10e3), "7 min");
});
