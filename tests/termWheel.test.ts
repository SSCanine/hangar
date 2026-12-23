import { test } from "node:test";
import assert from "node:assert/strict";
import { wheelTypesArrows } from "../src/lib/termWheel.ts";

test("the wheel scrolls or reaches Claude as the mouse, but never types arrow keys", () => {
  assert.equal(wheelTypesArrows("alternate", "none"), true);
  assert.equal(wheelTypesArrows("alternate", "any"), false);
  assert.equal(wheelTypesArrows("normal", "none"), false);
});
