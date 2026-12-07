// Pictures on Claude chats: one for a single chat, or one for every chat of a project folder.
// Hangar keeps its own small copy (512 px), so the file you picked can move or go away.

export interface ChatThumbs {
  /** Session id (or job id) -> path of the picture. */
  chats: Record<string, string>;
  /** Project folder key -> path of the picture. */
  projects: Record<string, string>;
}

export const NO_THUMBS: ChatThumbs = { chats: {}, projects: {} };

type Keyed = { id: string; session_id: string; cwd: string };

/** A project folder as a key, however it was typed (same rule as chat_thumbs.rs). */
export const projectKey = (cwd: string) => cwd.trim().replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();

/** The chat's own picture, if it has one. */
export const ownThumb = (t: ChatThumbs, c: Keyed) => (c.session_id && t.chats[c.session_id]) || t.chats[c.id] || undefined;

/** The picture of the chat's project folder, if it has one. */
export const projectThumb = (t: ChatThumbs, c: Keyed) => (c.cwd ? t.projects[projectKey(c.cwd)] : undefined);

/** What a chat shows: its own picture, else its project's. */
export const thumbOf = (t: ChatThumbs, c: Keyed) => ownThumb(t, c) ?? projectThumb(t, c);

/** How much of a w x h picture a centered square crop keeps: [sx, sy, side]. */
export function squareCrop(w: number, h: number): [number, number, number] {
  const side = Math.min(w, h);
  return [Math.round((w - side) / 2), Math.round((h - side) / 2), side];
}
