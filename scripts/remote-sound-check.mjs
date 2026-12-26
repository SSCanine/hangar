// Headless check of the phone page's Sound card (Hangar's phone remote, PC tab): what is playing with
// play / pause / skip, Mute everything, Bring sound back, and each output's own mute switch.
// Needs no server: the page is served from src-tauri/remote/index.html and /api/* is answered here
// by a small fake PC that keeps its own mute switches and "muted by Hangar" note.
//   node scripts/remote-sound-check.mjs [--shots <folder>] [--webkit]
// Prints one line per check; exits 1 if any failed.
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

// Playwright comes from this repo or from PLAYWRIGHT_FROM (a folder that has it installed).
const require = createRequire(process.env.PLAYWRIGHT_FROM ? path.join(process.env.PLAYWRIGHT_FROM, "package.json") : import.meta.url);
const { chromium, webkit, devices } = require("playwright");

const here = path.dirname(fileURLToPath(import.meta.url));
const PAGE = fs.readFileSync(path.join(here, "../src-tauri/remote/index.html"), "utf8").replace("__HANGAR_PAGE_VERSION__", "test");
const args = process.argv.slice(2);
const SHOTS = args.includes("--shots") ? args[args.indexOf("--shots") + 1] : "";
const WEBKIT = args.includes("--webkit");
const T = 10000;

// The fake PC. Same rules as src-tauri/src/sound.rs.
const pc = {
  media: [
    { id: "0|Chrome", app: "Chrome", title: "A very long video title that has to be cut off at the edge of the card", artist: "Some Channel", status: "playing", can_play: true, can_pause: true, can_next: true, can_prev: false },
    { id: "1|Spotify.exe", app: "Spotify", title: "Night Drive", artist: "The Band", status: "playing", can_play: true, can_pause: true, can_next: true, can_prev: true },
  ],
  outputs: [
    { id: "hs", name: "Speakers (Headset)", muted: false, volume: 100, default: true, active: true },
    { id: "mon", name: "Monitor (HD Audio)", muted: false, volume: 100, default: false, active: false },
    { id: "mix", name: "Music (Mixer) <b>", muted: true, volume: 100, default: false, active: false },
  ],
  quiet: null,
};
const state = () => JSON.parse(JSON.stringify(pc));
const calls = [];
function act(pathname, b) {
  calls.push({ pathname, ...b });
  if (pathname === "/api/sound/media") {
    if (b.action === "pause_all") pc.media.forEach(m => { if (m.status === "playing") m.status = "paused"; });
    else {
      const m = pc.media.find(x => x.id === b.id);
      if (!m) return { status: 409, body: { error: "That isn't playing anymore." } };
      if (b.action === "pause") m.status = "paused";
      if (b.action === "play") m.status = "playing";
    }
  } else if (b.id === undefined && b.muted) {
    const newly = pc.outputs.filter(o => !o.muted);
    newly.forEach(o => (o.muted = true));
    const ids = [...(pc.quiet ? pc.quiet.ids : []), ...newly.map(o => o.id)];
    pc.quiet = ids.length ? { at: Math.floor(Date.now() / 1000), ids, names: [] } : null;
  } else if (b.id === undefined) {
    if (!pc.quiet) return { status: 409, body: { error: "Hangar has no note of outputs it muted." } };
    pc.outputs.forEach(o => { if (pc.quiet.ids.includes(o.id)) o.muted = false; });
    pc.quiet = null;
  } else {
    const o = pc.outputs.find(x => x.id === b.id);
    if (!o) return { status: 409, body: { error: "That output isn't there anymore." } };
    o.muted = b.muted;
    if (pc.quiet) { pc.quiet.ids = pc.quiet.ids.filter(x => x !== b.id); if (!pc.quiet.ids.length) pc.quiet = null; }
  }
  return { status: 200, body: state() };
}

