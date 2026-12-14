import { test } from "node:test";
import assert from "node:assert/strict";
import { cueUrl, takeReply, VOICE_DEFAULTS, VOICE_SERVER, vocabFromText, watchReply, VOICE_WATCH_MS } from "../src/lib/voiceHotkey.ts";

test("the voice hotkey is off by default and uses Hangar's own speech server", () => {
  assert.equal(VOICE_DEFAULTS.enabled, false);
  assert.equal(VOICE_DEFAULTS.server, VOICE_SERVER);
  assert.equal(VOICE_DEFAULTS.mic, "");
  assert.equal(VOICE_DEFAULTS.ptt_button, "");
});

test("only the known cues map to a sound file", () => {
  assert.equal(cueUrl("sent"), "/sounds/voice-sent.wav");
  assert.equal(cueUrl("cancel"), "/sounds/voice-cancel.wav");
  assert.equal(cueUrl("../x"), null);
  assert.equal(cueUrl(""), null);
});

test("vocabulary lines are trimmed and blanks dropped", () => {
  assert.deepEqual(vocabFromText(" Sky Garden \n\n comfy you eye => ComfyUI \n"), ["Sky Garden", "comfy you eye => ComfyUI"]);
  assert.deepEqual(vocabFromText(""), []);
});

test("a chat you spoke to has its next reply read once, within the window", () => {
  const w = new Map<string, number>();
  watchReply(w, "a", 1000);
  watchReply(w, "", 1000);
  assert.equal(w.size, 1);
  assert.equal(takeReply(w, "b", 2000), false);
  assert.equal(takeReply(w, "a", 2000), true);
  assert.equal(takeReply(w, "a", 3000), false); // only once
  watchReply(w, "a", 1000);
  assert.equal(takeReply(w, "a", 1000 + VOICE_WATCH_MS + 1), false); // too late
  assert.equal(w.size, 0);
});
