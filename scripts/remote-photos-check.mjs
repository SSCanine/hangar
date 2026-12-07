// Headless check of photos in the phone chat (Hangar Remote): thumbnails in the bubbles, the
// full-screen viewer (double tap, pinch, swipe to the next photo, swipe down to close).
// Needs no server: the page is served from src-tauri/remote/index.html and /api/* is answered here.
//   node scripts/remote-photos-check.mjs [--shots <folder>]
// Prints one line per check; exits 1 on the first failure.
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

// Playwright comes from this repo or from PLAYWRIGHT_FROM (a folder that has it installed).
const require = createRequire(process.env.PLAYWRIGHT_FROM ? path.join(process.env.PLAYWRIGHT_FROM, "package.json") : import.meta.url);
const { chromium, devices } = require("playwright");

const here = path.dirname(fileURLToPath(import.meta.url));
const PAGE = fs.readFileSync(path.join(here, "../src-tauri/remote/index.html"), "utf8").replace("__HANGAR_PAGE_VERSION__", "test");
const args = process.argv.slice(2);
const SHOTS = args.includes("--shots") ? args[args.indexOf("--shots") + 1] : "";
const BASE = "http://hangar.test";
const T = 10000;
const UP = "C:\\Users\\me\\AppData\\Roaming\\app.hangar.desktop\\uploads\\2026-12-01\\";
const A = UP + "1a2b3c4d-IMG_0042.jpg", B = UP + "5e6f7a8b-IMG_0043.jpg", SOLO = UP + "0badf00d-porch.jpg", GONE = UP + "deadbeef-old.jpg";
const CHAT = { id: "fakechat", session_id: "fakesess", cwd: "C:\\Projects\\demo", name: "Fake chat", running: true, status: "idle", state: "idle", updated: Date.now(), thumb: "0a1b2c3d.jpg" };
const filler = Array.from({ length: 12 }, (_, i) => ({ role: i % 2 ? "assistant" : "user", text: `Earlier message ${i + 1}, long enough to take a line or two in the bubble.`, at: Date.now() - 9e5 + i * 1000 }));
const MESSAGES = [
  ...filler,
  { role: "user", text: `What do these two show?\n\nAttached files:\n- ${A}\n- ${B}\n- ${UP}9c9c9c9c-notes.pdf`, at: Date.now() - 5000 },
  { role: "assistant", text: "A red one and a blue one.", at: Date.now() - 4000 },
  { role: "user", text: `Attached files:\n- ${GONE}`, at: Date.now() - 3000 },
  { role: "user", text: `Attached files:\n- ${SOLO}`, at: Date.now() - 2000 },
  { role: "user", text: "Not a block: Attached files:\n- just a list item", at: Date.now() - 1000 },
];
const json = body => ({ status: 200, contentType: "application/json", body: JSON.stringify(body) });

const browser = await chromium.launch({ headless: true });
const context = await browser.newContext({ ...devices["iPhone 15 Pro"], serviceWorkers: "block" });
await context.addInitScript(() => { try { localStorage.setItem("hangarRemoteToken", "testtoken"); } catch {} });
const page = await context.newPage();
const problems = [];
page.on("pageerror", e => problems.push(String(e)));

// Test pictures, drawn in the page: tall (like a phone photo) with a grid so zoom is visible.
await page.route(BASE + "/", r => r.fulfill({ status: 200, contentType: "text/html; charset=utf-8", body: PAGE }));
await page.route(u => u.pathname.startsWith("/api/"), r => r.fulfill(json({})));
await page.goto(BASE + "/");
const photo = async color => Buffer.from(await page.evaluate(async color => {
  const c = document.createElement("canvas");
  c.width = 1200; c.height = 1600;
  const g = c.getContext("2d");
  g.fillStyle = color; g.fillRect(0, 0, 1200, 1600);
  g.strokeStyle = "#fff"; g.lineWidth = 4;
  for (let i = 0; i <= 1200; i += 200) { g.beginPath(); g.moveTo(i, 0); g.lineTo(i, 1600); g.stroke(); }
  for (let i = 0; i <= 1600; i += 200) { g.beginPath(); g.moveTo(0, i); g.lineTo(1200, i); g.stroke(); }
  g.fillStyle = "#fff"; g.font = "bold 120px sans-serif"; g.fillText(color, 80, 820);
  const blob = await new Promise(ok => c.toBlob(ok, "image/jpeg", 0.8));
  return [...new Uint8Array(await blob.arrayBuffer())];
}, color));
const FILES = { [A]: await photo("crimson"), [B]: await photo("royalblue"), [SOLO]: await photo("seagreen") };

