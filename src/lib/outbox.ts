// What happens to messages on their way into a chat: which one goes next, and when one is done.
// The rules only; ChatsView keeps the list and does the sending.

/** How the errors begin that mean "it may have arrived anyway": the same texts as
 *  `chats::unconfirmed` in src-tauri/src/chats.rs. tests/outbox.test.ts compares the two. */
export const CODEX_BUSY = "Codex is still working. Kept for the next turn.";

export const UNCONFIRMED_TEXTS = [
  "Codex delivery was not confirmed. Check the conversation before sending again.",
  "Typed it, but Claude hasn't taken it yet. It may be sitting in the message box: check the Terminal tab.",
  "Started, but couldn't read its id",
  "Continued, but couldn't read the new session's id",
  "Continued, but the new session didn't show up in the list",
];

/** True when a failed send may have reached the chat after all: sending it again could deliver it twice. */
export const isUnconfirmed = (error: string): boolean => UNCONFIRMED_TEXTS.some((t) => error.startsWith(t));

export const UNCONFIRMED_NOTE = "Not confirmed: check the chat before sending it again";

/** The outbox once the transcript has been read (`said` counts copies of a text in it): a message
 *  leaves when the transcript has one more copy than when it was typed. That proof clears an
 *  unconfirmed one too. A waiting or failed one never went, so no copy is its own. Each copy clears
 *  one message: the same words typed twice need two. */
export function settleOutbox<T extends { text: string; state: string; seen: number }>(items: T[], said: (text: string) => number): T[] {
  const words = (t: string) => t.replace(/\s+/g, " ").trim();
  const used = new Map<string, number>();
  const seen = (x: T) => Math.max(x.seen, used.get(words(x.text)) ?? 0);
  const left = items.filter((x) => {
    if (x.state === "waiting" || x.state === "failed" || said(x.text) <= seen(x)) return true;
    used.set(words(x.text), seen(x) + 1);
    return false;
  });
  return left.map((x) => ({ ...x, seen: seen(x) }));
}

/** Retry on one failed message puts back that one alone. The others have their own buttons, and an
 *  unconfirmed one is never sent again. */
export const retryOne = <T extends { key: number; state: string; error?: string }>(items: T[], key: number): T[] =>
  items.map((x) => (x.key === key && x.state === "failed" ? { ...x, state: "waiting", error: undefined } : x));

/** The next message to send, or nothing while an unconfirmed one holds up the rest: its text may
 *  still sit in the message box, and the next one would be glued to it. */
export const nextToSend = <T extends { state: string; idleOnly?: boolean }>(items: T[]): T | undefined =>
  items.some((x) => x.state === "unconfirmed") ? undefined : items.find((x) => x.state === "waiting" && !x.idleOnly) ?? items.find((x) => x.state === "waiting");

/** Is the first waiting message free to go by itself? One behind a failed message stays until you act. */
export const resumes = (items: { state: string }[]): boolean => {
  const i = items.findIndex((x) => x.state === "waiting");
  return i >= 0 && !items.slice(0, i).some((x) => x.state === "failed");
};

/** Did an unconfirmed message just leave the outbox, so that the ones waiting for it can go? */
export const releases = (before: { state: string }[], after: { state: string }[]): boolean => {
  const unsure = (xs: { state: string }[]) => xs.filter((x) => x.state === "unconfirmed").length;
  return unsure(after) < unsure(before) && resumes(after);
};
