// Places in a chat: where you had scrolled to, your own messages above the view, and the message a
// search found. Plain functions, so they can be tested.

/** The open chat as it is saved: its id, and its session in case the id changed since. */
export interface OpenChat {
  id: string;
  session_id: string;
}

/** The listed chat a saved one is now: by id, else by its session. */
export function reopened(saved: OpenChat | null, chats: OpenChat[]): string | null {
  if (!saved) return null;
  if (chats.some((c) => c.id === saved.id)) return saved.id;
  return (saved.session_id && chats.find((c) => c.session_id === saved.session_id)?.id) || null;
}

/** How close to the end (in pixels) still counts as being there, so new replies are followed. */
export const NEAR_END = 48;

export function atEnd(b: { scrollTop: number; scrollHeight: number; clientHeight: number }): boolean {
  return b.scrollHeight - b.clientHeight - b.scrollTop <= NEAR_END;
}

/** Space kept above a message the chat jumps to. */
export const GAP = 12;

/** The nearest of your messages above the view (`tops`: where each starts, in order), or null. */
export function mineAbove(tops: number[], scrollTop: number): number | null {
  // A few pixels of slack: after a jump the message starts GAP below the top, so it isn't above it.
  return tops.filter((t) => t < scrollTop - 4).pop() ?? null;
}

/** Which message is at the top of the view: the last one that starts at or above it. */
export function topmost(tops: number[], scrollTop: number): number {
  return Math.max(0, tops.filter((t) => t <= scrollTop).length - 1);
}

/** A message to show, as the chat search knows it. */
export interface Jump {
  /** The chat it is in. */
  id: string;
  role: string;
  at: string;
}

/** Where a found message is in the loaded ones, or -1 when it is older than all of them. A reply
 * saved in several pieces shows as one message with the first piece's time, so it is the last one
 * that had started by then. */
export function jumpIndex(msgs: { role: string; at: string }[], to: Pick<Jump, "role" | "at">): number {
  const when = Date.parse(to.at);
  let best = -1;
  msgs.forEach((m, i) => {
    if (m.role === to.role && Date.parse(m.at) <= when) best = i;
  });
  return best;
}
