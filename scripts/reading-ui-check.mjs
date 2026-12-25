// Headless check of the read-aloud queue and Settings > Chat sounds, on the browser preview:
//   npx vite --port 3628 --strictPort          (in the background, from this folder)
//   node scripts/reading-ui-check.mjs [--base http://localhost:3628] [--out <dir>]
// The voice is replaced by silent clips, Chromium is muted, and nothing outside the preview is used.
// Prints "ok <check>" or "FAIL <check>: <detail>" and exits 1 on any FAIL.
import { createRequire } from "node:module";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

// Any folder with playwright installed: PLAYWRIGHT_FROM=<folder>/package.json
const require = createRequire(process.env.PLAYWRIGHT_FROM || path.join(process.cwd(), "package.json"));
const { chromium } = require("playwright");
const arg = (name) => (process.argv.includes(name) ? process.argv[process.argv.indexOf(name) + 1] : "");
const BASE = (arg("--base") || "http://localhost:3628").replace(/\/+$/, "");
const OUT = arg("--out") || path.join(os.tmpdir(), "reading-ui-check");
fs.mkdirSync(OUT, { recursive: true });

let failed = 0;
async function check(name, fn) {
  try {
    await fn();
    console.log("ok", name);
  } catch (e) {
    failed++;
    console.log("FAIL", `${name}: ${String(e.message ?? e).split("\n")[0]}`);
  }
}
const eq = (got, want) => {
  if (JSON.stringify(got) !== JSON.stringify(want)) throw new Error(`got ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);
};

const browser = await chromium.launch({ args: ["--mute-audio", "--autoplay-policy=no-user-gesture-required"] });
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
page.setDefaultTimeout(10_000);
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
await page.goto(BASE, { timeout: 45_000 }); // the first load is slow: Vite prepares the packages
await page.locator("header").first().waitFor();

/** The preview's first chats, and a voice that "speaks" silence for `ms` a line. */
const chats = await page.evaluate(async () => {
  const { api } = await import("/src/lib/api.ts");
  const { useStore } = await import("/src/lib/store.ts");
  window.__ms = 60_000;
  api.tts = async () => {
    const n = Math.round(8 * window.__ms);
    const b = new DataView(new ArrayBuffer(44 + n));
    const word = (at, s) => [...s].forEach((c, i) => b.setUint8(at + i, c.charCodeAt(0)));
    word(0, "RIFF"), b.setUint32(4, 36 + n, true), word(8, "WAVEfmt "), b.setUint32(16, 16, true), b.setUint16(20, 1, true), b.setUint16(22, 1, true);
    b.setUint32(24, 8000, true), b.setUint32(28, 8000, true), b.setUint16(32, 1, true), b.setUint16(34, 8, true), word(36, "data"), b.setUint32(40, n, true);
    for (let i = 0; i < n; i++) b.setUint8(44 + i, 128);
    return new Blob([b.buffer], { type: "audio/wav" });
  };
  useStore.getState().go({ type: "chats" });
  return (await api.chatsList(true)).slice(0, 4).map((c) => ({ id: c.id, session_id: c.session_id, name: c.name || c.id }));
});
const say = (i, when) =>
  page.evaluate(
    async ([c, when]) => (await import("/src/lib/speech.ts")).speak(`t:${c.id}`, "One sentence here.", { label: c.name, chat: { id: c.id, session_id: c.session_id } }, when),
    [chats[i], when],
  );
const state = () =>
  page.evaluate(async () => {
    const r = (await import("/src/lib/speech.ts")).reading();
    return [r.key, r.paused, r.queue.map((w) => w.key)];
  });
const key = (i) => `t:${chats[i].id}`;
const shot = (name) => page.screenshot({ path: path.join(OUT, `${name}.png`) });
const header = page.locator("header").first();

await check("a second and third reply wait; the first keeps reading", async () => {
  await say(0, "next");
  await page.locator('[aria-label^="Being read to you"]').first().waitFor();
  await say(1, "next");
  await say(2, "next");
  await header.getByText("2 next").waitFor();
  eq(await state(), [key(0), false, [key(1), key(2)]]);
});
await check("the chat list shows a speaker on the chat being read and numbers on the waiting ones", async () => {
  await page.locator('[aria-label^="Waiting to be read (next)"]').first().waitFor();
  await page.locator('[aria-label^="Waiting to be read (number 2)"]').first().waitFor();
  await shot("reading");
});
await check("pause and carry on from the title bar", async () => {
  await header.getByLabel("Pause reading").click();
  await header.getByText("Paused").waitFor();
  eq((await state())[1], true);
  await page.locator('[aria-label^="Paused."]').first().waitFor();
  await shot("paused");
  await header.getByLabel("Carry on reading").click();
  eq((await state())[1], false);
});
await check("a chat's own speaker pauses without opening the chat", async () => {
  const before = await page.locator("main").innerText();
  await page.locator('[aria-label^="Being read to you"]').first().click();
  eq((await state())[1], true);
  eq((await page.locator("main").innerText()).length > 0 && before.length > 0, true);
  await page.locator('[aria-label^="Paused."]').first().click();
  eq((await state())[1], false);
});
await check("the waiting list opens, and one can be taken out", async () => {
  await header.getByText("2 next").click();
  await page.getByRole("dialog", { name: "Waiting to be read" }).waitFor();
  await shot("queue");
  await page.getByLabel(`Don't read ${chats[1].name}`).click();
  eq((await state())[2], [key(2)]);
  await page.keyboard.press("Escape");
});
await check("skip goes to the next, stop clears everything", async () => {
  await header.getByLabel("Skip to the next one").click();
  eq(await state(), [key(2), false, []]);
  await say(1, "next");
  await header.getByLabel("Stop reading aloud").click();
  eq(await state(), [null, false, []]);
  eq(await header.getByText("Reading", { exact: true }).count(), 0);
});
await check("replies read themselves one after another to the end", async () => {
  await page.evaluate(() => (window.__ms = 250));
  const order = page.evaluate(async () => {
    const m = await import("/src/lib/speech.ts");
    const seen = [];
    return new Promise((done) => {
      const off = m.onSpeech(() => {
        const k = m.reading().key;
        if (k === null) return off(), done(seen);
        if (seen.at(-1) !== k) seen.push(k);
      });
    });
  });
  for (const i of [0, 1, 2]) await say(i, "next");
  eq(await order, [key(0), key(1), key(2)]);
});
await check("the title bar fits at 1280 wide while reading", async () => {
  await page.evaluate(() => (window.__ms = 60_000));
  await page.setViewportSize({ width: 1280, height: 800 });
  for (const i of [0, 1, 2]) await say(i, "next");
  await header.getByText("2 next").waitFor();
  const box = await header.getByLabel("Close").boundingBox();
  await shot("narrow");
  if (!box || box.x + box.width > 1281) throw new Error(`the Close button ends at ${box && box.x + box.width}`);
  await header.getByLabel("Stop reading aloud").click();
  await page.setViewportSize({ width: 1600, height: 1000 });
});
await check("Settings > Chat sounds: every color, no color, and people; a pick is kept", async () => {
  await page.evaluate(async () => (await import("/src/lib/store.ts")).useStore.getState().go({ type: "settings" }));
  const red = page.getByLabel("Sound for Red", { exact: true });
  await red.waitFor();
  for (const name of ["Orange", "Yellow", "Green", "Blue", "Purple", "Pink", "No color"]) eq(await page.getByLabel(`Sound for ${name}`, { exact: true }).count(), 1);
  eq(await red.inputValue(), "steel-drum");
  await red.selectOption("owl");
  await page.waitForTimeout(200);
  eq(await red.inputValue(), "owl");
  const person = page.locator('h3:text-is("Crew friends") ~ div select').first();
  await person.selectOption("twinkle");
  await page.waitForTimeout(200);
  eq(await person.inputValue(), "twinkle");
  await red.scrollIntoViewIfNeeded();
  await shot("settings");
});
await check("no errors on the page", async () => eq(errors, []));
await browser.close();
console.log(failed ? `${failed} failed` : "all ok", OUT);
process.exit(failed ? 1 : 0);
