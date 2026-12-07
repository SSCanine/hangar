// Turns the picture you pick for a chat into the small square copy Hangar keeps.

import { api } from "./api";
import { squareCrop } from "./chatThumbs";

const SIDE = 512;

/** The picture at `path`, cropped to a centered square and shrunk, as base64 JPEG bytes. */
export async function makeThumb(path: string): Promise<string> {
  const bmp = await createImageBitmap(new Blob([await api.imageRead(path)]));
  const [sx, sy, side] = squareCrop(bmp.width, bmp.height);
  const out = Math.min(SIDE, side); // never upscale
  const c = document.createElement("canvas");
  c.width = c.height = out;
  const g = c.getContext("2d");
  if (!g) throw new Error("Couldn't prepare the picture.");
  g.fillStyle = "#14182b"; // see-through PNGs sit on the panel color, not black
  g.fillRect(0, 0, out, out);
  g.imageSmoothingQuality = "high";
  g.drawImage(bmp, sx, sy, side, side, 0, 0, out, out);
  bmp.close();
  const blob = await new Promise<Blob>((ok, bad) => c.toBlob((b) => (b ? ok(b) : bad(new Error("Couldn't prepare the picture."))), "image/jpeg", 0.86));
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
}
