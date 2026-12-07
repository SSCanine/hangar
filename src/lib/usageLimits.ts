// The account's limits as Claude Code reports them when asked (Rust `claude_usage_limits`):
// the all-models windows plus each model's own weekly window (Fable).

export interface LimitWindow {
  pct: number;
  resets_at?: number | null;
}
export interface ModelLimit extends LimitWindow {
  /** The server's label, e.g. "Fable". */
  name: string;
}
export interface UsageLimits {
  /** When Claude Code answered, epoch seconds. */
  at: number;
  five_hour?: LimitWindow | null;
  seven_day?: LimitWindow | null;
  models: ModelLimit[];
}

const live = <T extends LimitWindow>(w: T | null | undefined, now: number): T | null => (w && typeof w.pct === "number" && !(w.resets_at && w.resets_at <= now) ? w : null);

/** The better of two readings of one window. Use only rises inside a window, so the later
 * window wins and, inside the same window, the higher number (same rule as the status line). */
export function fresher(a: LimitWindow | null | undefined, b: LimitWindow | null | undefined, now: number): LimitWindow | null {
  const x = live(a, now);
  const y = live(b, now);
  if (!x || !y) return x ?? y;
  const rx = x.resets_at ?? 0;
  const ry = y.resets_at ?? 0;
  // Reset times of the same window can differ by a few seconds between readings.
  if (rx && ry && Math.abs(rx - ry) > 120) return rx > ry ? x : y;
  return x.pct >= y.pct ? x : y;
}

/** Each model's weekly window that is still running (a window past its reset is unknown). */
export const liveModels = (limits: UsageLimits | null | undefined, now: number): ModelLimit[] => (limits?.models ?? []).filter((m) => live(m, now));
