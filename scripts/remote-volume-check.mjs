// Headless check of the phone page's volume sliders (Hangar's phone remote, PC tab, Sound card),
// of the outputs and of the programs, and of "Lock PC" in the This PC card. All devices and programs here
// are invented.
// Needs no server and touches no real sound: the page is served from src-tauri/remote/index.html and
// /api/* is answered here by a made-up PC with the rules of src-tauri/src/levels.rs.
//   node scripts/remote-volume-check.mjs [--shots <folder>] [--webkit]
// Prints one line per check; exits 1 if any failed.
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

// Playwright comes from this repo or from PLAYWRIGHT_FROM (a folder that has it installed).
const require = createRequire(process.env.PLAYWRIGHT_FROM ? path.join(process.env.PLAYWRIGHT_FROM, "package.json") : import.meta.url);
const { chromium, webkit, devices } = require("playwright");

const here = path.dirname(fileURLToPath(import.meta.url));
const PAGE = fs.readFileSync(process.env.HANGAR_PAGE || path.join(here, "../src-tauri/remote/index.html"), "utf8").replace("__HANGAR_PAGE_VERSION__", "test");
const args = process.argv.slice(2);
const SHOTS = args.includes("--shots") ? args[args.indexOf("--shots") + 1] : "";
const WEBKIT = args.includes("--webkit");
const T = 8000;
const sleep = ms => new Promise(r => setTimeout(r, ms));

// ---------- The made-up PC ----------
const LONG = "Loudspeakers in the big room upstairs (Example Audio 2x4 USB Interface, Second Edition)";
const pc = {
  media: [],
  outputs: [
    { id: "hs", name: "Speakers (Example Headset)", muted: false, volume: 60, default: true, active: true },
    { id: "amp", name: "Living room amplifier (Example Audio USB)", muted: false, volume: 85, default: false, active: true },
    { id: "long", name: LONG, muted: true, volume: 35, default: false, active: false },
  ],
  programs: [
    { id: "br", name: "Example Browser", muted: false, volume: 100, active: true, tabs: true },
    { id: "mp", name: "Music Player", muted: false, volume: 40, active: true },
    { id: "p1", name: "Python", muted: false, volume: 100, active: false, started: 1700000000 },
    { id: "p2", name: "Python", muted: false, volume: 30, active: false, started: 1700010000, covers: 2 },
  ],
  quiet: null,
};
const calls = [];
const holds = {}; // key -> { ticket, n }
let lastTicket = 1000;
let delay = () => 0;  // milliseconds before a level call is answered
const lock = { locked: false, ask: [], locks: 0, error: "" };
let refuse = "";      // an error for the next level calls
let stays = false;     // a sound of the program that was muted before stays so at the next Unmute
let meddle = () => {}; // somebody else at the PC, right before a call is carried out
const other = (key, it) => { const ticket = ++lastTicket; holds[key] = { ticket, n: 0, left: it.volume }; return ticket; }; // a second phone takes hold
function levelCall(kind, b) {
  const list = kind === "o" ? pc.outputs : pc.programs, key = kind + ":" + b.id;
  const it = list.find(x => x.id === b.id);
  if (!it) return { status: 409, body: { error: kind === "o" ? "That output isn't there anymore." : "That program isn't playing sound anymore." } };
  const say = more => ({ status: 200, body: { volume: it.volume, ...(it.usual === undefined ? {} : { usual: it.usual }), superseded: false, changed: false, ...more } });
  meddle(b, it);
  if (b.do === "take") return say({ ticket: other(key, it) });
  const h = holds[key];
  if (!h || h.ticket !== b.ticket || b.n <= h.n) return say({ superseded: true });
  h.n = b.n;
  if (refuse) return { status: 409, body: { error: refuse } };
  const no = () => { h.ticket = 0; return say({ changed: true }); };
  if (it.volume !== h.left) return no();
  if (b.do === "make_usual" && b.level !== it.volume || b.do === "usual" && b.level !== (it.usual ?? it.volume)) return no();
  if (it.usual === undefined && (b.do === "level" || b.do === "usual")) it.usual = it.volume;
  if (b.do === "level") it.volume = b.level;
  if (b.do === "usual") it.volume = it.usual;
  if (b.do === "make_usual") it.usual = it.volume;
  if (b.do === "mute") { it.muted = b.muted; it.partly = !b.muted && stays; stays = false; }
  h.left = it.volume;
  return say();
}

