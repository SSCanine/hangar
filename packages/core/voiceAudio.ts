// Speech opens after 100 ms. Keep the leading consonants and close after a conversational pause.
export function detector() {
  let frames: Float32Array[] = [];
  let quiet = 0, hot = 0, voiced = 0, floor = 0.002;
  return (block: Float32Array, playing: boolean) => {
    const rms = Math.sqrt(block.reduce((sum, x) => sum + x * x, 0) / block.length);
    const audible = rms > Math.max(playing ? 0.029 : 0.012, floor * 3);
    if (!audible && !voiced) floor = Math.min(0.015, 0.97 * floor + 0.03 * rms);
    frames.push(block);
    if (!voiced && frames.length > 16) frames.shift();
    hot = audible ? hot + 1 : 0;
    const start = voiced === 0 && hot >= 5;
    if (start) voiced = hot - 1;
    if (!voiced) return { start };
    if (audible) voiced++;
    quiet = audible ? 0 : quiet + 1;
    const final = quiet >= 38;
    const overflow = frames.length >= 3000;
    if (final || overflow) {
      const audio = voiced >= 10 ? frames : undefined;
      frames = [];
      voiced = hot = quiet = 0;
      return { start, final: true, audio, overflow };
    }
    return { start, audio: frames.length % 85 === 0 ? frames.slice() : undefined };
  };
}

export function wav(blocks: Float32Array[], rate: number): string {
  const size = blocks.reduce((n, b) => n + b.length * 2, 0);
  const data = new Uint8Array(44 + size);
  const view = new DataView(data.buffer);
  const text = (at: number, s: string) => data.set(new TextEncoder().encode(s), at);
  const int = (at: number, n: number) => view.setUint32(at, n, true);
  const short = (at: number, n: number) => view.setInt16(at, n, true);
  text(0, "RIFF"); int(4, 36 + size); text(8, "WAVEfmt "); int(16, 16);
  short(20, 1); short(22, 1); int(24, rate); int(28, rate * 2); short(32, 2); short(34, 16);
  text(36, "data"); int(40, size);
  let at = 44;
  for (const b of blocks) for (const x of b) {
    short(at, Math.round(32767 * Math.max(-1, Math.min(1, x))));
    at += 2;
  }
  let binary = "";
  for (let i = 0; i < data.length; i += 8192) binary += String.fromCharCode(...data.subarray(i, i + 8192));
  return btoa(binary);
}

export type Message = { role: string; text: string; at: string; origin?: "voice" | "work" };
export const stamp = (m: Message) => JSON.stringify([m.role, m.at, m.text]);

// Anchor at the newest visible message. Loading older history must never speak it.
export function newReplies(messages: Message[], previous: string) {
  let index = messages.length - 1;
  while (index >= 0 && stamp(messages[index]) !== previous) index--;
  return index < 0 ? [] : messages.slice(index + 1).filter(m => m.role === "assistant" && m.text.trim());
}

// The hotkey stores either a device name or a distinctive part of it.
// WebView also lists default-device aliases. Never pick one for a named mic.
export function selectInput(devices: Pick<MediaDeviceInfo, "kind" | "deviceId" | "label">[], name: string) {
  const wanted = name.trim().toLowerCase();
  if (!wanted) return undefined;
  const inputs = devices.filter(d => d.kind === "audioinput" && d.deviceId &&
    d.deviceId !== "default" && d.deviceId !== "communications");
  const exact = inputs.filter(d => d.label.trim().toLowerCase() === wanted);
  const matches = exact.length ? exact : inputs.filter(d => d.label.toLowerCase().includes(wanted));
  if (matches.length !== 1) throw new Error(matches.length
    ? "Multiple microphones match. Pick a more specific mic in Voice settings."
    : "Selected microphone unavailable. Check the device and Voice settings.");
  return matches[0].deviceId;
}

export type Caption = { role: "assistant" | "user"; text: string; final: boolean; onDisk?: boolean };
export type Preview = { anchor: string; rows: Caption[]; matched: Set<string> };

export function beginPreview(saved: Message[]): Preview {
  return { anchor: saved.length ? stamp(saved[saved.length - 1]) : "", rows: [], matched: new Set() };
}
export const emptyPreview = beginPreview([]);

// Each delta already contains the text so far. Preserve the order in which
// speakers started when the user interrupts a reply.
export function captionUpdate(state: Preview, next?: Caption): Preview {
  const rows = state.rows.slice();
  if (!next) return { ...state, rows: rows.filter(row => row.final) };
  const i = rows.findIndex(row => !row.final && row.role === next.role);
  if (!next.text.trim()) {
    if (i >= 0) rows.splice(i, 1);
  } else if (i >= 0) rows[i] = next;
  else rows.push(next);
  return { ...state, rows };
}

// Only a newly persisted voice segment can replace its live bubble. Matching
// is one-to-one so a repeated phrase or identical typed text is never swallowed.
export function reconcile(state: Preview, saved: Message[]): Preview {
  if (!state.rows.length) return state;
  let start = saved.length;
  while (start && stamp(saved[start - 1]) !== state.anchor) start--;
  const rows = state.rows.slice();
  let changed = false;
  const matched = new Set(state.matched);
  const counts = new Map<string, number>();
  for (const msg of saved.slice(start)) {
    const key = stamp(msg);
    const count = counts.get(key) ?? 0;
    counts.set(key, count + 1);
    const occurrence = key + ":" + count;
    if (matched.has(occurrence)) continue;
    const i = rows.findIndex(row => row.final && row.role === msg.role && row.text.trim() === msg.text.trim());
    if (i < 0) {
      const partial = rows.findIndex(row => !row.final && !row.onDisk && row.role === msg.role
        && msg.text.trim().startsWith(row.text.trim()));
      if (partial >= 0) {
        rows[partial] = { ...rows[partial], onDisk: true };
        changed = true;
      }
      continue;
    }
    changed = true;
    rows.splice(i, 1);
    matched.add(occurrence);
  }
  return changed ? { ...state, rows, matched } : state;
}
