// The Sessions panel's rules, kept apart from the window so they can be tested: what a row
// says about its session, and what each key does.

/** One row, as `panel_sessions` (src-tauri/src/recent.rs) returns it. */
export interface PanelSession {
  session_id: string;
  /** Background job id; empty when Claude Code no longer has the job. */
  id: string;
  project: string;
  title: string;
  cwd: string;
  /** done | waiting | working */
  kind: string;
  /** When it last replied, epoch seconds; 0 = not yet. */
  at: number;
  snippet: string;
  /** When you last wrote to it, epoch seconds; 0 = unknown. */
  you_at: number;
  running: boolean;
  /** Live state of a running job: busy, idle or waiting. */
  status: string;
  label: string;
}

export interface PanelSettings {
  /** Accelerator text such as "Ctrl+Alt+S". Empty = the panel is off. */
  hotkey: string;
}

export interface PanelStatus {
  settings: PanelSettings;
  /** Why the key could not be taken (another app has it), when that happened. */
  error: string | null;
}

/** The keys Settings offers. "" is Off. */
export const PANEL_KEYS = ["", "Ctrl+Alt+S", "Ctrl+Alt+A", "Ctrl+Shift+S"];

/** "2 min ago" for an epoch-seconds time; "" when there is none. */
export function ago(sec: number, nowMs: number): string {
  if (!sec) return "";
  const m = Math.max(0, Math.round((nowMs / 1000 - sec) / 60));
  if (m < 1) return "just now";
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  return h < 24 ? `${h} h ago` : `${Math.round(h / 24)} d ago`;
}

/** The word and the light beside a row. A running job's live state wins over the inbox's last word. */
export function rowState(s: Pick<PanelSession, "kind" | "running" | "status">): { text: string; cls: "busy" | "warn" | "on" } {
  if (s.running && s.status === "busy") return { text: "working", cls: "busy" };
  if (s.kind === "waiting" || s.status === "waiting") return { text: "needs you", cls: "warn" };
  if (s.kind === "working") return { text: "working", cls: "busy" };
  return { text: "done", cls: "on" };
}

/** "replied 2 min ago", or when it has not replied yet, "you wrote 1 min ago". */
export function rowWhen(s: Pick<PanelSession, "at" | "you_at">, nowMs: number): string {
  if (s.at) return `replied ${ago(s.at, nowMs)}`;
  if (s.you_at) return `you wrote ${ago(s.you_at, nowMs)}`;
  return "";
}

export type PanelKey =
  | { do: "close" }
  | { do: "send" }
  | { do: "pick"; index: number }
  | { do: "read" }
  | { do: "type" };

/** What a key press means. With nothing typed yet, digits pick a row and R reads; once you are
 *  typing they are just text. Arrows, Enter and Esc always work. */
export function keyAction(
  e: { key: string; ctrlKey?: boolean; altKey?: boolean; metaKey?: boolean },
  st: { typed: string; count: number; sel: number },
): PanelKey {
  if (e.key === "Escape") return { do: "close" };
  if (e.key === "Enter") return { do: "send" };
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    if (!st.count) return { do: "type" };
    return { do: "pick", index: (st.sel + (e.key === "ArrowDown" ? 1 : st.count - 1)) % st.count };
  }
  if (!st.typed && !e.ctrlKey && !e.altKey && !e.metaKey) {
    if (/^[1-9]$/.test(e.key)) {
      const i = Number(e.key) - 1;
      if (i < st.count) return { do: "pick", index: i };
    }
    if (e.key === "r" || e.key === "R") return { do: "read" };
  }
  return { do: "type" };
}

/** Rows for a plain browser (no Hangar behind the page), so the panel can be previewed. */
export function mockPanelSessions(nowMs: number): PanelSession[] {
  const now = nowMs / 1000;
  return [
    { session_id: "a", id: "1", project: "notes-app", title: "search box", cwd: "C:\\work\\notes-app", kind: "done", at: now - 120, snippet: "Search is in: it matches titles and tags, and the tests pass.", you_at: 0, running: true, status: "idle", label: "notes-app · search box" },
    { session_id: "b", id: "2", project: "site", title: "", cwd: "C:\\work\\site", kind: "working", at: 0, snippet: "", you_at: now - 40, running: true, status: "busy", label: "site" },
    { session_id: "c", id: "3", project: "shop", title: "coupon flow", cwd: "C:\\work\\shop", kind: "waiting", at: now - 3600, snippet: "I need your OK to run the coupon migration.", you_at: 0, running: true, status: "waiting", label: "shop · coupon flow" },
  ];
}