const asked = []; // { path, auth }
await page.unroute(u => u.pathname.startsWith("/api/"));
await page.route(u => u.pathname.startsWith("/api/"), r => {
  const u = new URL(r.request().url());
  if (u.pathname === "/api/chats") return r.fulfill(json([CHAT]));
  if (u.pathname === "/api/chat") return r.fulfill(json({ stamp: "1", conversation: { total: MESSAGES.length, messages: MESSAGES } }));
  if (u.pathname === "/api/chat/thumb") {
    asked.push({ path: "thumb:" + u.searchParams.get("f"), auth: r.request().headers().authorization || "" });
    return r.fulfill({ status: 200, contentType: "image/jpeg", body: FILES[A] });
  }
  if (u.pathname === "/api/chat/file") {
    const p = u.searchParams.get("path");
    asked.push({ path: p, auth: r.request().headers().authorization || "" });
    return FILES[p] ? r.fulfill({ status: 200, contentType: "image/jpeg", body: FILES[p] }) : r.fulfill({ status: 404, contentType: "application/json", body: '{"error":"gone"}' });
  }
  return r.fulfill(json({}));
});

const cdp = await context.newCDPSession(page);
const touch = (type, pts) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: pts.map(([x, y], id) => ({ x, y, id })) });
async function swipe(from, to, steps = 8) {
  await touch("touchStart", [from]);
  for (let i = 1; i <= steps; i++) await touch("touchMove", [[from[0] + (to[0] - from[0]) * i / steps, from[1] + (to[1] - from[1]) * i / steps]]);
  await touch("touchMove", [to]); // hold still before lifting, so the browser does not start a fling that would eat the next tap
  await page.waitForTimeout(120);
  await touch("touchMove", [to]);
  await touch("touchEnd", []);
}
const doubleTap = async (x, y) => { await page.touchscreen.tap(x, y); await page.waitForTimeout(90); await page.touchscreen.tap(x, y); };
const scale = () => page.evaluate(() => new DOMMatrix(getComputedStyle(document.getElementById("vImg")).transform).a);
const viewerOpen = () => page.evaluate(() => !document.getElementById("viewer").classList.contains("hidden"));
const shot = async name => { if (SHOTS) { fs.mkdirSync(SHOTS, { recursive: true }); await page.screenshot({ path: path.join(SHOTS, name + ".png") }); } };
const must = (ok, why) => { if (!ok) throw new Error(why); };

