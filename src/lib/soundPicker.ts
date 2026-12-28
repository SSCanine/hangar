// The Sound picker's calls (src-tauri/src/sound_picker.rs), with made-up answers in a plain browser.
import { invoke } from "@tauri-apps/api/core";
import { inTauri } from "./api";

export interface FileHit {
  path: string;
  name: string;
  place: string;
  size: number;
}

export interface OnlineHit {
  title: string;
  creator: string;
  licence: string;
  licence_url: string;
  page: string;
  source: string;
  url: string;
  kind: string;
  ms: number | null;
}

export type Pick = { path: string } | { wav: string } | { online: OnlineHit };

let mockFolders = ["D:\\Sounds"];
const mockHits: FileHit[] = ["Click soft.wav", "Door close.ogg", "Rain loop.mp3"].map((name, i) => ({ path: `D:\\Sounds\\ui\\${name}`, name, place: "ui", size: 40_000 * (i + 1) }));
const mockOnline: OnlineHit[] = [
  { title: "Door slam", creator: "Riley", licence: "CC BY 4.0", licence_url: "https://creativecommons.org/licenses/by/4.0/", page: "https://example.com/1", source: "freesound", url: "https://example.com/1.mp3", kind: "mp3", ms: 1200 },
  { title: "Wooden door, slow creak", creator: "Sam", licence: "CC0", licence_url: "https://creativecommons.org/publicdomain/zero/1.0/", page: "https://example.com/2", source: "freesound", url: "https://example.com/2.mp3", kind: "mp3", ms: 64_000 },
];

export const picker = {
  folders: (): Promise<string[]> => (inTauri ? invoke("picker_folders") : Promise.resolve(mockFolders)),
  setFolders: (folders: string[]): Promise<string[]> => (inTauri ? invoke("picker_set_folders", { folders }) : Promise.resolve((mockFolders = folders))),
  search: (query: string): Promise<{ hits: FileHit[]; more: boolean }> =>
    inTauri ? invoke("picker_search", { query }) : Promise.resolve({ hits: mockHits.filter((h) => h.name.toLowerCase().includes(query.toLowerCase())), more: false }),
  read: (path: string): Promise<ArrayBuffer> => invoke("picker_read", { path }),
  online: (query: string, sell: boolean, page: number): Promise<{ hits: OnlineHit[]; total: number | null; pages: number | null }> =>
    inTauri ? invoke("picker_online", { query, sell, page }) : Promise.resolve({ hits: mockOnline, total: 2, pages: 1 }),
  /** Copies the sound into `dest` and returns the new file. */
  use: (pick: Pick, dest: string, name: string): Promise<string> => (inTauri ? invoke("picker_import", { pick, dest, name }) : Promise.resolve(`${dest}\\${name}.wav`)),
};