const json = (body, status = 200) => ({ status, contentType: "application/json", body: JSON.stringify(body) });
let failed = false;
const check = (name, ok, extra = "") => { console.log(`${ok ? "ok  " : "FAIL"} ${name}${extra ? "  " + extra : ""}`); if (!ok) failed = true; };
const until = async (page, fn, arg) => { try { await page.waitForFunction(fn, arg, { timeout: T }); return true; } catch { return false; } };

const browser = await (WEBKIT ? webkit : chromium).launch({ headless: true });
const context = await browser.newContext({ ...devices["iPhone 15 Pro"], serviceWorkers: "block" });
await context.addInitScript(() => { try { localStorage.setItem("hangarRemoteToken", "testtoken"); } catch {} });
const page = await context.newPage();
const problems = [];
page.on("pageerror", e => problems.push(String(e)));
const base = "https://hangar.test";
let soundDown = false;
await page.route(base + "/", r => r.fulfill({ status: 200, contentType: "text/html; charset=utf-8", body: PAGE }));
await page.route(u => u.pathname.startsWith("/api/"), r => {
  const u = new URL(r.request().url());
  const body = () => JSON.parse(r.request().postData() || "{}");
  switch (u.pathname) {
    case "/api/chats": return r.fulfill(json([]));
    case "/api/pc/lock": return r.fulfill(json({ locked: false }));
    case "/api/overview": return r.fulfill(json({ page: "test", sys: { cpu: 5, mem_used: 1024, mem_total: 4096 }, tasks: {}, inbox: [] }));
    case "/api/sound": return soundDown ? r.fulfill(json({ error: "Windows sound isn't answering." }, 504)) : r.fulfill(json(state()));
    case "/api/sound/media":
    case "/api/sound/mute": { const a = act(u.pathname, body()); return r.fulfill(json(a.body, a.status)); }
    default: return r.fulfill(json({}));
  }
});
const shot = async name => { if (SHOTS) { fs.mkdirSync(SHOTS, { recursive: true }); await page.screenshot({ path: path.join(SHOTS, name + ".png"), fullPage: false }); } };
const card = page.locator("#soundCard");
const text = async () => (await card.textContent()) || "";
const last = () => calls[calls.length - 1] || {};

await page.goto(base + "/");
await page.click('#tabs [data-tab="pc"]');
check("the PC tab starts with a Sound card", await until(page, () => document.querySelector("#main .sec")?.textContent === "Sound" && document.querySelectorAll("#soundCard .snd").length === 2));
check("it names what is playing, and where", (await text()).includes("A very long video title") && (await text()).includes("Chrome · Some Channel · Playing") && (await text()).includes("Night Drive"));
check("a long title is cut, not wrapped past the card", await card.locator(".snd .title").first().evaluate(el => el.scrollWidth > el.clientWidth && el.getBoundingClientRect().height < 30));
check("skip buttons only where the app offers them", (await card.locator('[data-media="0|Chrome"][data-act="prev"]').count()) === 0
  && (await card.locator('[data-media="0|Chrome"][data-act="next"]').count()) === 1 && (await card.locator('[data-media="1|Spotify.exe"][data-act="prev"]').count()) === 1);
check("buttons are big enough to tap", await card.locator(".mbtn").first().evaluate(el => el.getBoundingClientRect().width >= 40 && el.getBoundingClientRect().height >= 40));
await shot("sound-playing");

// Pause one.
await card.locator('[data-media="0|Chrome"][data-act="pause"]').tap();
check("Pause is sent for that one thing", await until(page, () => document.querySelector('#soundCard [data-media="0|Chrome"][data-act="play"]')) && last().id === "0|Chrome" && last().action === "pause");
check("the other keeps playing", (await card.locator('[data-media="1|Spotify.exe"][data-act="pause"]').count()) === 1 && (await text()).includes("Paused"));
check("with one thing left playing there is no Pause all", (await card.locator('[data-snd="pauseall"]').count()) === 0);
await card.locator('[data-media="0|Chrome"][data-act="play"]').tap();
check("Play starts it again", await until(page, () => document.querySelector('#soundCard [data-media="0|Chrome"][data-act="pause"]')) && last().action === "play");
await card.locator('[data-snd="pauseall"]').tap();
check("Pause all pauses both", await until(page, () => document.querySelectorAll('#soundCard [data-act="play"]').length === 2) && last().action === "pause_all");

