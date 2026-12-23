import assert from "node:assert/strict";
import { test } from "node:test";
import { addPage, catchUp, endOf, nextAfter, nothing, type Page, type Read } from "../src/lib/crewLines.ts";

/** Another app holding `all`, sending at most 200 lines at a time; the first `gone` are deleted. */
const app = (all: () => string[], gone = 0) => async (after: number): Promise<Page<string>> => {
  const start = Math.min(Math.max(after, gone), all().length);
  return { total: all().length, start, lines: all().slice(start, start + 200) };
};
const yes = () => true;

test("a reply that is still being written keeps growing on the friend's screen", async () => {
  let chat = ["hi", "Let me look."];
  let r = (await catchUp<string, Page<string>>(nothing, 1, app(() => chat), yes)).read;
  chat = ["hi", "Let me look.\n\nFound it: the port was taken."];
  r = (await catchUp(r, 1, app(() => chat), yes)).read;
  assert.deepEqual(r.lines, chat);
  const same = (await catchUp(r, 1, app(() => chat), yes)).read;
  assert.equal(same, r, "nothing new: nothing to draw again");
});

test("a long list is read to its end, not only its first page", async () => {
  const all = Array.from({ length: 650 }, (_, i) => `m${i}`);
  const r = (await catchUp<string, Page<string>>(nothing, 60, app(() => all), yes)).read;
  assert.deepEqual(r.lines, all);
  all.push("newest");
  all[640] = "changed state";
  const next = (await catchUp(r, 60, app(() => all), yes)).read;
  assert.equal(next.lines[640], "changed state");
  assert.equal(next.lines[650], "newest");
});

test("a list whose oldest lines are gone starts later", async () => {
  const all = Array.from({ length: 1200 }, (_, i) => `m${i}`);
  const r = (await catchUp<string, Page<string>>(nothing, 1, app(() => all, 200), yes)).read;
  assert.equal(r.base, 200);
  assert.equal(endOf(r), 1200);
  assert.equal(nextAfter(r, 5000), 200);
});

test("another, shorter transcript is read from its start", async () => {
  const old: Read<string> = { base: 0, lines: ["a", "b", "c"] };
  assert.equal(addPage(old, { total: 1, start: 1, lines: [] }).lines.length, 0);
  const r = (await catchUp(old, 1, app(() => ["x"]), yes)).read;
  assert.deepEqual(r.lines, ["x"]);
});
