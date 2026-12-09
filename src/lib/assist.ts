// Remote help: a paired person sees (and, if allowed, controls) your screen for a short, watched
// session, or you see theirs. The rules live in Rust (crates/crew/src/assist); this file types the
// commands, holds the small pure helpers the viewer uses, and mocks it all in a plain browser.

import { invoke } from "@tauri-apps/api/core";
import { inTauri } from "./api";
import { parseFrame, type AssistHelping, type AssistInput, type AssistKind, type AssistLogEntry, type AssistSharing, type AssistStatus, type ScreenInfo } from "./assistCore";

export * from "./assistCore";

/** The app's Crew event: remote help changes arrive on it too. */
export const CREW_EVENT = "hangar://crew";


// ---------------------------------------------------------------- mock (plain browser)

const T = Date.now();
const screens: ScreenInfo[] = [
  { name: "Screen 1 (main)", primary: true, w: 2560, h: 1440 },
  { name: "Screen 2", primary: false, w: 1920, h: 1080 },
];
const mockState: AssistStatus = { supported: true, unsupported: "", allowed: false, incoming: null, sharing: null, helping: null };
const mockLog: AssistLogEntry[] = [
  { start: T - 26 * 3600e3, end: T - 26 * 3600e3 + 7 * 60e3, name: "Riley", role: "shared", control: true, how: "You stopped it" },
  { start: T - 3 * 86400e3, end: T - 3 * 86400e3 + 4 * 60e3, name: "Riley", role: "helped", control: false, how: "Riley stopped it" },
];
let mockSeq = 0;

/** Scenarios for previews and UI tests: `?assistMock=ask|control|more|bar|barControl|live|waiting|ended|secure`. */
function scenario(name: string | null) {
  const now = 45_000;
  const sharing: AssistSharing = { id: "x1", peer: "a1", name: "Riley", mode: "view", left_ms: 13 * 60e3 + 22e3, paused: false, screen: 0, screens, rect: { x: 0, y: 0, w: 2560, h: 1440 }, hotkey: true, stop_key: "Ctrl+Alt+End" };
  const helping: AssistHelping = { id: "x2", peer: "a1", name: "Riley", phase: "live", mode: "view", left_ms: 11 * 60e3 + 8e3, asking: null, paused: false, secure: false, screens, screen: 0, note: "", seq: 1, was_live: true };
  switch (name) {
    case "ask":
      mockState.incoming = { id: "x1", peer: "a1", name: "Riley", kind: "view", reason: "Signing in to the bank site", left_ms: now, total_ms: 60e3 };
      break;
    case "control":
      mockState.incoming = { id: "x1", peer: "a1", name: "Riley", kind: "control", reason: "", left_ms: now, total_ms: 60e3 };
      mockState.sharing = sharing;
      break;
    case "more":
      mockState.incoming = { id: "x1", peer: "a1", name: "Riley", kind: "more", reason: "", left_ms: now, total_ms: 60e3 };
      mockState.sharing = { ...sharing, left_ms: 70e3 };
      break;
    case "bar":
      mockState.sharing = sharing;
      break;
    case "barControl":
      mockState.sharing = { ...sharing, mode: "control" };
      break;
    case "live":
      mockState.helping = helping;
      break;
    case "control-live":
      mockState.helping = { ...helping, mode: "control", left_ms: 2 * 60e3 + 40e3 };
      break;
    case "paused":
      mockState.helping = { ...helping, mode: "control", paused: true };
      break;
    case "secure":
      mockState.helping = { ...helping, mode: "control", secure: true };
      break;
    case "waiting":
      mockState.helping = { ...helping, phase: "waiting", asking: "view", screens: [], was_live: false };
      break;
    case "ended":
      mockState.helping = { ...helping, phase: "ended", note: "Riley stopped it" };
      break;
    case "declined":
      mockState.helping = { ...helping, phase: "ended", note: "Riley said no", was_live: false };
      break;
  }
}
if (!inTauri && typeof location !== "undefined") {
  const q = new URLSearchParams(location.search);
  scenario(q.get("assistMock") ?? (q.get("assist") === "ask" ? "ask" : q.get("assist") === "bar" || q.get("assist") === "border" ? "bar" : null));
}

