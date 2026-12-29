import { test } from "node:test";
import assert from "node:assert/strict";
import { createDrafts } from "./drafts.ts";
import { MAX_AGE, MAX_COUNT, movedDraft, parseDrafts, withDraft } from "./draftsCore.ts";

const NOW = 1_800_000_000_000;

test("a draft is saved per box and read back after a restart", () => {
  const a = withDraft({}, "chat1", { text: "half a thought" }, NOW);
  const b = withDraft(a, "chat2", { text: "another", files: ["photo.png"] }, NOW);
  const back = parseDrafts(JSON.stringify(b), NOW + 1000);
  assert.equal(back.chat1.text, "half a thought");
  assert.deepEqual(back.chat2.files, ["photo.png"]);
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

/** Exercise the real app binding, then simulate restarts and unavailable storage. */
export function testDrafts(app, key) {
  test("the app reads existing drafts and only writes its own storage key", () => {
    const previous = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
    const values = new Map([[key, JSON.stringify({
      first: { text: "old draft", files: ["note.txt"], at: Date.now() },
      second: { text: "", files: ["photo.png"], at: Date.now() },
    })]]);
    const storage = { getItem: k => values.get(k) ?? null, setItem: (k, v) => values.set(k, v) };
    Object.defineProperty(globalThis, "localStorage", { configurable: true, value: storage });
    try {
      assert.equal(app.draftSettings.storageKey, key);
      assert.equal(app.draftOf("first").text, "old draft");
      app.putDraft("first", { text: "edited" });
      app.putDraft("third", { text: "new", files: ["note.txt", "extra.txt"] });
      app.moveDraft("third", "first");
      app.clearDraft("second");
      const restart = createDrafts(app.draftSettings);
      assert.equal(restart.draftOf("first").text, "edited\n\nnew");
      assert.deepEqual(restart.draftOf("first").files, ["note.txt", "extra.txt"]);
      assert.equal(restart.draftOf("second"), undefined);
      assert.equal(restart.draftOf("third"), undefined);
      assert.deepEqual([...values.keys()], [key]);
      assert.ok(app.firstHandover(1));
      assert.ok(!app.firstHandover(1));
      assert.ok(restart.firstHandover(1));
    } finally {
      if (previous) Object.defineProperty(globalThis, "localStorage", previous);
      else delete globalThis.localStorage;
    }
  });

  test("blocked, malformed or full storage still lets you edit and clear drafts in memory", () => {
    const fail = () => { throw new Error("unavailable"); };
    for (const storage of [fail, () => ({ getItem: fail, setItem: fail }),
      () => ({ getItem: () => "{", setItem: fail })]) {
      const drafts = createDrafts({ ...app.draftSettings, storage, now: () => NOW });
      assert.equal(drafts.draftOf("one"), undefined);
      drafts.putDraft("one", { files: ["file.txt"] });
      drafts.putDraft("two", { text: "another" });
      drafts.putDraft("one", { text: "still here" });
      drafts.clearDraft("two");
      assert.deepEqual(drafts.draftOf("one"), { text: "still here", files: ["file.txt"], at: NOW });
      assert.equal(drafts.draftOf("two"), undefined);
    }
  });

  test("a failed write keeps saved drafts and the next successful write saves all edits", () => {
    let raw = JSON.stringify({ saved: { text: "before", at: NOW } });
    let full = true;
    const storage = () => ({
      getItem: () => raw,
      setItem: (_, value) => {
        if (full) throw new Error("quota");
        raw = value;
      },
    });
    const start = () => createDrafts({ ...app.draftSettings, storage, now: () => NOW });
    const drafts = start();
    drafts.putDraft("other", { text: "during" });
    assert.equal(start().draftOf("saved").text, "before");
    full = false;
    drafts.putDraft("saved", { text: "after" });
    assert.equal(start().draftOf("other").text, "during");
  });

  test("acknowledging a send preserves later typing or a replacement message", () => {
    assert.equal(app.afterSend("sent", "sent"), "");
    assert.equal(app.afterSend("sent\n\nnext", "sent"), "next");
    assert.equal(app.afterSend("edited", "sent"), "edited");
    assert.equal(app.afterSend("caption", ""), "caption");
    assert.equal(app.afterSend("", "sent"), "");
  });
}
