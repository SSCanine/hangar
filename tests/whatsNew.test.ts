import { test } from "node:test";
import assert from "node:assert/strict";
import { NEWS, firstSeen, hasNews, unread } from "../src/lib/whatsNew.ts";

test("the list is newest first, with its own id for each change", () => {
  assert.ok(NEWS.length >= 10);
  assert.equal(new Set(NEWS.map((n) => n.id)).size, NEWS.length);
  const dates = NEWS.map((n) => n.date);
  assert.deepEqual(dates, [...dates].sort().reverse());
  for (const n of NEWS) {
    assert.match(n.date, /^\d{4}-\d{2}-\d{2}$/);
    assert.ok(n.title && n.text && !/[\u2013\u2014]/.test(n.title + n.text), n.id);
  }
});

test("the dot shows after an update, not on a new install", () => {
  const item = (id: string) => ({ id, date: "2027-01-01", title: id, text: id });
  const before = [item("b"), item("a")];
  const after = [item("c"), ...before];
  assert.equal(hasNews(firstSeen(false, before), before), false);
  assert.equal(hasNews(firstSeen(true, before), before), true);
  assert.equal(hasNews("b", before), false);
  assert.equal(hasNews("b", after), true);
  assert.deepEqual([...unread("b", after)], ["c"]);
  assert.deepEqual([...unread("c", after)], []);
  assert.deepEqual([...unread("gone", after)], ["c", "b", "a"]);
  assert.equal(hasNews("", []), false);
});