const json = (body, status = 200) => ({ status, contentType: "application/json", body: JSON.stringify(body) });
let failed = false;
const check = (name, ok, extra = "") => { console.log(`${ok ? "ok  " : "FAIL"} ${name}${extra !== "" && !ok ? "  " + extra : ""}`); if (!ok) failed = true; };

const browser = await (WEBKIT ? webkit : chromium).launch({ headless: true, args: WEBKIT ? [] : ["--mute-audio"] });
const context = await browser.newContext({ ...devices["iPhone 15 Pro"], viewport: { width: 393, height: 852 }, serviceWorkers: "block" });
await context.addInitScript(() => { try { localStorage.setItem("hangarRemoteToken", "testtoken"); } catch {} });
const page = await context.newPage();
const problems = [];
page.on("pageerror", e => problems.push(String(e)));
const base = "https://hangar.test";
let soundDelay = 0;
const asked = [];      // what each look at the sound asked for
await page.route(base + "/", r => r.fulfill({ status: 200, contentType: "text/html; charset=utf-8", body: PAGE }));
await page.route(u => u.pathname.startsWith("/api/"), async r => {
  const u = new URL(r.request().url());
  const body = JSON.parse(r.request().postData() || "{}");
  try {
    switch (u.pathname) {
      case "/api/chats": return await r.fulfill(json([]));
      case "/api/overview": return await r.fulfill(json({ page: "test", sys: { cpu: 5, mem_used: 1024, mem_total: 4096 }, tasks: {}, inbox: Array.from({ length: 12 }, (_, i) => ({ id: "i" + i, title: "Example chat " + i, text: "Done.", at: Date.now() / 1000, kind: "done" })) }));
      case "/api/sound": { asked.push(u.search); const s = JSON.stringify({ ...pc, programs: u.search === "?programs=1" ? pc.programs : undefined }); if (soundDelay) await sleep(soundDelay); return await r.fulfill(json(JSON.parse(s))); }
      case "/api/sound/mute": { calls.push({ path: u.pathname, ...body }); const o = pc.outputs.find(x => x.id === body.id); o.muted = body.muted; return await r.fulfill(json({ ...pc, programs: undefined })); }
      case "/api/sound/program":
      case "/api/sound/level": {
        calls.push({ path: u.pathname, ...body });
        const a = levelCall(u.pathname.endsWith("level") ? "o" : "p", body), wait = delay(body);
        if (wait) await sleep(wait);
        return await r.fulfill(json(a.body, a.status));
      }
      case "/api/pc/lock": {
        if (r.request().method() === "GET") return await r.fulfill(json({ locked: lock.locked }));
        if (lock.error) return await r.fulfill(json({ error: lock.error }, 500));
        if (!lock.locked && !body.anyway && lock.ask.length) return await r.fulfill(json({ locked: lock.locked, ask: lock.ask }));
        if (!lock.locked) { lock.locks++; lock.locked = true; }
        return await r.fulfill(json({ locked: true }));
      }
      default: return await r.fulfill(json({}));
    }
  } catch { /* the page is closing */ }
});

const until = async (what, ms = T) => { const end = Date.now() + ms; while (Date.now() < end) { if (await what()) return true; await sleep(30); } return false; };
/** Where something is. The page may be drawing it anew at this very moment, so it is asked again. */
async function boxOf(l) { let b; await until(async () => (b = await l.boundingBox())); return b; }
const shot = async name => { if (SHOTS) { fs.mkdirSync(SHOTS, { recursive: true }); await page.screenshot({ path: path.join(SHOTS, name + ".png") }); } };
const card = page.locator("#soundCard");
const line = id => page.locator(`[data-lv="${id}"]`);
const handle = page.locator(".lvhandle");
const shown = async () => Number(await handle.textContent());
const levels = () => calls.filter(c => c.do === "level");
const idle = () => page.evaluate(() => !LV.hold && !LV.drag);
const vol = id => pc.outputs.find(o => o.id === id).volume;
const reload = () => page.evaluate(async () => { await loadOverview(); await loadSound(); renderPC(); });

