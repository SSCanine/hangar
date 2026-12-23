import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// A bare useStore() subscribes to the whole store, which changes every few seconds (CPU, GPU and
// tool status), so the component draws again each time. These are on screen all the time (or hold
// the open chat), so they pick the fields they show.
const ALWAYS_ON = ["src/components/Rail.tsx", "src/views/ToolHost.tsx", "src/components/CommandPalette.tsx", "src/views/HomeView.tsx", "src/views/ChatsView.tsx", "src/lib/attach.ts"];

test("always-mounted views never subscribe to the whole store", () => {
  for (const file of ALWAYS_ON) {
    const src = readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
    assert.equal(/useStore\(\s*\)/.test(src), false, `${file} calls useStore() with no selector`);
  }
});
