// Simple game and app sounds, made on the spot: one tone or noise with a slide and a fade, the way
// old game consoles did it. No imports: tests/soundMake.test.ts runs this file straight under Node.

export interface SoundRecipe {
  wave: "square" | "sine" | "saw" | "noise";
  /** Where the pitch starts and ends, in Hz. */
  from: number;
  to: number;
  /** A jump in pitch partway (1 = none), like a coin's second note. */
  jump: number;
  jumpAt: number;
  /** Seconds, and how quickly it fades (higher = shorter tail). */
  length: number;
  fade: number;
  /** Vibrato: how fast (Hz) and how deep (0 to 1). */
  wobble: number;
  depth: number;
}

const between = (r: () => number, a: number, b: number) => a + (b - a) * r();
const pick = <T,>(r: () => number, xs: T[]): T => xs[Math.min(xs.length - 1, Math.floor(r() * xs.length))];

const plain = { jump: 1, jumpAt: 0.5, wobble: 0, depth: 0 };

/** Each makes a fresh one of its kind every time. */
export const SOUND_KINDS: { id: string; label: string; make: (r: () => number) => SoundRecipe }[] = [
  { id: "coin", label: "Coin", make: (r) => { const f = between(r, 700, 1100); return { ...plain, wave: pick(r, ["square", "sine"]), from: f, to: f, jump: pick(r, [1.33, 1.5, 2]), jumpAt: between(r, 0.15, 0.3), length: between(r, 0.25, 0.45), fade: between(r, 3, 6) }; } },
  { id: "jump", label: "Jump", make: (r) => ({ ...plain, wave: pick(r, ["square", "sine"]), from: between(r, 180, 320), to: between(r, 500, 900), length: between(r, 0.15, 0.3), fade: between(r, 2, 4) }) },
  { id: "laser", label: "Laser", make: (r) => ({ ...plain, wave: pick(r, ["square", "saw"]), from: between(r, 900, 1800), to: between(r, 80, 250), length: between(r, 0.12, 0.3), fade: between(r, 2, 5) }) },
  { id: "hit", label: "Hit", make: (r) => ({ ...plain, wave: "noise", from: between(r, 2000, 5000), to: between(r, 200, 600), length: between(r, 0.1, 0.25), fade: between(r, 6, 10) }) },
  { id: "boom", label: "Explosion", make: (r) => ({ ...plain, wave: "noise", from: between(r, 900, 2000), to: between(r, 40, 120), length: between(r, 0.6, 1.2), fade: between(r, 3, 5) }) },
  { id: "power", label: "Power up", make: (r) => ({ ...plain, wave: pick(r, ["square", "saw"]), from: between(r, 200, 400), to: between(r, 800, 1400), length: between(r, 0.4, 0.7), fade: between(r, 1, 2.5), wobble: between(r, 8, 16), depth: between(r, 0.05, 0.15) }) },
  { id: "click", label: "Click", make: (r) => ({ ...plain, wave: "sine", from: between(r, 900, 1800), to: between(r, 500, 900), length: between(r, 0.03, 0.06), fade: between(r, 6, 10) }) },
  { id: "alert", label: "Alert", make: (r) => { const f = between(r, 500, 800); return { ...plain, wave: "sine", from: f, to: f, jump: pick(r, [0.75, 1.25, 1.5]), jumpAt: 0.5, length: between(r, 0.4, 0.6), fade: between(r, 1.5, 3) }; } },
  { id: "no", label: "Wrong", make: (r) => ({ ...plain, wave: "saw", from: between(r, 180, 240), to: between(r, 90, 140), jump: 0.8, jumpAt: 0.45, length: between(r, 0.3, 0.45), fade: between(r, 1.5, 3) }) },
];

export const RATE = 44100;

/** The sound as samples from -1 to 1, its loudest point at 0.8, silent at both ends. */
export function renderSound(s: SoundRecipe): Float32Array {
  const n = Math.max(1, Math.round(Math.min(Math.max(s.length, 0.01), 5) * RATE));
  const out = new Float32Array(n);
  let phase = 0;
  let noise = 0;
  let seed = 22222;
  let top = 0;
  for (let i = 0; i < n; i++) {
    const t = i / n;
    let f = s.from * Math.pow(s.to / s.from, t) * (t >= s.jumpAt ? s.jump : 1);
    if (s.depth) f *= 1 + s.depth * Math.sin((2 * Math.PI * s.wobble * i) / RATE);
    phase += Math.min(f, RATE / 2) / RATE;
    if (phase >= 1) {
      phase -= Math.floor(phase);
      seed = (seed * 1103515245 + 12345) & 0x7fffffff;
      noise = (seed / 0x7fffffff) * 2 - 1;
    }
    const w = s.wave === "sine" ? Math.sin(2 * Math.PI * phase) : s.wave === "square" ? (phase < 0.5 ? 1 : -1) : s.wave === "saw" ? 2 * phase - 1 : noise;
    // 3 ms in and out, so it never clicks.
    const edge = Math.min(1, i / (0.003 * RATE), (n - 1 - i) / (0.003 * RATE));
    out[i] = w * Math.exp(-s.fade * t) * edge;
    top = Math.max(top, Math.abs(out[i]));
  }
  if (top) for (let i = 0; i < n; i++) out[i] *= 0.8 / top;
  return out;
}

/** A 16-bit mono WAV file. */
export function wavFile(samples: Float32Array): Uint8Array<ArrayBuffer> {
  const b = new Uint8Array(44 + samples.length * 2);
  const v = new DataView(b.buffer);
  const word = (at: number, s: string) => [...s].forEach((c, i) => v.setUint8(at + i, c.charCodeAt(0)));
  word(0, "RIFF");
  v.setUint32(4, 36 + samples.length * 2, true);
  word(8, "WAVEfmt ");
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true);
  v.setUint16(22, 1, true);
  v.setUint32(24, RATE, true);
  v.setUint32(28, RATE * 2, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  word(36, "data");
  v.setUint32(40, samples.length * 2, true);
  samples.forEach((s, i) => v.setInt16(44 + i * 2, Math.round(Math.max(-1, Math.min(1, s)) * 32767), true));
  return b;
}

export function toBase64(b: Uint8Array): string {
  let s = "";
  for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return btoa(s);
}
