import { test } from "node:test";
import assert from "node:assert/strict";
import { cueUrl, VOICE_DEFAULTS, VOICE_SERVER, vocabFromText } from "../src/lib/voiceHotkey.ts";

test("the voice hotkey is off by default and uses Hangar's own speech server", () => {
  assert.equal(VOICE_DEFAULTS.enabled, false);
  assert.equal(VOICE_DEFAULTS.server, VOICE_SERVER);
  assert.equal(VOICE_DEFAULTS.mic, "");
  assert.equal(VOICE_DEFAULTS.ptt_button, "");
  assert.equal(VOICE_DEFAULTS.by_name, true);
  assert.deepEqual([VOICE_DEFAULTS.stop_hotkey, VOICE_DEFAULTS.keep_days, VOICE_DEFAULTS.keep_dir], ["F9", 3, ""]);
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
