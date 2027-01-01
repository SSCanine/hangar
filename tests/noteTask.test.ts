import { test } from "node:test";
import assert from "node:assert/strict";
import { handOver, takeOver, taskFromNote } from "../src/lib/noteTask.ts";
import { parseAppearance } from "../src/lib/appearance.ts";

test("a note becomes a task: first line the title, the rest its notes", () => {
  assert.deepEqual(taskFromNote({ text: "\n  Add a search box \n\nby title\nand text\n", project: "shop" }), { title: "Add a search box", project: "shop", notes: "by title\nand text" });
  assert.deepEqual(taskFromNote({ text: "One line", project: "" }), { title: "One line", project: "", notes: "" });
  assert.deepEqual(taskFromNote({ text: "  \n ", project: "x" }), { title: "", project: "x", notes: "" });
});

test("a note handed over is picked up once", () => {
  const t = { title: "a", project: "", notes: "" };
  handOver(t);
  assert.equal(takeOver(), t);
  assert.equal(takeOver(), null);
});

test("Notes has no place of its own in the side panel unless it is asked for", () => {
  assert.equal(parseAppearance(null).railNotes, false);
  assert.equal(parseAppearance(JSON.stringify({ palette: "forest" })).railNotes, false);
  assert.equal(parseAppearance(JSON.stringify({ railNotes: true })).railNotes, true);
  assert.equal(parseAppearance(JSON.stringify({ railNotes: "yes" })).railNotes, false);
});
