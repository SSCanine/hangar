// A light pixel-art fire along the bottom of whatever it sits in, for a chat Claude is working
// on right now. Heat starts at the bottom row and drifts up, cooling as it goes; each cell is
// drawn as one chunky pixel. Every flame on screen shares one slow timer, the timer stops while
// Hangar is hidden, and with "reduce motion" on the flame holds still.

import { useEffect, useRef } from "react";

/** Heat 0..PALETTE.length-1 -> color (r, g, b, alpha): clear, embers, orange, gold, pale tip. */
const PALETTE: [number, number, number, number][] = [
  [0, 0, 0, 0],
  [120, 24, 16, 70],
  [170, 36, 18, 120],
  [214, 58, 20, 165],
  [236, 92, 24, 200],
  [248, 128, 32, 225],
  [252, 164, 48, 240],
  [255, 198, 80, 250],
  [255, 226, 130, 255],
  [255, 244, 190, 255],
];
const TOP = PALETTE.length - 1;
const CELL = 3; // screen pixels per flame pixel
const FPS = 12;

/** One step of the fire: every cell takes the heat of a cell below it, a little to the side and a little cooler. */
export function stepFire(heat: Uint8Array, w: number, h: number, rand: () => number = Math.random): void {
  for (let x = 0; x < w; x++) heat[(h - 1) * w + x] = rand() < 0.82 ? TOP : TOP - 3; // the bed flickers
  for (let y = 0; y < h - 1; y++) {
    for (let x = 0; x < w; x++) {
      const r = rand();
      const from = Math.min(w - 1, Math.max(0, x + (r < 0.25 ? -1 : r > 0.75 ? 1 : 0)));
      const below = heat[(y + 1) * w + from];
      heat[y * w + x] = Math.max(0, below - (rand() < 0.62 ? 1 : rand() < 0.5 ? 2 : 0));
    }
  }
}

type Fire = { canvas: HTMLCanvasElement; heat: Uint8Array; w: number; h: number };
const fires = new Set<Fire>();
let timer: ReturnType<typeof setInterval> | null = null;

function paint(f: Fire) {
  const g = f.canvas.getContext("2d");
  if (!g) return;
  const img = g.createImageData(f.w, f.h);
  for (let i = 0; i < f.heat.length; i++) {
    const [r, gr, b, a] = PALETTE[f.heat[i]];
    img.data[i * 4] = r;
    img.data[i * 4 + 1] = gr;
    img.data[i * 4 + 2] = b;
    img.data[i * 4 + 3] = a;
  }
  g.putImageData(img, 0, 0);
}

function tick() {
  if (document.hidden) return;
  for (const f of fires) {
    stepFire(f.heat, f.w, f.h);
    paint(f);
  }
}

function sync() {
  if (fires.size && !timer) timer = setInterval(tick, 1000 / FPS);
  else if (!fires.size && timer) {
    clearInterval(timer);
    timer = null;
  }
}

/** Fills its parent's width; `height` is in screen pixels. Sits behind the content (no clicks). */
export function PixelFlame({ height = 24, className = "" }: { height?: number; className?: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    const still = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    let fire: Fire | null = null;
    const build = () => {
      const w = Math.max(8, Math.ceil(canvas.clientWidth / CELL));
      const h = Math.max(4, Math.ceil(height / CELL));
      if (fire && fire.w === w && fire.h === h) return;
      if (fire) fires.delete(fire);
      canvas.width = w;
      canvas.height = h;
      fire = { canvas, heat: new Uint8Array(w * h), w, h };
      for (let i = 0; i < h * 3; i++) stepFire(fire.heat, w, h); // already burning when it appears
      paint(fire);
      if (!still) fires.add(fire);
      sync();
    };
    build();
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(build) : null;
    ro?.observe(canvas);
    return () => {
      ro?.disconnect();
      if (fire) fires.delete(fire);
      sync();
    };
  }, [height]);
  return <canvas ref={ref} aria-hidden style={{ height, imageRendering: "pixelated" }} className={`pointer-events-none absolute inset-x-0 bottom-0 w-full ${className}`} />;
}
