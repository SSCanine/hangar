import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { CHAT_COLORS } from "../src/lib/chatColors.ts";
import { DEFAULT_COLOR_SOUNDS, hookSettings, SOUNDS, withSound } from "../src/lib/chatSounds.ts";

const folder = new URL("../public/sounds/", import.meta.url);

test("the hook's catalog lists the same sounds and colors, and every file is there", () => {
  const catalog = JSON.parse(readFileSync(new URL("catalog.json", folder), "utf8"));
  assert.deepEqual(catalog, { sounds: SOUNDS, colors: DEFAULT_COLOR_SOUNDS });
  for (const s of SOUNDS) assert.ok(existsSync(new URL(s.file, folder)), s.file);
});

test("every chat color starts with a different sound", () => {
  const picked = CHAT_COLORS.map((c) => DEFAULT_COLOR_SOUNDS[c.id]);
  assert.equal(new Set(picked).size, CHAT_COLORS.length);
  assert.ok(picked.every((id) => SOUNDS.some((s) => s.id === id)));
});

test("a choice is set and taken off without touching the others", () => {
  const before = { red: "owl", blue: "harp" };
  assert.deepEqual(withSound(before, "red", "coin"), { red: "coin", blue: "harp" });
  assert.deepEqual(withSound(before, "red", null), { blue: "harp" });
  assert.deepEqual(before, { red: "owl", blue: "harp" });
});

test("the hook gets every switch and the color sounds", () => {
  const s = { chime: true, chimeWaiting: false, chimeStyle: "bell", popups: false, colorSounds: { red: "owl" } };
  assert.deepEqual(hookSettings(s), { chime: true, chime_waiting: false, style: "bell", toast: false, colors: { red: "owl" } });
});
