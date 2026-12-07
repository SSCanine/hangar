import { test } from "node:test";
import assert from "node:assert/strict";
// @ts-expect-error plain .mjs tool, no types
import { changed, newest } from "../tools/claude-usage-statusline.mjs";

const w = (pct: number, resets_at: number) => ({ pct, resets_at });

test("an idle session's old number never replaces a fresher, higher one", () => {
  assert.deepEqual(newest(w(68, 1000), w(78, 1000)), w(78, 1000));
  assert.deepEqual(newest(w(78, 1000), w(68, 1000)), w(78, 1000));
  // Same window reported a few seconds apart.
  assert.deepEqual(newest(w(68, 1003), w(78, 1000)), w(78, 1000));
});

test("a new window replaces the old one even though its number is lower", () => {
  assert.deepEqual(newest(w(2, 700000), w(95, 1000)), w(2, 700000));
  // A session still holding last week's window does not bring it back.
  assert.deepEqual(newest(w(95, 1000), w(2, 700000)), w(2, 700000));
});

test("the history only gets a line when the weekly reading really changed", () => {
  assert.equal(changed(w(79, 1000), w(79, 1000)), false);
  assert.equal(changed(w(79, 1003), w(79, 1000)), false);
  assert.equal(changed(w(80, 1000), w(79, 1000)), true);
  assert.equal(changed(w(2, 700000), w(79, 1000)), true);
  assert.equal(changed(w(2, 700000), null), true);
  assert.equal(changed(null, w(79, 1000)), false);
});

test("missing values fall back to what is there", () => {
  assert.deepEqual(newest(null, w(5, 1)), w(5, 1));
  assert.deepEqual(newest(w(5, 1), null), w(5, 1));
  assert.equal(newest(null, null), null);
});
