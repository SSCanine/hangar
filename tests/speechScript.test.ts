import { test } from "node:test";
import assert from "node:assert/strict";
import { PAUSE, packed, sayable, sentences, speechScript } from "../src/lib/speechScript.ts";

const texts = (md: string) => speechScript(md).map((l) => l.text);

test("headings, list items and paragraphs each end as their own sentence", () => {
  const md = "## What changed\n\n- Faster start\n- Fewer clicks\n\nRestart Hangar to see it";
  assert.deepEqual(texts(md), ["What changed.", "Faster start.", "Fewer clicks.", "Restart Hangar to see it."]);
});

test("pauses follow the structure, longest around headings", () => {
  const s = speechScript("Intro line.\n\n## Next steps\n\n- One thing\n- Other thing\n\nClosing line.");
  assert.deepEqual(
    s.map((l) => l.pause),
    [PAUSE.beforeHeading, PAUSE.afterHeading, PAUSE.item, PAUSE.item, 0],
  );
});

test("numbered steps are counted out loud; bold-only lines act as headings", () => {
  assert.deepEqual(texts("**Steps**\n1. Close Hangar\n2. Open it again"), ["Steps.", "First: Close Hangar.", "Second: Open it again."]);
});

test("checkboxes say their state", () => {
  assert.deepEqual(texts("- [x] Built\n- [ ] Tested"), ["Done: Built.", "To do: Tested."]);
});

test("wrapped lines stay one sentence", () => {
  assert.deepEqual(texts("- A long item that\n  wraps onto a second line\n- Short"), ["A long item that wraps onto a second line.", "Short."]);
});

test("code blocks are skipped, even an unclosed one", () => {
  assert.deepEqual(texts("Run this:\n```bash\nnpm run dev\n```\nThen wait."), ["Run this:", "Then wait."]);
  assert.deepEqual(texts("Before.\n```\nhalf a block"), ["Before."]);
});

test("a table is read row by row with its column names", () => {
  const md = "| Voice | Speed | Needs |\n| --- | --- | --- |\n| Kokoro | fast | CPU |\n| Piper | slower | GPU |";
  assert.deepEqual(texts(md), ["Kokoro: fast. Needs: CPU.", "Piper: slower. Needs: GPU."]);
  assert.deepEqual(texts("| Key | Does |\n|---|---|\n| Ctrl+J | Opens the dock |"), ["Ctrl plus J: Opens the dock."]);
});

test("long tables are cut short and say so", () => {
  const rows = Array.from({ length: 15 }, (_, i) => `| row ${i} | x |`).join("\n");
  const t = texts(`| a | b |\n|---|---|\n${rows}`);
  assert.equal(t.length, 13);
  assert.equal(t[12], "Plus 3 more rows.");
});

test("sentences are not cut inside numbers, file names or abbreviations", () => {
  assert.deepEqual(sentences("It took 3.5 seconds. Dr. Smith agreed. Done!"), ["It took 3.5 seconds.", "Dr. Smith agreed.", "Done!"]);
  assert.deepEqual(sentences("Open hangar dot exe now. Then stop"), ["Open hangar dot exe now.", "Then stop"]);
});

test("long paragraphs are cut only between sentences", () => {
  const para = Array.from({ length: 12 }, (_, i) => `This is sentence number ${i} of the paragraph.`).join(" ");
  const lines = speechScript(para, { size: 120 });
  assert.ok(lines.length > 3);
  for (const l of lines) assert.match(l.text, /\.$/);
  assert.equal(lines[0].pause, PAUSE.sentence);
  assert.equal(lines.map((l) => l.text).join(" "), para);
});

test("markup is dropped and links keep their words", () => {
  assert.equal(sayable("**Bold** and _soft_ with [a link](https://x.y/z) 🎉"), "Bold and soft with a link");
  assert.equal(sayable("See https://example.com/a?b=1 for more"), "See a link for more");
});

test("inline code is said when it is sayable", () => {
  assert.equal(sayable("Run `npm run dev` first"), "Run npm run dev first");
  assert.equal(sayable("Edit `speech.ts` and `tools.json`"), "Edit speech dot ts and tools dot json");
  assert.equal(sayable("Call `speak()` or `chats_send`"), "Call speak or chats send");
  assert.equal(sayable("Use `--no-bundle` here"), "Use no-bundle here");
  assert.equal(sayable("It runs `const x = await tts(provider, text)` inside"), "It runs the code shown inside");
});

test("paths say only their last part", () => {
  assert.equal(sayable("Saved to D:\\Code\\apps\\notes\\src\\lib\\speech.ts today"), "Saved to speech dot ts today");
  assert.equal(sayable("See src/lib/speechScript.ts for it"), "See speech Script dot ts for it");
  assert.equal(sayable("The folder D:\\Code\\apps\\notes."), "The folder notes.");
});

test("ports, dates, versions, ranges and units are spoken", () => {
  assert.equal(sayable("Kokoro on :8084 and http://127.0.0.1:5173/x"), "Kokoro on port 80 84 and a link");
  assert.equal(sayable("Listening on 127.0.0.1:4173 now"), "Listening on port 41 73 now");
  assert.equal(sayable("Merged 2026-11-22 as v0.11.1"), "Merged November 22, 2026 as version 0 point 11 point 1");
  assert.equal(sayable("Speed 0.7-1.5, about 10–20 min"), "Speed 0.7 to 1.5, about 10 to 20 minutes");
  assert.equal(sayable("Uses 2.4GB, 1 GB free, ~3 s per clip, 4x faster"), "Uses 2.4 gigabytes, 1 gigabyte free, about 3 seconds per clip, 4 times faster");
});

test("symbols and shorthand become words", () => {
  assert.equal(sayable("PR #84 → main, e.g. A & B vs. C"), "PR number 84 to main, for example, A and B versus C");
  assert.equal(sayable("Start/stop tools — carefully"), "Start slash stop tools, carefully");
  assert.equal(sayable("Needs >= 8 GB, uses <5%, 90%+ is red"), "Needs at least 8 gigabytes, uses less than 5%, 90% or more is red");
  assert.equal(sayable("ComfyUI and GoXLR in WoW."), "Comfy UI and Go XLR in WoW.");
});

test("plain prose passes through untouched", () => {
  const s = "Yes, we can. It's a two-part fix: better text, then a better voice (if you want one).";
  assert.equal(sayable(s), s);
});

test("packed joins short lines for slow voices and keeps the last pause", () => {
  const lines = speechScript("- One\n- Two\n- Three\n\n## Next\n\nDone now.");
  const p = packed(lines, 300);
  assert.deepEqual(p.map((l) => l.text), ["One. Two. Three.", "Next. Done now."]);
  assert.equal(p[0].pause, PAUSE.beforeHeading);
  assert.equal(p[1].pause, 0);
});

test("nothing sayable gives an empty script", () => {
  assert.deepEqual(speechScript("```\ncode only\n```\n\n---\n"), []);
  assert.deepEqual(speechScript("🎉"), []);
});
