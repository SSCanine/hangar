import assert from "node:assert/strict";
import { test } from "node:test";
import { cliCommand, isFolder, projectLabel, runChatName, tabCounts, tabTasks, taskChatPrompt, waitingOnYou, workThroughPrompt, type Task } from "../src/lib/tasks.ts";

let seq = 0;
function task(p: Partial<Task>): Task {
  seq++;
  return {
    id: seq,
    title: `Task ${seq}`,
    project: "",
    who: "me",
    status: "open",
    priority: "normal",
    next: "",
    notes: "",
    log: [],
    created: `2026-12-0${Math.min(seq, 9)}T10:00:00.000Z`,
    updated: `2026-12-0${Math.min(seq, 9)}T10:00:00.000Z`,
    done_note: "",
    chat: "",
    ...p,
  };
}

const list: Task[] = [
  task({ id: 1, title: "Approve the design", who: "me", created: "2026-12-01T00:00:00Z" }),
  task({ id: 2, title: "Write tests", who: "claude", priority: "low", created: "2026-12-02T00:00:00Z" }),
  task({ id: 3, title: "Fix the crash", who: "claude", priority: "high", created: "2026-12-01T00:00:00Z" }),
  task({ id: 4, title: "Try the build", who: "me", created: "2026-12-03T00:00:00Z" }),
  task({ id: 5, title: "Old idea", who: "claude", status: "dropped", updated: "2026-12-05T00:00:00Z" }),
  task({ id: 6, title: "Shipped it", who: "me", status: "done", updated: "2026-12-06T00:00:00Z" }),
];

test("each tab shows the right tasks in order", () => {
  assert.deepEqual(tabTasks(list, "mine").map((t) => t.id), [4, 1], "open, yours, newest first");
  assert.deepEqual(tabTasks(list, "claude").map((t) => t.id), [3, 2], "high priority first");
  assert.deepEqual(tabTasks(list, "open").map((t) => t.id), [3, 4, 1, 2]);
  assert.deepEqual(tabTasks(list, "done").map((t) => t.id), [6, 5], "done and dropped, newest first");
  assert.deepEqual(tabCounts(list), { mine: 2, claude: 2, open: 4, done: 2 });
  assert.equal(waitingOnYou(list), 2);
  assert.equal(list[0].id, 1, "the list itself is left as it was");
});

test("projects read as folders or names", () => {
  assert.equal(isFolder("C:\\work\\app"), true);
  assert.equal(isFolder("D:/games"), true);
  assert.equal(isFolder("Hangar"), false);
  assert.equal(projectLabel("C:\\work\\my app\\"), "my app");
  assert.equal(projectLabel("Hangar"), "Hangar");
  assert.equal(cliCommand("C:\\Program Files\\Hangar\\hangar.exe"), '"C:/Program Files/Hangar/hangar.exe" task');
});

test("a task's chat prompt carries its details and how to finish it", () => {
  const t = task({ id: 12, title: "Fix the export", project: "C:/work/app", next: "Run the export test", notes: "Fails on big files\nOnly on Windows", priority: "high" });
  const p = taskChatPrompt(t, "C:/apps/hangar.exe");
  assert.match(p, /#12: Fix the export/);
  assert.match(p, /Next step: Run the export test/);
  assert.match(p, /Notes: Fails on big files/);
  assert.match(p, /Priority: high/);
  assert.match(p, /"C:\/apps\/hangar.exe" task done 12 -m/);
  assert.ok(!p.includes("\u2014"), "no em dashes");
});

test("the work-through prompt lists the tasks and the ground rules", () => {
  const picked = [list[2], list[1]];
  const p = workThroughPrompt(picked, "C:/apps/hangar.exe", { parallel: true, note: "  I'm going to bed, keep going until the list is done " });
  assert.match(p, /these 2 tasks/);
  assert.match(p, /#3: Fix the crash/);
  assert.match(p, /#2: Write tests/);
  assert.match(p, /Agent tool/);
  assert.match(p, /task done <id> -m/);
  assert.match(p, /-w me/);
  assert.match(p, /destructive, paid or irreversible/);
  assert.match(p, /short summary/);
  assert.match(p, /A note from me: I'm going to bed, keep going until the list is done$/);
  const solo = workThroughPrompt([list[2]], "hangar.exe", { parallel: false });
  assert.match(solo, /work through this task from/);
  assert.ok(!solo.includes("Agent tool"), "no subagents when parallel is off");
  assert.ok(!solo.includes("A note from me"));
  assert.ok(!p.includes("\u2014") && !solo.includes("\u2014"), "no em dashes");
  assert.equal(runChatName([list[2]]), "Task #3: Fix the crash");
  assert.equal(runChatName(picked), "Tasks: #3 #2");
});
