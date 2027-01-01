// One key setting: shows the key, and Learn takes the next key or combination you press.
import clsx from "clsx";
import { Keyboard } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, errText } from "../lib/api";

/** While Hangar listens for a key: a press anywhere outside `keep`, or leaving the window, ends it. */
export function useCancelOnClickAway(active: boolean, keep: React.RefObject<HTMLElement | null>) {
  useEffect(() => {
    if (!active) return;
    const stop = () => void api.voiceLearnCancel();
    const away = (e: PointerEvent) => {
      if (!keep.current?.contains(e.target as Node)) stop();
    };
    document.addEventListener("pointerdown", away, true);
    window.addEventListener("blur", stop);
    return () => {
      document.removeEventListener("pointerdown", away, true);
      window.removeEventListener("blur", stop);
    };
  }, [active, keep]);
}

const PLAIN: Record<string, string> = { MediaPlayPause: "Play/Pause", MediaTrackNext: "Next track", MediaTrackPrevious: "Previous track", MediaStop: "Media stop", Backquote: "`" };
export const prettyKey = (k: string) => k.split("+").filter(Boolean).map((p) => PLAIN[p] ?? p).join(" + ");

type Ui = { at: "rest" } | { at: "listening"; live: string } | { at: "ask"; combo: string; warning: string } | { at: "error"; message: string };

export function KeyPicker({ label, value, presets, hint, save }: {
  label: string; value: string; presets: string[]; hint: string;
  /** Resolves to what went wrong, or null. */
  save: (key: string) => Promise<string | null>;
}) {
  const [ui, setUi] = useState<Ui>({ at: "rest" });
  const [typed, setTyped] = useState("");
  const btn = useRef<HTMLButtonElement>(null);
  const listening = ui.at === "listening";
  useCancelOnClickAway(listening, btn);

  async function use(key: string) {
    const bad = await save(key);
    setUi(bad ? { at: "error", message: bad } : { at: "rest" });
    if (!bad) setTyped("");
  }

  async function learn() {
    if (listening) return void api.voiceLearnCancel();
    setUi({ at: "listening", live: "" });
    const off = api.onVoiceLearn((live) => setUi((u) => (u.at === "listening" ? { at: "listening", live } : u)));
    try {
      const got = await api.voiceLearnHotkey();
      if (got.error) setUi({ at: "error", message: got.error });
      else if (got.cancelled || !got.combo) setUi({ at: "rest" });
      else if (got.warning && got.combo !== value) setUi({ at: "ask", combo: got.combo, warning: got.warning });
      else await use(got.combo);
    } catch (e) {
      setUi({ at: "error", message: errText(e) });
    } finally {
      off();
    }
  }

  return (
    <div className="mt-4" role="group" aria-label={label}>
      <div className="text-[13px] text-dim mb-1.5">{label}</div>
      <div className="flex flex-wrap gap-2 items-center">
        <div
          aria-live="polite"
          className={clsx(
            "min-w-[11rem] rounded-lg border px-3 py-1.5 text-[14px] font-medium",
            listening ? "border-gold bg-gold/10 text-gold animate-pulse" : "border-line bg-night text-moon",
          )}
        >
          {listening ? ui.live || "Press your key now..." : prettyKey(value) || "None"}
        </div>
        <button
          ref={btn}
          onClick={() => void learn()}
          className={clsx(
            "flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-[13px] font-semibold",
            listening ? "border-line hover:border-faint" : "border-gold bg-gold text-night",
          )}
        >
          <Keyboard size={15} /> {listening ? "Cancel" : "Learn"}
        </button>
        {presets.filter((k) => k !== value).map((k) => (
          <button key={k} onClick={() => void use(k)} className="rounded-lg border border-line px-2.5 py-1.5 text-[13px] hover:border-faint">
            {prettyKey(k) || "None"}
          </button>
        ))}
        <input
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && typed.trim() && void use(typed.trim())}
          aria-label={`${label}, typed`}
          className="w-40 rounded-lg border border-line bg-night px-2.5 py-1.5 text-[13px]"
          placeholder="Or type it, Enter"
        />
      </div>
      <p className="text-[12px] text-faint mt-1">{listening ? "Press the key, or hold the combination. Esc or a click elsewhere cancels." : hint}</p>
      {ui.at === "error" && <p role="alert" className="text-[13px] text-bad mt-1">{ui.message}</p>}
      {ui.at === "ask" && (
        <div role="alert" className="mt-2 rounded-lg border border-warn/40 bg-warn/10 px-3 py-2 max-w-xl">
          <p className="text-[13px] text-warn">{ui.warning}</p>
          <div className="flex gap-2 mt-2">
            <button onClick={() => void use(ui.combo)} className="rounded-lg border border-warn/60 px-2.5 py-1 text-[13px] text-warn">
              Use {prettyKey(ui.combo)} anyway
            </button>
            <button onClick={() => setUi({ at: "rest" })} className="rounded-lg border border-line px-2.5 py-1 text-[13px] text-dim">
              Keep {prettyKey(value) || "none"}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
