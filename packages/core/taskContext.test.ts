import test from "node:test";
import assert from "node:assert/strict";
import { matchingTasks, withTask, withoutTask } from "./taskContext.ts";
const row = { id: 7, title: "Check layout", next: "Review\nheader", project: "Design", status: "open", notes: "hidden", log: ["private"] };
test("search selects only open tasks and strips unrelated details", () => {
  const matches = matchingTasks([row, {...row, status:"done"}], "#7 design LAYOUT");
  assert.deepEqual(matches, [{id:7,title:row.title,next:row.next}]);
  assert.deepEqual(matchingTasks([row], "hidden"), []);
});
test("cancel and remove leave the message intact, send includes only preview fields", () => {
  assert.equal(withTask("hello", null), "hello");
  const sent = withTask("hello", row);
  assert.match(sent, /Check layout/);
  assert.doesNotMatch(sent, /hidden|private|Design/);
  assert.equal(withoutTask(sent), "hello");
  assert.equal(withoutTask(withTask("", row)), "");
});
