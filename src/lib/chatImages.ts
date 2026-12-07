// Pictures named in chat messages, read from disk once and kept as object URLs for the
// thumbnails and the viewer. A file that is gone stays "gone"; other failures can be retried.

import { api } from "./api";

const TYPES: Record<string, string> = { jpg: "image/jpeg", jpeg: "image/jpeg", png: "image/png", gif: "image/gif", webp: "image/webp", bmp: "image/bmp" };
const cache = new Map<string, Promise<string>>();

/** An object URL for the picture at `path` (rejects when it can't be shown). */
export function imageUrl(path: string): Promise<string> {
  let p = cache.get(path);
  if (!p) {
    p = api.imageRead(path).then((bytes) => {
      const ext = path.split(".").pop()?.toLowerCase() ?? "";
      return URL.createObjectURL(new Blob([bytes], { type: TYPES[ext] ?? "application/octet-stream" }));
    });
    cache.set(path, p);
  }
  return p;
}
