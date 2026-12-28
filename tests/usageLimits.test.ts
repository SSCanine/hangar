import { test } from "node:test";
import assert from "node:assert/strict";
import { fresher, liveModels } from "../src/lib/usageLimits.ts";

const NOW = 1_000_000;
const RESET = NOW + 86400;

test("inside one window the higher reading wins", () => {
  assert.equal(fresher({ pct: 52, resets_at: RESET }, { pct: 55, resets_at: RESET + 1 }, NOW)?.pct, 55);
  assert.equal(fresher({ pct: 55, resets_at: RESET }, { pct: 52, resets_at: RESET }, NOW)?.pct, 55);
});

test("a later window wins even with a lower number", () => {
  assert.equal(fresher({ pct: 90, resets_at: RESET }, { pct: 3, resets_at: RESET + 7 * 86400 }, NOW)?.pct, 3);
});

test("missing and finished windows are skipped", () => {
  assert.equal(fresher(null, { pct: 40, resets_at: RESET }, NOW)?.pct, 40);
  assert.equal(fresher({ pct: 40 }, undefined, NOW)?.pct, 40);
  assert.equal(fresher({ pct: 99, resets_at: NOW - 10 }, { pct: 4, resets_at: RESET }, NOW)?.pct, 4);
  assert.equal(fresher({ pct: 99, resets_at: NOW - 10 }, null, NOW), null);
});

test("only models whose week is still running are listed", () => {
  const limits = { at: NOW, models: [{ name: "Fable", pct: 53, resets_at: RESET }, { name: "Old", pct: 80, resets_at: NOW - 5 }, { name: "NoReset", pct: 1 }] };
  assert.deepEqual(liveModels(limits, NOW).map((m) => m.name), ["Fable", "NoReset"]);
  assert.deepEqual(liveModels(null, NOW), []);
});

import { meterKey, modelKey, windowKey, showBar, readMeterPrefs } from "../src/lib/usageLimits.ts";

test("meter preferences are scoped to each assistant and Codex slot", () => {
  assert.notEqual(meterKey("claude"), meterKey("codex"));
  assert.notEqual(meterKey("codex", "1"), meterKey("codex", "2"));
  assert.notEqual(windowKey(300), windowKey(10080));
  assert.equal(modelKey(" Fable "), modelKey("fable"));
});
test("hiding and restoring bars preserves explicit choices across readings and restarts", () => {
  const prefs = readMeterPrefs(JSON.stringify({ week: false, five: false, [modelKey("Fable")]: true, [windowKey(300)]: false }));
  assert.equal(showBar(prefs, "week", true), false);
  assert.equal(showBar(prefs, "five", true), false);
  assert.equal(showBar(prefs, modelKey("Fable"), false), true);
  assert.equal(showBar(prefs, modelKey("New"), false), false);
  assert.equal(showBar(prefs, windowKey(300), true), false);
  assert.equal(showBar(prefs, windowKey(10080), true), true);
});
test("malformed or irrelevant settings do not hide meters", () => {
  for (const v of [null, "[", "null", "[true]", '{"week":"false","other":true,"__proto__":true}'])
    assert.deepEqual(readMeterPrefs(v), {});
});
