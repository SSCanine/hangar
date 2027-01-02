import { test } from "node:test";
import assert from "node:assert/strict";
import { chatName, chatRows, dayRows, dayStarts, groupOf, projectRows, roundUp, used, type ChatUse, type Tokens } from "../src/lib/tokenUse.ts";

const t = (fresh: number, output = 0, reread = 0): Tokens => ({ fresh, output, reread });
const chat = (session: string, days: Record<string, Tokens>, more: Partial<ChatUse> = {}): ChatUse => ({ id: session, done: false, session, codex: false, name: session, cwd: "C:\\work\\site", project: "", last: 0, days, ...more });

test("days begin at midnight on this PC's clock, today last", () => {
  const s = dayStarts(new Date(2026, 10, 3, 15, 30).getTime(), 5);
  assert.deepEqual(s.map((x) => new Date(x).getDate()), [30, 31, 1, 2, 3]);
  assert.ok(s.every((x) => new Date(x).getHours() === 0));
});

test("chats rank by new tokens, and only the days asked for count", () => {
  const list = [chat("a", { 0: t(900), 5: t(10, 5, 9999) }), chat("b", { 6: t(50) }), chat("old", { 1: t(7) }), chat("cached", { 6: t(0, 0, 3) })];
  const rows = chatRows(list, 5);
  assert.deepEqual(rows.map((r) => [r.item.session, used(r.tokens)]), [["b", 50], ["a", 15], ["cached", 0]]);
  assert.equal(rows[1].tokens.reread, 9999);
});

test("projects add up their chats and keep Claude and Codex apart", () => {
  const rows = chatRows([chat("a", { 0: t(10) }, { project: "Shop" }), chat("b", { 0: t(30) }, { project: "Shop", codex: true }), chat("c", { 0: t(5) }), chat("d", { 0: t(6) }, { cwd: "c:/work/SITE/" })], 0);
  const p = projectRows(rows);
  assert.deepEqual(p.map((x) => [x.item.name, x.claude, x.codex, x.chats]), [["Shop", 10, 30, 2], ["SITE", 11, 0, 2]]);
  assert.equal(used(p[0].tokens), 40);
});

test("a project and a folder with the same name stay apart", () => {
  assert.notEqual(groupOf(chat("a", {}, { project: "site" })).key, groupOf(chat("b", {})).key);
  assert.equal(groupOf(chat("c", {}, { cwd: "" })).name, "No project");
});

test("the days add up to the chats", () => {
  const starts = dayStarts(Date.now(), 4);
  const d = dayRows([chat("a", { 0: t(1), 2: t(10), 3: t(4) }), chat("b", { 3: t(3) }, { codex: true }), chat("x", { 9: t(1) })], starts, 1);
  assert.deepEqual(d.map((x) => [used(x.claude), used(x.codex)]), [[0, 0], [10, 0], [4, 3]]);
  assert.equal(d[0].start, starts[1]);
});

test("the chart's top is a round number that fits", () => {
  for (const [n, top] of [[0, 1], [1, 1], [13, 20], [210, 250], [251, 500], [7_300_000, 10_000_000]]) assert.equal(roundUp(n), top);
});

test("a chat without a name says where it ran", () => {
  assert.equal(chatName(chat("a", {}, { name: "" })), "Unnamed chat in site");
  assert.equal(chatName(chat("a", {}, { name: "", cwd: "" })), "Unnamed chat");
});
