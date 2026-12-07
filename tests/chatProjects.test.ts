import { test } from "node:test";
import assert from "node:assert/strict";
import { byProject, groupColor, menuSections, projectOf } from "../src/lib/chatProjects.ts";

const notes = { name: "Hangar", group: "Dev Tools", path: "D:/x/notes", manual: false };
const garden = { name: "Garden", group: "Home", path: "D:/x/garden", manual: true };
const map = { "sess-1": notes, job2: garden, "sess-3": notes };

test("a chat's project goes by its session id, else its job id", () => {
  assert.equal(projectOf(map, { id: "job1", session_id: "sess-1" })?.name, "Hangar");
  assert.equal(projectOf(map, { id: "job2", session_id: "" })?.name, "Garden");
  assert.equal(projectOf(map, { id: "job9", session_id: "sess-9" }), undefined);
});

test("the board by project: newest project first, chats with none last", () => {
  const chats = [
    { id: "job1", session_id: "sess-1", updated: 10 },
    { id: "job9", session_id: "sess-9", updated: 99 },
    { id: "job2", session_id: "", updated: 50 },
    { id: "job3", session_id: "sess-3", updated: 20 },
  ];
  const got = byProject(chats, map).map((g) => [g.project?.name ?? "", g.items.map((c) => c.id)]);
  assert.deepEqual(got, [["Garden", ["job2"]], ["Hangar", ["job1", "job3"]], ["", ["job9"]]]);
});

test("a long group is cut into parts that fit a menu", () => {
  const list = Array.from({ length: 30 }, (_, i) => ({ name: String.fromCharCode(65 + (i % 26)) + i, group: "Big", path: "p" + i }));
  list.push({ name: "Solo", group: "Small", path: "s" });
  const secs = menuSections(list, 14);
  assert.equal(secs.length, 4);
  assert.ok(secs.slice(0, 3).every((s) => s.items.length <= 14 && s.title.startsWith("Big (")));
  assert.equal(secs.slice(0, 3).reduce((n, s) => n + s.items.length, 0), 30);
  assert.equal(secs[3].title, "Small");
});

test("every group has a color, the same one each time", () => {
  assert.equal(groupColor("Audio & DJ"), groupColor("Audio & DJ"));
  assert.match(groupColor("Something new"), /^#/);
});
