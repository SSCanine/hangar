import { test } from "node:test";
import assert from "node:assert/strict";
import { GAP, NEAR_END, atEnd, jumpIndex, mineAbove, reopened, topmost } from "../src/lib/chatPlace.ts";
import { RAIL_CHATS, currentChats } from "../src/lib/railChats.ts";

test("the saved chat opens again while it is listed, also under a new id", () => {
  const chats = [{ id: "a", session_id: "s-a" }, { id: "b", session_id: "" }];
  assert.equal(reopened({ id: "b", session_id: "" }, chats), "b");
  assert.equal(reopened({ id: "old", session_id: "s-a" }, chats), "a");
  assert.equal(reopened({ id: "gone", session_id: "" }, chats), null, "no session never matches a chat without one");
  assert.equal(reopened(null, chats), null);
});

test("near the end counts as at the end", () => {
  const box = (scrollTop: number) => ({ scrollTop, scrollHeight: 2000, clientHeight: 500 });
  assert.equal(atEnd(box(1500)), true);
  assert.equal(atEnd(box(1500 - NEAR_END)), true);
  assert.equal(atEnd(box(1499 - NEAR_END)), false);
  assert.equal(atEnd({ scrollTop: 0, scrollHeight: 300, clientHeight: 500 }), true, "too short to scroll");
});

test("your previous message: one further back each time", () => {
  const tops = [100, 900, 2400];
  assert.equal(mineAbove(tops, 3000), 2400);
  assert.equal(mineAbove(tops, 2400 - GAP), 900, "just jumped to it");
  assert.equal(mineAbove(tops, 100 - GAP), null);
  assert.equal(mineAbove([], 50), null);
});

test("the message at the top of the view", () => {
  assert.equal(topmost([20, 300, 700], 0), 0);
  assert.equal(topmost([20, 300, 700], 300), 1);
  assert.equal(topmost([20, 300, 700], 699), 1);
  assert.equal(topmost([], 10), 0);
});

test("a found message is the one that had started by then; an older one isn't loaded", () => {
  const msgs = [
    { role: "user", at: "2026-01-05T10:00:00Z" },
    { role: "assistant", at: "2026-01-05T10:01:00Z" },
    { role: "tool", at: "2026-01-05T10:02:00Z" },
    { role: "user", at: "2026-01-05T10:09:00.000Z" },
    { role: "user", at: "" },
  ];
  assert.equal(jumpIndex(msgs, { role: "assistant", at: "2026-01-05T10:03:00Z" }), 1, "a later piece of the reply");
  assert.equal(jumpIndex(msgs, { role: "user", at: "2026-01-05T10:09:00Z" }), 3);
  assert.equal(jumpIndex(msgs, { role: "assistant", at: "2026-01-05T09:00:00Z" }), -1);
  assert.equal(jumpIndex(msgs, { role: "user", at: "" }), -1);
});

test("the side panel lists open chats, what needs you first, by your own names", () => {
  const chat = (id: string, stage: string, updated: number, running = true) => ({ id, session_id: `s-${id}`, name: id, updated, running, stage });
  const list = [chat("idle", "idle", 9), chat("busy", "working", 1), chat("ask", "needs", 1), chat("done", "done", 10, false), chat("ask2", "needs", 5)];
  const { shown, more } = currentChats(list, { "s-busy": "My build" }, (c) => c.stage);
  assert.deepEqual(shown.map((c) => c.name), ["ask2", "ask", "My build", "idle"]);
  assert.equal(more, 0);
  const many = Array.from({ length: RAIL_CHATS + 3 }, (_, i) => chat(`c${i}`, "idle", i));
  assert.equal(currentChats(many, {}, (c) => c.stage).more, 3);
});
