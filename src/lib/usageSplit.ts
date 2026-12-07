// "This PC vs everything else" for the weekly Claude limit, worked out by subtraction.
//
// Claude reports one weekly % for the whole account. This PC's tokens are known exactly (its
// own transcripts), priced at Claude's list prices and kept per model family. The status line
// logs each time the % goes up, so over any stretch of time we know how far the % rose and what
// this PC used. The % can never rise by LESS than this PC's own use, so the stretch with the
// smallest rise per dollar of PC use is the best view of what PC use alone costs (a stretch
// where nothing else was working).
//
// That rate is worked out PER MODEL, from stretches where the PC was almost only on that model:
// a dollar of Fable moves the weekly % about twice as far as a dollar of Opus (measured
// 2026-12-04: about $12 against $22 a point). One shared rate took the cheap Opus stretches as
// the price of everything and showed a Fable week's PC part at a third of what it was.
//
// Each model's rate times the PC's use of it this week, added up, is the PC's part of the %;
// the rest is everything else (other machines, the phone and desktop apps, claude.ai).
//
// It is an estimate: the % only moves in whole points, and if something else is ALWAYS working
// alongside this PC, the PC's part comes out too high.

/** One logged reading of the weekly %, from tools/claude-usage-statusline.mjs. */
export interface UsagePoint {
  /** Epoch seconds. */
  t: number;
  pct: number;
  resets_at: number;
}

/** This PC's cost per model family per time bucket: family -> start epoch seconds -> dollars. */
export type FamilyBuckets = Record<string, Record<string, number>>;

export interface Split {
  ready: boolean;
  /** Points of the weekly % that are this PC's / everything else's (when ready). */
  pc: number;
  other: number;
  /** The biggest rise of the % logged inside one week so far, and how much is needed. */
  rise: number;
  need: number;
}

/** A rise smaller than this is mostly rounding (the % moves in whole points). */
export const MIN_RISE = 5;
/** A stretch counts as one model's when that model is at least this much of the PC's cost in it. */
export const PURE = 0.9;
/**
 * Longer stretches are trusted over shorter ones. Over a 5-point stretch the rounding of the %
 * and a reading that arrives a little late can put the rate 20% off; over 20 points they can't
 * (on 2026-12-04 the 5-point stretches said $14.5 of Fable a point, the 20-point ones $12.3,
 * and the week as a whole agreed with $12.3). So stretches are sorted by how far the % rose
 * (20 points or more, 10 or more, the rest), and the rate comes from the longest kind there is.
 * Each step down to a shorter kind only counts with the slack given here (the steps multiply):
 * a short clean stretch still catches a long one that had another machine in it, without its
 * own noise setting the rate.
 */
export const LONG_RISES: [rise: number, slackForShorter: number][] = [
  [20, 1.1],
  [10, 1.25],
];

/**
 * @param points  logged readings, any order, any weeks
 * @param buckets this PC's cost per model family per time bucket
 * @param weekPct the account's weekly % right now
 * @param weekCost this PC's cost per model family since the weekly window started
 */
export function estimateSplit(points: UsagePoint[], buckets: FamilyBuckets, weekPct: number, weekCost: Record<string, number>, minRise = MIN_RISE): Split {
  // Cumulative PC use over time per family, to sum any stretch quickly.
  const fams = Object.keys(buckets);
  const series = fams.map((f) => {
    const times = Object.keys(buckets[f]).map(Number).filter(Number.isFinite).sort((a, b) => a - b);
    const sums: number[] = [];
    let run = 0;
    for (const t of times) sums.push((run += buckets[f][String(t)] || 0));
    return { times, sums, total: run };
  });
  /** A family's PC use in buckets starting before `t`. */
  const before = (s: (typeof series)[number], t: number) => {
    let lo = 0;
    let hi = s.times.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (s.times[mid] < t) lo = mid + 1;
      else hi = mid;
    }
    return lo ? s.sums[lo - 1] : 0;
  };

  // Readings only compare inside one weekly window (reset times of one window differ by seconds).
  const weeks = new Map<number, UsagePoint[]>();
  for (const p of points) {
    if (!Number.isFinite(p.t) || !Number.isFinite(p.pct) || !p.resets_at) continue;
    const key = Math.round(p.resets_at / 600);
    weeks.set(key, [...(weeks.get(key) ?? []), p]);
  }

  // Points of the % per dollar: the lowest seen over any stretch, and per family over the
  // stretches that were almost only that family. A reading is a whole number, so the real rise
  // of a stretch can be up to one point more than the logged one: counting that point keeps
  // each rate a true ceiling ("PC use can't have cost more than this"), and long quiet stretches
  // bring the ceiling down to the real rate.
  const long = LONG_RISES.filter(([r]) => r > minRise);
  const tiers = [...long.map(([r]) => r), minRise];
  const none = () => tiers.map(() => Infinity);
  const lows = none();
  const owns = fams.map(none);
  let rise = 0;
  for (const list of weeks.values()) {
    list.sort((a, b) => a.t - b.t);
    const at = list.map((p) => series.map((s) => before(s, p.t)));
    for (let i = 0; i < list.length; i++) {
      for (let j = i + 1; j < list.length; j++) {
        const up = list[j].pct - list[i].pct;
        if (up > rise) rise = up;
        const tier = tiers.findIndex((r) => up >= r);
        if (tier < 0) continue;
        let used = 0;
        for (let f = 0; f < fams.length; f++) used += at[j][f] - at[i][f];
        if (!(used > 0)) continue;
        const rate = (up + 1) / used;
        if (rate < lows[tier]) lows[tier] = rate;
        for (let f = 0; f < fams.length; f++) {
          if (at[j][f] - at[i][f] >= PURE * used && rate < owns[f][tier]) owns[f][tier] = rate;
        }
      }
    }
  }
  // The rate from the longest kind of stretch there is, unless a shorter kind is lower even
  // with its slack.
  const longest = (rates: number[]) => {
    const first = rates.findIndex(Number.isFinite);
    if (first < 0) return Infinity;
    let rate = rates[first];
    let slack = 1;
    for (let k = first + 1; k < rates.length; k++) {
      slack *= long[k - 1][1];
      rate = Math.min(rate, rates[k] * slack);
    }
    return rate;
  };
  const any = longest(lows);
  const own = owns.map(longest);
  if (!Number.isFinite(any) || !(weekPct > 0)) return { ready: false, pc: 0, other: 0, rise, need: minRise };

  // A model with no stretch of its own yet (new, or only ever used next to another) borrows the
  // rate of the most-used model that has one; with none measured, the lowest rate seen at all.
  let lead = -1;
  for (let f = 0; f < fams.length; f++) {
    if (Number.isFinite(own[f]) && (lead < 0 || series[f].total > series[lead].total)) lead = f;
  }
  const fallback = lead >= 0 ? own[lead] : any;
  let pc = 0;
  for (const [fam, cost] of Object.entries(weekCost)) {
    const f = fams.indexOf(fam);
    pc += (f >= 0 && Number.isFinite(own[f]) ? own[f] : fallback) * (cost || 0);
  }
  pc = Math.min(weekPct, pc);
  return { ready: true, pc, other: weekPct - pc, rise, need: minRise };
}
