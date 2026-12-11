// Duet hand-offs: a Claude reply can carry a ```duet block, a task worth handing to Claude Duet
// (Anthropic's cloud agent, which works through your claude.ai connectors such as Gmail and
// Google Drive). Hangar shows it as a card: Send copies the prompt with a return note and opens
// Duet; Pull result asks the chat to fetch what Duet saved. Duet has no API, and claude.ai must
// not be scripted, so sending is always copy + open + your own paste.
// Pure: no React, no storage.

export const DUET_URL = "https://claude.ai/duet";
/** The Google Drive folder Duet is asked to save results in. */
export const INBOX_FOLDER = "Duet Inbox";

/** A Google account connected to Claude, as you named it in Settings. */
export interface DuetAccount {
  label: string;
  email: string;
}

/** Settings > Claude Duet (kept in chat-settings.json). */
export interface DuetSettings {
  enabled: boolean;
  accounts: DuetAccount[];
  /** Email of the account Duet works in unless a card says otherwise ("" = not picked yet). */
  default: string;
}

export const NO_DUET: DuetSettings = { enabled: false, accounts: [], default: "" };

export interface DuetTask {
  /** Short stable id from the prompt text, so the same card keeps its id across re-renders. */
  id: string;
  title: string;
  /** One line on why Duet suits it (optional). */
  why: string;
  /** The account the task names (label or email), as written; "" when it names none. */
  account: string;
  prompt: string;
}

/** FNV-1a 32-bit, as 6 base-36 characters. */
export function duetId(text: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h.toString(36).padStart(7, "0").slice(-6);
}

/** Reads a ```duet block body: optional `title:`, `why:` and `account:` header lines, then the prompt. */
export function parseDuet(body: string): DuetTask | null {
  const lines = body.replace(/\r\n/g, "\n").split("\n");
  const head: Record<string, string> = { title: "", why: "", account: "" };
  let i = 0;
  for (; i < lines.length; i++) {
    const m = /^\s*(title|why|account)\s*:\s*(.*)$/i.exec(lines[i]);
    if (!m) break;
    head[m[1].toLowerCase()] = m[2].trim();
  }
  const prompt = lines.slice(i).join("\n").trim();
  if (!prompt) return null;
  const title = head.title || prompt.split("\n")[0].replace(/[#*_`>]/g, "").trim().slice(0, 60);
  return { id: duetId(prompt), title, why: head.why, account: head.account, prompt };
}

export const tag = (t: DuetTask) => `[Duet ${t.id}]`;

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

/** The account named by `want` (label or email), if it is one of yours. */
export function findAccount(accounts: DuetAccount[], want: string): DuetAccount | null {
  if (!want.trim()) return null;
  return accounts.find((a) => same(a.email, want) || same(a.label, want)) ?? null;
}

/** Which account a card starts on: the one it names, else your default, else your only one. */
export function accountFor(t: DuetTask, s: DuetSettings): DuetAccount | null {
  return findAccount(s.accounts, t.account) ?? findAccount(s.accounts, s.default) ?? (s.accounts.length === 1 ? s.accounts[0] : null);
}

/** True when you have more than one account and haven't picked which one Duet uses. */
export const needsDefault = (s: DuetSettings) => s.accounts.length > 1 && !findAccount(s.accounts, s.default);

const who = (a: DuetAccount) => (a.label && !same(a.label, a.email) ? `${a.email} (${a.label})` : a.email);

/** Standing rule on every hand-off: Duet writes emails and messages, you send them yourself. */
export const NO_SEND =
  "Never send email, texts or messages on my behalf, from Gmail or anywhere else, and don't reply to anyone for me. When the task calls for an email or message, write it out in full (To, Subject, body) in your reply and in the result, ready for me to copy and send myself. Reading my mail, for example to watch for a reply, is fine.";

/** What goes on the clipboard: the prompt, which account to work in, and where to leave the result. */
export function duetMessage(t: DuetTask, account: DuetAccount | null): string {
  const lines = [t.prompt, "", "---", NO_SEND];
  if (account) {
    lines.push(
      `Use only my Google account ${who(account)} for this task: read, draft and save in that account, and don't use any other account I have connected. Any email you write is for me to send from ${account.email}.`,
    );
  }
  lines.push(
    `When you finish, save your complete result as a Google Doc titled "${tag(t)} ${t.title}" in a Google Drive folder named "${INBOX_FOLDER}"${account ? ` in ${account.email}` : ""} (create the folder if it is missing). Put everything in it: findings, the full text of any emails or messages you wrote, links and sources, written so another Claude can pick the work up without asking you anything.`,
    `If you can't write to Google Drive, save the result as an unsent Gmail draft${account ? ` in ${account.email}` : ""} addressed to me with the subject "${tag(t)} ${t.title}" instead. Never send it.`,
    "Then tell me in one line that it is ready.",
  );
  return lines.join("\n");
}

/** What Pull result types into the chat the card came from. */
export function pullMessage(t: DuetTask, account: DuetAccount | null): string {
  const where = account ? ` Duet was told to save it in the Google account ${account.email}.` : "";
  return [
    `Duet finished the task "${t.title}" (${tag(t)}).${where} Fetch its result and continue the work here:`,
    `1. Search Google Drive for a doc whose title starts with "${tag(t)}" (folder "${INBOX_FOLDER}") and read it.`,
    `2. If there is none, look in my Gmail drafts (and then my mail) for the subject "${tag(t)}".`,
    `3. If neither turns up, tell me so and stop.${account ? ` Your Google connectors may be signed in to a different account than ${account.email}: if so, say which one, and ask me to paste Duet's reply or to share the "${INBOX_FOLDER}" folder with that account.` : ""}`,
    "Then summarize what Duet found, check anything that matters before relying on it, and carry on with the next step.",
  ].join("\n");
}

/** Cleans settings read from disk or typed in: trims, drops blank and repeated accounts, keeps a valid default. */
export function cleanSettings(raw: unknown): DuetSettings {
  const v = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  const accounts: DuetAccount[] = [];
  for (const a of Array.isArray(v.accounts) ? v.accounts : []) {
    const email = typeof a?.email === "string" ? a.email.trim() : "";
    const label = typeof a?.label === "string" ? a.label.trim() : "";
    if (!email || accounts.some((x) => same(x.email, email))) continue;
    accounts.push({ label: label || email, email });
  }
  const def = typeof v.default === "string" ? v.default.trim() : "";
  return { enabled: v.enabled === true, accounts, default: findAccount(accounts, def)?.email ?? (accounts.length === 1 ? accounts[0].email : "") };
}

export type DuetState = { sent?: number; pulled?: number; account?: string };
export type DuetLog = Record<string, DuetState>;

/** The most hand-offs remembered; the oldest go first. */
export const MAX_LOG = 300;

export function parseLog(raw: string | null): DuetLog {
  try {
    const v = raw ? JSON.parse(raw) : {};
    return v && typeof v === "object" && !Array.isArray(v) ? (v as DuetLog) : {};
  } catch {
    return {};
  }
}

/** Records a hand-off change (sent/pulled time, or the account picked on the card), trimming to MAX_LOG. */
export function mark(log: DuetLog, id: string, change: DuetState): DuetLog {
  const next: DuetLog = { ...log, [id]: { ...log[id], ...change } };
  const ids = Object.keys(next);
  if (ids.length <= MAX_LOG) return next;
  const last = (s: DuetState) => Math.max(s.sent ?? 0, s.pulled ?? 0);
  ids.sort((a, b) => last(next[a]) - last(next[b]));
  for (const old of ids.slice(0, ids.length - MAX_LOG)) delete next[old];
  return next;
}
