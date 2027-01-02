// Sample chats for previewing the Chats view in a plain browser (Vite dev, no Tauri).
import type { InboxItem } from "./api";
import type { ChatRequest } from "./chatRequests";
import type { CodexAsk } from "./codexAsk";
import type { ChatSession, ClaudeConversation, ClaudeMessage } from "./types";

export function mockChats(): ChatSession[] {
  const now = Date.now();
  return [
    {
      id: "a1b2c3d4", session_id: "a1b2c3d4-0000-4000-8000-000000000001", name: "notes app search", cwd: "D:\\Projects\\notes-app",
      kind: "background", status: "busy", state: "working", detail: "Adding the search box", updated: now - 60_000, running: true,
    },
    {
      id: "e5f6a7b8", session_id: "e5f6a7b8-0000-4000-8000-000000000002", name: "dashboard charts", cwd: "D:\\Projects\\dashboard",
      kind: "background", status: "", state: "done", detail: "Shipped the new charts", updated: now - 3 * 3_600_000, running: false,
    },
    {
      id: "c9d0e1f2", session_id: "c9d0e1f2-0000-4000-8000-000000000003", name: "VS Code session", cwd: "D:\\Projects",
      kind: "interactive", status: "idle", state: "", detail: "", updated: now - 600_000, running: true,
    },
    {
      id: "0d1e2f3a", session_id: "0d1e2f3a-0000-4000-8000-000000000004", name: "phone photos", cwd: "D:\\Projects\\notes-app",
      kind: "background", status: "waiting", state: "blocked", detail: "Asked which build to ship", updated: now - 240_000, running: true,
    },
  ];
}

export function mockConversation(sessionId: string, limit = 400): ClaudeConversation {
  const all = mockMessages();
  return { session_id: sessionId, title: "", cwd: "D:\\Projects\\notes-app", path: "", modified: 0, total: all.length, messages: all.slice(-limit) };
}

/** An older part to scroll through (`?longMock` makes it longer than what is read at first). */
function mockOlder(): ClaudeMessage[] {
  const n = typeof location !== "undefined" && new URLSearchParams(location.search).has("longMock") ? 400 : 12;
  return Array.from({ length: n }, (_, i): ClaudeMessage[] => [
    { role: "user", text: `Sorting, step ${i + 1}: what is left to do?`, at: new Date(Date.UTC(2026, 0, 5, 9, i)).toISOString() },
    { role: "assistant", text: `Step ${i + 1} is done.\n\n- pinned notes stay on top\n- the rest sorts by the day you changed it\n- an empty list says so\n\nNext is step ${i + 2}.`, at: new Date(Date.UTC(2026, 0, 5, 9, i, 30)).toISOString() },
  ]).flat();
}

function mockMessages(): ClaudeMessage[] {
  const late: ClaudeMessage[] = [
      { role: "user", text: "What is this error?\n\nAttached files:\n- C:\\Users\\me\\Pictures\\IMG_0042.jpg\n- C:\\Users\\me\\Pictures\\shot two.png\n- D:\\notes\\log.txt", at: "" },
      { role: "user", text: "Attached files:\n- C:\\Users\\me\\Pictures\\solo.png", at: "" },
      { role: "user", text: "Can the notes list get a search box?", at: "" },
      { role: "assistant", text: "Yes. Let me look at how the list is built first.", at: "" },
      { role: "tool", text: "Read: D:\\Projects\\notes-app\\src\\NotesList.tsx", at: "" },
      { role: "tool", text: "Grep: filterNotes", at: "" },
      { role: "tool", text: "Bash: npm test", at: "" },
      { role: "assistant", text: "Done. The list now has a search box:\n\n- type to filter by title or text\n- Esc clears it\n- the tests pass", at: "" },
  ];
  return [...mockOlder(), ...late.map((m, i) => ({ ...m, at: new Date(Date.UTC(2026, 0, 6, 10, i)).toISOString() }))];
}