const checks = [
  ["thumbnails-in-bubbles", async () => {
    await page.reload();
    await page.click('#tabs [data-tab="chats"]');
    await page.waitForFunction(() => typeof S !== "undefined" && S.chats && S.chats.length === 1, null, { timeout: T });
    // The chat's picture (set in Hangar on the PC) shows on its card in the list.
    await page.waitForFunction(() => { const t = document.querySelector("#main .cthumb"); return t && t.style.backgroundImage.startsWith('url("blob:'); }, null, { timeout: T });
    must(asked.some(a => a.path === "thumb:0a1b2c3d.jpg" && a.auth === "Bearer testtoken"), "the chat picture was not asked for with the token");
    await shot("0-chat-list");
    await page.evaluate(() => openChat(S.chats[0]));
    await page.waitForFunction(() => document.querySelectorAll("#msgList .pic img").length === 3 && [...document.querySelectorAll("#msgList .pic img")].every(i => i.complete && i.naturalWidth > 0), null, { timeout: T });
    const seen = await page.evaluate(() => ({
      text: document.getElementById("msgList").innerText,
      chips: [...document.querySelectorAll("#msgList .fchip")].map(c => c.innerText.trim()),
      solo: document.querySelectorAll("#msgList .pics.solo .pic").length,
      tiles: document.querySelectorAll("#msgList .pic").length,
    }));
    must(!/uploads|AppData/.test(seen.text), "a file path is still shown as text");
    must(seen.text.includes("What do these two show?"), "the typed text is gone");
    must(seen.text.includes("Not a block: Attached files:"), "a message that only mentions the words was changed");
    must(seen.chips.join() === "notes.pdf", "file chip: " + seen.chips.join());
    must(seen.tiles === 4 && seen.solo === 2, `tiles ${seen.tiles}, solo ${seen.solo}`);
    await shot("1-chat");
  }],
  ["photos-need-the-token", async () => {
    must(asked.length >= 3 && asked.every(a => a.auth === "Bearer testtoken"), "a photo was asked for without the device token");
  }],
  ["missing-photo-says-so", async () => {
    await page.waitForFunction(() => document.querySelector("#msgList .pic.gone")?.textContent === "Not on the PC anymore", null, { timeout: T });
  }],
  ["list-stays-at-the-bottom", async () => {
    const gap = await page.evaluate(() => { const m = document.getElementById("msgs"); return m.scrollHeight - m.clientHeight - m.scrollTop; });
    must(Math.abs(gap) <= 2, `list is ${gap}px above the bottom after the photos loaded`);
  }],
  ["tap-opens-the-viewer", async () => {
    await page.locator('#msgList [data-pic$="IMG_0042.jpg"]').tap();
    await page.waitForFunction(() => { const i = document.getElementById("vImg"); return !document.getElementById("viewer").classList.contains("hidden") && i.complete && i.naturalWidth === 1200; }, null, { timeout: T });
    must(await page.evaluate(() => document.getElementById("vCount").textContent) === "1 of 2", "counter");
    const box = await page.locator("#vImg").boundingBox();
    const vp = page.viewportSize();
    must(box.width >= vp.width - 1 && box.height > vp.height * 0.7, `photo is not shown large: ${box.width}x${box.height}`);
    await shot("2-viewer");
  }],
  ["double-tap-zooms-in-and-out", async () => {
    await doubleTap(120, 300);
    await page.waitForTimeout(300);
    must(Math.abs(await scale() - 2.5) < 0.01, "not zoomed in: " + await scale());
    await shot("3-zoomed");
    await doubleTap(200, 400);
    await page.waitForTimeout(300);
    must(Math.abs(await scale() - 1) < 0.01, "not zoomed back out: " + await scale());
  }],
  ["pinch-zooms", async () => {
    await touch("touchStart", [[150, 400], [250, 400]]);
    for (let i = 1; i <= 6; i++) await touch("touchMove", [[150 - i * 12, 400], [250 + i * 12, 400]]);
    await touch("touchEnd", []);
    await page.waitForTimeout(250);
    const s = await scale();
    must(s > 2.2 && s < 2.7, "pinch scale " + s);
    // Dragging a zoomed photo moves it and never goes to the next one.
    await swipe([300, 400], [80, 400]);
    await page.waitForTimeout(250);
    must(await page.evaluate(() => document.getElementById("vCount").textContent) === "1 of 2", "a drag while zoomed changed the photo");
    must(await viewerOpen(), "a drag while zoomed closed the viewer");
    await doubleTap(200, 400);
    await page.waitForTimeout(300);
    must(Math.abs(await scale() - 1) < 0.01, "double tap did not reset the pinch zoom");
  }],
  ["swipe-goes-to-the-next-photo", async () => {
    await swipe([320, 400], [80, 400]);
    await page.waitForFunction(() => document.getElementById("vCount").textContent === "2 of 2" && document.getElementById("vImg").naturalWidth === 1200, null, { timeout: T });
    await swipe([80, 400], [320, 400]);
    await page.waitForFunction(() => document.getElementById("vCount").textContent === "1 of 2", null, { timeout: T });
  }],
  ["swipe-down-closes", async () => {
    await swipe([200, 300], [205, 520]);
    await page.waitForTimeout(150);
    must(!(await viewerOpen()), "viewer still open");
  }],
  ["close-button-and-single-photo", async () => {
    await page.locator('#msgList [data-pic$="porch.jpg"]').tap();
    await page.waitForFunction(() => document.getElementById("vImg").naturalWidth === 1200, null, { timeout: T });
    must(await page.evaluate(() => document.getElementById("vCount").textContent) === "", "a single photo shows a counter");
    await swipe([320, 400], [80, 400]); // nothing to swipe to
    await page.waitForTimeout(250);
    must(await viewerOpen() && Math.abs(await scale() - 1) < 0.01, "sideways swipe on a single photo broke the viewer");
    await page.locator("#vClose").tap();
    must(!(await viewerOpen()), "Back to chat did not close the viewer");
    must(await page.evaluate(() => { const m = document.getElementById("msgList"); return !!m && m.getBoundingClientRect().height > 0 && m.querySelectorAll(".pic").length >= 3; }), "closing the photo left the chat");
  }],
  ["photo-menu-saves-or-says-how", async () => {
    await page.locator('#msgList [data-pic$="porch.jpg"]').tap();
    await page.waitForFunction(() => document.getElementById("vImg").naturalWidth === 1200, null, { timeout: T });
    const menu = await page.evaluate(() => [...document.querySelectorAll("#viewer .vmenu button")].map(b => {
      const r = b.getBoundingClientRect();
      return { text: b.innerText.trim(), h: Math.round(r.height), inside: r.top > 0 && r.bottom <= innerHeight && r.left >= 0 && r.right <= innerWidth };
    }));
    must(menu.length === 2 && menu[0].text === "Save to iPhone" && menu[1].text === "Back to chat", "menu is " + JSON.stringify(menu));
    must(menu.every(b => b.inside && b.h >= 44), "menu buttons are off screen or too small: " + JSON.stringify(menu));
    await shot("5-photo-menu");
    // With the share sheet (https): the photo itself is handed over, under the name it was sent with.
    await page.evaluate(() => {
      window.__shared = null;
      navigator.canShare = d => !!(d && d.files && d.files.length);
      navigator.share = async d => { window.__shared = { name: d.files[0].name, type: d.files[0].type, size: d.files[0].size }; };
    });
    await page.locator("#vSave").tap();
    await page.waitForFunction(() => window.__shared, null, { timeout: T });
    const shared = await page.evaluate(() => window.__shared);
    must(shared.name === "porch.jpg" && shared.type === "image/jpeg" && shared.size > 1000, "shared " + JSON.stringify(shared));
    must(await viewerOpen(), "saving closed the photo");
    // Without it (plain http): it says how to save instead of doing nothing.
    await page.evaluate(() => { navigator.canShare = undefined; });
    await page.locator("#vSave").tap();
    await page.waitForFunction(() => /Press and hold the photo/.test(document.getElementById("toast").innerText), null, { timeout: T });
    await page.locator("#vClose").tap();
    must(!(await viewerOpen()), "Back to chat did not close the viewer");
  }],
  ["photos-are-fetched-once", async () => {
    const counts = {};
    for (const a of asked) counts[a.path] = (counts[a.path] || 0) + 1;
    const twice = Object.entries(counts).filter(([, n]) => n > 1).map(([p]) => p);
    must(!twice.length, "fetched more than once: " + twice.join(", "));
  }],
  ["no-page-errors", async () => { must(!problems.length, problems.join(" | ")); }],
];

let failed = false;
for (const [name, run] of checks) {
  try { await run(); console.log("ok   " + name); }
  catch (e) { console.log("FAIL " + name + ": " + e.message); await shot("fail-" + name); failed = true; break; }
}
await browser.close();
process.exit(failed ? 1 : 0);
