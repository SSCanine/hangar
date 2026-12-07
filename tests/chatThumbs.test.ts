import { test } from "node:test";
import assert from "node:assert/strict";
import { ownThumb, projectKey, projectThumb, squareCrop, thumbOf } from "../src/lib/chatThumbs.ts";

const thumbs = { chats: { "sess-1": "own.jpg", job2: "job.jpg" }, projects: { "d:/work/game": "proj.jpg" } };

test("a project folder is one key however it is typed", () => {
  assert.equal(projectKey("D:/Work/Game/"), "d:/work/game");
  assert.equal(projectKey("  d:/work/game  "), "d:/work/game");
});

test("a chat shows its own picture before its project's", () => {
  assert.equal(thumbOf(thumbs, { id: "job1", session_id: "sess-1", cwd: "D:/Work/Game" }), "own.jpg");
  assert.equal(thumbOf(thumbs, { id: "job9", session_id: "sess-9", cwd: "D:/Work/Game" }), "proj.jpg");
  assert.equal(thumbOf(thumbs, { id: "job9", session_id: "sess-9", cwd: "D:/Other" }), undefined);
  assert.equal(ownThumb(thumbs, { id: "job2", session_id: "", cwd: "" }), "job.jpg");
  assert.equal(projectThumb(thumbs, { id: "x", session_id: "", cwd: "" }), undefined);
});

test("the square crop is centered", () => {
  assert.deepEqual(squareCrop(1200, 800), [200, 0, 800]);
  assert.deepEqual(squareCrop(600, 1000), [0, 200, 600]);
  assert.deepEqual(squareCrop(512, 512), [0, 0, 512]);
});
