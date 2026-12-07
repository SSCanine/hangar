import assert from "node:assert/strict";
import { test } from "node:test";
import { parseSplit, sideCount } from "../src/lib/chatSplit.ts";

test("a saved split reads back; anything broken falls back to one pane", () => {
  const s = parseSplit(JSON.stringify({ layout: 4, panes: [{ kind: "chat", id: "abc" }, { kind: "notes" }, { kind: "crew", peer: "p", share: "s", owner: "Riley", title: "Shaders" }] }));
  assert.equal(s.layout, 4);
  assert.deepEqual(s.panes[0], { kind: "chat", id: "abc" });
  assert.equal(s.panes[2].kind, "crew");
  assert.deepEqual(parseSplit("not json"), { layout: 1, panes: [{ kind: "empty" }, { kind: "empty" }, { kind: "empty" }] });
  const odd = parseSplit(JSON.stringify({ layout: 3, panes: [{ kind: "chat" }, { kind: "bogus" }] }));
  assert.equal(odd.layout, 1);
  assert.deepEqual(odd.panes, [{ kind: "empty" }, { kind: "empty" }, { kind: "empty" }]);
  assert.deepEqual([sideCount(1), sideCount(2), sideCount(4)], [0, 1, 3]);
});
