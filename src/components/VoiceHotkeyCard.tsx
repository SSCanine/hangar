// Settings > Voice hotkey: talk to your Claude chats from anywhere. Off until turned on.
import clsx from "clsx";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { Mic } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { KEEP_CHOICES } from "../lib/kept";
import { KeptList } from "./KeptMessages";
import { KeyPicker, useCancelOnClickAway } from "./KeyPicker";
import { api, errText } from "../lib/api";
import { STOP_KEYS, VOICE_DEFAULTS, VOICE_DELAYS, VOICE_KEYS, VOICE_SERVER, vocabFromText, type VoiceSettings } from "../lib/voiceHotkey";

function Switch({ on, onChange, label, hint }: { on: boolean; onChange: (v: boolean) => void; label: string; hint?: string }) {
  return (
    <label className="flex items-start gap-3 py-2 cursor-pointer">
      <button
        role="switch"
        aria-checked={on}
        onClick={() => onChange(!on)}
        className={clsx("mt-0.5 w-9 h-5 rounded-full relative transition-colors shrink-0", on ? "bg-gold" : "bg-line")}
      >
        <span className={clsx("absolute top-0.5 w-4 h-4 rounded-full bg-night transition-all", on ? "left-[18px]" : "left-0.5")} />
      </button>
      <span>
        <span className="block text-[14px]">{label}</span>
        {hint && <span className="block text-[12.5px] text-dim">{hint}</span>}
      </span>
    </label>
  );
}

