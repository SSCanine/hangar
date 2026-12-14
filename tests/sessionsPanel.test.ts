import { test } from "node:test";
import assert from "node:assert/strict";
import { ago, keyAction, mockPanelSessions, PANEL_KEYS, rowState, rowWhen } from "../src/lib/sessionsPanel.ts";

const NOW = 1_800_000_000_000;
const sec = NOW / 1000;

test("times read as a person would say them", () => {
  assert.equal(ago(0, NOW), "");
  assert.equal(ago(sec - 10, NOW), "just now");
  assert.equal(ago(sec - 120, NOW), "2 min ago");
  assert.equal(ago(sec - 3 * 3600, NOW), "3 h ago");
  assert.equal(ago(sec - 2 * 86400, NOW), "2 d ago");
  // A clock a little ahead never shows a negative time.
  assert.equal(ago(sec + 500, NOW), "just now");
});

test("a row says working, needs you or done", () => {
  assert.deepEqual(rowState({ kind: "done", running: true, status: "busy" }), { text: "working", cls: "busy" });
  assert.deepEqual(rowState({ kind: "waiting", running: true, status: "idle" }), { text: "needs you", cls: "warn" });
  assert.deepEqual(rowState({ kind: "done", running: true, status: "waiting" }), { text: "needs you", cls: "warn" });
  assert.deepEqual(rowState({ kind: "working", running: false, status: "" }), { text: "working", cls: "busy" });
  assert.deepEqual(rowState({ kind: "done", running: false, status: "" }), { text: "done", cls: "on" });
});

test("a row shows its last reply, or your last message when it has not replied", () => {
  assert.equal(rowWhen({ at: sec - 120, you_at: sec - 60 }, NOW), "replied 2 min ago");
  assert.equal(rowWhen({ at: 0, you_at: sec - 60 }, NOW), "you wrote 1 min ago");
  assert.equal(rowWhen({ at: 0, you_at: 0 }, NOW), "");
});

test("digits pick and R reads only before you start typing", () => {
  const empty = { typed: "", count: 3, sel: 0 };
  assert.deepEqual(keyAction({ key: "2" }, empty), { do: "pick", index: 1 });
  assert.deepEqual(keyAction({ key: "r" }, empty), { do: "read" });
  assert.deepEqual(keyAction({ key: "R" }, empty), { do: "read" });
  // No row 7: the digit is just text.
  assert.deepEqual(keyAction({ key: "7" }, empty), { do: "type" });
  const typing = { typed: "fix ", count: 3, sel: 0 };
  assert.deepEqual(keyAction({ key: "2" }, typing), { do: "type" });
  assert.deepEqual(keyAction({ key: "r" }, typing), { do: "type" });
  // Ctrl+R and friends are never taken.
  assert.deepEqual(keyAction({ key: "r", ctrlKey: true }, empty), { do: "type" });
  assert.deepEqual(keyAction({ key: "1", altKey: true }, empty), { do: "type" });
});

test("arrows wrap around, Enter sends, Esc closes", () => {
  assert.deepEqual(keyAction({ key: "ArrowDown" }, { typed: "", count: 3, sel: 2 }), { do: "pick", index: 0 });
  assert.deepEqual(keyAction({ key: "ArrowUp" }, { typed: "x", count: 3, sel: 0 }), { do: "pick", index: 2 });
  assert.deepEqual(keyAction({ key: "ArrowDown" }, { typed: "", count: 0, sel: 0 }), { do: "type" });
  assert.deepEqual(keyAction({ key: "Enter" }, { typed: "hi", count: 3, sel: 1 }), { do: "send" });
  assert.deepEqual(keyAction({ key: "Escape" }, { typed: "hi", count: 3, sel: 1 }), { do: "close" });
});

test("the panel is off unless a key is picked, and the preview rows are made up", () => {
  assert.equal(PANEL_KEYS[0], "");
  assert.equal(new Set(PANEL_KEYS).size, PANEL_KEYS.length);
  const rows = mockPanelSessions(NOW);
  assert.ok(rows.length >= 3 && rows.length <= 9);
  assert.deepEqual(rows.map((r) => rowState(r).text), ["done", "working", "needs you"]);
});
