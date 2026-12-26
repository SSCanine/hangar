// Who is using the CPU and GPU: tools, projects, scripts and programs, now and over the last hour.
// Reuse the local process samples while this page is visible. Hangar
// records the System page's own process readings instead (every 4 s while the page is open), so
// there is no extra polling while you game; minutes the page was closed show as a gap.

import { useSyncExternalStore } from "react";
import type { Group } from "./procmatch";
import type { GpuStats, SysStats } from "./types";
import { usesOf, type Use, type UsageOwner, type UsageSample } from "./usageMath";

export type { Use, UsageOwner, UsageSample } from "./usageMath";
export { byMinute, leaders, peaks } from "./usageMath";

export interface UsageReport {
  owners: UsageOwner[];
  history: UsageSample[];
  /** Every owner using anything in the latest reading, busiest first. */
  now: Use[];
}

const KEEP_MS = 60 * 60 * 1000;
/** Owners kept per reading (the rest add up into "everything else"). */
const TOP = 12;

const history: UsageSample[] = [];
const owners = new Map<string, UsageOwner>();
let report: UsageReport = { owners: [], history: [], now: [] };
const seen = new WeakSet<object>();
const listeners = new Set<() => void>();

/** Adds one process reading. The same snapshot twice (the groups were rebuilt) counts once. */
export function recordUsage(snap: object, groups: Group[], sys: SysStats | null, gpu: GpuStats | null, t = Date.now()): void {
  if (seen.has(snap)) return;
  seen.add(snap);
  const uses = usesOf(groups);
  for (const g of groups) owners.set(g.owner.key, { key: g.owner.key, kind: g.owner.kind, name: g.owner.name, detail: g.owner.detail ?? "" });
  history.push({
    t,
    cpu: sys ? sys.cpu : Math.min(100, uses.reduce((n, u) => n + u.cpu, 0)),
    gpu: gpu ? gpu.util : Math.min(100, uses.reduce((n, u) => n + u.gpu, 0)),
    top: uses.slice(0, TOP),
  });
  while (history.length && history[0].t < t - KEEP_MS) history.shift();
  // Forget owners that left the window, so names don't pile up over a long session.
  {
    const live = new Set(uses.map((u) => u.key));
    for (const sample of history) for (const u of sample.top) live.add(u.key);
    for (const k of owners.keys()) if (!live.has(k)) owners.delete(k);
  }
  report = { owners: [...owners.values()], history: [...history], now: uses };
  listeners.forEach((l) => l());
}

/** The latest report; re-renders on each new reading. */
export function useUsage(): UsageReport {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => report,
    () => report,
  );
}

// Series colors validated on the dark panel. An owner keeps its color
// for as long as it stays among the leaders, so a color follows the tool or program, never its rank.
export const SERIES = ["#3987e5", "#d95926", "#199e70", "#c98500", "#d55181", "#008300"];
export const OTHER = "#6b7280";
const slots = new Map<string, string>();

/** Colors for the charted owners: kept slots stay put, owners that dropped out free theirs. */
export function colorsFor(keys: string[]): Map<string, string> {
  for (const k of [...slots.keys()]) if (!keys.includes(k)) slots.delete(k);
  for (const k of keys) {
    if (slots.has(k)) continue;
    const used = new Set(slots.values());
    const c = SERIES.find((s) => !used.has(s));
    if (c) slots.set(k, c);
  }
  return new Map(slots);
}
