// Headless check of the phone chat's keyboard fit (Hangar Remote): the chat must stay on the visible
// area above the keyboard even when iOS moves that area WITHOUT telling the page.
// Measured on the iPhone (Home Screen app, probe log 2026-10-22; seen stuck 2026-12-04): right after
// the page shrinks to the visible area, iOS re-bases the viewport (offsetTop 245 -> 307) and may send
// no scroll or resize event, which left the chat 62 px too high with a gap above the keyboard.
// A real browser can't be made to do that, so the page's visualViewport is replaced by a fake one
// the test moves by hand, with or without events.
// Needs no server: the page is served from src-tauri/remote/index.html and /api/* is answered here.
//   node scripts/remote-keyboard-check.mjs [--webkit]
// Prints one line per check; exits 1 on the first failure.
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
const T = 10000;
const CHAT = { id: "fakechat", session_id: "fakesess", cwd: "C:\\Projects\\demo", name: "Fake chat", running: true, status: "idle", state: "idle", updated: Date.now() };
const MESSAGES = Array.from({ length: 30 }, (_, i) => ({ role: i % 2 ? "assistant" : "user", text: `Message ${i + 1}, long enough to take a line or two in the bubble.`, at: Date.now() - 9e5 + i * 1000 }));
const json = body => ({ status: 200, contentType: "application/json", body: JSON.stringify(body) });

const browser = await (WEBKIT ? webkit : chromium).launch({ headless: true });
const context = await browser.newContext({ ...devices["iPhone 15 Pro"], serviceWorkers: "block" });
await context.addInitScript(() => {
  try { localStorage.setItem("hangarRemoteToken", "testtoken"); } catch {}
  // The fake visible area. `reads` counts how often the page looks at it.
  const state = { height: window.innerHeight, offsetTop: 0, reads: 0 };
  const fake = new EventTarget();
  Object.defineProperties(fake, {
    height: { get() { state.reads++; return state.height; } },
    offsetTop: { get() { state.reads++; return state.offsetTop; } },
    width: { get: () => window.innerWidth }, offsetLeft: { get: () => 0 },
    pageTop: { get: () => state.offsetTop }, pageLeft: { get: () => 0 }, scale: { get: () => 1 },
  });
  Object.defineProperty(window, "visualViewport", { configurable: true, get: () => fake });
  // Moves the visible area. silent = the way iOS sometimes does it: new numbers, no event.
  window.__vv = (height, offsetTop, silent) => {
    const resized = height !== state.height, moved = offsetTop !== state.offsetTop;
    state.height = height; state.offsetTop = offsetTop;
    if (silent) return;
    if (resized) fake.dispatchEvent(new Event("resize"));
    if (moved) fake.dispatchEvent(new Event("scroll"));
  };
  window.__vvReads = () => state.reads;
});
const page = await context.newPage();
const problems = [];
page.on("pageerror", e => problems.push(String(e)));
await page.route(BASE + "/", r => r.fulfill({ status: 200, contentType: "text/html; charset=utf-8", body: PAGE }));
await page.route(u => u.pathname.startsWith("/api/"), r => {
  const u = new URL(r.request().url());
  if (u.pathname === "/api/chats") return r.fulfill(json([CHAT]));
  if (u.pathname === "/api/chat") return r.fulfill(json({ stamp: "1", conversation: { total: MESSAGES.length, messages: MESSAGES } }));
  return r.fulfill(json({}));
});

const must = (ok, why) => { if (!ok) throw new Error(why); };
// Where the page has put the chat: the height and top it applied, and whether it thinks a keyboard is up.
const fit = () => page.evaluate(() => {
  const css = getComputedStyle(document.documentElement);
  return { h: css.getPropertyValue("--app-h").trim(), top: css.getPropertyValue("--app-top").trim(), kb: document.documentElement.classList.contains("kb") };
});
const waitFit = (h, top, ms) => page.waitForFunction(([h, top]) => {
  const css = getComputedStyle(document.documentElement);
  return css.getPropertyValue("--app-h").trim() === h && css.getPropertyValue("--app-top").trim() === top;
}, [h, top], { timeout: ms });
let FULL = 0; // the page's height with no keyboard

