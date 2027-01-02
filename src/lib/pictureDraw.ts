// Redraws pictures for the picture library. A still picture is never kept as the file you chose:
// it is opened here, in the page, and drawn again, which leaves camera data and location behind.

import { pictureInfo, turned, type Crop } from "./pictureCrop";

/** The longest side of a kept picture, and of the square cut from it. */
const KEEP = 2048;
const SQUARE = 1024;
const MAX_FILE = 64 * 1024 * 1024;
const MAX_PIXELS = 80_000_000;
const MAX_MOVING = 10 * 1024 * 1024;

type Bytes = Uint8Array<ArrayBuffer>;

/** A picture ready to crop and keep. */
export interface Ready {
  bytes: Bytes;
  moving: boolean;
  /** Said once: what was done to a picture that didn't fit as it was. */
  note?: string;
}

/** A picture as drawn: what the cropper shows and what crops are cut from. */
export interface Drawn {
  pic: HTMLCanvasElement;
  /** It may have see-through parts. */
  clear: boolean;
}

function canvas(w: number, h: number): [HTMLCanvasElement, CanvasRenderingContext2D] {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const g = c.getContext("2d");
  if (!g) throw new Error("Couldn't prepare the picture.");
  g.imageSmoothingQuality = "high";
  return [c, g];
}

async function fileOf(c: HTMLCanvasElement, type: "image/png" | "image/jpeg", quality = 0.9): Promise<Bytes> {
  const blob = await new Promise<Blob | null>((ok) => c.toBlob(ok, type, quality));
  if (!blob) throw new Error("Couldn't prepare the picture.");
  return new Uint8Array(await blob.arrayBuffer());
}

/** Checks a file you chose and turns it into what the library keeps. */
export async function prepare(file: File): Promise<Ready> {
  if (file.size > MAX_FILE) throw new Error("That file is over 64 MB.");
  const bytes = new Uint8Array(await file.arrayBuffer());
  const info = pictureInfo(bytes);
  if (!info) throw new Error("Hangar can keep JPEG, PNG, WebP, GIF and BMP pictures.");
  if (info.w * info.h > MAX_PIXELS) throw new Error("That picture is over 80 megapixels.");
  if (info.moving && bytes.length <= MAX_MOVING && Math.max(info.w, info.h) <= KEEP) return { bytes, moving: true };
  const bmp = await createImageBitmap(new Blob([bytes])).catch(() => {
    throw new Error("That picture file is damaged.");
  });
  const k = Math.min(1, KEEP / Math.max(bmp.width, bmp.height));
  const [c, g] = canvas(Math.max(1, Math.round(bmp.width * k)), Math.max(1, Math.round(bmp.height * k)));
  g.drawImage(bmp, 0, 0, c.width, c.height);
  bmp.close();
  return {
    bytes: await fileOf(c, info.kind === "jpg" || info.kind === "bmp" ? "image/jpeg" : "image/png"),
    moving: false,
    note: info.moving ? "That moving picture is over 10 MB or 2048 pixels, so only its first frame is used." : undefined,
  };
}

/** Opens a kept picture (a moving one: its first frame), turned the way you set it. */
export async function draw(bytes: Bytes, turns = 0): Promise<Drawn> {
  const bmp = await createImageBitmap(new Blob([bytes]));
  const [w, h] = turned(bmp.width, bmp.height, turns);
  const [c, g] = canvas(w, h);
  g.translate(w / 2, h / 2);
  g.rotate((turns * Math.PI) / 2);
  g.drawImage(bmp, -bmp.width / 2, -bmp.height / 2);
  bmp.close();
  return { pic: c, clear: pictureInfo(bytes)?.kind !== "jpg" };
}

function cut({ pic }: Drawn, crop: Crop, max: number, back?: string): HTMLCanvasElement {
  const side = Math.max(1, Math.min(max, Math.round(crop.side))); // never blown up
  const [c, g] = canvas(side, side);
  if (back) {
    g.fillStyle = back;
    g.fillRect(0, 0, side, side);
  }
  const k = side / crop.side;
  g.drawImage(pic, -crop.x * k, -crop.y * k, pic.width * k, pic.height * k);
  return c;
}

/** The square the library keeps. */
export function squareOf(d: Drawn, crop: Crop): Promise<Bytes> {
  const room = crop.side > Math.min(d.pic.width, d.pic.height);
  return fileOf(cut(d, crop, SQUARE), d.clear || room ? "image/png" : "image/jpeg");
}

/** The small copy a chat or project (512 px JPEG) or a tool or theme (128 px PNG) shows. */
export function copyOf(d: Drawn, crop: Crop, scope: "chat" | "project" | "tool" | "theme"): Promise<Bytes> {
  if (scope === "tool" || scope === "theme") return fileOf(cut(d, crop, 128), "image/png");
  // See-through parts sit on the panel color, not black.
  return fileOf(cut(d, crop, 512, "#14182b"), "image/jpeg", 0.86);
}

export function toBase64(bytes: Uint8Array): string {
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
}
