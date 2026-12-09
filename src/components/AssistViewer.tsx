// Remote help, the helper's side: the request while it waits for an answer, then the other
// person's screen filling the window, with Ask for control, More time and Stop. With control,
// the mouse and keys over their screen go to their PC (local input on their side always wins).

import clsx from "clsx";
import { Clock, Hand, Monitor, MousePointer2, ShieldAlert, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { errText, inTauri } from "../lib/api";
import { assist, clock, CREW_EVENT, fitRect, HeldKeys, InputQueue, sendableKey, toFraction, wheelUnits, type AssistHelping, type AssistStatus } from "../lib/assist";
import { useStore } from "../lib/store";

/** Remote help status, polled every `ms` and refreshed on Crew events. Null while Crew is off. */
export function useAssistStatus(ms: number): AssistStatus | null {
  const [st, setSt] = useState<AssistStatus | null>(null);
  useEffect(() => {
    let live = true;
    const tick = () => void assist.status().then((s) => live && setSt(s), () => live && setSt(null));
    tick();
    const t = setInterval(tick, ms);
    let un: (() => void) | undefined;
    if (inTauri) void listen(CREW_EVENT, tick).then((f) => (live ? (un = f) : f()));
    return () => {
      live = false;
      clearInterval(t);
      un?.();
    };
  }, [ms]);
  return st;
}

const btn = "h-8 px-3 rounded-lg text-[13px] inline-flex items-center gap-1.5 shrink-0 disabled:opacity-50";

function Card({ children }: { children: React.ReactNode }) {
  return (
    <div className="fixed inset-0 z-[66] bg-night/60 backdrop-blur-[2px] grid place-items-center p-6">
      <div role="dialog" aria-modal="true" className="room-dialog w-full max-w-[440px] rounded-2xl border border-line bg-panel shadow-2xl p-6">
        {children}
      </div>
    </div>
  );
}

function Waiting({ h }: { h: AssistHelping }) {
  return (
    <Card>
      <div className="flex items-center gap-3">
        <span className="w-10 h-10 rounded-full grid place-items-center bg-gold/15 text-gold shrink-0">
          <Monitor size={19} />
        </span>
        <div className="min-w-0">
          <h2 className="text-[16px] font-semibold">Asking {h.name}…</h2>
          <p className="text-[13px] text-dim mt-0.5">They see a prompt on their screen and have a minute to answer.</p>
        </div>
      </div>
      <div className="mt-4 h-1 rounded-full bg-raise overflow-hidden">
        <div className="assist-wait h-full w-1/3 bg-gold rounded-full" />
      </div>
      <div className="flex justify-end mt-5">
        <button className={clsx(btn, "text-dim hover:text-moon hover:bg-raise")} onClick={() => void assist.stop(h.id)}>
          Cancel
        </button>
      </div>
    </Card>
  );
}

function Ended({ h }: { h: AssistHelping }) {
  return (
    <Card>
      <h2 className="text-[16px] font-semibold">{h.was_live ? "Remote help ended" : "Remote help didn't start"}</h2>
      {h.note && <p className="text-[13.5px] text-dim mt-1.5">{h.note}</p>}
      {h.was_live && <p className="text-[12.5px] text-faint mt-2">Nothing of their screen was kept.</p>}
      <div className="flex justify-end mt-5">
        <button autoFocus className={clsx(btn, "bg-gold text-night font-medium")} onClick={() => void assist.dismiss()}>
          Close
        </button>
      </div>
    </Card>
  );
}

function Live({ h }: { h: AssistHelping }) {
  const toast = useStore((s) => s.toast);
  const [frame, setFrame] = useState<{ url: string; w: number; h: number } | null>(null);
  const [box, setBox] = useState({ w: 0, h: 0 });
  const [note, setNote] = useState("");
  const area = useRef<HTMLDivElement>(null);
  const pic = useRef<HTMLDivElement>(null);
  const queue = useRef(new InputQueue());
  const keys = useRef(new HeldKeys());
  const buttons = useRef(new Set<number>());
  const control = h.mode === "control" && !h.secure;

  // Frames: ask for the next one as soon as one arrives (the PC waits up to 1.5 s for a change).
  useEffect(() => {
    let live = true;
    let after = 0;
    let url = "";
    void (async () => {
      while (live) {
        const f = await assist.frame(after).catch(() => null);
        if (!live) break;
        if (!f) {
          await new Promise((r) => setTimeout(r, 150));
          continue;
        }
        after = f.seq;
        const next = URL.createObjectURL(new Blob([f.jpeg as BlobPart], { type: "image/jpeg" }));
        const old = url;
        url = next;
        setFrame({ url: next, w: f.w, h: f.h });
        if (old) setTimeout(() => URL.revokeObjectURL(old), 1000);
      }
    })();
    return () => {
      live = false;
      if (url) URL.revokeObjectURL(url);
    };
  }, [h.id]);

  useEffect(() => {
    const el = area.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setBox({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Input goes out every 33 ms, one batch at a time.
  useEffect(() => {
    if (!control) {
      queue.current.clear();
      return;
    }
    let busy = false;
    const t = setInterval(() => {
      if (busy || !queue.current.size) return;
      busy = true;
      assist
        .input(queue.current.take())
        .catch((e) => {
          queue.current.clear();
          const m = errText(e);
          if (!/control/i.test(m)) setNote(m);
        })
        .finally(() => (busy = false));
    }, 33);
    return () => clearInterval(t);
  }, [control]);

  // The answer to my last question ("Riley said no"), shown for a while.
  useEffect(() => {
    if (h.note) setNote(h.note);
  }, [h.note]);
  useEffect(() => {
    if (!note) return;
    const t = setTimeout(() => setNote(""), 6000);
    return () => clearTimeout(t);
  }, [note]);

  const at = useCallback((e: { clientX: number; clientY: number }) => {
    const r = pic.current?.getBoundingClientRect();
    return r ? toFraction(e.clientX, e.clientY, r) : null;
  }, []);

  // The wheel needs a non-passive listener to keep the page from scrolling.
  useEffect(() => {
    const el = pic.current;
    if (!el || !control) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const p = at(e);
      if (p) queue.current.push({ t: "wheel", ...p, dx: -wheelUnits(e.deltaX, e.deltaMode), dy: wheelUnits(e.deltaY, e.deltaMode) });
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [control, at, frame !== null]);

  const letGo = () => {
    for (const e of keys.current.releaseAll()) queue.current.push(e);
    for (const b of buttons.current) queue.current.push({ t: "up", x: 0, y: 0, b });
    buttons.current.clear();
  };

  const fit = frame ? fitRect(box.w, box.h, frame.w, frame.h) : null;
  const asking = h.asking;
  const short = h.left_ms < 5 * 60e3;

  return (
    <div className="fixed inset-x-0 bottom-0 top-11 z-[65] bg-night flex flex-col" role="dialog" aria-label={`${h.name}'s screen`}>
      <div className="h-12 shrink-0 flex items-center gap-2.5 px-4 border-b border-line bg-panel">
        <Monitor size={16} className="text-gold shrink-0" />
        <span className="font-semibold text-[14px] truncate">{h.name}'s screen</span>
        <span className={clsx("h-6 px-2 rounded-full text-[11.5px] font-medium inline-flex items-center gap-1 shrink-0", h.mode === "control" ? "bg-bad/15 text-bad" : "bg-gold/15 text-gold")}>
          {h.mode === "control" ? <MousePointer2 size={12} /> : <Monitor size={12} />}
          {h.mode === "control" ? "You have control" : "Viewing"}
        </span>
        <span className={clsx("text-[12.5px] num flex items-center gap-1 shrink-0", short ? "text-warn" : "text-faint")} title="The session ends by itself when this runs out">
          <Clock size={12} /> {clock(h.left_ms)} left
        </span>
        {h.screens.length > 1 && (
          <select
            value={h.screen}
            onChange={(e) => void assist.screen(Number(e.target.value)).catch((er) => toast(errText(er), "bad"))}
            className="h-8 bg-night border border-line rounded-lg px-2 text-[12.5px] outline-none focus:border-gold"
            title="Which of their screens to show"
          >
            {h.screens.map((s, i) => (
              <option key={i} value={i}>
                {s.name} · {s.w}×{s.h}
              </option>
            ))}
          </select>
        )}
        <span className="flex-1" />
        {h.mode === "view" && (
          <button className={clsx(btn, "border border-line text-moon hover:bg-raise")} disabled={!!asking} onClick={() => void assist.ask("control").catch((e) => toast(errText(e), "bad"))}>
            <Hand size={14} /> {asking === "control" ? `Waiting for ${h.name}…` : "Ask for control"}
          </button>
        )}
        {short && (
          <button className={clsx(btn, "border border-line text-moon hover:bg-raise")} disabled={!!asking} onClick={() => void assist.ask("more").catch((e) => toast(errText(e), "bad"))}>
            <Clock size={14} /> {asking === "more" ? `Waiting for ${h.name}…` : "Ask for more time"}
          </button>
        )}
        <button className={clsx(btn, "bg-bad text-night font-medium")} onClick={() => void assist.stop(h.id)}>
          <X size={14} /> Stop
        </button>
      </div>

      {(note || (control && h.paused) || h.secure) && (
        <div className="shrink-0 px-4 py-2 border-b border-line bg-raise/60 text-[13px] flex items-center gap-2">
          {h.secure ? (
            <>
              <ShieldAlert size={15} className="text-warn shrink-0" />
              {h.name}'s screen is showing a Windows security prompt (like "Do you want to allow this app to make changes?" or Ctrl+Alt+Del). It can't be seen or clicked from here: they need to click it themselves.
            </>
          ) : control && h.paused ? (
            <>
              <Hand size={15} className="text-warn shrink-0" />
              {h.name} is using their mouse or keyboard. Your control comes back a second after they stop.
            </>
          ) : (
            <span className="text-dim">{note}</span>
          )}
        </div>
      )}

      <div ref={area} className="flex-1 min-h-0 relative bg-[#0b0d18]">
        {!frame && <p className="absolute inset-0 grid place-items-center text-dim text-[13.5px]">Waiting for {h.name}'s screen…</p>}
        {frame && fit && (
          <div
            ref={pic}
            tabIndex={0}
            aria-label={control ? `${h.name}'s screen. Your mouse and keys go to their PC.` : `${h.name}'s screen`}
            className={clsx("absolute outline-none", control ? "cursor-default ring-2 ring-bad/70 focus:ring-bad" : "ring-1 ring-line")}
            style={{ left: fit.x, top: fit.y, width: fit.w, height: fit.h }}
            onContextMenu={(e) => control && e.preventDefault()}
            onPointerMove={(e) => {
              if (!control) return;
              const p = at(e);
              if (p) queue.current.push({ t: "move", ...p });
            }}
            onPointerDown={(e) => {
              if (!control || e.button > 2) return;
              e.preventDefault();
              (e.currentTarget as HTMLDivElement).focus();
              (e.currentTarget as HTMLDivElement).setPointerCapture(e.pointerId);
              const p = at(e);
              if (!p) return;
              buttons.current.add(e.button);
              queue.current.push({ t: "down", ...p, b: e.button });
            }}
            onPointerUp={(e) => {
              if (!control || !buttons.current.has(e.button)) return;
              const p = at(e);
              buttons.current.delete(e.button);
              queue.current.push({ t: "up", ...(p ?? { x: 0, y: 0 }), b: e.button });
            }}
            onKeyDown={(e) => {
              if (!control || !sendableKey(e.code)) return;
              e.preventDefault();
              e.stopPropagation();
              keys.current.down(e.code);
              queue.current.push({ t: "key_down", code: e.code });
            }}
            onKeyUp={(e) => {
              if (!control || !sendableKey(e.code)) return;
              e.preventDefault();
              e.stopPropagation();
              if (keys.current.up(e.code)) queue.current.push({ t: "key_up", code: e.code });
            }}
            onBlur={letGo}
          >
            <img src={frame.url} alt="" draggable={false} className="w-full h-full select-none pointer-events-none" />
          </div>
        )}
      </div>

      <div className="h-9 shrink-0 px-4 flex items-center text-[12px] text-faint border-t border-line bg-panel">
        {control
          ? "Your mouse and keyboard work on their PC while you click into their screen. Ctrl+Alt+Del, Windows+L and Alt+Tab stay on your PC, and apps running as administrator on theirs can't be controlled."
          : "You can see their screen but not click or type. Ask for control if you need to, and they decide."}
      </div>
    </div>
  );
}

/** Mount once in the main window: shows itself while you ask, help, or just finished helping. */
export function AssistViewer() {
  const st = useAssistStatus(1000);
  const h = st?.helping;
  if (!h) return null;
  if (h.phase === "waiting") return <Waiting h={h} />;
  if (h.phase === "ended") return <Ended h={h} />;
  return <Live h={h} />;
}
