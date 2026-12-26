import clsx from "clsx";
import { useEffect, useRef } from "react";
import { useAppearance, useCalmMotion } from "../lib/appearance";

// Dot-matrix LED meters for the System page, including an equalizer
// (per-core columns with falling peak dots), a slime tank (a wobbling surface with bubbles that
// pop) and comets (flying faster and thicker the busier something is).
//
// Light on the CPU: every meter shares one loop at 25 frames a second, the unlit dot grid is
// drawn once per size and copied, and meters skip their frames while scrolled out of view or
// while the window is hidden. Calm motion (Settings > Appearance) or "reduce motion" in Windows
// stops the loop: each meter then draws one still frame per new reading.

export type LedKind = "equalizer" | "slime" | "comets";

export interface LedProps {
  kind: LedKind;
  /** How full the meter is, 0 to 1. */
  level: number;
  /** Comets only: how many fly and how fast, 0 to 1. Follows `level` if left out. */
  activity?: number;
  /** Equalizer only: real per-core loads in percent, one group of columns each. */
  cores?: number[];
  /** Any CSS color, including palette variables such as "var(--color-live)". */
  color: string;
  /** Amber past this fraction of full, red past `bad`. Leave out for meters where high is fine. */
  warn?: number;
  bad?: number;
  className?: string;
}

/** One hue per reading, the same on every machine column and meter. The screen stays dark in
 *  every palette, so these stay readable. RAM and GPU power follow a dark palette's live and gold;
 *  light palettes tune those for white paper, so on the dark screen they use the fallback. */
export const LED_COLOR = {
  cpu: "#5cc8ff",
  ram: "var(--color-live, #6ee7a8)",
  commit: "#7be0d0",
  gpu: "#b98cff",
  vram: "#d58cff",
  temp: "#ff9a5c",
  power: "var(--color-gold, #f2c66d)",
  fan: "#7fd4ff",
  net: "#ffd27a",
  disk: "#7be0d0",
} as const;

const PITCH = 3;
const DOT = 2;
const FRAME_MS = 40;
const WHITE = "#ffffff";
const WARN = "var(--color-warn, #ffb25b)";
const BAD = "var(--color-bad, #ff7a8a)";

// ---------- the shared loop ----------

const drawers = new Set<(now: number) => void>();
let raf = 0;
let last = 0;

function loop(now: number) {
  raf = drawers.size ? requestAnimationFrame(loop) : 0;
  if (document.hidden || now - last < FRAME_MS) return;
  last = now;
  drawers.forEach((d) => d(now));
}

function join(draw: (now: number) => void) {
  drawers.add(draw);
  if (!raf) raf = requestAnimationFrame(loop);
  return () => void drawers.delete(draw);
}

// ---------- palette colors ----------

// Canvas can't read CSS variables, so "var(--color-live, #6ee7a8)" is looked up once per palette.
// Light palettes (html[data-light]) take the fallback: their colors are tuned for a light page.
const resolved = new Map<string, string>();
function paint(color: string, palette: string): string {
  if (!color.startsWith("var(")) return color;
  const key = `${palette}|${color}`;
  let v = resolved.get(key);
  if (v === undefined) {
    const [name, fallback = ""] = color.slice(4, -1).split(/,(.*)/s).map((x) => (x ?? "").trim());
    const root = document.documentElement;
    const live = root.hasAttribute("data-light") && fallback ? "" : getComputedStyle(root).getPropertyValue(name).trim();
    v = live || fallback || WHITE;
    resolved.set(key, v);
  }
  return v;
}

const unit = (v: number) => Math.max(0, Math.min(1, Number.isFinite(v) ? v : 0));

/** A cheap stable "random" per row, so still frames don't jump between readings. */
const hash = (n: number) => {
  const x = Math.sin(n * 127.1 + 311.7) * 43758.5453;
  return x - Math.floor(x);
};

