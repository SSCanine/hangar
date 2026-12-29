// Unsent text (and attached files) per message box, so switching chats, pages or tabs, or
// restarting the app, never wipes what you had started to type. Pure: the storage is passed in.

export interface Draft {
  text: string;
  /** Attached file paths, for boxes that take files. */
  files?: string[];
  /** When it was last typed in (ms). */
  at: number;
}

export type Drafts = Record<string, Draft>;

/** Drafts older than this are dropped when the list is read, so a forgotten chat doesn't keep one forever. */
export const MAX_AGE = 30 * 24 * 3600 * 1000;
/** The most drafts kept; the oldest go first. */
export const MAX_COUNT = 200;

const empty = (d: Partial<Draft> | undefined) => !d || (!d.text?.trim() && !d.files?.length);

/** Parses saved drafts, skipping anything malformed, too old, or over the limit. */
export function parseDrafts(raw: string | null, now: number): Drafts {
  if (!raw) return {};
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    return {};
  }
  if (!data || typeof data !== "object") return {};
  const ok: [string, Draft][] = [];
  for (const [k, v] of Object.entries(data as Record<string, unknown>)) {
    const d = v as Partial<Draft>;
    if (!d || typeof d.text !== "string" || typeof d.at !== "number" || now - d.at > MAX_AGE) continue;
    const files = Array.isArray(d.files) ? d.files.filter((f): f is string => typeof f === "string") : undefined;
    if (empty({ text: d.text, files })) continue;
    ok.push([k, files?.length ? { text: d.text, files, at: d.at } : { text: d.text, at: d.at }]);
  }
  ok.sort((a, b) => b[1].at - a[1].at);
  return Object.fromEntries(ok.slice(0, MAX_COUNT));
}

/** Sets one box's draft; an empty one is removed. Returns the same object when nothing changed. */
export function withDraft(all: Drafts, key: string, patch: { text?: string; files?: string[] }, now: number): Drafts {
  const old = all[key];
  const text = patch.text ?? old?.text ?? "";
  const files = patch.files ?? old?.files ?? [];
  if (empty({ text, files })) {
    if (!old) return all;
    const rest = { ...all };
    delete rest[key];
    return rest;
  }
  if (old && old.text === text && sameList(old.files ?? [], files)) return all;
  return { ...all, [key]: files.length ? { text, files, at: now } : { text, at: now } };
}

/** A chat that continued under a new id takes its draft along. Text already under the new id is kept first. */
export function movedDraft(all: Drafts, from: string, to: string, now: number): Drafts {
  const d = all[from];
  if (!d || from === to) return all;
  const rest = { ...all };
  delete rest[from];
  const there = rest[to];
  const text = there?.text.trim() ? (d.text.trim() ? `${there.text}\n\n${d.text}` : there.text) : d.text;
  const files = [...(there?.files ?? []), ...(d.files ?? []).filter((f) => !there?.files?.includes(f))];
  return withDraft(rest, to, { text, files }, now);
}

function sameList(a: string[], b: string[]) {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

/** Keep edits made while a Crew message was in flight. */
export function afterSend(current: string, sent: string): string {
  if (!current.startsWith(sent)) return current;
  return current.slice(sent.length).trimStart();
}
