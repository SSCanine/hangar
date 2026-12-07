import { test } from "node:test";
import assert from "node:assert/strict";
import { CHAT_COLORS, carryColor, colorOf, withColor } from "../src/lib/chatColors.ts";

const chat = (id: string, session_id = "") => ({ id, session_id });

test("there are seven colors with unique ids", () => {
  assert.equal(CHAT_COLORS.length, 7);
  assert.equal(new Set(CHAT_COLORS.map((c) => c.id)).size, 7);
});

test("a color is saved under the session id and read back", () => {
  const colors = withColor({}, chat("job1", "sess1"), "red");
  assert.deepEqual(colors, { sess1: "red" });
  assert.equal(colorOf(colors, chat("job1", "sess1"))?.id, "red");
  // The same session listed under another job id (reopened) keeps its color.
  assert.equal(colorOf(colors, chat("job2", "sess1"))?.id, "red");
});

test("a chat without a session id yet keeps its color once it gets one", () => {
  const colors = withColor({}, chat("job1"), "blue");
  assert.deepEqual(colors, { job1: "blue" });
  assert.equal(colorOf(colors, chat("job1", "sess1"))?.id, "blue");
  // Recoloring moves it onto the session id and leaves no stale entry behind.
  assert.deepEqual(withColor(colors, chat("job1", "sess1"), "green"), { sess1: "green" });
});

test("taking a color off removes it, and unknown colors are not saved", () => {
  const colors = withColor({}, chat("job1", "sess1"), "pink");
  assert.deepEqual(withColor(colors, chat("job1", "sess1"), null), {});
  assert.deepEqual(withColor(colors, chat("job1", "sess1"), "teal"), {});
  assert.equal(colorOf({ sess1: "teal" }, chat("job1", "sess1")), undefined);
});

test("a chat that continues as a new session carries its color over", () => {
  const colors = withColor({ other: "red" }, chat("job1", "sess1"), "purple");
  assert.deepEqual(carryColor(colors, chat("job1", "sess1"), chat("job2", "sess2")), { other: "red", sess2: "purple" });
  // No color: nothing changes.
  assert.equal(carryColor(colors, chat("job9", "sess9"), chat("job10", "sess10")), colors);
});
