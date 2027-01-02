import test from "node:test";
import assert from "node:assert/strict";
import { context, countTasks, guide, matchModels, memory, quickModel, restore, row, withModel, type Thread } from "../src/localChat/core.ts";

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
test("an answer you spoke over is still known to the next one", () => {
  const turns = [{role:"user" as const, content:"two ideas"}, {role:"assistant" as const, content:"First, a pond", incomplete:false, cut:true}];
  assert.deepEqual(context(turns).map(m => m.content), ["two ideas", "First, a pond"]);
});
test("a call offers a quick model only to a chat with a big one", () => {
  const gb = 2**30;
  const models = [
    {name:"sample-gemma:27b", bytes:16*gb}, {name:"sample-llama:1b", bytes:1.3*gb}, {name:"sample-llama:3b", bytes:2*gb},
    {name:"sample-coder:3b", bytes:3*gb}, {name:"sample-vl:3b", bytes:3.2*gb},
  ];
  assert.equal(quickModel(models, "sample-gemma:27b")?.name, "sample-llama:3b");
  assert.equal(quickModel(models, "sample-llama:1b"), undefined);
  assert.equal(quickModel(models.slice(0, 1), "sample-gemma:27b"), undefined);
});
test("older answers keep the name of the model that wrote them", () => {
  const before = {...t, turns:[{role:"user" as const,content:"hi"}, {role:"assistant" as const,content:"hello"}]};
  const after = withModel(before, "example:tiny");
  assert.equal(after.model, "example:tiny");
  assert.deepEqual(after.turns.map(m => m.model), [undefined, "example:small"]);
  assert.equal(withModel(after, "example:third").turns[1].model, "example:small");
  assert.equal(withModel(before, before.model), before);
});
test("only a live reading is labeled as loaded", () => {
  const m = {name:"small", bytes:2**30};
  assert.match(memory(m), /^~/);
  assert.equal(memory({...m, resident:2**31}), "2.0 GiB loaded");
  assert.match(guide("sample-vl:latest").task, /Image/);
  assert.match(guide("sample-coder").task, /Coding/);
  assert.match(guide("custom").note, /No specific/);
});

test("task filters use installed entries, rank primary fits and combine with search", () => {
  const entries = ["sample-story", "sample-reason", "sample-coder", "custom"].map(name =>
    ({model: {name, bytes: 0}, info: guide(name)}));
  const counts = countTasks(entries);
  assert.equal(counts.get("Debugging"), 2);
  assert.ok(!counts.has("Photo captions"));
  assert.deepEqual(matchModels(entries, "", ""), entries);
  assert.deepEqual(matchModels(entries, "Debugging", ""), [entries[2], entries[1]]);
  assert.deepEqual(matchModels(entries, "Debugging", "  REVIEW  sample "), [entries[2]]);
  assert.deepEqual(matchModels(entries, "", "roleplay"), [entries[0]]);
  assert.deepEqual(matchModels(entries, "Coding", "custom"), []);
  assert.deepEqual(matchModels(entries.slice(0, 1), "Debugging", ""), []);
});
