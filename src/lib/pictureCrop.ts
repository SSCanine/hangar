// The parts of the picture library that are plain numbers and bytes: what a file is, before anything
// opens it, and the square that is cut out of a picture. No DOM here, so it can be tested.

export interface PictureInfo {
  kind: "jpg" | "png" | "gif" | "webp" | "bmp";
  w: number;
  h: number;
  /** An animated GIF or WebP. */
  moving: boolean;
}

const text = (b: Uint8Array, at: number, n: number) => String.fromCharCode(...b.subarray(at, at + n));

/** What a picture file says it is and how big, from its first bytes; null when Hangar can't keep it. */
export function pictureInfo(b: Uint8Array): PictureInfo | null {
  try {
    const info = read(b, new DataView(b.buffer, b.byteOffset, b.byteLength));
    return info && info.w > 0 && info.h > 0 ? info : null;
  } catch {
    return null; // cut short
  }
}

function read(b: Uint8Array, v: DataView): PictureInfo | null {
  if (b[0] === 0x89 && text(b, 1, 3) === "PNG") return { kind: "png", w: v.getUint32(16), h: v.getUint32(20), moving: false };
  if (/^GIF8[79]a$/.test(text(b, 0, 6))) return { kind: "gif", w: v.getUint16(6, true), h: v.getUint16(8, true), moving: gifFrames(b) > 1 };
  if (text(b, 0, 2) === "BM") return { kind: "bmp", w: Math.abs(v.getInt32(18, true)), h: Math.abs(v.getInt32(22, true)), moving: false };
  if (text(b, 0, 4) === "RIFF" && text(b, 8, 4) === "WEBP") {
    const first = text(b, 12, 4);
    const at = (i: number) => v.getUint16(i, true) | (v.getUint8(i + 2) << 16);
    if (first === "VP8X") return { kind: "webp", w: at(24) + 1, h: at(27) + 1, moving: (b[20] & 2) !== 0 };
    if (first === "VP8 ") return { kind: "webp", w: v.getUint16(26, true) & 0x3fff, h: v.getUint16(28, true) & 0x3fff, moving: false };
    if (first === "VP8L") return { kind: "webp", w: (v.getUint32(21, true) & 0x3fff) + 1, h: ((v.getUint32(21, true) >>> 14) & 0x3fff) + 1, moving: false };
    return null;
  }
  if (b[0] === 0xff && b[1] === 0xd8) {
    for (let i = 2; ; ) {
      if (v.getUint8(i) !== 0xff) return null;
      const m = v.getUint8(i + 1);
      if (m === 0xff) i++;
      else if (m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc) return { kind: "jpg", w: v.getUint16(i + 7), h: v.getUint16(i + 5), moving: false };
      else i += 2 + Math.max(2, v.getUint16(i + 2));
    }
  }
  return null;
}

/** How many frames a GIF has (stops counting at 2). */
function gifFrames(b: Uint8Array): number {
  const table = (flags: number) => (flags & 0x80 ? 3 << ((flags & 7) + 1) : 0);
  let i = 13 + table(b[10]);
  let frames = 0;
  while (i < b.length && frames < 2) {
    if (b[i] === 0x21) i += 2;
    else if (b[i] === 0x2c) {
      frames++;
      i += 11 + table(b[i + 9]);
    } else break;
    while (b[i]) i += b[i] + 1;
    i++;
  }
  return frames;
}

/** The square cut out of a picture, in pixels of the picture after `turns` quarter turns to the right. */
export interface Crop {
  x: number;
  y: number;
  side: number;
  turns: number;
}

/** A w x h picture's size after `turns` quarter turns. */
export const turned = (w: number, h: number, turns: number): [number, number] => (turns % 2 ? [h, w] : [w, h]);

/** The smallest and biggest square. A still picture can be shown whole, with room around it. */
export function sides(w: number, h: number, whole: boolean): [number, number] {
  const short = Math.min(w, h);
  return [Math.min(short, Math.max(16, short / 10)), whole ? Math.max(w, h) : short];
}

/** Keeps the square on the picture: inside it, or centered on it where the square is the bigger one. */
export function clampCrop(c: Crop, w: number, h: number, whole: boolean): Crop {
  const [min, max] = sides(w, h, whole);
  const side = Math.min(max, Math.max(min, c.side));
  const keep = (at: number, size: number) => (side >= size ? (size - side) / 2 : Math.min(size - side, Math.max(0, at)));
  return { ...c, side, x: keep(c.x, w), y: keep(c.y, h) };
}

/** A new size, with the point at (fx, fy) of the square (0 to 1) staying where it is. */
export function zoomCrop(c: Crop, side: number, fx: number, fy: number, w: number, h: number, whole: boolean): Crop {
  const [min, max] = sides(w, h, whole);
  const to = Math.min(max, Math.max(min, side));
  return clampCrop({ ...c, side: to, x: c.x + (c.side - to) * fx, y: c.y + (c.side - to) * fy }, w, h, whole);
}

/** The size on a slider from 0 (biggest square) to 1 (closest) that feels even all the way, and back. */
export const sliderOf = (side: number, [min, max]: [number, number]) => (max > min ? Math.log(max / side) / Math.log(max / min) : 0);
export const sideOf = (t: number, [min, max]: [number, number]) => max * Math.pow(min / max, t);

/** The CSS object-view-box that shows only the crop of a w x h picture. */
export function viewBox(c: Crop, w: number, h: number): string {
  const pc = (n: number, of: number) => `${Number(((n / of) * 100).toFixed(3))}%`;
  return `inset(${pc(c.y, h)} ${pc(w - c.x - c.side, w)} ${pc(h - c.y - c.side, h)} ${pc(c.x, w)})`;
}

/** "sunset-at-sea.JPG" -> "sunset at sea". */
export const nameFromFile = (file: string) =>
  file.replace(/\.[^.]+$/, "").replace(/[-_\s]+/g, " ").trim().slice(0, 80) || "Picture";