// A finger: real touches in Chromium (so the browser itself decides what is a scroll), the mouse in WebKit.
const cdp = WEBKIT ? null : await context.newCDPSession(page);
const finger = {
  x: 0, y: 0,
  async down(x, y) { this.x = x; this.y = y; if (cdp) await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] }); else { await page.mouse.move(x, y); await page.mouse.down(); } },
  async move(x, y, steps = 8) {
    const [x0, y0] = [this.x, this.y];
    for (let i = 1; i <= steps; i++) {
      const p = { x: x0 + (x - x0) * i / steps, y: y0 + (y - y0) * i / steps };
      if (cdp) await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [p] }); else await page.mouse.move(p.x, p.y);
      await sleep(16);
    }
    this.x = x; this.y = y; this.moved = true;
  },
  async up() {
    if (!cdp) return page.mouse.up();
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    if (!this.moved) return;
    // Chromium makes no click of the first made-up tap after a swipe (on an empty page too): spend it on the title.
    this.moved = false;
    await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: 60, y: 20 }] });
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  },
};
const mid = async l => { const b = await boxOf(l); return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; };
const perPoint = async () => { const t = await boxOf(page.locator(".lvtrack")), h = await boxOf(handle); return (t.width - h.width) / 100; };
/** A tap by the same finger. */
async function tap(l) { const m = await mid(l); await finger.down(m.x, m.y); await sleep(30); await finger.up(); await sleep(60); }
/** Drags the handle by `points` percent; `hold` leaves the finger on it. */
async function drag(points, hold = false) {
  const m = await mid(handle), p = await perPoint();
  await finger.down(m.x, m.y);
  await finger.move(m.x + points * p + Math.sign(points) * 6, m.y + 2);
  if (!hold) await finger.up();
}

// ---------- Closed ----------
await page.goto(base + "/");
await page.click('#tabs [data-tab="pc"]');
await page.locator('[data-snd="outs"]').tap();
await until(async () => (await page.locator(".outs .row").count()) === 3);
check("every output is one line with its level and its mute switch", (await page.locator(".outs .lvline .num").allTextContents()).join() === "60%,85%,35%" && (await page.locator("[data-out]").count()) === 3);
check("no slider while all are closed", (await handle.count()) === 0);
check("a long name stays on one line", (await boxOf(line("o:long").locator(".title"))).height < 30);
await shot("1-closed");

// ---------- Open ----------
await line("o:amp").tap();
check("a tap on the line opens its slider at the true level", (await handle.count()) === 1 && (await shown()) === 85);
check("it shows the usual level, with nothing to go back to yet", (await card.textContent()).includes("Usual: 85%") && (await page.locator('[data-lvdo="usual"]').isDisabled()));
const hb = await boxOf(handle);
check("the handle is big enough for a thumb", hb.width >= 44 && hb.height >= 44);
check("nothing is sent by opening it", calls.length === 0);
await line("o:hs").tap();
check("one open at a time", (await handle.count()) === 1 && (await shown()) === 60);
await line("o:hs").tap();
check("a second tap closes it", (await handle.count()) === 0);
await line("o:amp").tap();

// ---------- What must not move it ----------
const tr = await boxOf(page.locator(".lvtrack"));
await page.touchscreen.tap(tr.x + 40, tr.y + tr.height / 2);
await finger.down(tr.x + 60, tr.y + tr.height / 2); await finger.move(tr.x + 160, tr.y + tr.height / 2); await finger.up();
check("a tap or a swipe on the track does nothing", calls.length === 0 && (await shown()) === 85);
await tap(handle);
check("a tap on the handle does nothing", calls.length === 0 && (await idle()));
if (cdp) {
  await page.evaluate(() => { document.querySelector("#main").scrollTop = 0; });
  const m = await mid(handle);
  await finger.down(m.x, m.y); await finger.move(m.x + 4, m.y - 160, 12); await finger.up();
  await sleep(300);
  const top = await page.evaluate(() => document.querySelector("#main").scrollTop + scrollY);
  check("a scroll that starts on the handle scrolls the page and moves nothing", top > 50 && calls.length === 0 && (await shown()) === 85 && (await idle()), `scrolled ${top}`);
  await page.evaluate(() => { document.querySelector("#main").scrollTop = 0; scrollTo(0, 0); });
}

