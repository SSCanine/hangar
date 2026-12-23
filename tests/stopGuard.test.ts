import { test } from "node:test";
import assert from "node:assert/strict";
import { unsafePortMate } from "../src/lib/stopGuard.ts";
import type { Tool } from "../src/lib/types.ts";

const tool = (id: string, port: number | undefined, stoppable: boolean, cmd?: string, cwd?: string): Tool =>
  ({ id, name: id, theme: "ai", description: "", kind: "service", embed: false, gpu: false, port, stoppable,
     start: cmd ? { cmd: [cmd], window: "hidden", cwd } : undefined }) as Tool;

test("a port shared with a tool marked not safe to stop is flagged", () => {
  const page = tool("page", 8090, true, "page.exe");
  const engine = tool("engine", 8090, false);
  assert.equal(unsafePortMate(page, [page, engine])?.id, "engine");
});

test("the same server under two names, a port of its own, or no port is fine", () => {
  const one = tool("one", 8100, true, "server.exe");
  const two = tool("two", 8100, false, "server.exe");
  assert.equal(unsafePortMate(one, [one, two]), undefined);
  const solo = tool("solo", 8110, true, "python.exe");
  assert.equal(unsafePortMate(solo, [solo, tool("other", 8111, false)]), undefined);
  const app = tool("app", undefined, true, "app.exe");
  assert.equal(unsafePortMate(app, [app, tool("x", undefined, false)]), undefined);
});

test("the same command in another folder is another server", () => {
  const page = tool("page", 8100, true, "npm run dev", "C:\\work\\page");
  assert.equal(unsafePortMate(page, [page, tool("engine", 8100, false, "npm run dev", "C:\\work\\engine")])?.id, "engine");
  assert.equal(unsafePortMate(page, [page, tool("again", 8100, false, "npm run dev", "c:/work/page/")]), undefined);
});
