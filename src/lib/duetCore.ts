// Duet hand-offs: a Claude reply can carry a ```duet block, a task worth handing to Claude Duet
// (Anthropic's cloud agent, which works through your claude.ai connectors such as Gmail and
// Google Drive). Hangar shows it as a card: Send copies the prompt with a return note and opens
// Duet; Pull result asks the chat to fetch what Duet saved. Duet has no API, and claude.ai must
// not be scripted, so sending is always copy + open + your own paste.
// Pure: no React, no storage.
import type { SearchChat, SearchHit } from "./chatSearchCore";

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

/** Where a card stands, and what the board lists it by (src-tauri/src/duet_log.rs keeps it). */
export type DuetState = {
  sent?: number;
  pulled?: number;
  done?: number;
  /** Taken off the board. */
  hidden?: number;
  /** When it was written. */
  at?: number;
  account?: string;
  title?: string;
  session_id?: string;
  /** Name of the chat it is from. */
  chat?: string;
  cwd?: string;
};
export type DuetLog = Record<string, DuetState>;
/** null takes a field away. */
export type DuetChange = { [K in keyof DuetState]?: DuetState[K] | null };

export function parseLog(raw: string | null): DuetLog {
  try {
    const v = raw ? JSON.parse(raw) : {};
    return v && typeof v === "object" && !Array.isArray(v) ? (v as DuetLog) : {};
  } catch {
    return {};
  }
}

/** The log with these changes in it. `keep`: only fields a card doesn't have yet (as duet_log.rs does). */
export function changed(log: DuetLog, changes: Record<string, DuetChange>, keep = false): DuetLog {
  const next = { ...log };
  for (const [id, change] of Object.entries(changes)) {
    const card: Record<string, unknown> = { ...next[id] };
    for (const [k, v] of Object.entries(change)) {
      if (v === undefined || (keep && (v === null || k in card))) continue;
      if (v === null) delete card[k];
      else card[k] = v;
    }
    next[id] = card as DuetState;
  }
  return next;
}

export type Stage = "ready" | "sent" | "pulled" | "done";
export const stageOf = (s: DuetState | undefined): Stage => (s?.done ? "done" : s?.pulled ? "pulled" : s?.sent ? "sent" : "ready");

/** The body of every ```duet block in a message. One shown inside another code block is an example, not a card. */
export function duetBlocks(text: string): string[] {
  const out: string[] = [];
  let open: { fence: string; card: boolean; lines: string[] } | null = null;
  for (const line of text.replace(/\r\n/g, "\n").split("\n")) {
    const m = /^ {0,3}(`{3,}|~{3,})\s*(.*?)\s*$/.exec(line);
    if (!open) {
      if (m) open = { fence: m[1], card: m[2].split(/\s/)[0] === "duet", lines: [] };
    } else if (m && !m[2] && m[1][0] === open.fence[0] && m[1].length >= open.fence.length) {
      if (open.card) out.push(open.lines.join("\n"));
      open = null;
    } else open.lines.push(line);
  }
  return out;
}

/** One card on the board. */
export interface BoardCard {
  id: string;
  state: DuetState;
  /** The card itself. Missing when its chat is gone: the log only keeps the title. */
  body?: string;
  why?: string;
  /** The message it is in. */
  from?: { chat: SearchChat; hit: SearchHit };
}

/** Every card in the chats, each once. Chats come newest first, and a resumed chat repeats older messages. */
export function cardsIn(chats: SearchChat[]): Map<string, { task: DuetTask; body: string; chat: SearchChat; hit: SearchHit }> {
  const out = new Map<string, { task: DuetTask; body: string; chat: SearchChat; hit: SearchHit }>();
  for (const chat of chats)
    for (const hit of chat.hits)
      for (const body of duetBlocks(hit.snippet)) {
        const task = parseDuet(body);
        if (task && !out.has(task.id)) out.set(task.id, { task, body, chat, hit });
      }
  return out;
}

/** What the log should know of each card found. */
export function facts(found: ReturnType<typeof cardsIn>): Record<string, DuetChange> {
  return Object.fromEntries(
    [...found].map(([id, c]) => [id, { at: Date.parse(c.hit.at) || undefined, title: c.task.title, session_id: c.chat.session_id, chat: c.chat.title, cwd: c.chat.cwd }]),
  );
}

/** The board: everything in the log, newest first, with the card itself where its chat is still there. */
export function boardCards(log: DuetLog, found: ReturnType<typeof cardsIn>): BoardCard[] {
  return Object.entries(log)
    .map(([id, state]): BoardCard => {
      const c = found.get(id);
      return { id, state, body: c?.body, why: c?.task.why, from: c && { chat: c.chat, hit: c.hit } };
    })
    .sort((a, b) => (b.state.at ?? b.state.sent ?? 0) - (a.state.at ?? a.state.sent ?? 0));
}

export const cardTitle = (c: BoardCard) => c.state.title || "A card from before the board";

/** Cards with every typed word in their title, tag, reason or chat name. */
export function matching(cards: BoardCard[], query: string): BoardCard[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return cards.filter((c) => {
    const text = `${cardTitle(c)} ${c.id} ${c.why ?? ""} ${c.state.chat ?? ""} ${c.state.account ?? ""}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
}
