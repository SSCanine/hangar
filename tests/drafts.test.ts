import { test } from "node:test";
import assert from "node:assert/strict";
import { MAX_AGE, MAX_COUNT, movedDraft, parseDrafts, withDraft } from "../src/lib/draftsCore.ts";

const NOW = 1_800_000_000_000;

test("a draft is saved per box and read back after a restart", () => {
  const a = withDraft({}, "chat1", { text: "half a thought" }, NOW);
  const b = withDraft(a, "chat2", { text: "another", files: ["C:/x.png"] }, NOW);
  const back = parseDrafts(JSON.stringify(b), NOW + 1000);
  assert.equal(back.chat1.text, "half a thought");
  assert.deepEqual(back.chat2.files, ["C:/x.png"]);
});

test("typing text keeps the files, and attaching keeps the text", () => {
  let d = withDraft({}, "c", { text: "hi" }, NOW);
  d = withDraft(d, "c", { files: ["a.txt"] }, NOW);
  assert.deepEqual(d.c, { text: "hi", files: ["a.txt"], at: NOW });
  d = withDraft(d, "c", { text: "hi there" }, NOW);
  assert.deepEqual(d.c.files, ["a.txt"]);
});

test("an emptied box leaves no draft, and nothing changed returns the same object", () => {
  const d = withDraft({}, "c", { text: "x" }, NOW);
  assert.equal(withDraft(d, "c", { text: "x" }, NOW + 5), d);
  assert.deepEqual(withDraft(d, "c", { text: "   " }, NOW), {});
  const none = {};
  assert.equal(withDraft(none, "c", { text: "" }, NOW), none);
});

test("old, malformed and surplus drafts are dropped on read", () => {
  assert.deepEqual(parseDrafts("not json", NOW), {});
  assert.deepEqual(parseDrafts(null, NOW), {});
  const raw = {
    old: { text: "stale", at: NOW - MAX_AGE - 1 },
    bad: { text: 5, at: NOW },
    blank: { text: " ", at: NOW },
    ok: { text: "keep", at: NOW, files: ["a", 3] },
  };
  assert.deepEqual(parseDrafts(JSON.stringify(raw), NOW), { ok: { text: "keep", at: NOW, files: ["a"] } });
  const many = Object.fromEntries(Array.from({ length: MAX_COUNT + 10 }, (_, i) => [`k${i}`, { text: "t", at: NOW - i }]));
  const kept = parseDrafts(JSON.stringify(many), NOW);
  assert.equal(Object.keys(kept).length, MAX_COUNT);
  assert.ok(kept.k0 && !kept[`k${MAX_COUNT + 5}`]);
});

test("a chat that continues under a new id takes its draft along", () => {
  const d = withDraft({}, "job1", { text: "next message", files: ["a"] }, NOW);
  const m = movedDraft(d, "job1", "job2", NOW);
  assert.equal(m.job1, undefined);
  assert.deepEqual(m.job2, { text: "next message", files: ["a"], at: NOW });
  // Something already typed under the new id comes first.
  const both = movedDraft(withDraft(d, "job2", { text: "there" }, NOW), "job1", "job2", NOW);
  assert.equal(both.job2.text, "there\n\nnext message");
  assert.equal(movedDraft(d, "nope", "job2", NOW), d);
});