// ---------- Dragging ----------
await drag(-30);
await until(idle);
check("dragging the handle sets the level", vol("amp") === await shown() && Math.abs(vol("amp") - 55) <= 1, `${vol("amp")}`);
check("it takes hold first, then sends numbered levels", calls[0].do === "take" && levels().every((c, i) => c.n === i + 1 && c.ticket === levels()[0].ticket));
check("the usual level stays, with a way back", (await card.textContent()).includes("Usual: 85%") && !(await page.locator('[data-lvdo="usual"]').isDisabled()));
check("the line shows the new level", (await line("o:amp").locator(".num").textContent()) === vol("amp") + "%");
await shot("2-open");
await drag(90);
await until(idle);
check("it stops at 100", vol("amp") === 100 && levels().every(c => c.level <= 100));
await tap(page.locator('[data-lvdo="usual"]'));
await until(idle);
check("Back to usual", vol("amp") === 85 && (await shown()) === 85 && calls.at(-1).do === "usual");
await drag(-20); await until(idle);
await tap(page.locator('[data-lvdo="make_usual"]'));
check("making it usual asks first, with both levels", (await page.locator("#dialog").textContent()).includes(`Make ${vol("amp")}% the usual level?`) && (await page.locator("#dialog").textContent()).includes("85%"));
await tap(page.locator('#dialog [data-r="1"]'));
await until(async () => pc.outputs[1].usual === vol("amp"));
await until(idle);
check("then the mark moves", (await card.textContent()).includes(`Usual: ${vol("amp")}%`));

// ---------- True level, late answers, other phones ----------
pc.outputs[1].volume = 50;
await reload();
check("a change made on the PC appears", (await shown()) === 50);
await drag(-10, true);
await until(() => vol("amp") < 50);
soundDelay = 200;
await until(() => page.evaluate(() => LV.hold.settled === LV.hold.n && LV.hold.want === LV.hold.sent));
const real = vol("amp");
pc.outputs[1].volume = 77; // what an older read would say
const before = await shown();
await page.evaluate(() => refresh());
check("a read that comes in while the finger is down doesn't move it", (await shown()) === before);
soundDelay = 0; pc.outputs[1].volume = real;
await finger.up(); await until(idle);

pc.outputs[1].volume = 50; await reload();
calls.length = 0;
delay = b => b.do === "level" && b.n === 1 ? 700 : 0; // the first answer comes last
await drag(20); await until(idle); await sleep(800);
check("an answer that comes late doesn't move it back", (await shown()) === vol("amp") && vol("amp") >= 69, `${await shown()} ${vol("amp")}`);
delay = () => 0;

await drag(-15, true);
await until(() => vol("amp") < 60);
pc.outputs[1].volume = 25; other("o:amp", pc.outputs[1]);
await finger.move(finger.x - 40, finger.y);
await until(idle);
check("when another phone takes over, this one says so and shows the true level", (await shown()) === 25 && vol("amp") === 25 && (await page.locator("#toast").textContent()).includes("Changed somewhere else"));
await finger.up();

delay = b => b.do === "level" ? 900 : 0; // a slow rise
await drag(40);
await drag(-50);
delay = () => 0;
await until(idle);
check("it can be turned down while it is still going up", vol("amp") < 25 && (await shown()) === vol("amp"), `${vol("amp")}`);

