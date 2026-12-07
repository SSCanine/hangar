import { test } from "node:test";
import assert from "node:assert/strict";
import { estimateSplit, type UsagePoint } from "../src/lib/usageSplit.ts";
import { family, weigh } from "../tools/claude-usage-scan.mjs";

const RESET = 2_000_000;
const pt = (t: number, pct: number, resets_at = RESET): UsagePoint => ({ t, pct, resets_at });
/** `each` dollars of PC use in every 10-minute bucket from `from` (inclusive) to `to` (exclusive). */
const span = (from: number, to: number, each: number) => Object.fromEntries(Array.from({ length: (to - from) / 600 }, (_, i) => [String(from + i * 600), each]));
// $100 of Fable in every bucket from t=0 to t=6000: $1000 in all.
const steady = { fable: span(0, 6000, 100) };

test("not ready until the % has risen enough inside one week", () => {
  const s = estimateSplit([pt(0, 10), pt(3000, 13)], steady, 13, { fable: 1000 });
  assert.equal(s.ready, false);
  assert.equal(s.rise, 3);
  assert.equal(s.need, 5);
});

test("only this PC working: the whole % is the PC's", () => {
  const s = estimateSplit([pt(0, 10), pt(6000, 20)], steady, 20, { fable: 2000 });
  assert.equal(s.ready, true);
  assert.equal(Math.round(s.pc), 20);
  assert.equal(Math.round(s.other), 0);
});

test("another machine working part of the time shows up as everything else", () => {
  // First half: PC alone, $2000 -> 20 points. Second half: PC $2000 again, but the % rose 40.
  const buckets = { fable: span(0, 24000, 100) };
  const s = estimateSplit([pt(0, 0), pt(12000, 20), pt(24000, 60)], buckets, 60, { fable: 4000 });
  assert.equal(s.ready, true);
  // The PC's real part is 40. The estimate is a ceiling: never under, and close on a long stretch.
  assert.ok(s.pc >= 40 && s.pc <= 42.1, `pc ${s.pc}`);
  assert.ok(s.other >= 17.9 && s.other <= 20, `other ${s.other}`);
});

test("each model gets its own rate", () => {
  // A dollar of Fable moves the % twice as far as a dollar of Opus. The PC was on Opus alone
  // ($400 -> 20 points), then on Fable alone ($400 -> 40 points), then on Fable again ($200,
  // 20 points) while another machine added 10 more.
  const buckets = { opus: span(0, 12000, 20), fable: span(12000, 30000, 20) };
  const points = [pt(0, 0), pt(12000, 20), pt(24000, 60), pt(30000, 90)];
  const s = estimateSplit(points, buckets, 90, { opus: 400, fable: 600 });
  // Real: 20 + 40 + 20 = 80 for the PC, 10 for everything else. One shared rate would take the
  // cheap Opus stretch as the price of everything and say about 52.
  assert.ok(s.pc >= 80 && s.pc <= 83, `pc ${s.pc}`);
  assert.ok(s.other >= 7 && s.other <= 10, `other ${s.other}`);
});

test("a model with no stretch of its own borrows the most-used model's rate", () => {
  // Haiku only ever runs next to Fable (a cent a bucket), so no stretch is "almost only Haiku".
  const buckets = { fable: span(0, 12000, 100), haiku: span(0, 12000, 0.01) };
  const s = estimateSplit([pt(0, 0), pt(12000, 20)], buckets, 30, { fable: 2000, haiku: 100 });
  // Fable: 21 points per $2000.2. Haiku's $100 at the same rate adds about one point.
  assert.ok(s.pc > 21.9 && s.pc < 22.2, `pc ${s.pc}`);
});

test("long stretches are trusted over short ones", () => {
  // The PC alone took the % from 0 to 40 on $4000, $100 a point. The reading of 15 was logged
  // 20 minutes late, so the stretch 10 -> 15 looks like $700 for 5 points. Taken at its word
  // that would put the PC's part at 34.
  const buckets = { fable: span(0, 24000, 100) };
  const points = [pt(0, 0), pt(6000, 10), pt(10200, 15), pt(12000, 20), pt(24000, 40)];
  const s = estimateSplit(points, buckets, 40, { fable: 4000 });
  assert.ok(s.pc >= 39, `pc ${s.pc}`);
});

test("readings from different weeks are never compared", () => {
  // Last week ended at 90, this week is at 6: the drop is a reset, not negative use.
  const points = [pt(0, 90, RESET), pt(600, 1, RESET + 604800), pt(3000, 4, RESET + 604800)];
  const s = estimateSplit(points, steady, 4, { fable: 500 });
  assert.equal(s.ready, false);
  assert.equal(s.rise, 3);
});

test("the PC's part never exceeds the account's %", () => {
  const s = estimateSplit([pt(0, 10), pt(6000, 20)], steady, 20, { fable: 999_999 });
  assert.equal(s.pc, 20);
  assert.equal(s.other, 0);
});

test("stretches with no PC use don't break the rate", () => {
  // The % rose 10 while this PC used nothing at all (t before any bucket): ignored.
  const points = [pt(-5000, 0), pt(-100, 10), pt(6000, 20)];
  const s = estimateSplit(points, steady, 20, { fable: 1000 });
  assert.equal(s.ready, true);
  // Real: 10. The clean stretch says (10 + 1) points per $1000; the 20-point stretch had the
  // other machine in it and would say 20.
  assert.ok(s.pc >= 10 && s.pc <= 12.2, `pc ${s.pc}`);
});

test("the scan prices a reply at list price, by model and kind of token", () => {
  const u = { input_tokens: 1e6, output_tokens: 1e6, cache_read_input_tokens: 1e6, cache_creation_input_tokens: 2e6, cache_creation: { ephemeral_1h_input_tokens: 1e6 } };
  // Fable 5.2: input 8 + output 40 + read 0.2 + a 5-minute write 10 + a 1-hour write 16.
  assert.equal(Math.round(weigh("claude-fable-5-2", u) * 100) / 100, 74.2);
  // Opus 5.5 is half of Fable per token, except a cache read costs the same.
  assert.equal(Math.round(weigh("claude-opus-5-5", u) * 100) / 100, 37.2);
  // No word on how long a cache write is kept: counted as 5 minutes.
  assert.equal(weigh("claude-sonnet-5-5", { cache_creation_input_tokens: 1e6 }), 2.5);
  assert.equal(family("claude-haiku-5-5"), "haiku");
  assert.equal(family("claude-mythos-5-2"), "fable");
  assert.equal(family("some-new-model"), "fable");
});
