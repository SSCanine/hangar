// What is being read aloud, wherever it shows: the title bar's Reading chip (pause, skip, stop and the
// replies waiting their turn) and the small speaker on a chat in the chat list.
import clsx from "clsx";
import { ListMusic, Loader2, Pause, Play, SkipForward, Square, Volume2, X } from "lucide-react";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { onSpeech, reading, speech } from "../lib/speech";
import { chatReading, type Reading, type SpeechSource } from "../lib/speechCore";
import { useStore } from "../lib/store";

/** The part of the read-aloud state `pick` takes. Return something simple (a word, a number): the
 *  component draws again only when it changes. */
export function useReading<T extends string | number | boolean | null | Reading>(pick: (r: Reading) => T): T {
  return useSyncExternalStore(onSpeech, () => pick(reading()));
}

const all = (r: Reading) => r;
const nameOf = (s: SpeechSource | null) => s?.label || "A reply";

function openSource(s: SpeechSource | null) {
  if (!s?.chat) return;
  const st = useStore.getState();
  st.set({ chatFocus: s.chat });
  st.go({ type: "chats" });
}

const chip = "h-full px-2 grid place-items-center border-l border-gold/40 text-gold hover:bg-gold hover:text-night transition-colors";

/** Shows on every page while something is read aloud: what is being read (click it to open the
 *  chat), Pause, the replies waiting, Skip and Stop. */
export function ReadingNow() {
  const r = useReading(all);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const waiting = r.queue.length;
  useEffect(() => {
    if (!waiting) setOpen(false);
  }, [waiting]);
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => !box.current?.contains(e.target as Node) && setOpen(false);
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    window.addEventListener("pointerdown", away);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("pointerdown", away);
      window.removeEventListener("keydown", esc);
    };
  }, [open]);
  if (r.key === null) return null;
  const label = r.source?.label ?? "";
  const chat = r.source?.chat;
  const Icon = r.paused ? Pause : r.loading ? Loader2 : Volume2;
  const hold = r.paused ? "Carry on reading" : "Pause reading";
  return (
    <div ref={box} className="relative shrink-0">
      <div className="flex items-center h-7 rounded-lg border border-gold/50 bg-gold/10 text-[12.5px] overflow-hidden">
        <button
          disabled={!chat}
          onClick={() => openSource(r.source)}
          title={chat ? `Reading aloud from "${label}". Click to open the chat.` : label ? `Reading aloud: ${label}` : "Reading aloud"}
          className="flex items-center gap-1.5 min-w-0 h-full pl-2.5 pr-2 text-gold enabled:hover:bg-gold/15 transition-colors"
        >
          <Icon size={14} className={clsx("shrink-0", r.loading && !r.paused && "animate-spin")} />
          <span className="shrink-0 text-dim hidden min-[1500px]:inline">{r.paused ? "Paused" : "Reading"}</span>
          {label && <span className="truncate text-moon max-w-[90px] min-[1500px]:max-w-[130px] min-[1900px]:max-w-[220px]">{label}</span>}
        </button>
        <button onClick={() => (r.paused ? speech.resume() : speech.pause())} title={hold} aria-label={hold} className={chip}>
          {r.paused ? <Play size={12} fill="currentColor" /> : <Pause size={12} fill="currentColor" />}
        </button>
        {waiting > 0 && (
          <>
            <button onClick={speech.skip} title={`Skip to the next one: ${nameOf(r.queue[0].source)}`} aria-label="Skip to the next one" className={chip}>
              <SkipForward size={12} fill="currentColor" />
            </button>
            <button
              onClick={() => setOpen(!open)}
              aria-expanded={open}
              title={`${waiting} more waiting to be read`}
              className={clsx("h-full px-2 flex items-center gap-1 border-l border-gold/40 whitespace-nowrap transition-colors", open ? "bg-gold text-night" : "text-gold hover:bg-gold hover:text-night")}
            >
              <ListMusic size={13} /> <span className="num">{waiting} next</span>
            </button>
          </>
        )}
        <button onClick={speech.stop} title={waiting ? "Stop, and clear the ones waiting" : "Stop reading aloud"} aria-label="Stop reading aloud" className={chip}>
          <Square size={11} fill="currentColor" />
        </button>
      </div>
      {open && (
        <div role="dialog" aria-label="Waiting to be read" className="absolute z-50 top-9 right-0 w-[300px] max-h-[60vh] overflow-y-auto rounded-xl border border-line bg-panel shadow-xl shadow-black/40 p-1.5 text-[13px]">
          <div className="flex items-center px-2 py-1 text-[12px] text-faint">
            Up next
            <button onClick={speech.clear} className="ml-auto text-dim hover:text-moon">
              Clear all
            </button>
          </div>
          {r.queue.map((w, i) => (
            <div key={w.key} className="group flex items-center gap-1 rounded-lg hover:bg-raise">
              <button disabled={!w.source?.chat} onClick={() => openSource(w.source)} title={w.source?.chat ? "Open the chat" : undefined} className="flex-1 min-w-0 flex items-center gap-2 px-2 py-1.5 text-left">
                <span className="w-4 shrink-0 text-faint num">{i + 1}</span>
                <span className="truncate text-moon">{nameOf(w.source)}</span>
              </button>
              <button onClick={() => speech.now(w.key)} title="Read this one now" aria-label={`Read ${nameOf(w.source)} now`} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-gold">
                <Play size={13} />
              </button>
              <button onClick={() => speech.drop(w.key)} title="Don't read this one" aria-label={`Don't read ${nameOf(w.source)}`} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-bad">
                <X size={13} />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** The speaker on a chat in the list, only while its reply is read aloud or waiting for its turn.
 *  Press it to pause and carry on; a waiting one is read right away. A span, because the chat around
 *  it can be a button itself. */
export function ChatSpeaker({ c, className }: { c: { id: string; session_id?: string }; className?: string }) {
  const at = useReading((r) => chatReading(r, c));
  if (at === null) return null;
  const waiting = typeof at === "number";
  const title = waiting ? `Waiting to be read (${at === 1 ? "next" : `number ${at}`}). Click to hear it now.` : at === "paused" ? "Paused. Click to carry on." : "Being read to you. Click to pause.";
  const press = (e: React.SyntheticEvent) => {
    e.stopPropagation();
    e.preventDefault();
    if (waiting) speech.now(reading().queue[at - 1]?.key);
    else if (at === "paused") speech.resume();
    else speech.pause();
  };
  return (
    <span
      role="button"
      tabIndex={0}
      title={title}
      aria-label={title}
      onClick={press}
      onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && press(e)}
      className={clsx(
        "h-5 min-w-5 px-1 shrink-0 inline-flex items-center justify-center gap-0.5 rounded-md cursor-pointer transition-colors",
        waiting ? "bg-gold/15 text-gold hover:bg-gold/30" : "bg-gold text-night hover:bg-gold/80",
        className,
      )}
    >
      {at === "loading" ? <Loader2 size={12} className="animate-spin" /> : at === "paused" ? <Pause size={12} fill="currentColor" /> : <Volume2 size={12} className={clsx(at === "playing" && "animate-pulse")} />}
      {waiting && <span className="text-[10.5px] font-semibold num">{at}</span>}
    </span>
  );
}