export function LedMeter({ className, ...props }: LedProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const still = useCalmMotion();
  const palette = useAppearance().palette;
  const latest = useRef({ props, palette });
  latest.current = { props, palette };
  const redraw = useRef<(() => void) | null>(null);

  useEffect(() => {
    const c = canvas.current;
    const ctx = c?.getContext("2d");
    if (!c || !ctx) return;
    let level = unit(latest.current.props.level);
    let before = 0;
    let phase = Math.random() * 100;
    let carry = 0;
    let peaks: number[] = [];
    let bubbles: { c: number; r: number; v: number }[] = [];
    let splashes: { c: number; r: number; life: number }[] = [];
    let comets: { x: number; r: number; v: number; len: number }[] = [];
    let cols = 0;
    let rows = 0;
    let w = 0;
    let h = 0;
    let grid: HTMLCanvasElement | null = null;
    // Colors are resolved once per palette, and the canvas state only changes when it must:
    // a meter draws hundreds of dots a frame, so this is most of its cost.
    let pal = "";
    const own = new Map<string, string>();
    let fill = "";
    let alphaNow = -1;
    const col = (color: string) => {
      let v = own.get(color);
      if (v === undefined) own.set(color, (v = paint(color, pal)));
      return v;
    };

    const dot = (x: number, row: number, color: string, alpha: number) => {
      if (x < 0 || x >= cols || row < 0 || row >= rows) return;
      if (alpha !== alphaNow) ctx.globalAlpha = alphaNow = alpha;
      const c2 = col(color);
      if (c2 !== fill) ctx.fillStyle = fill = c2;
      ctx.fillRect(Math.round(x) * PITCH + 0.5, Math.round(row) * PITCH + 0.5, DOT, DOT);
    };

    /** Matches the canvas to its box; rebuilds the unlit grid only when the size changes. */
    const fit = () => {
      w = c.clientWidth;
      h = c.clientHeight;
      const ratio = window.devicePixelRatio || 1;
      const pw = Math.round(w * ratio);
      const ph = Math.round(h * ratio);
      if (c.width !== pw || c.height !== ph || !grid) {
        c.width = pw;
        c.height = ph;
        ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
        cols = Math.floor(w / PITCH);
        rows = Math.floor(h / PITCH);
        grid = document.createElement("canvas");
        grid.width = pw;
        grid.height = ph;
        const g = grid.getContext("2d");
        if (g) {
          g.setTransform(ratio, 0, 0, ratio, 0, 0);
          g.fillStyle = WHITE;
          g.globalAlpha = 0.055;
          for (let x = 0; x < cols; x++) for (let r = 0; r < rows; r++) g.fillRect(x * PITCH + 0.5, r * PITCH + 0.5, DOT, DOT);
        }
        peaks = [];
      }
    };

    const toned = (p: LedProps) => (level > (p.bad ?? 2) ? BAD : level > (p.warn ?? 2) ? WARN : p.color);

    const equalizer = (p: LedProps, dt: number, calm: boolean) => {
      phase += dt * (1.2 + level * 8);
      const warnAt = p.warn ?? 2;
      const badAt = p.bad ?? 2;
      for (let x = 0; x < cols; x++) {
        const n = calm ? 0.5 : 0.5 + 0.25 * Math.sin(phase + x * 0.9) + 0.25 * Math.sin(phase * 1.7 + x * 2.3);
        // Real cores barely wobble, so the columns still tell the truth.
        const base = p.cores?.length ? p.cores[Math.floor((x / cols) * p.cores.length)] / 100 : level;
        const tall = rows * unit(calm ? base : base * (p.cores?.length ? 0.85 + 0.3 * n : 0.4 + 1.2 * n));
        const lit = calm ? Math.round(tall) : Math.max(n > 0.86 ? 1 : 0, Math.floor(tall));
        for (let r = 0; r < lit; r++) {
          const f = (r + 1) / rows;
          dot(x, rows - 1 - r, f > badAt ? BAD : f > warnAt ? WARN : p.color, 0.5 + (0.5 * (r + 1)) / lit);
        }
        if (calm) continue;
        peaks[x] = Math.max(tall, (peaks[x] ?? 0) - dt * rows * 0.8);
        if (peaks[x] >= 1) dot(x, rows - Math.ceil(peaks[x]), WHITE, 0.85);
      }
    };

    const slime = (p: LedProps, dt: number, calm: boolean) => {
      phase += dt * (1 + level * 1.5);
      const color = toned(p);
      const surface = (x: number) =>
        calm ? rows * (1 - level) : rows * (1 - level) + Math.sin(x * 0.33 + phase * 1.7) * 0.8 + Math.sin(x * 0.11 - phase) * 0.7;
      for (let x = 0; x < cols; x++) {
        const top = surface(x);
        for (let r = Math.max(0, Math.ceil(top)); r < rows; r++) {
          const depth = (r - top) / rows;
          dot(x, r, r - top < 1 ? WHITE : color, r - top < 1 ? 0.7 : Math.max(0.3, 0.8 - depth * 0.6));
        }
      }
      if (calm) return;
      carry += dt * (0.5 + level * 2.5) * (cols / 30);
      for (; carry >= 1; carry--) bubbles.push({ c: Math.floor(Math.random() * cols), r: rows, v: 3 + Math.random() * 5 });
      bubbles = bubbles.filter((b) => {
        b.r -= b.v * dt;
        if (b.r > surface(b.c)) {
          dot(b.c, b.r, WHITE, 0.8);
          return true;
        }
        splashes.push({ c: b.c, r: b.r - 1, life: 1 }, { c: b.c + (Math.random() < 0.5 ? -1 : 1), r: b.r, life: 0.7 });
        return false;
      });
      splashes = splashes.filter((s) => {
        s.life -= dt * 2.5;
        s.r -= dt * 2;
        if (s.life > 0) dot(s.c, s.r, color, s.life);
        return s.life > 0;
      });
    };

    const flyers = (p: LedProps, dt: number, calm: boolean) => {
      const a = unit(p.activity ?? p.level);
      const color = toned(p);
      const filled = Math.round(level * cols);
      for (let x = 0; x < filled; x++) for (let r = 0; r < rows; r++) dot(x, r, color, x === filled - 1 ? 0.6 : 0.26);
      const len = 2 + Math.floor(a * 7);
      if (calm) {
        // Held still: one parked comet per lane in use, so activity still shows without motion.
        const lanes = a > 0.01 ? Math.max(1, Math.round(a * rows)) : 0;
        for (let i = 0; i < lanes; i++) {
          const r = Math.floor((i + 0.5) * (rows / lanes));
          const x = len + Math.floor(hash(r) * Math.max(1, cols - len));
          dot(x, r, WHITE, 1);
          for (let k = 1; k <= len; k++) dot(x - k, r, color, 0.9 * (1 - k / (len + 1)));
        }
        return;
      }
      carry += dt * (0.6 + a * 26) * (rows / 9);
      for (; carry >= 1; carry--) {
        const v = (5 + a * 34) * (0.7 + Math.random() * 0.6);
        comets.push({ x: -1, r: Math.floor(Math.random() * rows), v, len });
      }
      comets = comets.filter((m) => {
        m.x += m.v * dt;
        dot(m.x, m.r, WHITE, 1);
        for (let i = 1; i <= m.len; i++) dot(m.x - i, m.r, color, 0.9 * (1 - i / (m.len + 1)));
        return m.x - m.len < cols;
      });
    };

    const kinds = { equalizer, slime, comets: flyers };

    const frame = (now: number, calm: boolean) => {
      const { props: p, palette } = latest.current;
      if (palette !== pal) {
        pal = palette;
        own.clear();
      }
      const dt = Math.min(0.1, before ? (now - before) / 1000 : 0.04);
      before = now;
      fit();
      level = calm ? unit(p.level) : level + (unit(p.level) - level) * Math.min(1, dt * 4);
      ctx.globalAlpha = alphaNow = 1;
      ctx.clearRect(0, 0, w, h);
      if (grid) ctx.drawImage(grid, 0, 0, w, h);
      // fit() may have resized the canvas, which resets its state: start from known values.
      ctx.fillStyle = fill = WHITE;
      kinds[p.kind](p, dt, calm);
    };

    if (still) {
      const draw = () => frame(performance.now(), true);
      redraw.current = draw;
      draw();
      const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(draw) : null;
      ro?.observe(c);
      return () => {
        ro?.disconnect();
        redraw.current = null;
      };
    }

    // Scrolled out of view: skip the frames (the page has a couple of dozen meters).
    let seen = true;
    const io = typeof IntersectionObserver !== "undefined" ? new IntersectionObserver(([e]) => (seen = e.isIntersecting)) : null;
    io?.observe(c);
    const leave = join((now) => {
      if (seen) frame(now, false);
      else before = 0;
    });
    return () => {
      leave();
      io?.disconnect();
    };
  }, [still]);

  // Held still: draw again whenever a reading (or the palette) changes.
  useEffect(() => {
    redraw.current?.();
  });

  return <canvas ref={canvas} aria-hidden className={clsx("block", className)} />;
}
