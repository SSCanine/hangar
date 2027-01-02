// Browser preview of the picture library: made-up pictures, drawn here and kept until you reload.

import { mockThumbs } from "./chatMocks";
import { pictureInfo } from "./pictureCrop";
import { sampleGif } from "./pictureSample";
import type { Library, Picture, PicturesApi } from "./pictures";

const files = new Map<string, Uint8Array<ArrayBuffer>>();
const copies = new Map<string, { picture: string; label: string; crop: Picture["crop"] }>();
const thumbs = mockThumbs();

export const mockToolPictures: Record<string, string> = {};
export const mockChatThumbs = () => structuredClone(thumbs);
/** The bytes of a made-up picture, if `path` is one. */
export const mockFile = (path: string) => files.get(path)?.slice().buffer;

const bytesOf = (b64: string) => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
let n = 0;
function save(bytes: Uint8Array<ArrayBuffer>): string {
  const path = `C:/preview/pictures/${++n}.${pictureInfo(bytes)?.kind}`;
  files.set(path, bytes);
  return path;
}

async function drawn(w: number, h: number, sky: string, hill: string): Promise<Uint8Array<ArrayBuffer>> {
  const c = new OffscreenCanvas(w, h);
  const g = c.getContext("2d")!;
  g.fillStyle = sky;
  g.fillRect(0, 0, w, h);
  g.fillStyle = "#f2c66d";
  g.beginPath();
  g.arc(w * 0.66, h * 0.35, Math.min(w, h) * 0.14, 0, 7);
  g.fill();
  g.fillStyle = hill;
  g.beginPath();
  g.ellipse(w * 0.3, h * 1.1, w * 0.5, h * 0.5, 0, 0, 7);
  g.fill();
  return new Uint8Array(await (await c.convertToBlob()).arrayBuffer());
}

function picture(name: string, original: Uint8Array<ArrayBuffer>, square?: Uint8Array<ArrayBuffer>, crop?: Picture["crop"]): Picture {
  const { w, h, moving } = pictureInfo(original)!;
  const side = Math.min(w, h);
  const kept = save(original);
  return { id: `p${++n}`, name, created: Date.now() + n, path: square ? save(square) : kept, original: kept, w, h, moving, crop: crop ?? { x: 0, y: 0, side, turns: 0 }, used: [] };
}

let items: Promise<Picture[]> | null = null;
const start = () =>
  Promise.all([drawn(600, 600, "#3b4a8c", "#6ee7a8"), drawn(600, 600, "#7d3b5c", "#2b315c")]).then(([a, b]) => [
    picture("Green hill", a),
    picture("Evening", b),
    picture("Walking bar", sampleGif(96, 96, 8)),
  ]);

/** Makes one change, then works out where each picture is used, as pictures.rs does. */
async function change(edit: (all: Picture[]) => string | void): Promise<Library> {
  const all = await (items ??= start());
  const added = edit(all) ?? null;
  const moving: Library["moving"] = {};
  for (const p of all) p.used = [];
  const places = [
    ...Object.entries(thumbs.chats).map(([key, file]) => ({ scope: "chat" as const, key, shown: file })),
    ...Object.entries(thumbs.projects).map(([key, file]) => ({ scope: "project" as const, key, shown: file })),
    ...Object.keys(mockToolPictures).map((shown) => ({ scope: shown.startsWith("tools/") ? ("tool" as const) : ("theme" as const), key: shown.split("/")[1], shown })),
  ];
  for (const { scope, key, shown } of places) {
    const copy = copies.get(shown);
    const p = all.find((x) => x.id === copy?.picture);
    if (!copy || !p) continue;
    p.used.push({ scope, key, label: copy.label });
    if (p.moving && p.original) moving[shown] = { path: p.original, w: p.w, h: p.h, crop: copy.crop };
  }
  return { items: structuredClone(all).sort((a, b) => b.created - a.created), moving, added };
}

export const mockPictures: PicturesApi = {
  list: () => change(() => {}),
  add: (name, square, original, crop) =>
    change((all) => {
      all.push(picture(name, bytesOf(original), bytesOf(square), crop));
      return all[all.length - 1].id;
    }),
  recrop: (id, square, crop) => change((all) => void Object.assign(all.find((p) => p.id === id)!, { path: save(bytesOf(square)), crop })),
  rename: (id, name) => change((all) => void (all.find((p) => p.id === id)!.name = name)),
  remove: (id) => change((all) => void all.splice(all.findIndex((p) => p.id === id), 1)),
  give: (to, copy) =>
    change(() => {
      const tool = to.scope === "tool" || to.scope === "theme";
      const map = tool ? mockToolPictures : to.scope === "chat" ? thumbs.chats : thumbs.projects;
      const key = tool ? `${to.scope}s/${to.key}` : to.scope === "chat" ? to.key : to.key.replace(/\\/g, "/").toLowerCase();
      delete map[key];
      if (!copy) return;
      map[key] = tool ? `data:image/png;base64,${copy.data}` : save(bytesOf(copy.data));
      copies.set(tool ? key : map[key], copy);
    }),
};
