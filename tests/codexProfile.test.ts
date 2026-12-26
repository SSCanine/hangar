import { test } from "node:test";
import assert from "node:assert/strict";
import { chooseProfile, profileForChat } from "../src/lib/codexProfile.ts";

test("a profile change for new work never retargets old conversations", () => {
  for (const slot of [1, 2, 1] as const) {
    chooseProfile(slot);
    assert.equal(profileForChat("codex:1-example"), 1);
    assert.equal(profileForChat("codex:2-example"), 2);
    assert.equal(profileForChat("codex:3-example"), null);
    assert.equal(profileForChat("example"), null);
  }
});
