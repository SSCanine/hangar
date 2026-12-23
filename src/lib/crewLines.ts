// Reading a list that lives in someone else's app, page by page: a shared chat, or the messages
// between two linked Claudes. The rules only; the views do the asking.

export interface Page<T> {
  /** How many there are in all. */
  total: number;
  /** The place of the first line in this page. */
  start: number;
  lines: T[];
}

export interface Read<T> {
  /** The place of the first line here. */
  base: number;
  lines: T[];
}

export const nothing = { base: 0, lines: [] };
export const endOf = (r: Read<unknown>): number => r.base + r.lines.length;

/** Where to read from next. The last `again` lines are read again: Claude's reply is one line that
 *  grows while it works, and a message between the Claudes changes from waiting to sent. */
export const nextAfter = (r: Read<unknown>, again: number): number => Math.max(r.base, endOf(r) - again);

/** What is known once a page has come in. The same object when nothing changed. */
export function addPage<T>(r: Read<T>, p: Page<T>): Read<T> {
  // Shorter than before: another transcript, or a new link. Start over.
  if (p.total < endOf(r)) return nothing as Read<T>;
  if (!p.lines.length) return r;
  if (!r.lines.length || p.start < r.base || p.start > endOf(r)) return { base: p.start, lines: p.lines };
  const kept = p.start - r.base;
  if (kept + p.lines.length === r.lines.length && JSON.stringify(r.lines.slice(kept)) === JSON.stringify(p.lines)) return r;
  return { base: r.base, lines: [...r.lines.slice(0, kept), ...p.lines] };
}

/** Reads on until nothing is missing (at most `most` pages at a time). `alive` false = stop, the
 *  view shows something else by now. */
export async function catchUp<T, P extends Page<T>>(read: Read<T>, again: number, ask: (after: number) => Promise<P | null>, alive: () => boolean, most = 25): Promise<{ read: Read<T>; page: P | null }> {
  let page: P | null = null;
  for (let i = 0; i < most; i++) {
    const p = await ask(i === 0 ? nextAfter(read, again) : endOf(read));
    if (!p || !alive()) break;
    page = p;
    const next = addPage(read, p);
    const on = endOf(next) < p.total && (endOf(next) > endOf(read) || next.lines.length === 0);
    read = next;
    if (!on) break;
  }
  return { read, page };
}
