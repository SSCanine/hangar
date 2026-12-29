// Exercise new and existing Codex chats without launching a real assistant.
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

// Playwright comes from this repo or from PLAYWRIGHT_FROM (a folder that has it installed).
const require = createRequire(process.env.PLAYWRIGHT_FROM ? path.join(process.env.PLAYWRIGHT_FROM, "package.json") : import.meta.url);
const { chromium, webkit, devices } = require("playwright");

const here = path.dirname(fileURLToPath(import.meta.url));
const PAGE = fs.readFileSync(path.join(here, "../src-tauri/remote/index.html"), "utf8").replace("__HANGAR_PAGE_VERSION__", "test");
const WEBKIT = process.argv.includes("--webkit");
const BASE = "http://hangar.test";
import assert from "node:assert/strict";
const browser = await (WEBKIT ? webkit : chromium).launch();
try {
  const context = await browser.newContext({ ...devices["iPhone 15 Pro"], serviceWorkers: "block" });
  await context.addInitScript(() => localStorage.setItem("hangarRemoteToken", "testtoken"));
  const page = await context.newPage();
  page.setDefaultTimeout(8000);
  const errors = [];
  page.on("pageerror", e => errors.push(String(e)));
  const id = "codex:1-00000000-0000-4000-8000-000000000001";
  const chat = { id, session_id: id, name: "Sample", cwd: "workspace", running: true, kind: "background", status: "busy", updated: Date.now(), effort: "low" };
  const posted = [];
  await page.route("**/*", r => r.abort());
  await page.route(BASE + "/", r => r.fulfill({ contentType: "text/html; charset=utf-8", body: PAGE }));
  await page.route(u => u.pathname.startsWith("/api/"), r => {
    const route = new URL(r.request().url()).pathname;
    const json = data => r.fulfill({ json: data });
    if (r.request().method() === "POST") posted.push([route, r.request().postDataJSON()]);
    if (route === "/api/chats") return json([chat]);
    if (route === "/api/chat") return json({stamp: "1", conversation: {total: 1, messages: [{role: "assistant", text: "Hello"}]}});
    if (route === "/api/codex/effort") chat.effort = posted.at(-1)[1].effort;
    if (route === "/api/chat/new") return json({ id: "codex:2-00000000-0000-4000-8000-000000000002" });
    return json({});
  });
  await page.goto(BASE + "/", { waitUntil: "domcontentloaded", timeout: 30000 });
  await page.locator("[data-chat]").first().tap();
  await page.locator("#msgList .msg").first().waitFor();
  assert.equal(await page.locator("#chatModes").isVisible(), false);
  await page.locator("#chatEffort").tap();
  assert.equal(await page.inputValue("#nextEffort"), "low");
  await page.selectOption("#nextEffort", "high");
  await page.locator(".sheet:has(#nextEffort) [data-go]").tap();
  await page.locator("#chatEffort").filter({hasText: "high"}).waitFor();
  assert.deepEqual(posted, [["/api/codex/effort", {id, effort: "high"}]]);
  await page.locator("#chatBack").tap();
  await page.locator("#newChat").tap();
  await page.selectOption("#ncEngine", "2");
  await page.selectOption("#ncEffort", "medium");
  await page.fill("#ncPrompt", "Example chat");
  await page.locator(".sheet:has(#ncPrompt) [data-go]").tap();
  await page.waitForFunction(() => S.chat?.session_id?.startsWith("codex:2-"));
  const [route, body] = posted.at(-1);
  assert.equal(route, "/api/chat/new");
  assert.equal(body.name, "Example chat");
  assert.equal(body.profile, 2);
  assert.equal(body.effort, "medium");
  assert.deepEqual(errors, []);
  console.log("Passed phone chat list, transcript, effort, profile and named start");
} finally { await browser.close(); }
