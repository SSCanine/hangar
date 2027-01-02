import { test } from "node:test";
import assert from "node:assert/strict";
import { currentChats } from "../src/lib/railChats.ts";
import { whenReady } from "../src/lib/shareNew.ts";
import { carryStar, isStarred, starFirst, withStar } from "../src/lib/starred.ts";
import type { ChatSession } from "../src/lib/types.ts";

const c = (id: string, session_id = "") => ({ id, session_id });
const chat = (id: string, more: Partial<ChatSession> = {}) => ({ id, session_id: `s-${id}`, name: id, cwd: "C:\\work", updated: 0, running: true, status: "idle", ...more }) as ChatSession;

test("a star stays when a chat gets its session id, and comes off under either id", () => {
  let stars = withStar([], c("job1"), true);
  assert.ok(isStarred(stars, c("job1", "sess1")));
  stars = withStar(stars, c("job1", "sess1"), true);
  assert.deepEqual(stars, ["sess1"]);
  assert.deepEqual(withStar(stars, c("job1", "sess1"), false), []);
  assert.ok(!isStarred(["x"], c("job2")), "no session id matches nothing");
});

test("a star goes along with a chat that moves on, once", () => {
  const moved = carryStar(["a", "s1"], c("j1", "s1"), c("j2", "s2"));
  assert.deepEqual(moved, ["a", "s2"]);
  assert.deepEqual(carryStar(moved, c("j1", "s1"), c("j2", "s2")), ["a", "s2"], "told twice");
  assert.deepEqual(carryStar(["a"], c("j1", "s1"), c("j2", "s2")), ["a"]);
});

test("starred chats come first, then the usual order", () => {
  assert.deepEqual([c("a"), c("b"), c("d")].sort(starFirst(["d"])).map((x) => x.id), ["d", "a", "b"]);
  const list = [chat("old", { updated: 1 }), chat("new", { updated: 9 }), chat("gone", { running: false }), chat("busy", { status: "busy" })];
  const stage = (x: ChatSession) => (x.status === "busy" ? "working" : "idle");
  assert.deepEqual(currentChats(list, {}, stage, ["s-old", "s-gone"]).shown.map((x) => x.id), ["old", "busy", "new"]);
  assert.deepEqual(currentChats(list, {}, stage).shown.map((x) => x.id), ["busy", "new", "old"]);
});

test("a new chat is shared once it has its session id", async () => {
  const answers = [[], [chat("n", { session_id: "" })], [chat("other"), chat("n")]];
  let waits = 0;
  const ref = await whenReady("n", async () => answers.shift() ?? [], async () => waits++);
  assert.deepEqual([ref.session_id, waits], ["s-n", 2]);
  await assert.rejects(whenReady("never", async () => { throw new Error("busy"); }, async () => {}, 3), /too long/);
});