/** Sample bell messages for previewing the inbox in a plain browser. */
export function mockInbox(): InboxItem[] {
  const now = Date.now() / 1000;
  return [
    {
      id: "m1", at: now - 7200, kind: "done", session_id: "a1b2c3d4-0000-4000-8000-000000000001", cwd: "D:\\Projects\\notes-app", project: "notes-app",
      title: "notes app search",
      text: "The search box is in and merged.\n\n**What changed**\n- The list filters as you type\n- Esc clears the search\n\nI ran the tests and they pass.\n\nresult: Notes now has search; restart the app to get it.",
    },
    {
      id: "m2", at: now - 600, kind: "waiting", session_id: "e5f6a7b8-0000-4000-8000-000000000002", cwd: "D:\\Projects\\dashboard", project: "dashboard",
      title: "dashboard charts", text: "Claude needs your permission to use Bash",
    },
    {
      id: "m3", at: now - 60, kind: "done", session_id: "c9d0e1f2-0000-4000-8000-000000000003", cwd: "D:\\Projects", project: "Projects",
      title: "old build cleanup",
      text: "Nothing has been deleted yet; I need one yes from you first.\n\n**1. Old builds**\n- 14 build folders are older than a month, 4.1 GB in all.\n- They would go to the Recycle Bin.\n\n**2. Logs**\nThe log folder is 300 MB; I left it alone.\n\nReply yes to move the old builds to the Recycle Bin.",
    },
  ];
}

/** Preview only: the first chat has its own picture, and every chat in one folder shares another. */
export function mockThumbs(): { chats: Record<string, string>; projects: Record<string, string> } {
  return { chats: { "a1b2c3d4-0000-4000-8000-000000000001": "C:/preview/own.png" }, projects: { "d:/projects/dashboard": "C:/preview/project.png" } };
}

/** Preview only. */
export function mockProjectList(): { name: string; group: string; path: string }[] {
  return [
    { name: "Notes app", group: "Apps", path: "D:\\Projects\\notes-app" },
    { name: "Dashboard", group: "Apps", path: "D:\\Projects\\dashboard" },
    { name: "Garden planner", group: "Home", path: "D:\\Projects\\garden" },
  ];
}
export function mockProjects(): Record<string, { name: string; group: string; path: string; manual: boolean }> {
  const [notes, dash] = mockProjectList();
  return {
    "a1b2c3d4-0000-4000-8000-000000000001": { ...notes, manual: false },
    "0d1e2f3a-0000-4000-8000-000000000004": { ...notes, manual: true },
    "e5f6a7b8-0000-4000-8000-000000000002": { ...dash, manual: false },
  };
}

/** `?requestMock=new|claude|update|preview` shows a chat's request in a plain browser. */
export function mockRequests(): ChatRequest[] {
  const kind = new URLSearchParams(location.search).get("requestMock");
  const base = { id: "0123456789abcdef", from: "codex:x", account: 1, chat: "", chat_name: "notes app search", urls: [], mode: "default", folder_settings: kind === "claude", changes: [] };
  if (kind === "preview") return [{ ...base, kind, engine: "", cwd: "", name: "", text: "", urls: ["http://localhost:5173/", "http://localhost:8000/"] }];
  if (kind === "update") return [{ ...base, kind, engine: "", cwd: "", name: "", text: "", changes: ["a1b2c3d Clickable files in replies", "b2c3d4e Quieter sounds at night"] }];
  if (kind !== "new" && kind !== "claude") return [];
  return [{ ...base, kind: "new", engine: kind === "new" ? "codex" : "claude", cwd: "D:\\Projects\\notes-app", name: "Search tests", text: "Write tests for the search box in src/NotesList.tsx.\nRun them and fix what fails." }];
}

/** `?askMock=command|files` shows a question from Codex in a plain browser. */
const askStart = typeof location !== "undefined" ? new URLSearchParams(location.search).get("askMock") : null;
const askBase = { chat: "codex:1-x", name: "notes app search", cwd: "D:\\Projects\\notes-app", text: "", changes: [] };
let asksNow: CodexAsk[] =
  askStart === "command"
    ? [{ ...askBase, id: "k1", kind: "command", reason: "Install the test runner the project needs.", text: "npm install --save-dev vitest" + (new URLSearchParams(location.search).has("long") ? "\n[60 empty lines]\n" + "echo line\n".repeat(60) + "echo the end" : "") }]
    : askStart === "files"
      ? [{ ...askBase, id: "k2", kind: "files", reason: "", changes: [{ path: "D:\\Projects\\shared\\config.json", kind: "update", diff: "@@ -1,3 +1,3 @@\n {\n-  \"search\": false\n+  \"search\": true\n }" }, { path: "D:\\Projects\\shared\\old.json", kind: "delete", diff: "" }] }]
      : [];
export const mockAsks = (): CodexAsk[] => asksNow;
export const answerMockAsk = (id: string): void => void (asksNow = asksNow.filter((a) => a.id !== id));
