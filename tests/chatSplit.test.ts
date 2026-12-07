import assert from "node:assert/strict";
import { test } from "node:test";
import { LAYOUTS, parseSplit, placement, sideCount } from "../src/lib/chatSplit.ts";

test("a saved split reads back; anything broken falls back to one pane", () => {
  const s = parseSplit(JSON.stringify({ layout: 4, panes: [{ kind: "chat", id: "abc" }, { kind: "notes" }, { kind: "crew", peer: "p", share: "s", owner: "Riley", title: "Shaders" }] }));
  assert.equal(s.layout, 4);
  assert.deepEqual(s.panes[0], { kind: "chat", id: "abc" });
  assert.equal(s.panes[2].kind, "crew");
  assert.deepEqual(parseSplit("not json"), { layout: 1, panes: [{ kind: "empty" }, { kind: "empty" }, { kind: "empty" }] });
  const odd = parseSplit(JSON.stringify({ layout: 3, panes: [{ kind: "chat" }, { kind: "bogus" }] }));
  assert.equal(odd.layout, 1);
  assert.deepEqual(odd.panes, [{ kind: "empty" }, { kind: "empty" }, { kind: "empty" }]);
  assert.deepEqual([sideCount(1), sideCount(2), sideCount("1+2"), sideCount("2+1"), sideCount(4)], [0, 1, 2, 2, 3]);
  assert.equal(parseSplit(JSON.stringify({ layout: "2+1" })).layout, "2+1");
});

test("every layout places exactly as many side panes as it shows", () => {
  for (const l of LAYOUTS) assert.equal(placement(l).panes.length, sideCount(l), String(l));
  // 2 & 1: the tall pane is the second side pane, on the right, both rows.
  assert.match(placement("2+1").panes[1], /col-start-2.*row-span-2/);
  assert.match(placement("1+2").main, /row-span-2/);
});
