// The Voice button in a chat with a local model: talk, and the answer is read aloud while the model is
// still writing it. Speech, model and voice all run on this PC.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState, type ComponentProps } from "react";
import { VoiceLink } from "../../packages/core/VoiceLink";
import { ensureRunning } from "../lib/actions";
import { api, errText } from "../lib/api";
import { sentenceFeed } from "../lib/liveSpeech";
import { reading, speak, speech } from "../lib/speech";
import { liveText } from "../lib/speechCore";
import { STT_TOOL, STT_URL } from "../lib/voice";
import { gib, quickModel, shortName, type Model } from "../localChat/core";
import type { VoiceControls } from "../localChat/Local";
import { changeLocal, talkLocal, useLocalThread } from "../localChat/store";

/** Which model answers, and a quicker one when the chat has a big one. */
function CallModel({ id }: { id: string }) {
  const t = useLocalThread(id);
  const [models, setModels] = useState<Model[]>();
  const [error, setError] = useState("");
  const device = t?.device;
  useEffect(() => {
    let alive = true;
    if (device) void invoke<Model[]>("local_models", { device }).then((m) => alive && setModels(m), (e) => alive && setError(errText(e)));
    return () => void (alive = false);
  }, [device]);
  if (!t) return null;
  const use = (model: string) => void changeLocal(id, { model }).catch((e) => setError(errText(e)));
  const quick = models && quickModel(models, t.model);
  const now = models?.find((m) => m.name === t.model);
  return (
    <div className="my-1.5">
      <label className="flex flex-wrap items-center gap-2">
        Model for this chat
        <select
          className="min-w-0 max-w-full rounded-lg border border-line bg-night px-2 py-1 text-moon"
          value={t.model}
          disabled={t.pending || !models}
          onChange={(e) => use(e.target.value)}
        >
          {!now && <option value={t.model}>{shortName(t.model)}</option>}
          {[...(models ?? [])].sort((a, b) => a.bytes - b.bytes).map((m) => (
            <option key={m.name} value={m.name}>
              {shortName(m.name)} ({gib(m.bytes)})
            </option>
          ))}
        </select>
      </label>
      {quick && (
        <p>
          Smaller models answer sooner.{" "}
          <button type="button" className="text-gold underline disabled:opacity-50" disabled={t.pending} onClick={() => use(quick.name)}>
            Use {shortName(quick.name)} ({gib(quick.bytes)})
          </button>
        </p>
      )}
      {now && !now.resident && <p>The first answer takes longer, because the model loads then.</p>}
      {error && <p role="alert" className="text-bad">{error}</p>}
    </div>
  );
}

export function LocalVoice({ id, keep, caption }: ComponentProps<VoiceControls>) {
  const t = useLocalThread(id);
  /** A call is on. */
  const on = useRef(false);
  /** Counts what you said, so an answer to something earlier stays silent. */
  const turns = useRef(0);
  if (!t) return null;
  const mine = `call/${id}/`;
  const source = { label: t.name, chat: { id } };
  const say = (text: string) => void (on.current && speak(mine + crypto.randomUUID(), text, source, "next"));

  function hush() {
    for (const job of reading().queue) if (job.key.startsWith(mine)) speech.drop(job.key);
    if (reading().key?.startsWith(mine)) speech.skip();
  }

  function send(text: string): boolean {
    // What is being read answers something you said before.
    hush();
    const turn = ++turns.current;
    const aloud = liveText();
    const next = sentenceFeed();
    let begun = false;
    const hear = (all: string, done: boolean) => {
      aloud.add(next(all, done));
      if (begun || !on.current || turn !== turns.current || !aloud.lines.length) return;
      begun = true;
      speak(mine + crypto.randomUUID(), aloud, source, "next");
    };
    talkLocal(id, text, {
      text: (all) => hear(all, false),
      end(all, problem) {
        hear(all, true);
        aloud.end();
        if (problem) say("The model didn't finish its answer. Look at the chat.");
      },
    }).catch(() => {
      keep(text);
      say("That wasn't sent. Your words are in the message box.");
    });
    return true;
  }

  return (
    <VoiceLink
      id={id}
      session=""
      codex={false}
      enabled
      canTalk={!!t.model}
      messages={null}
      model={{
        name: shortName(t.model),
        where: t.device === "pc" ? "Nothing leaves this PC." : "The text goes to your Mac.",
        setup: <CallModel id={id} />,
      }}
      host={{
        live(now) {
          on.current = now;
          void api.voiceCallOn(now).catch(() => {});
        },
        unsent: keep,
        caption: (c) => caption(c?.role === "user" ? c.text : ""),
        openClaude: () => Promise.resolve(),
        microphone: async () => (await api.voiceGet()).settings.mic,
        ready: () => ensureRunning(STT_TOOL, 45_000),
        transcribe: (audio) => api.stt(STT_URL, audio, "audio/wav"),
        send,
        playing: () => !!reading().key && !reading().loading,
        interrupt: hush,
        say,
      }}
    />
  );
}