export function VoiceHotkeyCard() {
  const [v, setV] = useState<VoiceSettings>(VOICE_DEFAULTS);
  const [err, setErr] = useState<string | null>(null);
  const [mics, setMics] = useState<string[] | null>(null);
  const [folder, setFolder] = useState("");
  const [serverDraft, setServerDraft] = useState("");
  const [capturing, setCapturing] = useState(false);
  const [btnWarn, setBtnWarn] = useState<string | null>(null);
  const [vocabDraft, setVocabDraft] = useState("");
  const captureBtn = useRef<HTMLButtonElement>(null);
  useCancelOnClickAway(capturing, captureBtn);

  useEffect(() => {
    void api
      .voiceGet()
      .then((st) => {
        setV(st.settings);
        setFolder(st.folder);
        setServerDraft(st.settings.server);
        setVocabDraft(st.settings.vocabulary.join("\n"));
        setErr(st.error);
        // The mic list needs the speech server: only ask for it once the hotkey is on.
        if (st.settings.enabled) loadMics();
      })
      .catch((e) => setErr(errText(e)));
  }, []);

  function loadMics() {
    void api
      .voiceMics()
      .then(setMics)
      .catch((e) => {
        setMics([]);
        setErr(errText(e));
      });
  }

  /** Resolves to what went wrong, or null. */
  async function save(patch: Partial<VoiceSettings>): Promise<string | null> {
    const next = { ...v, ...patch };
    try {
      const st = await api.voiceSet(next);
      setV(st.settings);
      setFolder(st.folder);
      setServerDraft(st.settings.server);
      setErr(st.error);
      if (st.settings.enabled && (mics === null || patch.server !== undefined)) loadMics();
      return st.error;
    } catch (e) {
      setErr(errText(e));
      setServerDraft(v.server);
      return errText(e);
    }
  }

  const [moving, setMoving] = useState(false);
  async function moveTo(dir: string) {
    setMoving(true);
    setErr(null);
    try {
      const st = await api.voiceKeepFolder(dir);
      setV(st.settings);
      setFolder(st.folder);
    } catch (e) {
      setErr(errText(e));
      void api.voiceGet().then((st) => (setV(st.settings), setFolder(st.folder))).catch(() => {});
    } finally {
      setMoving(false);
    }
  }

  async function chooseFolder() {
    try {
      const got = await pickFolder({ directory: true, multiple: false, defaultPath: folder || undefined, title: "Where to keep your voice messages" });
      if (typeof got === "string") await moveTo(got);
    } catch (e) {
      setErr(errText(e));
    }
  }

  async function captureButton() {
    setCapturing(true);
    setBtnWarn(null);
    try {
      const got = await api.voiceCaptureButton();
      if (got) {
        setBtnWarn(got.warning);
        await save({ ptt_button: got.name });
      }
    } catch (e) {
      setErr(errText(e));
    } finally {
      setCapturing(false);
    }
  }

  function saveVocab() {
    const list = vocabFromText(vocabDraft);
    if (list.join("\n") !== v.vocabulary.join("\n")) void save({ vocabulary: list });
  }

  const micMatch = (mics ?? []).find((m) => v.mic && m.toLowerCase().includes(v.mic.toLowerCase()));

  return (
    <section data-advanced className="rounded-2xl border border-line bg-panel/50 p-6 mb-5">
      <h2 className="flex items-center gap-2.5 text-[17px] font-semibold mb-1">
        <Mic size={18} className="text-gold" /> Voice hotkey
      </h2>
      <p className="text-[13.5px] text-dim mb-3">
        Talk to your Claude chats from anywhere in Windows, even over a full-screen app. <b className="text-moon">Hold</b> the key and talk, let go to send.
        Or <b className="text-moon">tap</b> it, talk, and it sends when you stop. It goes to the chat you have open, after a short countdown. Press
        the key again during the countdown to stop it, or say "never mind".
      </p>

      <Switch on={v.enabled} onChange={(on) => void save({ enabled: on })} label="Voice hotkey on" hint="Needs Hangar's speech-to-text (see the README)." />
      {err && <p className="text-[13px] text-bad mb-2">{err}</p>}

      <div className={clsx(!v.enabled && "opacity-50 pointer-events-none")}>
        <KeyPicker
          label="Talk key"
          value={v.hotkey}
          presets={VOICE_KEYS}
          hint="Click Learn and press the key you want, also the play/pause key of your keyboard. While Hangar runs, no other app sees this key."
          save={(hotkey) => save({ hotkey })}
        />
      </div>
      <KeyPicker
        label="Stop key"
        value={v.stop_hotkey}
        presets={STOP_KEYS}
        hint="Ends a recording or a voice call in a chat without sending. Hangar only takes this key while one is on, so your other apps keep it."
        save={(stop_hotkey) => save({ stop_hotkey })}
      />

      <div className="mt-4 text-[13px] text-dim mb-1.5">Keep my voice messages</div>
      <div className="flex flex-wrap gap-2">
        {KEEP_CHOICES.map((c) => (
          <button
            key={c.days}
            aria-pressed={v.keep_days === c.days}
            onClick={() => void save({ keep_days: c.days })}
            className={clsx("rounded-lg border px-2.5 py-1.5 text-[13px]", v.keep_days === c.days ? "border-gold bg-gold/10" : "border-line hover:border-faint")}
          >
            {c.name}
          </button>
        ))}
      </div>
      <p className="text-[12px] text-faint mt-1">
        A message you stopped, or that failed to send, waits above the message box of your chat. Words and sound stay on this PC. Once a message
        is sent its sound goes after an hour, because that is what takes the space.
      </p>
      <div className="flex flex-wrap items-center gap-2 mt-2 text-[13px]">
        <span className="text-dim">Folder</span>
        <code className="rounded-md bg-night border border-line px-2 py-1 text-[12px] break-all">{folder}</code>
        <button disabled={moving} onClick={() => void chooseFolder()} className="rounded-lg border border-line px-2.5 py-1 hover:border-faint">{moving ? "Moving them…" : "Change"}</button>
        {v.keep_dir && (
          <button disabled={moving} onClick={() => void moveTo("")} className="rounded-lg border border-line px-2.5 py-1 text-dim hover:border-faint">Use Hangar's own</button>
        )}
      </div>
      <Switch
        on={v.keep_skip_bin}
        onChange={(keep_skip_bin) => void save({ keep_skip_bin })}
        label="Free the space right away"
        hint="Old messages are deleted for good. Off: they go to the Recycle Bin and take up space there until it is emptied."
      />
      <KeptList />

      <div className={clsx(!v.enabled && "opacity-50 pointer-events-none")}>
        <div className="mt-4 text-[13px] text-dim mb-1.5">Push-to-talk button</div>
        <div className="flex flex-wrap gap-2 items-center">
          <button
            ref={captureBtn}
            onClick={() => void captureButton()}
            disabled={capturing}
            className={clsx(
              "rounded-lg border px-2.5 py-1.5 text-[13px] min-w-[9rem]",
              capturing ? "border-gold bg-gold/10 animate-pulse" : v.ptt_button ? "border-gold bg-gold/10" : "border-line hover:border-faint",
            )}
          >
            {capturing ? "Press it now... (Esc cancels)" : v.ptt_button || "Set button"}
          </button>
          {v.ptt_button && !capturing && (
            <button onClick={() => void save({ ptt_button: "" })} className="rounded-lg border border-line px-2.5 py-1.5 text-[13px] hover:border-faint">
              Clear
            </button>
          )}
        </div>
        {btnWarn && <p className="text-[12.5px] text-bad mt-1">{btnWarn}</p>}
        <p className="text-[12px] text-faint mt-1">
          Optional. One button, no combo, so it works while you hold Shift or Ctrl. Good picks: a mouse thumb button, or a spare mouse or keyboard button
          set to F13 in its own software. Hangar takes that button for itself while it runs. The key above keeps working too.
        </p>

        <div className="mt-4 text-[13px] text-dim mb-1.5">Microphone</div>
        <select
          value={micMatch ?? v.mic}
          onChange={(e) => void save({ mic: e.target.value })}
          className="w-full max-w-md rounded-lg border border-line bg-night px-2.5 py-1.5 text-[13px]"
        >
          <option value="">Windows default</option>
          {v.mic && !micMatch && <option value={v.mic}>{v.mic} (not found)</option>}
          {(mics ?? []).map((m) => (
            <option key={m} value={m}>
              {m}
            </option>
          ))}
        </select>

        <div className="mt-4 text-[13px] text-dim mb-1.5">Words it should know</div>
        <textarea
          value={vocabDraft}
          onChange={(e) => setVocabDraft(e.target.value)}
          onBlur={saveVocab}
          rows={4}
          className="w-full max-w-md rounded-lg border border-line bg-night px-2.5 py-1.5 text-[13px] font-mono"
          placeholder={"One per line. A name:  Sky Garden\nOr a fix:  comfy you eye => ComfyUI"}
        />
        <p className="text-[12px] text-faint mt-1">
          Names are spelled your way even when heard split up ("comfy UI" becomes ComfyUI). A line with =&gt; swaps what it keeps hearing for what you meant.
          Your recent chats' project names are added for you.
        </p>

        <div className="mt-4 text-[13px] text-dim mb-1.5">Countdown before it sends</div>
        <div className="flex gap-2">
          {VOICE_DELAYS.map((d) => (
            <button
              key={d.ms}
              aria-pressed={v.send_delay_ms === d.ms}
              onClick={() => void save({ send_delay_ms: d.ms })}
              className={clsx("rounded-lg border px-2.5 py-1.5 text-[13px]", v.send_delay_ms === d.ms ? "border-gold bg-gold/10" : "border-line hover:border-faint")}
            >
              {d.name}
            </button>
          ))}
        </div>

        <div className="mt-3">
          <Switch
            on={v.by_name}
            onChange={(on) => void save({ by_name: on })}
            label="Send to a chat by saying its name"
            hint='Start with the name of a running chat: "tell garden planner to add a day" or "to garden planner: add a day". After "the", also say "chat". The pop-up names the chat before it sends. When no name clearly fits, it goes where it always does.'
          />
          <Switch
            on={v.read_back}
            onChange={(on) => void save({ read_back: on })}
            label="Read the answer aloud"
            hint="When a chat you spoke to replies, Hangar reads a short version (the Voice settings pick the voice)."
          />
          <Switch on={v.sounds} onChange={(on) => void save({ sounds: on })} label="Sound cues" hint="Soft tones for listening, got it, sent and cancelled." />
        </div>

        <div className="mt-3 text-[13px] text-dim mb-1.5">Speech server</div>
        <input
          value={serverDraft}
          onChange={(e) => setServerDraft(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && serverDraft.trim() !== v.server && void save({ server: serverDraft.trim() })}
          onBlur={() => serverDraft.trim() !== v.server && void save({ server: serverDraft.trim() })}
          className="w-full max-w-md rounded-lg border border-line bg-night px-2.5 py-1.5 text-[13px] font-mono"
          placeholder={VOICE_SERVER}
        />
        <p className="text-[12px] text-faint mt-1">
          Hangar's own (stt/stt_server.py) runs on the CPU, never the GPU, and Hangar starts it when needed. Another address must offer the same /listen
          endpoints. Speech never leaves your PC with the default.
        </p>
      </div>
    </section>
  );
}