// Mute everything, then bring back exactly those.
check("the outputs button counts what is on", (await card.locator('[data-snd="outs"]').textContent()) === "Outputs (2 of 3 on)");
check("no Bring sound back before Hangar muted anything", (await card.locator('[data-snd="restore"]').count()) === 0);
await card.locator('[data-snd="muteall"]').tap();
check("Mute everything mutes the two that were on", await until(page, () => document.querySelector('#soundCard [data-snd="restore"]')) && last().muted === true && last().id === undefined
  && pc.outputs.every(o => o.muted) && pc.quiet.ids.join() === "hs,mon");
check("it says how many", ((await page.locator("#toast").textContent()) || "").includes("Muted 2 outputs."));
check("it says what Bring sound back will do", (await text()).includes("Hangar muted 2 outputs") && (await text()).includes("switches on only those"));
check("Mute everything goes away once all are muted", (await card.locator('[data-snd="muteall"]').count()) === 0);
await shot("sound-muted");
await card.locator('[data-snd="outs"]').tap();
check("Outputs opens the list", await until(page, () => document.querySelectorAll("#soundCard .outs [data-out]").length === 3));
check("it marks which ones Hangar muted", (await card.locator(".outs .row").nth(0).textContent()).includes("muted by Hangar") && !(await card.locator(".outs .row").nth(2).textContent()).includes("muted by Hangar"));
check("an output's name is shown as text", (await card.locator(".outs .row").nth(2).locator(".title").textContent()) === "Music (Mixer) <b>");
await shot("sound-outputs");
await card.locator('[data-snd="restore"]').tap();
check("Bring sound back unmutes only what Hangar muted", await until(page, () => !document.querySelector('#soundCard [data-snd="restore"]')) && last().muted === false
  && !pc.outputs[0].muted && !pc.outputs[1].muted && pc.outputs[2].muted);
check("and says how many came back", ((await page.locator("#toast").textContent()) || "").includes("2 outputs back on."));

// One output by hand.
await card.locator('.outs [data-out="mon"]').tap();
check("one output mutes by itself", await until(page, () => document.querySelector('#soundCard .outs [data-out="mon"]')?.textContent === "Unmute") && last().id === "mon" && last().muted === true);
check("a hand-muted output is not Hangar's to bring back", pc.quiet === null && (await card.locator('[data-snd="restore"]').count()) === 0);
await card.locator('.outs [data-out="mix"]').tap();
check("an output muted before can be switched on", await until(page, () => document.querySelector('#soundCard .outs [data-out="mix"]')?.textContent === "Mute") && last().id === "mix" && last().muted === false);
check("the list stays open across the page's refreshes", await page.evaluate(async () => { await refresh(); return document.querySelectorAll("#soundCard .outs [data-out]").length === 3; }));

// Nothing playing, and Windows not answering.
pc.media = [];
await page.evaluate(async () => { await loadSound(); renderPC(); });
check("says so when nothing is playing", (await text()).includes("Nothing is playing on the PC."));
soundDown = true;
await page.evaluate(async () => { await loadSound(); renderPC(); });
check("a sound failure shows Hangar's message and the rest of the tab stays", (await text()).includes("Windows sound isn't answering.") && (await page.locator("#main").textContent()).includes("This PC"));
await shot("sound-down");

check("no page errors", problems.length === 0, problems.join(" | "));
await browser.close();
process.exit(failed ? 1 : 0);
