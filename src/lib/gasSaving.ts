// Gas saving: one switch for when your limits run low. New chats start on a smaller model with less
// effort, and a long chat offers, once, to go on in a fresh one from a short note.
import { visible } from "./handoffs.ts";
import { stripPasted } from "./pasted.ts";

/** What `claude --model` takes; "" = what Claude Code's own settings say. */
export const MODELS = ["fable", "opus", "sonnet", "haiku"] as const;

/** The model and effort a new chat starts with. `null` = you didn't pick one, so gas saving may. */
export function startsWith(on: boolean, engine: string, usual: string, model: string | null, effort: string | null): { model: string; effort: string } {
  const small = /sonnet|haiku/i.test(usual);
  return {
    model: engine === "codex" ? "" : (model ?? (on && !small ? "sonnet" : "")),
    effort: effort ?? (on ? "medium" : ""),
  };
}

/** From here on a chat is long: this much is read again with every message. */
export const LONG = 120_000;

export const ASK_NOTE =
  "Write a handoff note for a fresh chat that takes over this work. It has seen nothing of what was said here. In under 400 words: the goal, what is done, what was decided and why, what is still open (the next step first), and the files and commands that matter. Leave out passwords and keys. Answer with the note alone, and don't change anything.";

type Said = { role: string; text: string; kind?: string };

/** Where the note stands, read from the conversation itself, so it survives a restart.
 * Going on talking after it makes it out of date: then there is none. */
export function noteIn(msgs: Said[] | null, working: boolean): { state: "none" | "asked" } | { state: "ready"; note: string } {
  const all = (msgs ?? []).filter((m) => m.kind !== "summary");
  const last = all.map((m) => m.role).lastIndexOf("user");
  if (last < 0 || stripPasted(all[last].text).trim() !== ASK_NOTE) return { state: "none" };
  const note = all.slice(last + 1).filter((m) => m.role === "assistant" && m.text.trim()).pop();
  if (working) return { state: "asked" };
  // "Limit reached" is no note: it can be asked for again.
  return note && note.kind !== "error" ? { state: "ready", note: note.text } : { state: "none" };
}

type Keyed = { id: string; session_id: string };
const FIRST = "Go on with the work of an earlier chat";

/** The first message of the fresh chat. It names the old one, so its star can come along. */
export function freshPrompt(from: Keyed, note: string): string {
  const body = visible(note).trim();
  // A fence longer than any in the note, so the note can't end it.
  const fence = "`".repeat(Math.max(3, ...(body.match(/`+/g) ?? []).map((r) => r.length + 1)));
  return `${FIRST} (${from.id} ${from.session_id || "-"}). Below is the note it left.
Check how things are now, tell me in a few lines what is done and what comes next, and wait for my go before you change anything.

${fence}markdown
${body}
${fence}
`;
}

/** What New chat's box holds after this. Words of your own are never replaced, only put below: an
 * earlier prompt (`last`) goes when it was left exactly as it came. */
export function withFresh(prompt: string, typed: string, last: string): string {
  const own = typed.trim();
  return !own || own === last.trim() ? prompt : `${prompt}\n${own}`;
}

/** The chat a first message takes over from, if it is one of these. */
export function takesOver(text: string): Keyed | null {
  const m = text.match(/^Go on with the work of an earlier chat \((\S+) (\S+)\)\. /);
  return m ? { id: m[1], session_id: m[2] === "-" ? "" : m[2] } : null;
}

// Each chat is asked about once. Kept small: the newest 300.
const KEY = "hangar.freshNo";
const saidNo = (): string[] => {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
};
const keep = (k: string) => {
  try {
    localStorage.setItem(KEY, JSON.stringify([...saidNo().filter((x) => x !== k), k].slice(-300)));
  } catch {
    // Asked again next time.
  }
};
const keyOf = (c: Keyed) => c.session_id || c.id;
export const wasAsked = (c: Keyed) => saidNo().includes(keyOf(c));
export const dontAsk = (c: Keyed) => keep(keyOf(c));
/** Its note was taken to New chat, or closed. */
export const wasUsed = (c: Keyed) => saidNo().includes(`${keyOf(c)}:note`);
export const setNoteUsed = (c: Keyed) => keep(`${keyOf(c)}:note`);
