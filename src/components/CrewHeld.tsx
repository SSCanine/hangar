// A friend's assistant and your Codex chat write to each other through Crew. Codex works without
// asking and can read this whole PC, so every message, out or in, waits here for your yes.
import clsx from "clsx";
import { ArrowDownLeft, ArrowUpRight } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { create } from "zustand";
import { errText, inTauri } from "../lib/api";
import { CREW_EVENT } from "../lib/assist";
import { crew, type HeldMessage } from "../lib/crew";
import { syncNotices } from "../lib/notices";
import { useReadAll } from "../lib/readAll";
import { useStore } from "../lib/store";

const btn = "h-9 px-4 rounded-lg text-[13.5px] font-medium disabled:opacity-40";

/** Cards share one place on the screen, one at a time: a question from Codex (its chat stands still),
 *  then what a chat asks Hangar for, then this one. One that waits starts over when it shows, so the
 *  second half of a double click can't land on its yes. */
export const useOtherCard = create<{ codex: boolean; request: boolean }>(() => ({ codex: false, request: false }));

const list = (held: HeldMessage[]) =>
  syncNotices("crew-held:", held.map((h) => ({ kind: "crew-request", key: `crew-held:${h.id}`, title: h.out ? `Send this to ${h.who}'s assistant?` : `${h.who}'s assistant wrote to your Codex`, text: h.text, open: h.chat ? { to: "chat", id: h.chat, name: h.title } : { to: "crew" } })));

export function CrewHeld() {
  const other = useOtherCard((s) => s.codex || s.request);
  const toast = useStore((s) => s.toast);
  const set = useStore((s) => s.set);
  const [held, setHeld] = useState<HeldMessage[]>([]);
  const [later, setLater] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [armed, setArmed] = useState(false);
  const look = () => void crew.partnerHeld().then((l) => (setHeld(l ?? []), list(l ?? [])), () => {});
  useEffect(() => {
    look();
    if (!inTauri) return;
    const un = listen(CREW_EVENT, look);
    return () => void un.then((f) => f());
  }, []);
  const waiting = held.filter((h) => !later.includes(h.id));
  const m = waiting[0];
  const all = useReadAll(m?.id);
  // A card that slides in under the pointer must not take a click meant for something else.
  useEffect(() => {
    setArmed(false);
    if (!m?.id || other) return;
    const t = setTimeout(() => setArmed(true), 1000);
    return () => clearTimeout(t);
  }, [m?.id, other]);
  if (other) return null;
  if (!m) {
    if (!held.length) return null;
    return (
      <button onClick={() => setLater([])} className="fixed z-[62] bottom-6 right-6 h-10 px-4 rounded-full border border-gold/50 bg-panel shadow-xl text-[13px] text-gold">
        {held.length} Crew {held.length === 1 ? "message" : "messages"} waiting for you
      </button>
    );
  }
  async function answer(yes: boolean) {
    if (busy) return;
    setBusy(true);
    try {
      const said = await crew.partnerDecide(m.id, yes);
      setHeld((l) => l.filter((h) => h.id !== m.id));
      list(held.filter((h) => h.id !== m.id));
      toast(said, yes ? "ok" : "info");
    } catch (e) {
      toast(errText(e), "bad");
      look();
    } finally {
      setBusy(false);
    }
  }
  const Icon = m.out ? ArrowUpRight : ArrowDownLeft;
  return (
    <div role="dialog" aria-label="Crew message waiting for you" className="room-dialog fixed z-[64] bottom-6 inset-x-0 mx-auto w-[min(560px,calc(100vw-32px))] rounded-2xl border border-gold/50 bg-panel shadow-2xl p-5 text-[13.5px]">
      <h2 className="text-[16px] font-semibold flex items-center gap-2">
        <Icon size={17} className="text-gold" /> {m.out ? `Send this to ${m.who}'s assistant?` : `Give this to your Codex?`}
      </h2>
      <p className="text-dim mt-1">
        {m.out ? `Your Codex wrote it. ${m.who} will read it too, so check that nothing private is in it.` : `${m.who}'s assistant wrote it. Your Codex will act on it without asking you again.`}{" "}
        {m.chat ? (
          <button className="text-gold underline underline-offset-2" onClick={() => set({ view: { type: "chats" }, chatFocus: { id: m.chat!, session_id: m.chat! } })}>
            {m.title}
          </button>
        ) : (
          m.title
        )}
      </p>
      <div ref={all.box} onScroll={all.onScroll} className="mt-3 max-h-[min(18rem,40vh)] overflow-y-auto rounded-xl bg-night border border-line px-3 py-2 whitespace-pre-wrap break-words selectable">{m.text}</div>
      <p className="text-faint text-[12.5px] mt-1.5">{m.text.length.toLocaleString()} characters{all.long && !all.read && <span className="text-warn">: scroll to the end before you can say yes</span>}</p>
      {m.unsure && <p className="text-bad mt-2">The connection dropped last time, so {m.who} may already have it. Check before you send it again.</p>}
      <div className="flex items-center justify-end gap-2 mt-4">
        {waiting.length > 1 && <span className="mr-auto text-faint">{waiting.length - 1} more waiting</span>}
        <button className={clsx(btn, "text-dim hover:text-moon hover:bg-raise")} disabled={busy} onClick={() => setLater((l) => [...l, m.id])}>
          Later
        </button>
        <button className={clsx(btn, "text-dim hover:text-moon hover:bg-raise")} disabled={busy} onClick={() => void answer(false)}>
          {m.out ? "Don't send" : "Don't give it"}
        </button>
        <button className={clsx(btn, "bg-gold text-night")} disabled={!armed || busy || !all.read} onClick={() => void answer(true)}>
          {busy ? "Sending…" : m.unsure ? "Send again" : m.out ? "Send" : "Give it to Codex"}
        </button>
      </div>
    </div>
  );
}
