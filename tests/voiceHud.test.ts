import { test } from "node:test";
import assert from "node:assert/strict";
import { hudStatus, mergeHud, type HudState } from "../src/lib/voiceHud.ts";

test("each step says what is happening and names the user's key", () => {
  assert.equal(hudStatus({ phase: "listening", hotkey: "F13" }).label, "Listening: let go to send");
  assert.equal(hudStatus({ phase: "listening", hands_free: true, hotkey: "F13" }).label, "Listening: stop talking or press F13 to send");
  assert.equal(hudStatus({ phase: "countdown", hotkey: "Mouse4" }).label, "Sending: press Mouse4 to stop it");
  assert.equal(hudStatus({ phase: "countdown", hotkey: "Mouse4", stop_key: "F9" }).label, "Sending: press F9 to stop it");
  assert.equal(hudStatus({ phase: "listening", stop_key: "F9" }).label, "Listening: let go to send, F9 to stop");
  assert.equal(hudStatus({ phase: "cancelled", kept: true }).label, "Stopped, not sent. It's kept in Hangar");
  assert.equal(hudStatus({ phase: "countdown" }).label, "Sending: press the key to stop it");
  assert.equal(hudStatus({ phase: "sent", note: "queued: Claude was mid-task" }).label, "Sent (queued: Claude was mid-task)");
  assert.equal(hudStatus({ phase: "sent", note: "sent" }).label, "Sent");
  assert.deepEqual(hudStatus({ phase: "error", error: "No mic" }), { label: "No mic", tone: "bad" });
});

test("live text that arrives after the key came up is ignored", () => {
  const prev: HudState = { phase: "transcribing", gen: 3, text: "add a box" };
  assert.equal(mergeHud(prev, { phase: "listening", gen: 3, text: "add a" }), prev);
  // A new round starts fresh.
  assert.equal(mergeHud(prev, { phase: "listening", gen: 4 }).text, "");
});

test("the words stay on screen through the steps that don't resend them", () => {
  const prev: HudState = { phase: "countdown", gen: 3, text: "add a box", label: "Reply" };
  assert.equal(mergeHud(prev, { phase: "sending", gen: 3 }).text, "add a box");
  assert.equal(mergeHud(prev, { phase: "sent" }).text, "add a box");
  assert.equal(mergeHud(prev, { phase: "countdown", gen: 3, text: "new" }).text, "new");
  assert.equal(mergeHud({ phase: "listening", gen: 2, text: "hi" }, { phase: "listening", gen: 2, hands_free: true }).text, "hi");
});
