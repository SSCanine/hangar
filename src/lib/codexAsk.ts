// What Codex asks before it goes outside its sandbox (src-tauri/src/codex_ask.rs), as the card says it.
// No imports: tests/codexAsk.test.ts runs this file straight under Node.

export interface CodexAsk {
  id: string;
  /** The chat's id in Chats, and its name. */
  chat: string;
  name: string;
  kind: "command" | "input" | "network" | "files" | "tool";
  /** Codex's own words on why. */
  reason: string;
  text: string;
  cwd: string;
  changes: { path: string; kind: string; diff: string }[];
}

/** The question, and what a yes means. A yes always counts for this one time only. */
export function askWords(a: Pick<CodexAsk, "kind" | "changes">): { title: string; means: string } {
  const files = a.changes.length === 1 ? "this file" : `these ${a.changes.length} files`;
  switch (a.kind) {
    case "command":
      return { title: "Let Codex run this command?", means: "It runs outside the sandbox: it can change files anywhere on this PC and use the internet." };
    case "input":
      return { title: "Let Codex type this into a running program?", means: "The program does what it says, also outside the sandbox." };
    case "network":
      return { title: "Let Codex connect to this address?", means: "It can send and get data there." };
    case "tool":
      return { title: "Let Codex use this connected tool?", means: "The tool works outside the sandbox." };
    case "files":
      return { title: a.changes.every((c) => c.kind === "delete") ? `Let Codex delete ${files}?` : `Let Codex change ${files}?`, means: "Codex needs your yes for this change." };
  }
}

export const changeWord = (kind: string): string => (kind === "add" ? "New" : kind === "delete" ? "Delete" : "Change");
