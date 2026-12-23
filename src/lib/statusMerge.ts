// The tool-status poll runs every 5 s (1.5 s while a tool starts) and used to hand the store a new
// object for every tool each time, so every view showing a status drew again even when nothing had
// changed. These keep the old objects when what a view shows is the same, so a quiet poll draws
// nothing. Pure, so the test can check it.
import type { ToolStatus } from "./types";

/** `next`, reusing each old entry whose running state and check kind are unchanged (the check's
 *  timing, `ms`, is not shown anywhere), and the old object itself when every entry is reused. */
export function keepSameStatus(prev: Record<string, ToolStatus>, next: Record<string, ToolStatus>): Record<string, ToolStatus> {
  let same = Object.keys(prev).length === Object.keys(next).length;
  const out: Record<string, ToolStatus> = {};
  for (const [id, s] of Object.entries(next)) {
    const old = prev[id];
    if (old && old.running === s.running && old.via === s.via) out[id] = old;
    else (out[id] = s), (same = false);
  }
  return same ? prev : out;
}

/** `next`, or `prev` when both hold the same keys and values. */
export function keepSameRecord<T>(prev: Record<string, T>, next: Record<string, T>): Record<string, T> {
  const keys = Object.keys(next);
  if (keys.length !== Object.keys(prev).length) return next;
  return keys.every((k) => Object.prototype.hasOwnProperty.call(prev, k) && Object.is(prev[k], next[k])) ? prev : next;
}
