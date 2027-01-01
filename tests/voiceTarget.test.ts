import { test } from "node:test";
import assert from "node:assert/strict";
import { onScreen } from "../src/lib/voiceTarget.ts";
import { offered, OFFER_MS, fate, length, size, type Kept } from "../src/lib/kept.ts";

const chat = (id: string, kind = "background") => ({ id, kind, session_id: `s-${id}`, cwd: "C:\\work\\shop", name: id }) as never;
const isLocal = (c: { id: string }) => c.id.startsWith("local");
const base = { newChat: false, friend: false, isLocal };

test("a spoken message goes to the chat that is open", () => {
  assert.deepEqual(onScreen({ ...base, open: chat("a") }), { kind: "chat", id: "a", session_id: "s-a", cwd: "C:\\work\\shop", name: "a" });
  assert.equal(onScreen(base).kind, "elsewhere");
});

test("the New chat page wins over the chat that was open before it", () => {
  assert.equal(onScreen({ ...base, newChat: true, open: chat("a") }).kind, "new_chat");
});

test("a chat that can't take it says so, and never passes it on", () => {
  for (const s of [{ open: chat("local-1") }, { open: chat("a", "interactive") }, { friend: true }]) {
    const v = onScreen({ ...base, ...s });
    assert.ok(v.kind === "closed" && v.why.length > 10);
  }
});

const kept = (id: number, patch: Partial<Kept> = {}): Kept =>
  ({ id: String(id), state: "unsent", reason: "", text: "hi", rough: false, seconds: 0, to: null, seen: false, sound: false, ...patch });

test("the card offers the newest message that reached no chat", () => {
  const now = 1_700_000_100_000;
  const list = [kept(now - 1, { state: "sent" }), kept(now - 2, { seen: true }), kept(now - 3, { text: "" }), kept(now - 4), kept(now - 5)];
  assert.equal(offered(list, now)?.id, String(now - 4));
  assert.equal(offered([kept(now - OFFER_MS - 1)], now), undefined);
});

test("what became of it, in words", () => {
  assert.equal(fate(kept(1, { state: "sent", to: { id: "a", title: "coupons", project: "shop" } })), "Sent to coupons");
  assert.equal(fate(kept(1, { reason: "You stopped it" })), "You stopped it");
  assert.equal(length(6.4), "6s");
  assert.equal(length(125), "2m 05s");
});

test("the room they take, in plain sizes", () => {
  assert.deepEqual([0, 900, 2.5 * 2 ** 20, 561 * 2 ** 20, 1.5 * 2 ** 30].map(size), ["0 KB", "1 KB", "2.5 MB", "561 MB", "1.5 GB"]);
});
