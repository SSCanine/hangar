// Remote help, the sharer's side. Each part is its own small always-on-top window that the app
// opens and closes with the session (see crew_app.rs), so it shows even when the app is minimized:
//
// - AssistAskWindow: "[name] wants to see your screen", with Allow and No. It never takes focus,
//   and Allow only works after a moment, so a keypress or a stray click can't say yes.
// - AssistBar: "[name] is viewing your screen", time left, View only, Stop, and the stop key.
// - AssistBorder: a colored frame around the shared screen; clicks pass through it.

import clsx from "clsx";
import { Monitor, MousePointer2, Users } from "lucide-react";
import { useEffect, useState } from "react";
import { errText } from "../lib/api";
import { assist, clock, type AssistIncoming } from "../lib/assist";
import { useAssistStatus } from "./AssistViewer";

/** These windows draw their own rounded card on a see-through window. */
export function useSeeThrough() {
  useEffect(() => {
    for (const el of [document.documentElement, document.body, document.getElementById("root")]) {
      if (el) el.style.background = "transparent";
    }
  }, []);
}

/** How long Allow stays off after a question appears. */
const ARM_MS = 1500;

function Question({ q }: { q: AssistIncoming }) {
  const [armed, setArmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  useEffect(() => {
    setArmed(false);
    const t = setTimeout(() => setArmed(true), ARM_MS);
    return () => clearTimeout(t);
  }, [q.id, q.kind]);

  const answer = async (allow: boolean) => {
    if (busy || (allow && !armed)) return;
    setBusy(true);
    try {
      await assist.answer(q.id, allow);
    } catch (e) {
      setErr(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const title =
    q.kind === "view" ? `${q.name} wants to see your screen` : q.kind === "control" ? `${q.name} wants to control your mouse and keyboard` : `${q.name} wants 15 more minutes`;
  const body =
    q.kind === "view"
      ? "They'll see everything on this screen until you stop it. They can't click or type unless you allow that separately."
      : q.kind === "control"
        ? "They'll be able to click and type on this PC. To take over at any time, just move your mouse or type. You can also switch back to View only, or Stop."
        : "Allow to keep going for 15 more minutes. No ends the session when the time runs out.";
  const pct = Math.max(0, Math.min(100, (q.left_ms / q.total_ms) * 100));

  return (
    <div className="h-full p-2">
      <div className={clsx("assist-ask h-full rounded-2xl border-2 bg-panel shadow-2xl flex flex-col overflow-hidden", q.kind === "control" ? "border-bad/80" : "border-gold/80")}>
        <div data-tauri-drag-region className="flex items-center gap-2 px-5 pt-4 text-[12px] text-faint">
          <Users size={13} className="text-gold" /> Remote help
          <span className="flex-1" />
          <span className="num">Closes in {Math.ceil(q.left_ms / 1000)} s</span>
        </div>
        <div className="px-5 pt-3 flex gap-3.5 flex-1 min-h-0">
          <span className={clsx("w-11 h-11 shrink-0 rounded-full grid place-items-center text-night font-semibold text-[17px]", q.kind === "control" ? "bg-bad" : "bg-gold")}>
            {q.kind === "control" ? <MousePointer2 size={19} /> : (q.name.trim()[0] ?? "?").toUpperCase()}
          </span>
          <div className="min-w-0">
            <h1 className="text-[16.5px] font-semibold leading-snug">{title}</h1>
            {q.kind === "view" && q.reason && <p className="mt-1.5 text-[13.5px] text-moon break-words line-clamp-2">“{q.reason}”</p>}
            <p className="mt-1.5 text-[12.5px] text-dim leading-relaxed">{body}</p>
            {err && <p className="mt-1 text-[12.5px] text-bad">{err}</p>}
          </div>
        </div>
        <div className="flex justify-end gap-2 px-5 pb-4 pt-3">
          <button type="button" disabled={busy} onClick={() => void answer(false)} className="h-9 px-5 rounded-lg text-[13.5px] text-moon border border-line hover:bg-raise">
            No
          </button>
          <button
            type="button"
            disabled={busy || !armed}
            onClick={() => void answer(true)}
            className={clsx("h-9 px-5 rounded-lg text-[13.5px] font-medium text-night transition-opacity disabled:opacity-40", q.kind === "control" ? "bg-bad" : "bg-gold")}
          >
            Allow
          </button>
        </div>
        <div className="h-[3px] bg-raise">
          <div className={clsx("h-full transition-[width] duration-300 ease-linear", q.kind === "control" ? "bg-bad" : "bg-gold")} style={{ width: `${pct}%` }} />
        </div>
      </div>
    </div>
  );
}

/** The question window. Empty when there's no question (the app closes it then). */
export function AssistAskWindow() {
  useSeeThrough();
  const st = useAssistStatus(250);
  const q = st?.incoming;
  if (!q) return null;
  return <Question key={`${q.id}:${q.kind}`} q={q} />;
}

/** The bar shown while your screen is shared. */
export function AssistBar() {
  useSeeThrough();
  const st = useAssistStatus(500);
  const [busy, setBusy] = useState(false);
  const s = st?.sharing;
  if (!s) return null;
  const control = s.mode === "control";
  const run = async (f: () => Promise<void>) => {
    setBusy(true);
    try {
      await f();
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="h-full p-1.5">
      <div
        data-tauri-drag-region
        className={clsx("h-full rounded-2xl border-2 bg-panel shadow-2xl flex items-center gap-3 pl-4 pr-2", control ? "border-bad" : "border-gold")}
        title="Drag to move"
      >
        <span data-tauri-drag-region className={clsx("assist-dot w-2.5 h-2.5 rounded-full shrink-0", control ? "bg-bad" : "bg-gold")} />
        <div data-tauri-drag-region className="min-w-0 flex-1">
          <div data-tauri-drag-region className="text-[13.5px] font-semibold truncate flex items-center gap-1.5">
            {control ? <MousePointer2 size={13} className="text-bad shrink-0" /> : <Monitor size={13} className="text-gold shrink-0" />}
            {s.name} is {control ? "controlling" : "viewing"} your screen
          </div>
          <div data-tauri-drag-region className="text-[11.5px] text-faint truncate num">
            {control && s.paused ? (
              <span className="text-warn">Paused while you use your mouse or keyboard</span>
            ) : (
              <>
                {clock(s.left_ms)} left{s.hotkey ? ` · ${s.stop_key} stops it` : ""}
                {s.screens.length > 1 ? ` · ${s.screens[s.screen]?.name ?? ""}` : ""}
              </>
            )}
          </div>
        </div>
        {control && (
          <button type="button" disabled={busy} onClick={() => void run(assist.viewOnly)} className="h-9 px-3 rounded-lg text-[13px] text-moon border border-line hover:bg-raise shrink-0">
            View only
          </button>
        )}
        <button type="button" disabled={busy} onClick={() => void run(() => assist.stop(s.id))} className="h-9 px-4 rounded-lg text-[13px] font-semibold bg-bad text-night shrink-0">
          Stop
        </button>
      </div>
    </div>
  );
}

/** The colored frame around the shared screen. */
export function AssistBorder() {
  useSeeThrough();
  const st = useAssistStatus(1000);
  const s = st?.sharing;
  if (!s) return null;
  return <div className={clsx("assist-border fixed inset-0 pointer-events-none", s.mode === "control" ? "control" : "view")} />;
}