// ---------- Somebody else moves it at the worst moment ----------
// (From here on the page looks only when told to: its own look every 7 seconds could move the handle away
// between finding it and touching it.)
await page.evaluate(() => timers.forEach(clearInterval));
await until(() => page.evaluate(() => !busy));
const amp = pc.outputs[1];
async function stale(real, screen) { amp.volume = screen; await reload(); amp.volume = real; calls.length = 0; } // the page's number is old
await stale(10, 85);
await drag(-8); await until(idle);
check("moved before the finger went down: a drag down goes down from the true level", amp.volume <= 10 && levels().every(c => c.level <= 10) && (await shown()) === amp.volume, `${amp.volume} ${JSON.stringify(levels().map(c => c.level))}`);
await stale(80, 20);
await drag(8); await until(idle);
check("and a drag up goes up from it", amp.volume >= 86 && levels().every(c => c.level >= 80), `${amp.volume} ${JSON.stringify(levels().map(c => c.level))}`);
await stale(10, 85);
delay = b => b.do === "take" ? 500 : 0;
await drag(-6); // lifted before Hangar has answered
await until(() => calls.length > 0);
delay = () => 0;
await until(idle);
check("also when the finger is quicker than the answer", amp.volume < 10 && levels().every(c => c.level < 10), `${amp.volume} ${JSON.stringify(levels().map(c => c.level))}`);

for (const [when, name] of [[b => b.do === "level" && b.n === 1, "right after the finger went down"], [b => b.do === "level" && b.n === 3, "in the middle of the drag"]]) {
  await stale(70, 70);
  meddle = (b, it) => { if (when(b)) it.volume = 12; };
  await drag(-30); await until(idle);
  meddle = () => {};
  check(`moved ${name}: nothing goes over it, and the page says so`, amp.volume === 12 && (await shown()) === 12 && (await page.locator("#toast").textContent()).includes("It is at 12% now"), `${amp.volume} ${await shown()}`);
}
await stale(70, 70);
await drag(-30, true);
await until(() => holds["o:amp"].n >= 2 && amp.volume <= 41);
amp.volume = 12;
await finger.move(finger.x - 4, finger.y, 1);
await finger.up(); await until(idle);
check("moved right before the finger lifts: the same", amp.volume === 12 && (await shown()) === 12, `${amp.volume} ${await shown()}`);

amp.volume = 60; amp.usual = 85; await reload();
await tap(page.locator('[data-lvdo="make_usual"]'));
amp.volume = 5;
await tap(page.locator('#dialog [data-r="1"]'));
await until(async () => (await page.locator("#dialog").textContent()).includes("Make 5%"));
check("the usual level is asked again when it moved before the yes", amp.usual === 85 && (await page.locator("#dialog").textContent()).includes("Make 5% the usual level?"));
await tap(page.locator('#dialog [data-r="0"]'));
check("and a no saves nothing", amp.usual === 85 && (await idle()));

amp.volume = 50; await reload(); calls.length = 0;
delay = b => b.do === "level" ? 600 : 0; refuse = "Windows sound isn't answering.";
await drag(10); await until(idle);
delay = () => 0; refuse = "";
await until(() => calls.at(-1).do === "take");
check("a change that failed is withdrawn, so it can't land later", calls.at(-1).do === "take" && holds["o:amp"].n === 0 && amp.volume === 50);
amp.volume = 20; await reload();

// ---------- Muted, failing, unplugged ----------
await tap(page.locator('[data-out="amp"]'));
await until(async () => (await card.textContent()).includes("Muted. The level can be set"));
await drag(20); await until(idle);
check("moving it doesn't unmute, and it says so", pc.outputs[1].muted && (await card.textContent()).includes("but stays silent"));
await sleep(2700);
await shot("3-muted");
await tap(page.locator('[data-out="amp"]'));
await until(() => !pc.outputs[1].muted);

const was = vol("amp");
refuse = "Windows refused the level: access denied";
await drag(15); await until(idle);
check("a refusal is said, and the slider goes back", (await page.locator("#toast").textContent()).includes("Windows refused the level") && (await until(async () => (await shown()) === was)));
refuse = "";
await sleep(300);

await tap(line("o:long"));
check("the open line shows the whole name", (await boxOf(line("o:long").locator(".title"))).height > 30 && !(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)));
await sleep(5000);
await shot("4-long-name");
await tap(line("o:amp"));
await drag(5, true);
pc.outputs.splice(1, 1);
await finger.move(finger.x - 30, finger.y);
await until(async () => (await handle.count()) === 0);
check("unplugged under the finger: it closes and says why", (await handle.count()) === 0 && (await idle()) && (await page.locator("#toast").textContent()).includes("isn't there anymore") && (await page.locator(".outs .row").count()) === 2);
await finger.up();


