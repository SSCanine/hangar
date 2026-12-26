import { test } from "node:test";
import assert from "node:assert/strict";
import { byMinute, leaders, peaks, usesOf, type Use, type UsageSample } from "../src/lib/usageMath.ts";
import type { Group } from "../src/lib/procmatch.ts";

const use = (key: string, cpu: number, gpu = 0): Use => ({ key, cpu, gpu, vram: 0, mem: 0, procs: 1 });
const at = (min: number, sec: number, cpu: number, top: Use[], gpu = 0): UsageSample => ({ t: min * 60_000 + sec * 1000, cpu, gpu, top });

test("minutes average their readings per owner", () => {
  const m = byMinute([at(10, 0, 40, [use("a", 30)]), at(10, 30, 60, [use("a", 10), use("b", 20)])], "cpu");
  assert.equal(m.length, 1);
  assert.equal(m[0].total, 50);
  assert.equal(m[0].parts.get("a"), 20);
  assert.equal(m[0].parts.get("b"), 10);
});

test("minutes with no readings come back empty, so the chart shows the gap", () => {
  const m = byMinute([at(10, 0, 40, [use("a", 30)]), at(13, 0, 20, [use("a", 10)])], "cpu");
  assert.deepEqual(
    m.map((x) => [x.t / 60_000, x.total, x.parts.size]),
    [
      [10, 40, 1],
      [11, 0, 0],
      [12, 0, 0],
      [13, 20, 1],
    ],
  );
  assert.deepEqual(byMinute([], "cpu"), []);
});

test("leaders rank by total use over the window and skip idle owners", () => {
  const h = [at(1, 0, 0, [use("a", 5), use("b", 30), use("c", 0)]), at(2, 0, 0, [use("a", 40)])];
  assert.deepEqual(leaders(h, "cpu", 6), ["a", "b"]);
  assert.deepEqual(leaders(h, "cpu", 1), ["a"]);
  assert.deepEqual(leaders(h, "gpu", 6), []);
});

test("a busy stretch is one peak at its highest point, newest first", () => {
  const h = [
    at(1, 0, 75, [use("a", 70)]),
    at(1, 30, 90, [use("b", 80), use("a", 5)]),
    at(2, 0, 50, []),
    at(10, 0, 80, [use("c", 60)]),
  ];
  const p = peaks(h, "cpu");
  assert.deepEqual(
    p.map((x) => [x.t, x.total, x.who[0].key]),
    [
      [600_000, 80, "c"],
      [90_000, 90, "b"],
    ],
  );
});

test("a reading's owners add up their processes' GPU load, capped, busiest first", () => {
  const row = (gpu_load: number) => ({ pid: 1, ppid: null, name: "x.exe", exe: "", cmd: "", cwd: "", cpu: 0, mem: 10, ports: [], vram: 0, gpu_load, gpu: gpu_load > 0 });
  const group = (key: string, cpu: number, loads: number[], vram = 0): Group => ({
    owner: { kind: "other", key, name: key },
    procs: loads.map(row),
    cpu,
    mem: 10 * loads.length,
    vram,
    gpu: loads.some((l) => l > 0),
    ports: [],
    scripts: [],
  });
  const u = usesOf([group("idle", 0, [0]), group("game", 12, [70, 60], 9000), group("chrome", 20, [0, 0, 0])]);
  assert.deepEqual(
    u.map((x) => [x.key, x.cpu, x.gpu, x.procs]),
    [
      ["game", 12, 100, 2],
      ["chrome", 20, 0, 3],
    ],
  );
});