/** A pretend screen for previews: a sign-in page in a browser window. */
async function mockFrame(): Promise<ArrayBuffer> {
  const w = 1600;
  const h = 900;
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const g = c.getContext("2d")!;
  g.fillStyle = "#2a5d8f";
  g.fillRect(0, 0, w, h);
  g.fillStyle = "#1b1b1f";
  g.fillRect(0, h - 48, w, 48);
  g.fillStyle = "#fff";
  g.fillRect(160, 70, 1280, 740);
  g.fillStyle = "#e8e8ec";
  g.fillRect(160, 70, 1280, 64);
  g.fillStyle = "#fff";
  g.fillRect(260, 86, 900, 32);
  g.fillStyle = "#555";
  g.font = "18px sans-serif";
  g.fillText("https://example.com/sign-in", 280, 108);
  g.fillStyle = "#222";
  g.font = "bold 40px sans-serif";
  g.fillText("Sign in", 650, 260);
  g.font = "20px sans-serif";
  g.fillStyle = "#666";
  g.fillText("Email", 560, 330);
  g.strokeStyle = "#aaa";
  g.lineWidth = 2;
  g.strokeRect(560, 345, 480, 52);
  g.fillText("Password", 560, 440);
  g.strokeRect(560, 455, 480, 52);
  g.fillStyle = "#2a6ef2";
  g.fillRect(560, 545, 480, 56);
  g.fillStyle = "#fff";
  g.font = "bold 22px sans-serif";
  g.fillText("Continue", 752, 581);
  // The pointer.
  g.fillStyle = "#000";
  g.beginPath();
  g.moveTo(820, 572);
  g.lineTo(820, 604);
  g.lineTo(829, 596);
  g.lineTo(836, 611);
  g.lineTo(842, 608);
  g.lineTo(835, 594);
  g.lineTo(847, 594);
  g.closePath();
  g.fill();
  const blob = await new Promise<Blob>((r) => c.toBlob((b) => r(b!), "image/jpeg", 0.8));
  const jpeg = new Uint8Array(await blob.arrayBuffer());
  const head = new TextEncoder().encode(JSON.stringify({ seq: ++mockSeq, w, h }));
  const out = new Uint8Array(4 + head.length + jpeg.length);
  new DataView(out.buffer).setUint32(0, head.length, false);
  out.set(head, 4);
  out.set(jpeg, 4 + head.length);
  return out.buffer;
}

const mock: Record<string, (a?: Record<string, unknown>) => unknown> = {
  crew_assist_status: () => structuredClone(mockState),
  crew_assist_allow: (a) => ((mockState.allowed = !!a?.on), null),
  crew_assist_request: (a) => {
    mockState.helping = { id: "x2", peer: String(a?.peer), name: "Riley", phase: "waiting", mode: "view", left_ms: 0, asking: "view", paused: false, secure: false, screens: [], screen: 0, note: "", seq: 0, was_live: false };
    return "x2";
  },
  crew_assist_answer: () => ((mockState.incoming = null), null),
  crew_assist_ask: (a) => (mockState.helping && (mockState.helping.asking = a?.kind as AssistKind), null),
  crew_assist_view_only: () => (mockState.sharing && (mockState.sharing.mode = "view"), null),
  crew_assist_stop: () => {
    mockState.sharing = null;
    mockState.incoming = null;
    if (mockState.helping) mockState.helping = { ...mockState.helping, phase: "ended", note: "You stopped it" };
    return null;
  },
  crew_assist_dismiss: () => ((mockState.helping = null), null),
  crew_assist_input: () => mockState.helping?.paused ?? false,
  crew_assist_screen: (a) => (mockState.helping && (mockState.helping.screen = Number(a?.screen)), null),
  crew_assist_log: () => mockLog,
};

function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (inTauri) return invoke<T>(cmd, args);
  if (cmd === "crew_assist_frame") {
    // One frame, then "nothing new" (as an unchanged screen behaves).
    if (mockSeq > 0) return new Promise((r) => setTimeout(() => r(new ArrayBuffer(4) as T), 1500));
    return mockFrame() as Promise<T>;
  }
  return new Promise((r) => setTimeout(() => r((mock[cmd]?.(args) ?? null) as T), 60));
}

if (import.meta.env.DEV && typeof window !== "undefined") (window as unknown as { __assistMock: unknown }).__assistMock = { state: mockState, scenario };

export const assist = {
  status: () => call<AssistStatus | null>("crew_assist_status"),
  allow: (on: boolean) => call<void>("crew_assist_allow", { on }),
  request: (peer: string, reason: string) => call<string>("crew_assist_request", { peer, reason }),
  answer: (id: string, allow: boolean) => call<void>("crew_assist_answer", { id, allow }),
  ask: (kind: "control" | "more") => call<void>("crew_assist_ask", { kind }),
  viewOnly: () => call<void>("crew_assist_view_only"),
  stop: (id: string) => call<void>("crew_assist_stop", { id }),
  dismiss: () => call<void>("crew_assist_dismiss"),
  input: (events: AssistInput[]) => call<boolean>("crew_assist_input", { events }),
  screen: (screen: number) => call<void>("crew_assist_screen", { screen }),
  frame: async (after: number) => parseFrame(await call<ArrayBuffer>("crew_assist_frame", { after })),
  log: () => call<AssistLogEntry[]>("crew_assist_log"),
};
