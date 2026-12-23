import { test } from "node:test";
import assert from "node:assert/strict";
import { safeStorage, type KeyValue } from "../src/lib/safeStorage.ts";

/** A localStorage stand-in that holds at most `room` characters and counts its writes. */
function fake(room = Infinity) {
  const data = new Map<string, string>();
  const s = {
    writes: 0,
    data,
    getItem: (k: string) => data.get(k) ?? null,
    setItem(k: string, v: string) {
      s.writes++;
      if (v.length > room) throw new DOMException("The quota has been exceeded.", "QuotaExceededError");
      data.set(k, v);
    },
    removeItem: (k: string) => void data.delete(k),
  };
  return s;
}

test("a save that does not fit never throws, keeps the last good save and is reported once", () => {
  const back = fake(20);
  const fails: unknown[] = [];
  const s: KeyValue = safeStorage(back, (e) => fails.push(e));
  s.setItem("hangar", "small");
  assert.doesNotThrow(() => s.setItem("hangar", "x".repeat(50)));
  assert.doesNotThrow(() => s.setItem("hangar", "y".repeat(50)));
  assert.equal(back.data.get("hangar"), "small", "the last good save stays");
  assert.equal(fails.length, 1, "told once while it keeps failing");
  s.setItem("hangar", "fits again");
  s.setItem("hangar", "z".repeat(50));
  assert.equal(fails.length, 2, "told again after a save worked in between");
});

test("saving the same text again writes nothing", () => {
  const back = fake();
  back.data.set("hangar", "{\"v\":1}");
  const s = safeStorage(back);
  assert.equal(s.getItem("hangar"), "{\"v\":1}");
  s.setItem("hangar", "{\"v\":1}");
  assert.equal(back.writes, 0, "what was read is not written back");
  s.setItem("hangar", "{\"v\":2}");
  s.setItem("hangar", "{\"v\":2}");
  assert.equal(back.writes, 1);
  s.removeItem("hangar");
  s.setItem("hangar", "{\"v\":2}");
  assert.equal(back.writes, 2, "after a remove the same text is saved again");
});

test("a failing report never breaks the save", () => {
  const s = safeStorage(fake(0), () => {
    throw new Error("the store is not ready yet");
  });
  assert.doesNotThrow(() => s.setItem("hangar", "x"));
});
