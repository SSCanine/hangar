import { test } from "node:test";
import assert from "node:assert/strict";
import { sameFields, skipUnchanged } from "../src/lib/persistSkip.ts";

type S = { view: { type: string }; chats: string[]; n: number };

function fake(stored: { state: S; version: number } | null = null) {
  const writes: { state: S; version: number }[] = [];
  return {
    writes,
    storage: {
      getItem: (_name: string) => stored,
      setItem: (_name: string, value: { state: S; version: number }) => void writes.push(value),
      removeItem: (_name: string) => {},
    },
  };
}

test("fields compare by reference, and the key set must match", () => {
  const chats = ["a"];
  assert.equal(sameFields({ chats, n: 1 }, { chats, n: 1 }), true);
  assert.equal(sameFields({ chats, n: 1 }, { chats: ["a"], n: 1 }), false);
  assert.equal(sameFields({ chats, n: 1 }, { chats }), false);
  assert.equal(sameFields({ n: NaN }, { n: NaN }), true);
});

test("a change to a field that isn't saved writes nothing", () => {
  const f = fake();
  const s = skipUnchanged<S>(f.storage)!;
  const view = { type: "home" };
  const chats = ["a"];
  s.setItem("hangar", { state: { view, chats, n: 1 }, version: 1 });
  // The next poll: partialize builds a new object with the same fields.
  s.setItem("hangar", { state: { view, chats, n: 1 }, version: 1 });
  s.setItem("hangar", { state: { view, chats, n: 1 }, version: 1 });
  assert.equal(f.writes.length, 1);
  s.setItem("hangar", { state: { view, chats: [...chats, "b"], n: 1 }, version: 1 });
  assert.equal(f.writes.length, 2);
  assert.deepEqual(f.writes[1].state.chats, ["a", "b"]);
});

test("right after loading, the loaded objects are not written back", () => {
  const loaded = { state: { view: { type: "chats" }, chats: ["x"], n: 2 }, version: 1 };
  const f = fake(loaded);
  const s = skipUnchanged<S>(f.storage)!;
  const read = s.getItem("hangar") as { state: S; version: number };
  // zustand merges the loaded fields into the store as they are, so the next write holds them.
  s.setItem("hangar", { state: { ...read.state }, version: 1 });
  assert.equal(f.writes.length, 0);
  s.setItem("hangar", { state: { ...read.state, n: 3 }, version: 1 });
  assert.equal(f.writes.length, 1);
});

test("a new version is always written", () => {
  const f = fake();
  const s = skipUnchanged<S>(f.storage)!;
  const state = { view: { type: "home" }, chats: [], n: 0 };
  s.setItem("hangar", { state, version: 1 });
  s.setItem("hangar", { state: { ...state }, version: 2 });
  assert.equal(f.writes.length, 2);
});

test("no storage stays no storage", () => {
  assert.equal(skipUnchanged<S>(undefined), undefined);
});

test("with zustand's own persist: polls write nothing, a saved change writes once", async () => {
  const { createStore } = await import("zustand/vanilla");
  const { createJSONStorage, persist } = await import("zustand/middleware");
  const data = new Map<string, string>([["hangar", JSON.stringify({ state: { pinned: ["a"] }, version: 1 })]]);
  let writes = 0;
  const local = {
    getItem: (k: string) => data.get(k) ?? null,
    setItem: (k: string, v: string) => void (writes++, data.set(k, v)),
    removeItem: (k: string) => void data.delete(k),
  };
  type T = { pinned: string[]; sys: number };
  const store = createStore<T>()(
    persist(() => ({ pinned: [] as string[], sys: 0 }), {
      name: "hangar",
      version: 1,
      partialize: (s) => ({ pinned: s.pinned }),
      storage: skipUnchanged(createJSONStorage<{ pinned: string[] }>(() => local)),
    }),
  );
  assert.deepEqual(store.getState().pinned, ["a"]);
  for (let i = 1; i <= 5; i++) store.setState({ sys: i });
  assert.equal(writes, 0);
  store.setState({ pinned: ["a", "b"] });
  store.setState({ sys: 6 });
  assert.equal(writes, 1);
  assert.deepEqual(JSON.parse(data.get("hangar")!).state.pinned, ["a", "b"]);
});
