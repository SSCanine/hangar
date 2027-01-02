import { test } from "node:test";
import assert from "node:assert/strict";
import { DEFAULT_APPEARANCE, FONTS, PALETTES, SIZES, parseAppearance } from "../src/lib/appearance.ts";

test("nothing saved, or something broken, gives the original look", () => {
  assert.deepEqual(parseAppearance(null), DEFAULT_APPEARANCE);
  assert.deepEqual(parseAppearance("{not json"), DEFAULT_APPEARANCE);
});

test("saved choices come back; unknown ones fall back one by one", () => {
  const a = parseAppearance(JSON.stringify({ palette: "forest", font: "readable", size: "xl", simple: true, calm: true }));
  assert.deepEqual(a, { palette: "forest", font: "readable", size: "xl", simple: true, calm: true, railNotes: false, railChats: false });
  const b = parseAppearance(JSON.stringify({ palette: "neon", font: "readable", size: 3, simple: "yes" }));
  assert.deepEqual(b, { ...DEFAULT_APPEARANCE, font: "readable" });
});

test("every palette sets every color, and ids are unique", () => {
  for (const p of PALETTES.slice(1)) assert.equal(Object.keys(p.colors).length, 11, p.id);
  for (const list of [PALETTES, FONTS, SIZES]) assert.equal(new Set(list.map((x) => x.id)).size, list.length);
});
