// What a chat asks Hangar for (src-tauri/src/chat_requests.rs), and when a restart that was asked
// for may happen. The rules only; components/ChatRequests.tsx draws and does it.
// No imports: tests/chatRequests.test.ts runs this file straight under Node.

export interface ChatRequest {
  id: string;
  kind: "new" | "update" | "preview" | "ask" | "send";
  from: string;
  engine: "codex" | "claude" | "";
  account: number;
  cwd: string;
  name: string;
  text: string;
  /** The asking chat in Chats ("" when Hangar doesn't know it). */
  chat: string;
  chat_name: string;
  /** What the new chat may do unasked, from Settings: a Claude mode, or "ask" or "never" for Codex. */
  mode: string;
  /** The folder has Claude settings of its own. */
  folder_settings: boolean;
  changes: string[];
  /** A preview: the page, then what else it may reach. */
  urls: string[];
}

/** Who the request says it comes from: any program on this PC can write one. */
export const askedBy = (r: Pick<ChatRequest, "from" | "chat_name">): string => {
  const who = r.from.startsWith("codex:") ? "Codex" : r.from ? "Claude" : "a program on this PC";
  return r.chat_name ? `${who} in “${r.chat_name}”` : who;
};

/** What the new chat may do without asking, for the card. */
export function mayDo(r: Pick<ChatRequest, "engine" | "mode" | "folder_settings">): string {
  if (r.engine === "codex") return `can change files in that folder and run commands there without asking${r.mode === "ask" ? ", and asks before it goes outside" : ""}`;
  if (r.mode === "bypassPermissions") return "can do anything without asking (your setting)";
  const usual = r.mode === "acceptEdits" ? "can change files without asking (your setting)" : "asks before it acts";
  return r.folder_settings ? `${usual}, but this folder has Claude settings of its own that can allow more` : usual;
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** Why the restart has to wait, or null when it can go. Closing Hangar ends Codex's turns and loses
 *  the messages still waiting to be sent. Half-typed text is kept. */
export function restartWaits(codexWorking: number, outbox: Record<string, { state: string }[]>): string | null {
  if (codexWorking) return `${plural(codexWorking, "Codex chat")} still working`;
  const unsent = Object.values(outbox).flat().filter((m) => m.state === "waiting" || m.state === "sending").length;
  return unsent ? `${plural(unsent, "message")} still to be sent` : null;
}

export const RETURN_KEY = "hangar.returnTo";
const RETURN_MS = 10 * 60_000;

/** The chat to open after the restart. An old note (the restart never came) is ignored. */
export function returnTo(saved: string | null, now: number): string | null {
  try {
    const v = JSON.parse(saved ?? "null") as { id?: unknown; at?: unknown } | null;
    return v && typeof v.id === "string" && v.id && typeof v.at === "number" && now - v.at >= 0 && now - v.at < RETURN_MS ? v.id : null;
  } catch {
    return null;
  }
}
