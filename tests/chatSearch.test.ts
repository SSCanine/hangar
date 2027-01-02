import { test } from "node:test";
import assert from "node:assert/strict";
import { dayLabel, listedChat, markParts, searchWords, summary, type SearchChat } from "../src/lib/chatSearchCore.ts";

test("words and quoted phrases, cut the way the PC side does", () => {
  assert.deepEqual(searchWords("  Paint   plan "), ["paint", "plan"]);
  assert.deepEqual(searchWords('"Red paint" roof'), ["red paint", "roof"]);
  assert.deepEqual(searchWords('"never closed'), ["never closed"]);
  assert.deepEqual(searchWords("go go GO"), ["go"]);
  assert.deepEqual(searchWords(' "" '), []);
});

test("words are marked in any letter case, and overlaps join", () => {
  const marked = (text: string, words: string[]) => markParts(text, words).map((p) => (p.hit ? `[${p.text}]` : p.text)).join("");
  assert.equal(marked("Paint the paintbox", ["paint"]), "[Paint] the [paint]box");
  assert.equal(marked("lighthouse", ["light", "ghth", "house"]), "[lighthouse]");
  assert.equal(marked("abab", ["ab"]), "[ab][ab]");
  assert.equal(marked("nothing", ["x", ""]), "nothing");
  assert.equal(marked("İ light", ["light"]), "İ light", "no wrong place when lower case is longer");
  for (const w of [["a"], ["a", "ab", "b"]]) assert.equal(markParts("xabcab", w).map((p) => p.text).join(""), "xabcab");
});

test("days are named, with the year when it is another one", () => {
  const now = new Date(2026, 2, 12, 9);
  assert.equal(dayLabel(new Date(2026, 2, 12, 1).toISOString(), now), "Today");
  assert.equal(dayLabel(new Date(2026, 2, 11, 23).toISOString(), now), "Yesterday");
  assert.equal(dayLabel(new Date(2026, 0, 5).toISOString(), now), "Jan 5");
  assert.equal(dayLabel(new Date(2024, 0, 5).toISOString(), now), "Jan 5, 2024");
  assert.equal(dayLabel("", now), "");
});

test("only a chat in the list opens to write in", () => {
  const list = [{ session_id: "s1" }, { session_id: "" }];
  assert.equal(listedChat({ session_id: "s1", place: "open" }, list), list[0]);
  for (const place of ["other", "archived", "note"] as const) assert.equal(listedChat({ session_id: "s1", place }, list), undefined, place);
  assert.equal(listedChat({ session_id: "", place: "open" }, list), undefined);
});

test("the line under the box", () => {
  const chats = [{ total: 1 }, { total: 2 }] as SearchChat[];
  assert.match(summary(null, "", true), /first time/);
  assert.equal(summary({ chats: [], searched: 1, messages: 1200 }, "", false), "1 chat and 1,200 messages to look through");
  assert.equal(summary({ chats, searched: 9, messages: 9 }, "x", false), "3 messages in 2 chats");
  assert.equal(summary({ chats: [], searched: 9, messages: 9 }, "x", false), "Nothing found in 9 chats");
});