// ---------- Programs ----------
await tap(page.locator('[data-snd="outs"]'));
check("the programs are closed until asked for, and not looked up", (await line("p:br").count()) === 0 && (await page.locator('[data-snd="progs"]').textContent()).includes("Programs") && asked.length > 3 && asked.every(a => a === ""));
await tap(page.locator('[data-snd="progs"]'));
await until(async () => (await line("p:br").count()) === 1);
check("each program is one line with its level", (await page.locator(".progs .outs .lvline .num").allTextContents()).join() === "100%,40%,100%,30%" && asked.at(-1) === "?programs=1");
check("two with the same name say since when they run", (await page.locator(".progs .outs").textContent()).split("running since").length === 3);
const prog = id => pc.programs.find(p => p.id === id);
await tap(line("p:br"));
check("a browser says it is one level for all tabs", (await card.textContent()).includes("One level for all its tabs") && !(await card.textContent()).includes("Usual:"));
await tap(line("p:p2"));
check("copies that can't be told apart are named as such", (await card.textContent()).includes("One level for 2 running copies"));
await tap(line("p:mp"));
check("a program that was never changed offers no way back", (await page.locator('[data-lvdo="usual"]').count()) === 0 && (await page.locator('[data-lvdo="full"]').textContent()) === "Turn up to 100%");
calls.length = 0;
await drag(-25); await until(idle);
check("its slider moves the program, not an output", Math.abs(prog("mp").volume - 15) <= 1 && calls.every(c => c.path === "/api/sound/program"), JSON.stringify(calls));
check("then there is a way back to where it was", (await page.locator('[data-lvdo="usual"]').textContent()) === "Back to 40%" && (await card.textContent()).includes("Usual: 40%"));
await sleep(5200);
await shot("5-programs");
await tap(page.locator('[data-lvdo="usual"]')); await until(idle);
check("Back to 40%", prog("mp").volume === 40 && (await shown()) === 40);
await tap(page.locator('[data-lvdo="full"]')); await until(idle);
check("Turn up to 100%, and still back to 40%", prog("mp").volume === 100 && (await page.locator('[data-lvdo="usual"]').textContent()) === "Back to 40%");
await tap(page.locator('[data-lvdo="mute"][data-key="p:mp"]')); await until(idle);
check("a program is muted by itself", prog("mp").muted && pc.outputs.every(o => o.id === "long" || !o.muted) && (await card.textContent()).includes("Muted. The level can be set"));
await tap(page.locator('[data-lvdo="mute"][data-key="p:mp"]')); await until(idle);
check("and unmuted", !prog("mp").muted);
await tap(page.locator('[data-lvdo="mute"][data-key="p:mp"]')); await until(idle);
stays = true;
await tap(page.locator('[data-lvdo="mute"][data-key="p:mp"]')); await until(idle);
await until(async () => (await page.locator('[data-lvdo="unmute"]').count()) === 1);
check("when a part of it stays muted the line says so", (await line("p:mp").textContent()).includes("part of it muted"));
await tap(page.locator('[data-lvdo="unmute"]')); await until(idle);
await until(async () => (await page.locator('[data-lvdo="unmute"]').count()) === 0);
check("and one more tap switches on all of it", !prog("mp").muted && !prog("mp").partly && !(await line("p:mp").textContent()).includes("part of it"));
await drag(-10, true);
await until(async () => (await shown()) < 95);
check("the number on its own line follows the finger", (await line("p:mp").locator(".num").textContent()) === (await shown()) + "%" && (await page.locator('[data-snd="progs"] .num').textContent()).startsWith("4"));
pc.programs.splice(1, 1);
await finger.move(finger.x - 30, finger.y);
await until(async () => (await handle.count()) === 0);
check("a program that ends while open closes cleanly", (await handle.count()) === 0 && (await idle()) && (await page.locator("#toast").textContent()).includes("isn't playing sound anymore"));
await finger.up();

