// The arithmetic behind "Who's using the PC": kept free of
// app imports so it can be tested alone.

import type { Group, OwnerKind } from "./procmatch";

export type Metric = "cpu" | "gpu";

export interface UsageOwner {
  key: string;
  kind: OwnerKind;
  name: string;
  detail: string;
}

/** What one owner (tool, project, script or program) used in one reading. */
export interface Use {
  key: string;
  /** Share of the whole machine, 0-100. */
  cpu: number;
  /** GPU engine load of its processes added up, capped at 100. */
  gpu: number;
  /** VRAM, MB. */
  vram: number;
  /** Working set, MB. */
  mem: number;
  procs: number;
}

export interface UsageSample {
  t: number;
  /** The whole machine at that moment, 0-100. */
  cpu: number;
  gpu: number;
  top: Use[];
}

const MINUTE = 60_000;

/** One reading's owners, busiest first, keeping only those using something. */
export function usesOf(groups: Group[]): Use[] {
  return groups
    .map((g) => ({
      key: g.owner.key,
      cpu: g.cpu,
      gpu: Math.min(100, g.procs.reduce((n, p) => n + (p.gpu_load || 0), 0)),
      vram: g.vram,
      mem: g.mem,
      procs: g.procs.length,
    }))
    .filter((u) => u.cpu >= 0.05 || u.gpu > 0 || u.vram > 0)
    .sort((a, b) => Math.max(b.cpu, b.gpu) - Math.max(a.cpu, a.gpu));
}

/**
 * Minute buckets of the history: the average use per owner in each minute. Minutes with no
 * readings (the System page was closed) come back empty, so the chart shows the gap.
 */
export function byMinute(history: UsageSample[], metric: Metric): { t: number; total: number; parts: Map<string, number> }[] {
  const buckets = new Map<number, { n: number; total: number; parts: Map<string, number> }>();
  for (const s of history) {
    const t = Math.floor(s.t / MINUTE) * MINUTE;
    let b = buckets.get(t);
    if (!b) buckets.set(t, (b = { n: 0, total: 0, parts: new Map() }));
    b.n++;
    b.total += s[metric];
    for (const u of s.top) b.parts.set(u.key, (b.parts.get(u.key) ?? 0) + u[metric]);
  }
  if (!buckets.size) return [];
  const keys = [...buckets.keys()];
  const first = Math.min(...keys);
  const last = Math.max(...keys);
  const out: { t: number; total: number; parts: Map<string, number> }[] = [];
  for (let t = first; t <= last; t += MINUTE) {
    const b = buckets.get(t);
    out.push(b ? { t, total: b.total / b.n, parts: new Map([...b.parts].map(([k, v]) => [k, v / b.n])) } : { t, total: 0, parts: new Map() });
  }
  return out;
}

/** The owners that used the most over the window, biggest first. */
export function leaders(history: UsageSample[], metric: Metric, n: number): string[] {
  const sum = new Map<string, number>();
  for (const s of history) for (const u of s.top) sum.set(u.key, (sum.get(u.key) ?? 0) + u[metric]);
  return [...sum.entries()]
    .filter(([, v]) => v > 0)
    .sort((a, b) => b[1] - a[1])
    .slice(0, n)
    .map(([k]) => k);
}

/** Moments the machine was busy, with who was doing it: one per busy stretch, newest first. */
export function peaks(history: UsageSample[], metric: Metric, over = 70): { t: number; total: number; who: Use[] }[] {
  const out: { t: number; total: number; who: Use[] }[] = [];
  let last = -Infinity;
  for (const s of history) {
    if (s[metric] < over) continue;
    const who = [...s.top].sort((a, b) => b[metric] - a[metric]).slice(0, 3);
    // A stretch of busy samples close together is one peak: keep its highest point.
    if (s.t - last < 120_000 && out.length) {
      if (s[metric] > out[out.length - 1].total) out[out.length - 1] = { t: s.t, total: s[metric], who };
    } else out.push({ t: s.t, total: s[metric], who });
    last = s.t;
  }
  return out.reverse();
}
