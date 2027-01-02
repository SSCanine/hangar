// The picture library (pictures.rs): pictures you added, used for chats, projects, tools and themes.

import { invoke } from "@tauri-apps/api/core";
import { create } from "zustand";
import { inTauri } from "./api";
import type { Crop } from "./pictureCrop";
import { mockPictures } from "./pictureMocks";

export type Scope = "chat" | "project" | "tool" | "theme";

export interface Picture {
  id: string;
  name: string;
  created: number;
  /** The square crop. */
  path: string;
  /** The picture it was cut from. */
  original: string | null;
  w: number;
  h: number;
  moving: boolean;
  crop: Crop;
  used: { scope: Scope; key: string; label: string }[];
}

/** A moving picture to play in place of a still copy, showing only `crop`. */
export interface Moving {
  path: string;
  w: number;
  h: number;
  crop: Crop;
}

export interface Library {
  items: Picture[];
  /** "tools/<id>", "themes/<id>" or the path of a chat's or project's copy. */
  moving: Record<string, Moving>;
  added: string | null;
}

export interface PicturesApi {
  list: () => Promise<Library>;
  /** `square` and `original` are picture files as base64. */
  add: (name: string, square: string, original: string, crop: Crop) => Promise<Library>;
  recrop: (id: string, square: string, crop: Crop) => Promise<Library>;
  rename: (id: string, name: string) => Promise<Library>;
  /** Both its files go to the Recycle Bin. */
  remove: (id: string) => Promise<Library>;
  /** Gives something a small copy of a picture; null takes its picture off. */
  give: (to: { scope: Scope; key: string }, copy: { data: string; picture: string; crop: Crop; label: string } | null) => Promise<Library>;
}

const api: PicturesApi = inTauri
  ? {
      list: () => invoke("pictures_list"),
      add: (name, square, original, crop) => invoke("picture_add", { name, square, original, crop }),
      recrop: (id, square, crop) => invoke("picture_recrop", { id, square, crop }),
      rename: (id, name) => invoke("picture_rename", { id, name }),
      remove: (id) => invoke("picture_remove", { id }),
      give: (to, copy) => invoke("picture_give", { to, copy }),
    }
  : mockPictures;

export const useLibrary = create<Library>(() => ({ items: [], moving: {}, added: null }));

const shown =
  <A extends unknown[]>(call: (...a: A) => Promise<Library>) =>
  async (...a: A) => {
    const lib = await call(...a);
    useLibrary.setState(lib, true);
    return lib;
  };

/** Every call brings the whole library back and shows it. */
export const pictures: PicturesApi = {
  list: shown(api.list),
  add: shown(api.add),
  recrop: shown(api.recrop),
  rename: shown(api.rename),
  remove: shown(api.remove),
  give: shown(api.give),
};
