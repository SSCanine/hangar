// Run: npm test (Node's own test runner; Node 22.18+ runs .ts files directly).
import { test } from "node:test";
import assert from "node:assert/strict";
import { askWords, changeWord } from "../src/lib/codexAsk.ts";

const file = (kind: string) => ({ path: "D:\\out\\a.txt", kind, diff: "hi\n" });

test("the card says what a yes allows", () => {
  assert.match(askWords({ kind: "command", changes: [] }).means, /outside the sandbox/);
  assert.equal(askWords({ kind: "files", changes: [file("add")] }).title, "Let Codex change this file?");
  assert.equal(askWords({ kind: "files", changes: [file("add"), file("delete")] }).title, "Let Codex change these 2 files?");
  assert.equal(askWords({ kind: "files", changes: [file("delete")] }).title, "Let Codex delete this file?");
  for (const kind of ["input", "network", "tool"] as const) assert.match(askWords({ kind, changes: [] }).title, /^Let Codex .*\?$/);
  assert.deepEqual(["add", "delete", "update"].map(changeWord), ["New", "Delete", "Change"]);
});
