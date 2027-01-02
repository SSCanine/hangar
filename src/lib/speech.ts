// Read-aloud: the voice behind the queue in speechCore.ts. A reply is first turned into a speech
// script (speechScript.ts): whole sentences with the pause that follows each. Lines are prepared a
// couple ahead of the one playing, so speech starts in a second or two and never waits mid-reply.
import { setOutput } from "../../packages/core/voiceDevices";
import { api, errText, inTauri } from "./api";
import { ensureRunning } from "./actions";
import { SOUNDS } from "./chatSounds";
import { useStore } from "./store";
import { speechScript, type Line } from "./speechScript";
import { speechQueue, type Clip, type SpeechSource, type Text, type When } from "./speechCore";

export type { SpeechSource } from "./speechCore";

async function synth(text: string): Promise<Blob> {
  const s = useStore.getState();
  const voice = s.ttsVoice.kokoro ?? "";
  try {
    return await api.tts(text, voice, s.ttsSpeed);
  } catch (e) {
    // Kokoro is a light CPU server: start it once (when it's in the tool list) and try again.
    if (await ensureRunning("kokoro", 45_000)) return api.tts(text, voice, s.ttsSpeed);
    throw e;
  }
}

function play(blob: Blob, key: string): Clip {
  const url = URL.createObjectURL(blob);
  const audio = new Audio(url);
  let end = () => {};
  const done = new Promise<void>((resolve) => {
    end = () => {
      URL.revokeObjectURL(url);
      resolve();
    };
  });
  audio.onended = audio.onerror = end;
  let held = false;
  // Pausing before the sound has started makes play() fail: that is not its end.
  // Route only this conversation. Preserve the existing output for unrelated alerts.
  let ready = false;
  const start = () => {
    if (ready && !held) void audio.play().catch(() => held || end());
  };
  if (key.startsWith("call/")) {
    void setOutput(audio).then(() => { ready = true; start(); }, e => {
      if (!held) useStore.getState().toast(errText(e), "bad");
      end();
    });
  } else {
    ready = true;
    start();
  }
  return {
    done,
    pause() {
      held = true;
      audio.pause();
    },
    resume() {
      held = false;
      start();
    },
    stop() {
      held = true;
      audio.pause();
      end();
    },
  };
}

/** The script for a reply. */
export function scriptFor(markdown: string): Line[] {
  return speechScript(markdown);
}

const queue = speechQueue<Blob>({
  script: scriptFor,
  synth,
  play,
  wait: (ms) => new Promise((r) => setTimeout(r, ms / Math.min(Math.max(useStore.getState().ttsSpeed || 1, 0.5), 2))),
  ahead: 2,
  failed: (e) => useStore.getState().toast(`Couldn't read it aloud: ${errText(e)}`, "bad"),
});

/** What is being read now and what is waiting. */
export const reading = queue.get;
/** Hear every change of `reading()`. */
export const onSpeech = queue.on;

/** Reads `text` aloud. "now" (a button you pressed) goes first, and pressed again it stops; "next"
 *  waits until everything before it has been read. `source` names it in the title bar (and the chat
 *  to open from there). */
export function speak(key: string, text: Text, source?: SpeechSource, when: When = "now"): void {
  if (inTauri || import.meta.env.DEV) queue.say(key, text, source ?? null, when);
}

/** The controls of the title bar and the chat list. */
export const speech = {
  pause: queue.pause,
  resume: queue.resume,
  skip: queue.skip,
  drop: queue.drop,
  clear: queue.clear,
  movedOn: queue.movedOn,
  stop: queue.stop,
  /** Reads a waiting reply right away. */
  now(key: string | undefined) {
    if (key !== undefined && reading().queue.some((w) => w.key === key)) queue.say(key, "", null, "now");
  },
};

/** Plays one of the chime files (public/sounds/<style>-<kind>.wav). `volume` is 0 to 100. */
export function playChime(kind: "done" | "waiting", style?: string, volume = 100) {
  const s = style ?? useStore.getState().chimeStyle;
  const a = new Audio(`/sounds/${s}-${kind}.wav`);
  a.volume = (0.9 * volume) / 100;
  void a.play().catch(() => {});
}

/** Plays one of the chat sounds by its id; "none" and unknown ids play nothing. */
export function playSound(id: string, volume = 100) {
  const file = SOUNDS.find((s) => s.id === id)?.file;
  if (!file) return;
  const a = new Audio(`/sounds/${file}`);
  a.volume = (0.9 * volume) / 100;
  void a.play().catch(() => {});
}
