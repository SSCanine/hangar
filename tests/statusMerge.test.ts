import { test } from "node:test";
import assert from "node:assert/strict";
import { keepSameRecord, keepSameStatus } from "../src/lib/statusMerge.ts";

const up = (id: string, ms = 3) => ({ id, running: true, via: "http" as const, ms });
const down = (id: string, ms = 3) => ({ id, running: false, via: "tcp" as const, ms });

test("a quiet poll gives back the very same status object", () => {
  const prev = { a: up("a"), b: down("b") };
  // A new poll: new objects, only the timing differs.
  const next = { a: up("a", 9), b: down("b", 12) };
  assert.equal(keepSameStatus(prev, next), prev);
});

test("a tool that went up or down is new, the others keep their objects", () => {
  const prev = { a: up("a"), b: down("b") };
  const out = keepSameStatus(prev, { a: up("a", 5), b: up("b") });
  assert.notEqual(out, prev);
  assert.equal(out.a, prev.a);
  assert.notEqual(out.b, prev.b);
  assert.equal(out.b.running, true);
});

test("a tool added to or taken off the list makes a new object", () => {
  const prev = { a: up("a") };
  const added = keepSameStatus(prev, { a: up("a"), b: down("b") });
  assert.notEqual(added, prev);
  assert.equal(added.a, prev.a);
  assert.notEqual(keepSameStatus({ a: up("a"), b: down("b") }, { a: up("a") }), prev);
  assert.deepEqual(Object.keys(keepSameStatus({ a: up("a"), b: down("b") }, { a: up("a") })), ["a"]);
});

test("the starting list is kept when nothing in it changed", () => {
  const prev = { a: 100 };
  assert.equal(keepSameRecord(prev, { a: 100 }), prev);
  assert.deepEqual(keepSameRecord(prev, {}), {});
  assert.deepEqual(keepSameRecord(prev, { a: 100, b: 5 }), { a: 100, b: 5 });
  assert.deepEqual(keepSameRecord(prev, { a: 101 }), { a: 101 });
});
