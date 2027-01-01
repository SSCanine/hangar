// The voice hotkey's heads-up display. It runs in its own small window ("voice-hud") that
// floats over other apps, never takes focus and lets clicks through; voice.rs drives it with
// `voice://hud` events.
import clsx from "clsx";
import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { inTauri } from "../lib/api";
import { hudStatus, mergeHud, type HudState } from "../lib/voiceHud";

export function VoiceHud() {
  const [s, setS] = useState<HudState>({ phase: "listening", text: "" });
  const [countStart, setCountStart] = useState(0);
  const textRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    // The window itself is transparent; only the card is drawn.
    document.documentElement.style.background = "transparent";
    document.body.style.background = "transparent";
    const onState = (payload: HudState) => {
      setS((prev) => mergeHud(prev, payload));
      if (payload.phase === "countdown") setCountStart(performance.now());
    };
    if (!inTauri) {
      // Browser preview (index.html?hud): drive it from the console with window.__voiceHud({...}).
      (window as unknown as { __voiceHud: typeof onState }).__voiceHud = onState;
      return;
    }
    const un = listen<HudState>("voice://hud", (e) => onState(e.payload));
    return () => {
      void un.then((f) => f());
    };
  }, []);

  useEffect(() => {
    const el = textRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [s.text]);

  const st = hudStatus(s);
  const listening = s.phase === "listening";
  const level = Math.max(0, Math.min(1, s.level ?? 0));
  const showLabel = (s.phase === "listening" || s.phase === "countdown" || s.phase === "sending" || s.phase === "sent" || s.phase === "error") && s.label;

  return (
    <div className="h-screen w-screen flex items-start justify-center p-2 select-none overflow-hidden">
      <div
        className={clsx(
          "w-full rounded-2xl border px-4 py-3 shadow-2xl backdrop-blur",
          "bg-[color-mix(in_srgb,var(--color-night)_88%,transparent)]",
          st.tone === "bad" ? "border-bad/60" : st.tone === "live" ? "border-live/40" : "border-line",
        )}
      >
        <div className="flex items-center gap-2.5 text-[13px]">
          <span className={clsx("led", st.tone === "live" ? "on" : st.tone === "bad" ? "bad" : st.tone === "gold" ? "busy" : "idle")} />
          <span className={clsx("font-medium truncate", st.tone === "bad" ? "text-bad" : st.tone === "live" ? "text-live" : st.tone === "gold" ? "text-gold" : "text-dim")}>
            {st.label}
          </span>
          {listening && (
            <span className="ml-auto flex items-center gap-2 text-faint tabular-nums">
              <span className="w-16 h-1.5 rounded-full bg-line overflow-hidden">
                <span className="block h-full bg-live transition-[width] duration-150" style={{ width: `${Math.round(level * 100)}%` }} />
              </span>
              {(s.seconds ?? 0).toFixed(0)}s
            </span>
          )}
        </div>

        {showLabel && <div className="mt-1.5 text-[12.5px] text-gold font-semibold truncate">{listening ? `To: ${s.label}` : s.label}</div>}
        <div ref={textRef} className={clsx("mt-2 max-h-[150px] overflow-hidden text-[16px] leading-snug", s.text ? "text-moon" : "text-faint italic")}>
          {s.text || (listening ? "Say it like you'd type it." : "")}
        </div>

        {s.phase === "countdown" && (
          <div className="mt-2.5 h-1 rounded-full bg-line overflow-hidden">
            <div key={countStart} className="h-full bg-gold" style={{ animation: `voice-count ${s.ms ?? 2500}ms linear forwards` }} />
          </div>
        )}
      </div>
      <style>{"@keyframes voice-count { from { width: 100%; } to { width: 0%; } }"}</style>
    </div>
  );
}
