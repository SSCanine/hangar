// Read-aloud player: one voice at a time. The reply is first turned into a speech script
// (speechScript.ts): whole sentences with the pause that follows each. Lines are prepared a
// couple ahead of the one playing, so speech starts in a second or two and never waits mid-reply.
import { api, errText, inTauri } from "./api";
import { ensureRunning } from "./actions";
import { useStore } from "./store";
import { speechScript, type Line } from "./speechScript";

type Listener = (playingKey: string | null, loading: boolean) => void;

const listeners = new Set<Listener>();
let playingKey: string | null = null;
let loading = false;
let run = 0;
let audio: HTMLAudioElement | null = null;

function emit() {
  for (const l of listeners) l(playingKey, loading);
}

export function onSpeech(l: Listener): () => void {
  listeners.add(l);
  l(playingKey, loading);
  return () => listeners.delete(l);
}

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

function playBlob(blob: Blob, my: number): Promise<void> {
  return new Promise((resolve) => {
    if (my !== run) return resolve();
    const url = URL.createObjectURL(blob);
    audio = new Audio(url);
    const done = () => {
      URL.revokeObjectURL(url);
      resolve();
    };
    audio.onended = done;
    audio.onerror = done;
    audio.play().catch(done);
  });
}

/** How many lines to have ready beyond the one playing. */
const AHEAD = 2;

/** The script for a reply, shaped for the chosen voice. */
export function scriptFor(markdown: string): Line[] {
  return speechScript(markdown);
}

function wait(ms: number): Promise<void> {
  return new Promise((r) => setTimeout(r, ms));
}

/** Reads `text` aloud. Pressing play on the same key again stops it. */
export async function speak(key: string, markdown: string): Promise<void> {
  if (!inTauri) return;
  if (playingKey === key) return stop();
  stop();
  const my = ++run;
  const lines = scriptFor(markdown);
  if (!lines.length) return;
  playingKey = key;
  loading = true;
  emit();
  // Lines are prepared in order, one request at a time, up to AHEAD beyond the one playing.
  const ready: Promise<Blob>[] = [];
  const prepare = (upTo: number) => {
    while (ready.length <= Math.min(upTo, lines.length - 1)) {
      const i = ready.length;
      const before: Promise<unknown> = i ? ready[i - 1].catch(() => {}) : Promise.resolve();
      ready.push(
        before.then(() => {
          if (my !== run) throw new Error("stopped");
          return synth(lines[i].text);
        }),
      );
      ready[i].catch(() => {}); // a line that is never played must not raise an unhandled error
    }
  };
  try {
    const speed = Math.min(Math.max(useStore.getState().ttsSpeed || 1, 0.5), 2);
    for (let i = 0; i < lines.length && my === run; i++) {
      prepare(i + AHEAD);
      const blob = await ready[i];
      if (my !== run) break;
      loading = false;
      emit();
      await playBlob(blob, my);
      if (my === run && lines[i].pause) await wait(lines[i].pause / speed);
    }
  } catch (e) {
    if (my === run) useStore.getState().toast(`Couldn't read it aloud: ${errText(e)}`, "bad");
  } finally {
    if (my === run) {
      playingKey = null;
      loading = false;
      emit();
    }
  }
}

export function stop() {
  run++;
  audio?.pause();
  audio = null;
  if (playingKey !== null || loading) {
    playingKey = null;
    loading = false;
    emit();
  }
}

/** Plays one of the chime files (public/sounds/<style>-<kind>.wav). */
export function playChime(kind: "done" | "waiting", style?: string) {
  const s = style ?? useStore.getState().chimeStyle;
  const a = new Audio(`/sounds/${s}-${kind}.wav`);
  a.volume = 0.9;
  void a.play().catch(() => {});
}
