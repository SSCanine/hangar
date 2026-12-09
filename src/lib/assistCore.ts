// Remote help's pure parts: types and the small helpers the viewer uses. No imports, so the tests
// run them directly (tests/assist.test.ts). The commands and the browser mock are in assist.ts.

export type AssistKind = "view" | "control" | "more";
export type AssistMode = "view" | "control";

export interface ScreenInfo {
  name: string;
  primary: boolean;
  w: number;
  h: number;
}

/** A question waiting for you. */
export interface AssistIncoming {
  id: string;
  peer: string;
  name: string;
  kind: AssistKind;
  reason: string;
  left_ms: number;
  total_ms: number;
}

/** Your screen is being shared. */
export interface AssistSharing {
  id: string;
  peer: string;
  name: string;
  mode: AssistMode;
  left_ms: number;
  /** Their input is held back while you use your own mouse or keyboard. */
  paused: boolean;
  screen: number;
  screens: ScreenInfo[];
  rect: { x: number; y: number; w: number; h: number };
  hotkey: boolean;
  stop_key: string;
}

/** You are helping someone. */
export interface AssistHelping {
  id: string;
  peer: string;
  name: string;
  phase: "waiting" | "live" | "ended";
  mode: AssistMode;
  left_ms: number;
  asking: AssistKind | null;
  paused: boolean;
  secure: boolean;
  screens: ScreenInfo[];
  screen: number;
  note: string;
  seq: number;
  /** Their screen was shown at some point (false when they said no or didn't answer). */
  was_live: boolean;
}

export interface AssistStatus {
  supported: boolean;
  unsupported: string;
  allowed: boolean;
  incoming: AssistIncoming | null;
  sharing: AssistSharing | null;
  helping: AssistHelping | null;
}

export interface AssistLogEntry {
  start: number;
  end: number;
  name: string;
  role: "shared" | "helped";
  control: boolean;
  how: string;
}

export type AssistInput =
  | { t: "move"; x: number; y: number }
  | { t: "down"; x: number; y: number; b: number }
  | { t: "up"; x: number; y: number; b: number }
  | { t: "wheel"; x: number; y: number; dx: number; dy: number }
  | { t: "key_down"; code: string }
  | { t: "key_up"; code: string };

export interface AssistFrame {
  seq: number;
  w: number;
  h: number;
  jpeg: Uint8Array;
}

// ---------------------------------------------------------------- pure helpers (tested)

/** The largest `fw` x `fh` box that fits in `cw` x `ch`, centered. */
export function fitRect(cw: number, ch: number, fw: number, fh: number): { x: number; y: number; w: number; h: number } {
  if (cw <= 0 || ch <= 0 || fw <= 0 || fh <= 0) return { x: 0, y: 0, w: 0, h: 0 };
  const s = Math.min(cw / fw, ch / fh);
  const w = Math.round(fw * s);
  const h = Math.round(fh * s);
  return { x: Math.round((cw - w) / 2), y: Math.round((ch - h) / 2), w, h };
}

/** A pointer position over the shown picture as fractions (0 to 1) of their screen. */
export function toFraction(clientX: number, clientY: number, r: { left: number; top: number; width: number; height: number }): { x: number; y: number } | null {
  if (r.width <= 0 || r.height <= 0) return null;
  const x = (clientX - r.left) / r.width;
  const y = (clientY - r.top) / r.height;
  const c = (v: number) => Math.min(1, Math.max(0, Math.round(v * 10000) / 10000));
  return { x: c(x), y: c(y) };
}

/** A browser wheel delta as Windows wheel units (120 a notch, positive = up / right). */
export function wheelUnits(delta: number, mode: number): number {
  // deltaMode 0 = pixels (about 100 a notch), 1 = lines (3 a notch), 2 = pages.
  const notches = mode === 1 ? delta / 3 : mode === 2 ? delta * 3 : delta / 100;
  return Math.max(-1200, Math.min(1200, Math.round(-notches * 120)));
}

/** Keys that never go to the other PC: they don't exist there or the browser can't name them. */
export function sendableKey(code: string): boolean {
  return !!code && code !== "Unidentified" && !code.startsWith("Launch") && !code.startsWith("Browser") && !code.startsWith("Media") && !code.startsWith("Audio");
}

/** Reads `crew_assist_frame` bytes: `[u32 length][JSON {seq,w,h}][JPEG]`; null for "no new frame". */
export function parseFrame(buf: ArrayBuffer): AssistFrame | null {
  if (buf.byteLength < 4) return null;
  const n = new DataView(buf).getUint32(0, false);
  if (!n || 4 + n > buf.byteLength) return null;
  try {
    const head = JSON.parse(new TextDecoder().decode(new Uint8Array(buf, 4, n))) as { seq: number; w: number; h: number };
    const jpeg = new Uint8Array(buf, 4 + n);
    if (!jpeg.length) return null;
    return { seq: head.seq, w: head.w, h: head.h, jpeg };
  } catch {
    return null;
  }
}

/** "4:05" from milliseconds. */
export function clock(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** "12 min" / "45 s": a session's length for the log. */
export function lasted(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${s} s`;
  return `${Math.round(s / 60)} min`;
}

/**
 * Input waiting to go out. Mouse moves between other events collapse into the newest one, so a
 * fast mouse doesn't flood the link; clicks, wheel and keys keep their order.
 */
export class InputQueue {
  private q: AssistInput[] = [];
  push(e: AssistInput) {
    const last = this.q[this.q.length - 1];
    if (e.t === "move" && last?.t === "move") this.q[this.q.length - 1] = e;
    else this.q.push(e);
    if (this.q.length > 400) this.q.splice(0, this.q.length - 400);
  }
  take(max = 200): AssistInput[] {
    return this.q.splice(0, max);
  }
  get size() {
    return this.q.length;
  }
  clear() {
    this.q = [];
  }
}

/** Keys held down in the viewer, so they can all be let go when it loses focus. */
export class HeldKeys {
  private held = new Set<string>();
  down(code: string) {
    this.held.add(code);
  }
  up(code: string): boolean {
    return this.held.delete(code);
  }
  releaseAll(): AssistInput[] {
    const out: AssistInput[] = [...this.held].map((code) => ({ t: "key_up", code }));
    this.held.clear();
    return out;
  }
}
