// Run: npm test (Node's own test runner; Node 22.18+ runs .ts files directly).
import { test } from "node:test";
import assert from "node:assert/strict";
import { askedBy, mayDo, restartWaits, returnTo } from "../src/lib/chatRequests.ts";

test("the card says who asks", () => {
  assert.equal(askedBy({ from: "codex:1", chat_name: "Notes" }), "Codex in “Notes”");
  assert.equal(askedBy({ from: "a1b2c3d4", chat_name: "" }), "Claude");
  assert.equal(askedBy({ from: "", chat_name: "" }), "a program on this PC");
});

test("the card says what the new chat may do unasked", () => {
  const claude = { engine: "claude", folder_settings: false } as const;
  assert.match(mayDo({ engine: "codex", mode: "never", folder_settings: false }), /without asking$/);
  assert.match(mayDo({ engine: "codex", mode: "ask", folder_settings: false }), /asks before it goes outside/);
  assert.equal(mayDo({ ...claude, mode: "default" }), "asks before it acts");
  assert.match(mayDo({ ...claude, mode: "default", folder_settings: true }), /settings of its own/);
  assert.match(mayDo({ ...claude, mode: "acceptEdits" }), /files without asking/);
  assert.match(mayDo({ ...claude, mode: "bypassPermissions" }), /anything without asking/);
});

test("a restart waits for working Codex chats and unsent messages", () => {
  assert.equal(restartWaits(0, {}), null);
  assert.equal(restartWaits(1, {}), "1 Codex chat still working");
  assert.equal(restartWaits(2, {}), "2 Codex chats still working");
  assert.equal(restartWaits(0, { a: [{ state: "sent" }, { state: "failed" }], b: [{ state: "waiting" }] }), "1 message still to be sent");
});

test("only a fresh note opens a chat after the restart", () => {
  const now = 1_000_000_000;
  assert.equal(returnTo(JSON.stringify({ id: "codex:1-x", at: now - 60_000 }), now), "codex:1-x");
  for (const bad of [null, "", "{", "3", JSON.stringify({ id: "", at: now }), JSON.stringify({ id: "x" }), JSON.stringify({ id: "x", at: now - 3_600_000 }), JSON.stringify({ id: "x", at: now + 5000 })]) {
    assert.equal(returnTo(bad, now), null, String(bad));
  }
});
