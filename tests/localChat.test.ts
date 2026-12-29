import test from "node:test";
import assert from "node:assert/strict";
import { context, guide, memory, restore, row, type Thread } from "../src/localChat/core.ts";

const t: Thread = {
  id: "local-test", name: "Test", model: "example:small", device: "pc", updated: 1, pending: true, done: false, turns: [],
};

test("local rows never claim a terminal or agent session", () => {
  assert.equal(row(t).session_id, "");
  assert.equal(row(t).kind, "local");
  assert.equal(row(t).status, "busy");
  assert.equal(row(restore(t)).status, "idle");
  assert.match(restore(t).error!, /interrupted/);
  assert.equal(row({...t, done:true, pending:false}).running, false);
});
test("context omits attachment metadata and incomplete answers", () => {
  assert.deepEqual(context([
    {role:"user", content:"one", picture:true}, {role:"assistant", content:"cut", incomplete:true},
    {role:"assistant",content:""}, {role:"user",content:"two"}
  ]), [{role:"user",content:"one"}, {role:"user",content:"two"}]);
  assert.equal(context(Array.from({length:35},(_,i) => ({role:"user",content:String(i)})))[0].content,"5");
});
test("only a live reading is labeled as loaded", () => {
  const m = {name:"small", bytes:2**30};
  assert.match(memory(m), /^~/);
  assert.equal(memory({...m, resident:2**31}), "2.0 GiB loaded");
  assert.match(guide("sample-vl:latest").task, /Image/);
  assert.match(guide("sample-coder").task, /Coding/);
  assert.match(guide("custom").note, /No specific/);
});
