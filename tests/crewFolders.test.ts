import assert from "node:assert/strict";
import { test } from "node:test";
import { counts, itemLabel, LIMITS, logText, size, summary, type FolderCopy, type FolderItem } from "../src/lib/crewFolders.ts";

const item = (what: FolderItem["what"], needs_ok = false): FolderItem => ({ path: `${what}.lua`, what, size: 1, hash: "", needs_ok });
const copy = (o: Partial<FolderCopy>): FolderCopy => ({
  peer: "a", owner: "Riley", share: "s", title: "BagMod", path: "", auto: false, auto_send: false, can_send: false, checked: 1, error: "", note: "", items: [], more: 0, files: 1, total: 1, moving: null, bytes: [0, 0], over: 0, busy: 0, old: "", ...o,
});

test("counts what each button would do", () => {
  const items = [item("get"), item("get", true), item("remove"), item("send"), item("send", true), item("send_remove"), item("clash")];
  assert.deepEqual(counts({ items, can_send: true }), { get: 3, waiting: 1, send: 2, mine: 1, clash: 1 });
  assert.deepEqual(counts({ items, can_send: false }), { get: 3, waiting: 1, send: 0, mine: 3, clash: 1 });
});

test("says how a copy stands", () => {
  assert.deepEqual(summary(copy({})), { text: "Up to date", tone: "ok" });
  assert.equal(summary(copy({ checked: 0 })).text, "Comparing…");
  assert.deepEqual(summary(copy({ error: "Riley isn't reachable", items: [item("get")] })), { text: "Riley isn't reachable", tone: "bad" });
  assert.equal(summary(copy({ moving: [2, 5], bytes: [1, 900] })).text, "Updating 2 of 5…");
  const gb = 1024 ** 3;
  assert.equal(summary(copy({ moving: [0, 1], bytes: [2.5 * gb, 10 * gb] })).text, "Updating 0 of 1… 2.5 GB of 10 GB");
  assert.deepEqual(summary(copy({ busy: 1 })), { text: "1 big file being prepared on Riley's PC", tone: "busy" });
  assert.deepEqual(summary(copy({ items: [item("get"), item("clash")] })), { text: "1 file changed on both sides · 1 update", tone: "warn" });
  assert.equal(summary(copy({ can_send: true, items: [item("send"), item("send_remove")] })).text, "2 changes to send");
});

test("words for files, activity and sizes", () => {
  assert.match(itemLabel(item("get", true), "Riley", true), /waits for your click/);
  assert.equal(itemLabel(item("send"), "Riley", false), "your change, stays here");
  const l = { at: 0, share: "s", title: "t", who: "Riley", count: 5, files: ["a/b.lua", "c.lua", "d.lua", "e.lua"] };
  assert.equal(logText({ ...l, kind: "got" }), "Got b.lua, c.lua, d.lua and 2 more from Riley");
  assert.equal(logText({ ...l, kind: "from", count: 1, files: ["x.lua"] }), "Riley changed x.lua");
  assert.deepEqual([size(12), size(2048), size(300 * 1024 * 1024)], ["12 B", "2 KB", "300 MB"]);
  assert.deepEqual(LIMITS.map(size), ["256 MB", "1 GB", "2 GB", "5 GB", "10 GB"]);
});

import { sharedReference } from "../src/lib/crewFile.ts";
test("a Crew draft references a shared file without exposing local roots", () => {
  const roots = [{title:"Project",path:"/folder"}];
  assert.equal(sharedReference("\\folder\\notes\\todo.md", roots), 'Crew file in "Project" · notes/todo.md');
  for (const path of ["/folder2/data","/folder/../other","/folder/.env","/folder/.git/HEAD","/folder/node_modules/file","/folder/x:secret"]) {
    assert.equal(sharedReference(path,roots),null);
  }
});
