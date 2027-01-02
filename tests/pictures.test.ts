import { test } from "node:test";
import assert from "node:assert/strict";
import { clampCrop, nameFromFile, pictureInfo, sideOf, sides, sliderOf, turned, viewBox, zoomCrop } from "../src/lib/pictureCrop.ts";
import { sampleGif } from "../src/lib/pictureSample.ts";

const bytes = (...parts: (string | number[])[]) => new Uint8Array(parts.flatMap((p) => (typeof p === "string" ? [...p].map((c) => c.charCodeAt(0)) : p)));

test("a file is known by its first bytes, never by its name", () => {
  const png = bytes([0x89], "PNG\r\n\x1a\n", [0, 0, 0, 13], "IHDR", [0, 0, 1, 0, 0, 0, 0, 200]);
  assert.deepEqual(pictureInfo(png), { kind: "png", w: 256, h: 200, moving: false });
  const jpg = bytes([0xff, 0xd8, 0xff, 0xe1, 0, 4, 1, 2, 0xff, 0xff, 0xc2, 0, 11, 8, 0, 30, 0, 40]);
  assert.deepEqual(pictureInfo(jpg), { kind: "jpg", w: 40, h: 30, moving: false });
  const webp = (flags: number) => bytes("RIFF", [0, 0, 0, 0], "WEBPVP8X", [10, 0, 0, 0, flags, 0, 0, 0, 99, 0, 0, 49, 0, 0]);
  assert.deepEqual(pictureInfo(webp(2)), { kind: "webp", w: 100, h: 50, moving: true });
  assert.equal(pictureInfo(webp(0))?.moving, false);
  for (const not of [bytes(), bytes("<svg/>"), bytes("MZ"), bytes([0xff, 0xd8, 0xff]), png.slice(0, 18), bytes("GIF89a", [0, 0, 0, 0, 0, 0, 0])]) assert.equal(pictureInfo(not), null);
});

test("only a GIF with more than one frame moves", () => {
  assert.deepEqual(pictureInfo(sampleGif(24, 16, 3)), { kind: "gif", w: 24, h: 16, moving: true });
  assert.equal(pictureInfo(sampleGif(24, 16, 1))?.moving, false);
});

test("the square stays on the picture", () => {
  const c = { x: -50, y: 500, side: 100, turns: 0 };
  assert.deepEqual(clampCrop(c, 400, 200, true), { x: 0, y: 100, side: 100, turns: 0 });
  // Bigger than the short side: the whole picture, centered, with room above and below.
  assert.deepEqual(clampCrop({ ...c, side: 9999 }, 400, 200, true), { x: 0, y: -100, side: 400, turns: 0 });
  assert.deepEqual(clampCrop({ ...c, side: 9999 }, 400, 200, false), { x: 0, y: 0, side: 200, turns: 0 });
  assert.equal(clampCrop({ ...c, side: 1 }, 400, 200, true).side, 20);
  assert.equal(clampCrop({ ...c, side: 1 }, 8, 9, true).side, 8, "a tiny picture can't be cropped smaller");
});

test("zooming keeps the point under the pointer in place", () => {
  const c = { x: 100, y: 100, side: 200, turns: 0 };
  const z = zoomCrop(c, 100, 0.25, 0.75, 800, 800, true);
  assert.equal(z.x + 0.25 * z.side, c.x + 0.25 * c.side);
  assert.equal(z.y + 0.75 * z.side, c.y + 0.75 * c.side);
});

test("the zoom slider goes there and back", () => {
  const range = sides(1000, 500, true);
  assert.deepEqual(range, [50, 1000]);
  assert.equal(sliderOf(1000, range), 0);
  assert.equal(sliderOf(50, range), 1);
  assert.ok(Math.abs(sideOf(sliderOf(300, range), range) - 300) < 1e-9);
  assert.equal(sliderOf(8, [8, 8]), 0);
});

test("a moving picture is cropped as it is drawn", () => {
  assert.equal(viewBox({ x: 100, y: 0, side: 200, turns: 0 }, 400, 200), "inset(0% 25% 0% 25%)");
  assert.equal(viewBox({ x: 10, y: 20, side: 50, turns: 0 }, 100, 100), "inset(20% 40% 30% 10%)");
});

test("names and turns", () => {
  assert.equal(nameFromFile("sunset-at_sea.final.JPG"), "sunset at sea.final");
  assert.equal(nameFromFile(".png"), "Picture");
  assert.deepEqual(turned(4, 3, 3), [3, 4]);
  assert.deepEqual(turned(4, 3, 2), [4, 3]);
});
