import assert from "node:assert/strict";
import { test } from "node:test";
import { LAYOUTS, applyDrop, edgeAt, normalize, parseSplit, sideCount, slotCount, slots, snapFrac, swap, visible, type Item } from "../src/lib/chatSplit.ts";

test("a saved split reads back; anything broken falls back to one pane", () => {
  const s = parseSplit(JSON.stringify({ layout: 4, panes: [{ kind: "chat", id: "abc" }, { kind: "notes" }, { kind: "crew", peer: "p", share: "s", owner: "Riley", title: "Shaders" }], order: [1, -1, 0, 2], cols: 0.3, rows: 9 }));
  assert.equal(s.layout, 4);
  assert.deepEqual(s.panes[0], { kind: "chat", id: "abc" });
  assert.equal(s.panes[2].kind, "crew");
  assert.deepEqual(s.order, [1, -1, 0, 2]);
  assert.equal(s.cols, 0.3);
  assert.equal(s.rows, 0.8, "sizes are kept between a fifth and four fifths");
  const bad = parseSplit("not json");
  assert.equal(bad.layout, 1);
  assert.deepEqual(bad.order, [-1, 0, 1, 2]);
  const odd = parseSplit(JSON.stringify({ layout: 3, panes: [{ kind: "chat" }, { kind: "bogus" }], order: [0, 0, 1, 2] }));
  assert.equal(odd.layout, 1);
  assert.deepEqual(odd.panes, [{ kind: "empty" }, { kind: "empty" }, { kind: "empty" }]);
  assert.deepEqual(odd.order, [-1, 0, 1, 2]);
  // Split views saved before panes could move still read (no order, no sizes).
  assert.deepEqual(parseSplit(JSON.stringify({ layout: "2+1", panes: [] })).order, [-1, 0, 1, 2]);
});

test("every layout has a slot for each pane it shows", () => {
  assert.deepEqual(LAYOUTS.map(sideCount), [0, 1, 2, 2, 3]);
  for (const l of LAYOUTS) assert.equal(slots(l).length, slotCount(l), String(l));
});

test("the main pane never ends up hidden", () => {
  // Main was in the 4th slot; going down to two panes brings it back into view.
  const o = normalize([0, 1, 2, -1], 2);
  assert.deepEqual(visible({ layout: 2, order: o }), [0, -1]);
  assert.deepEqual(normalize([-1, 0, 1, 2], 4), [-1, 0, 1, 2]);
});

test("dropping a pane on another swaps them", () => {
  assert.deepEqual(swap([-1, 0, 1, 2], -1, 1), [1, 0, -1, 2]);
  assert.deepEqual(applyDrop({ layout: 4, order: [-1, 0, 1, 2] }, 2, { kind: "swap", with: 0 }), { layout: 4, order: [-1, 2, 1, 0] });
});

test("with three panes, the left or right edge makes a pane the tall one on that side", () => {
  const s = { layout: "1+2" as const, order: [-1, 0, 1, 2] as Item[] };
  assert.deepEqual(applyDrop(s, 1, { kind: "edge", side: "left" }), { layout: "1+2", order: [1, -1, 0, 2] });
  assert.deepEqual(applyDrop(s, 0, { kind: "edge", side: "right" }), { layout: "2+1", order: [-1, 1, 0, 2] });
  // Not on screen, or not a three-pane layout: nothing changes.
  assert.deepEqual(applyDrop(s, 2, { kind: "edge", side: "left" }), s);
  assert.deepEqual(applyDrop({ layout: 4, order: [-1, 0, 1, 2] }, 0, { kind: "edge", side: "left" }).layout, 4);
});

test("edge zones exist only with three panes; dividers snap to thirds and half", () => {
  assert.equal(edgeAt("1+2", 0.02, 1000), "left");
  assert.equal(edgeAt("2+1", 0.98, 1000), "right");
  assert.equal(edgeAt("2+1", 0.5, 1000), null);
  assert.equal(edgeAt(4, 0.01, 1000), null);
  assert.equal(snapFrac(0.52), 0.5);
  assert.equal(snapFrac(0.35), 1 / 3);
  assert.equal(snapFrac(0.42), 0.42);
  assert.equal(snapFrac(0.05), 0.2);
});
