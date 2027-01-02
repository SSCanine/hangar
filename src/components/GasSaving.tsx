// Gas saving (lib/gasSaving.ts): its switch, and the bar on a long chat.
import clsx from "clsx";
import { Fuel, X } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { ASK_NOTE, LONG, dontAsk, freshPrompt, noteIn, setNoteUsed, wasAsked, wasUsed } from "../lib/gasSaving";
import { useStore } from "../lib/store";
import type { ChatSession, ClaudeMessage } from "../lib/types";

export function GasSwitch({ className }: { className?: string }) {
  const on = useStore((s) => s.gasSaving);
  const set = useStore((s) => s.set);
  return (
    <label className={clsx("flex items-start gap-2.5 cursor-pointer", className)}>
      <input type="checkbox" role="switch" checked={on} onChange={(e) => set({ gasSaving: e.target.checked })} className="mt-0.5 accent-[var(--color-gold)]" />
      <span>
        <span className="inline-flex items-center gap-1.5 font-medium">
          <Fuel size={13} className={on ? "text-gold" : "text-faint"} /> Gas saving
        </span>
        <span className="block text-[12.5px] text-dim">New chats start on a smaller model with medium effort unless you pick one. A long chat offers to go on in a fresh one.</span>
      </span>
    </label>
  );
}

const about = (n: number) => `${Math.round(n / 10_000) * 10}k`;

/** On a long chat, while gas saving is on: what it reads again each time, and the way to a fresh one.
 * Two steps, both yours: the chat writes a note, then New chat opens with it for you to check. */
export function FreshStart({ c, msgs, working, free, ask, go }: {
  c: ChatSession;
  msgs: ClaudeMessage[] | null;
  working: boolean;
  /** Nothing is waiting to be sent, so a question can go now. */
  free: boolean;
  ask: (text: string) => void;
  go: (prompt: string) => void;
}) {
  const on = useStore((s) => s.gasSaving);
  const [size, setSize] = useState(0);
  const [no, setNo] = useState(() => wasAsked(c));
  const count = msgs?.length ?? 0;
  useEffect(() => {
    if (!on || no || working || !count) return;
    let alive = true;
    void api.chatContext(c.id, c.session_id, c.cwd).then((n) => alive && setSize(n), () => {});
    return () => {
      alive = false;
    };
  }, [on, no, working, count, c.id, c.session_id, c.cwd]);

  const found = noteIn(msgs, working);
  const text = found.state === "ready" ? found.note : "";
  // The chat's state is looked up less often than its words: a note counts once it has stood still.
  const [settled, setSettled] = useState("");
  useEffect(() => {
    if (!text) return;
    const t = setTimeout(() => setSettled(text), 8000);
    return () => clearTimeout(t);
  }, [text]);
  const note = found.state === "ready" && settled !== text ? { state: "asked" as const } : found;
  const ready = note.state === "ready";
  const [used, setUsed] = useState(() => wasUsed(c));
  // Once there is a note, this chat isn't asked about again, also when you talk on in it.
  useEffect(() => {
    if (!ready) return;
    dontAsk(c);
    setNo(true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ready]);
  if (found.state === "ready" && used) return null;
  // A note that was asked for is shown until you use or close it, whatever was switched meanwhile.
  if (note.state === "none" && (!on || no || size < LONG)) return null;
  const close = () => {
    dontAsk(c);
    setNo(true);
    if (!ready) return;
    setNoteUsed(c);
    setUsed(true);
  };
  const button = "h-7 px-2.5 rounded-md bg-gold text-night font-medium shrink-0 disabled:opacity-40";
  return (
    <div role="status" className="flex flex-wrap items-center gap-x-3 gap-y-1.5 border-b border-line bg-gold/10 px-4 py-2 text-[12.5px]">
      <Fuel size={14} className="text-gold shrink-0" />
      {note.state === "asked" ? (
        <span className="flex-1 text-dim">Writing a short note for a fresh chat…</span>
      ) : note.state === "ready" ? (
        <>
          <span className="flex-1 min-w-[16rem]">The note is ready. New chat opens with it, for you to check and start. This chat stays as it is.</span>
          <button className={button} onClick={() => (close(), go(freshPrompt(c, note.note)))}>Open New chat</button>
          <button title="Close this" aria-label="Close this" onClick={close} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise">
            <X size={14} />
          </button>
        </>
      ) : (
        <>
          <span className="flex-1 min-w-[16rem]">This chat is long: it reads about {about(size)} tokens again with every message. A fresh chat with a short note uses far less.</span>
          <button className={button} disabled={!free || working} onClick={() => ask(ASK_NOTE)}>Write the note</button>
          <button title="Don't ask again for this chat" aria-label="Don't ask again for this chat" onClick={close} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise">
            <X size={14} />
          </button>
        </>
      )}
    </div>
  );
}