const checks = [
  ["keyboard-up", async () => {
    await page.goto(BASE + "/");
    await page.click('#tabs [data-tab="chats"]');
    await page.waitForFunction(() => typeof S !== "undefined" && S.chats && S.chats.length === 1, null, { timeout: T });
    await page.evaluate(() => openChat(S.chats[0]));
    await page.waitForFunction(() => document.querySelectorAll("#msgList .msg").length === 30, null, { timeout: T });
    FULL = await page.evaluate(() => window.innerHeight);
    must(FULL > 600, "test screen too short: " + FULL);
    await page.focus("#chatIn");
    // The keyboard comes up: 330 px left to see, and iOS has panned the page 245 px to show the box.
    await page.evaluate(() => window.__vv(330, 245));
    await waitFit("330px", "245px", 2000).catch(() => {});
    const f = await fit();
    must(f.kb && f.h === "330px" && f.top === "245px", "with the keyboard up the chat should be 330 px tall at 245: " + JSON.stringify(f));
  }],
  ["follows-a-silent-move", async () => {
    // iOS re-bases the viewport and sends no event (the 62 px jump from the iPhone log).
    await page.evaluate(() => window.__vv(330, 307, true));
    await waitFit("330px", "307px", 1000).catch(() => {});
    const f = await fit();
    must(f.top === "307px", `the visible area moved to 307 without an event and the chat stayed at ${f.top}: it sits ${307 - parseInt(f.top)} px too high`);
  }],
  ["follows-a-silent-move-while-typing-on", async () => {
    // The same a few seconds into typing, long after the keyboard came up.
    await page.waitForTimeout(2200);
    await page.evaluate(() => window.__vv(330, 245, true));
    await waitFit("330px", "245px", 1000).catch(() => {});
    const f = await fit();
    must(f.top === "245px", `the visible area moved back to 245 without an event and the chat stayed at ${f.top}`);
  }],
  ["follows-a-silent-resize", async () => {
    // The bar above the keyboard grows (suggestions, the arrows bar) with no event.
    await page.evaluate(() => window.__vv(286, 245, true));
    await waitFit("286px", "245px", 1000).catch(() => {});
    const f = await fit();
    must(f.h === "286px", `the visible area shrank to 286 without an event and the chat stayed ${f.h} tall`);
  }],
  ["composer-on-the-keyboard", async () => {
    // The chat's own box ends exactly where the page was told the visible area ends.
    const r = await page.evaluate(() => {
      const s = document.getElementById("chatSheet").getBoundingClientRect(), c = document.querySelector("#chatComposer").getBoundingClientRect();
      return { sheetH: Math.round(s.height), gap: Math.round(s.bottom - c.bottom) };
    });
    must(r.sheetH === 286 && r.gap === 0, "chat is not the visible area, or the message box is off its bottom edge: " + JSON.stringify(r));
  }],
  ["keyboard-down", async () => {
    await page.evaluate(() => { document.activeElement.blur(); window.__vv(window.innerHeight, 0); });
    await page.waitForFunction(() => !document.documentElement.classList.contains("kb"), null, { timeout: 2000 }).catch(() => {});
    const f = await fit();
    must(!f.kb && f.h === FULL + "px" && f.top === "0px", "after the keyboard closed the chat should be full height at 0: " + JSON.stringify(f));
  }],
  ["no-watching-with-the-keyboard-down", async () => {
    // The re-reading is only for typing: with the keyboard down the page must not keep polling.
    await page.waitForTimeout(700); // let the close-time re-checks finish
    const before = await page.evaluate(() => window.__vvReads());
    await page.waitForTimeout(1200);
    const after = await page.evaluate(() => window.__vvReads());
    must(after === before, `the page read the visible area ${after - before} times in 1.2 s with no keyboard and nothing happening`);
  }],
  ["watching-again-next-time", async () => {
    await page.focus("#chatIn");
    await page.evaluate(() => window.__vv(330, 245));
    await waitFit("330px", "245px", 2000).catch(() => {});
    await page.evaluate(() => window.__vv(330, 307, true));
    await waitFit("330px", "307px", 1000).catch(() => {});
    const f = await fit();
    must(f.kb && f.top === "307px", "second time the keyboard came up the silent move was missed: " + JSON.stringify(f));
    await page.evaluate(() => { document.activeElement.blur(); window.__vv(window.innerHeight, 0); });
  }],
  ["no-page-errors", async () => { must(!problems.length, problems.join(" | ")); }],
];

let failed = false;
for (const [name, run] of checks) {
  try { await run(); console.log("ok   " + name); }
  catch (e) { console.log("FAIL " + name + ": " + e.message); failed = true; break; }
}
await browser.close();
process.exit(failed ? 1 : 0);