// ---------- Lock PC ----------
await tap(page.locator('[data-snd="progs"]'));
const main = page.locator("#main"), lockBtn = page.locator("#lockPc"), box = page.locator("#dialog");
check("Power is closed until asked for", (await page.locator("#power").count()) === 1 && (await lockBtn.count()) === 0);
await page.evaluate(() => refresh());
await tap(page.locator("#power"));
check("it holds one button, and says unlocking happens at the PC", (await lockBtn.textContent()) === "Lock PC" && (await main.textContent()).includes("Unlocking happens at the PC"));
await sleep(5200);
await shot("6-lock");
lock.ask = ["Example Recorder is open", "Example Mixer is open"];
await tap(lockBtn);
await until(async () => (await box.textContent()).includes("Lock anyway?"));
check("while a recorder is open it asks first, with what would suffer", (await box.textContent()).includes("Example Recorder is open and Example Mixer is open. Lock anyway?") && lock.locks === 0);
await shot("7-lock-question");
await tap(page.locator('#dialog [data-r="0"]'));
await until(async () => (await lockBtn.textContent()) === "Lock PC");
check("Not now locks nothing", lock.locks === 0);
await tap(lockBtn);
await until(async () => (await box.textContent()).includes("Lock anyway?"));
await tap(page.locator('#dialog [data-r="1"]'));
await until(async () => (await main.textContent()).includes("Locked."));
check("a yes locks", lock.locks === 1 && (await lockBtn.count()) === 0);
lock.locked = false; lock.ask = []; await page.evaluate(async () => { await loadLock(); renderPC(); });
check("unlocked at the PC: the page follows", (await lockBtn.count()) === 1);
lock.error = "Windows refused to lock: access denied";
await tap(lockBtn);
await until(async () => (await page.locator("#toast").textContent()).includes("refused to lock"));
check("a refusal is said and it doesn't claim to be locked", (await page.locator("#toast").textContent()).includes("refused to lock") && !(await main.textContent()).includes("Locked."));
lock.error = "";
await until(async () => (await lockBtn.textContent()) === "Lock PC");
await tap(lockBtn);
await until(async () => (await main.textContent()).includes("Locked."));
check("one tap locks when nothing needs the screen", lock.locks === 2 && (await main.textContent()).includes("Windows turns the screens off after a while."));
await sleep(5200);
await shot("8-locked");
lock.locked = false; await page.evaluate(async () => { await loadLock(); renderPC(); });
lock.locked = true; await page.evaluate(async () => { await loadLock(); renderPC(); });
check("locked at the PC: the page says so", (await main.textContent()).includes("Locked."));

// ---------- Other PCs: one output, none, other languages ----------
await tap(page.locator("#power"));
pc.quiet = null; pc.media = [];
pc.outputs = [{ id: "jp", name: "スピーカー (サンプル オーディオ)", muted: false, volume: 55, default: true, active: false }];
await reload();
check("the only output is there at once, without an Outputs button", (await page.locator(".outs .row").count()) === 1 && (await page.locator('[data-snd="outs"]').count()) === 0 && (await page.locator('[data-snd="muteall"]').count()) === 0);
await tap(line("o:jp"));
await drag(-15); await until(idle);
check("its slider works", Math.abs(vol("jp") - 40) <= 1 && (await line("o:jp").textContent()).includes("スピーカー"));
pc.outputs[0].volume = 56; pc.outputs[0].at_usual = true; await reload();
check("as near to the usual level as the output's steps allow counts as usual", (await page.locator('[data-lvdo="usual"]').isDisabled()) && (await page.locator('[data-lvdo="make_usual"]').count()) === 0);
pc.outputs[0].volume = 40; pc.outputs[0].at_usual = false; await reload();
await sleep(5200);
await shot("9-one-output");
pc.outputs[0].muted = true; pc.quiet = { at: Math.floor(Date.now() / 1000), ids: ["jp"], names: [] }; await reload();
check("muted by Hangar, it can be brought back", (await page.locator('[data-snd="restore"]').count()) === 1 && (await card.textContent()).includes("muted by Hangar"));
pc.outputs = []; pc.quiet = null; await reload();
check("a PC without a sound output says so and offers nothing to press", (await card.textContent()).includes("This PC has no sound output right now.") && (await card.locator("button").count()) === 0);
await shot("10-no-output");

check("no page errors", problems.length === 0, problems.join(" | "));
await browser.close();
process.exit(failed ? 1 : 0);
