import test from "node:test";
import assert from "node:assert/strict";
import { composerCore } from "./composer.mjs";

test("only an empty box can enter history, and editing ends navigation", () => {
  const c = composerCore();
  const box = { value: "" };
  const up = { key: "ArrowUp", preventDefault() {} };
  c.remember("a", "one");
  c.remember("b", "private");
  c.remember("a", "two");
  for (const key of ["shiftKey", "metaKey", "ctrlKey", "altKey", "isComposing"]) {
    assert.equal(c.recall({ ...up, [key]: true }, box, "a", "", false), undefined);
  }
  assert.equal(c.recall(up, box, "a", "draft", false), undefined);
  assert.equal(c.recall(up, box, "a", "", true), undefined);
  const step = (key = "ArrowUp") => box.value = c.recall({ ...up, key }, box, "a", box.value, false);
  assert.equal(step(), "two");
  assert.equal(step(), "one");
  assert.equal(step(), "one");
  assert.equal(step("ArrowDown"), "two");
  assert.equal(step("ArrowDown"), "");
  assert.equal(step(), "two");
  c.edited(box);
  assert.equal(step(), undefined);
});

test("approval text cannot create a plan or tick a step", () => {
  const c = composerCore();
  assert.throws(() => c.checklist("Go ahead"));
  const steps = c.checklist("- [ ] Read\n- [ ] Fix\n- [ ] Test");
  const plan = { phase: "ready", id: "abc", steps };
  const report = { role: "assistant", text: "[abc] 1 done\n[abc] 2 changed reason\n[abc] 3 skipped offline" };
  assert.equal(c.progress(plan, [report]), plan);
  plan.phase = "sent";
  const before = c.progress(plan, [{ ...report, role: "user" }, { role: "assistant", text: "[def] 1 done" }]);
  assert.deepEqual(before, plan);
  const after = c.progress(plan, [report]);
  assert.deepEqual(after.steps.map(s => s.status), ["done", "changed", "skipped"]);
  assert.equal(after.steps[1].change, "reason");
  assert.equal(after.steps[2].reason, "offline");
  assert.deepEqual(c.progress(JSON.parse(JSON.stringify(after)), []), after);
});

test("revisions keep previous steps and the request", () => {
  const c = composerCore();
  const previous = { steps: c.checklist("- [ ] Check spelling") };
  assert.match(c.request("Edit", [], previous, "Also check names"), /Edit.*Check spelling.*Also check names/s);
});

test("transcript recall ignores automation, assistant text and approval instructions", () => {
  const c = composerCore();
  const box = { value: "" };
  const history = [
    { role: "user", text: "My message" },
    { role: "user", text: "<other-agent>Continue</other-agent>" },
    { role: "user", text: "Approved checklist [abc]" },
    { role: "assistant", text: "Go ahead" },
  ];
  const event = { key: "ArrowUp", preventDefault() {} };
  assert.equal(c.recall(event, box, "chat", "", false, history), "My message");
});
