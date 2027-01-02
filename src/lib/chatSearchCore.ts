// Chat search: what the page does with an answer from the PC (src-tauri/src/chat_search.rs): mark
// the words, name the day, and match a found chat to one in the list. No page in here, so it can be
// tested.

export interface SearchHit {
  /** Which message of the chat. */
  n: number;
  role: "user" | "assistant" | "note";
  at: string;
  snippet: string;
}

export interface SearchChat {
  key: string;
  session_id: string;
  title: string;
  cwd: string;
  engine: "claude" | "codex";
  /** open: a Claude chat or one of Hangar's Codex chats. archived: taken off the list with Done.
   * other: a Codex chat Hangar didn't start. note: wiped, only its note is left. */
  place: "open" | "archived" | "other" | "note";
  last_at: string;
  total: number;
  hits: SearchHit[];
}

export interface SearchFound {
  chats: SearchChat[];
  searched: number;
  messages: number;
}

export type SaidAt = Omit<SearchHit, "snippet"> & { text: string };

export type Who = "" | "you" | "claude" | "codex";

export function saidBy(role: SearchHit["role"], engine: SearchChat["engine"]): string {
  return role === "user" ? "You" : role === "note" ? "Note" : engine === "codex" ? "Codex" : "Claude";
}

/** The words a search looks for: plain words, and "quoted phrases" kept whole. The PC side cuts the
 * query the same way. */
export function searchWords(query: string): string[] {
  const words = [...query.matchAll(/"([^"]*)"?|(\S+)/g)].map((m) => (m[1] ?? m[2]).trim().toLowerCase());
  return [...new Set(words.filter(Boolean))].slice(0, 8);
}

/** `text` cut into pieces with the search words marked (any letter case, overlaps joined). */
export function markParts(text: string, words: string[]): { text: string; hit: boolean }[] {
  const low = text.toLowerCase();
  // A few rare letters get longer in lower case; then the places would not line up.
  if (low.length !== text.length) return [{ text, hit: false }];
  const spans: [number, number][] = [];
  for (const w of words) for (let at = w ? low.indexOf(w) : -1; at >= 0; at = low.indexOf(w, at + w.length)) spans.push([at, at + w.length]);
  spans.sort((a, b) => a[0] - b[0]);
  const parts: { text: string; hit: boolean }[] = [];
  let at = 0;
  for (const [from, to] of spans) {
    if (to <= at) continue;
    const last = parts[parts.length - 1];
    if (from > at) parts.push({ text: text.slice(at, from), hit: false });
    if (from < at && last) last.text += text.slice(at, to);
    else parts.push({ text: text.slice(from, to), hit: true });
    at = to;
  }
  if (at < text.length) parts.push({ text: text.slice(at), hit: false });
  return parts;
}

/** "Today", "Yesterday", "Mar 11", or "Mar 11, 2024" for another year. Empty for no date. */
export function dayLabel(iso: string, now = new Date()): string {
  const d = new Date(iso);
  if (!iso || isNaN(d.getTime())) return "";
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (d.toDateString() === now.toDateString()) return "Today";
  if (d.toDateString() === yesterday.toDateString()) return "Yesterday";
  return d.toLocaleDateString("en-US", { month: "short", day: "numeric", ...(d.getFullYear() === now.getFullYear() ? {} : { year: "numeric" }) });
}

/** "Mar 11, 3:42 PM": when one message was said. */
export function whenLabel(iso: string, now = new Date()): string {
  const day = dayLabel(iso, now);
  return day && `${day}, ${new Date(iso).toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" })}`;
}

/** The chat in the list that a found one is. Only those open as a chat you can write in; everything
 * else can only be read. */
export function listedChat<T extends { session_id: string }>(found: Pick<SearchChat, "session_id" | "place">, list: T[]): T | undefined {
  return found.place === "open" && found.session_id ? list.find((c) => c.session_id === found.session_id) : undefined;
}

const many = (n: number, what: string) => `${n.toLocaleString("en-US")} ${what}${n === 1 ? "" : "s"}`;

/** The line under the search box. */
export function summary(f: SearchFound | null, query: string, busy: boolean): string {
  if (!f) return busy ? "Reading your chats. The first time can take a minute…" : "";
  if (!searchWords(query).length) return `${many(f.searched, "chat")} and ${many(f.messages, "message")} to look through`;
  if (!f.chats.length) return busy ? "Searching…" : `Nothing found in ${many(f.searched, "chat")}`;
  return `${many(f.chats.reduce((s, c) => s + c.total, 0), "message")} in ${many(f.chats.length, "chat")}`;
}
