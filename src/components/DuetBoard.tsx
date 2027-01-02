// Chats > Duet cards: every card your chats wrote for Claude Duet, in one list, by where it stands.
// The cards are read from the chats (chat_search.rs); what you did with them is in the log
// (duet_log.rs). Sending and pulling a result stay on the card itself.
import clsx from "clsx";
import { Check, ChevronDown, EyeOff, MessageSquare, RefreshCw, RotateCcw, Search, Send, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, errText } from "../lib/api";
import { dayLabel, type SearchChat, type SearchHit } from "../lib/chatSearchCore";
import { useDuet, useDuetLog } from "../lib/duet";
import { boardCards, cardTitle, cardsIn, facts, matching, stageOf, type BoardCard, type DuetChange, type Stage } from "../lib/duetCore";
import { useStore } from "../lib/store";
import { DuetCard } from "./DuetCard";

const STAGES: { id: Stage; name: string; hint: string }[] = [
  { id: "sent", name: "With Duet", hint: "Sent. When Duet says it's ready, open the chat and press Pull result." },
  { id: "ready", name: "Ready to send", hint: "Not sent yet." },
  { id: "pulled", name: "Result pulled", hint: "The chat has the result. Mark it done when nothing is left to do." },
  { id: "done", name: "Done", hint: "" },
];
type Show = "open" | Stage | "hidden";

/** Opens the board. Only there while Duet is switched on in Settings. */
export function DuetBoardButton({ active, onOpen }: { active: boolean; onOpen: () => void }) {
  const { settings, load } = useDuet();
  const log = useDuetLog((s) => s.log);
  useEffect(() => {
    void load();
    void useDuetLog.getState().load().catch(() => {});
  }, [load]);
  if (!settings.enabled) return null;
  const out = Object.values(log).filter((s) => !s.hidden && stageOf(s) === "sent").length;
  return (
    <button
      onClick={onOpen}
      aria-pressed={active}
      title="Every card your chats wrote for Claude Duet"
      className={clsx("w-full h-8 px-2.5 rounded-lg border flex items-center gap-2 text-[13px] text-left", active ? "bg-raise border-gold text-moon" : "bg-night border-line text-dim hover:text-moon")}
    >
      <Send size={13} className="shrink-0" />
      <span className="flex-1 truncate">Duet cards</span>
      {out > 0 && <span className="num text-[11.5px] text-gold">{out} with Duet</span>}
    </button>
  );
}

export function DuetBoard({ onOpen, onClose }: {
  /** Shows the message a card is in. */
  onOpen: (chat: SearchChat, hit: SearchHit) => void;
  onClose: () => void;
}) {
  const toast = useStore((s) => s.toast);
  const log = useDuetLog((s) => s.log);
  const put = useDuetLog((s) => s.put);
  const [chats, setChats] = useState<SearchChat[] | null>(null);
  const [err, setErr] = useState("");
  const [show, setShow] = useState<Show>("open");
  const [query, setQuery] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);

  const look = useCallback(async () => {
    setErr("");
    setChats(null);
    try {
      const found = await api.duetFind();
      await put(facts(cardsIn(found)), true);
      setChats(found);
    } catch (e) {
      setErr(errText(e));
      setChats([]);
    }
  }, [put]);
  useEffect(() => void look(), [look]);

  const cards = useMemo(() => matching(boardCards(log, cardsIn(chats ?? [])), query), [log, chats, query]);
  const shown = cards.filter((c) => !c.state.hidden);
  const hidden = cards.filter((c) => c.state.hidden);
  const at = (stage: Stage) => shown.filter((c) => stageOf(c.state) === stage);
  const save = (id: string, change: DuetChange) => void put({ [id]: change }).catch((e) => toast(errText(e), "bad"));

  const chips: { id: Show; name: string; n: number }[] = [
    { id: "open", name: "Open", n: shown.length - at("done").length },
    ...STAGES.map((s) => ({ id: s.id, name: s.name, n: at(s.id).length })),
    { id: "hidden", name: "Hidden", n: hidden.length },
  ];
  const groups = show === "hidden" ? [{ id: "hidden", name: "Hidden", hint: "Taken off the board.", list: hidden }] : STAGES.filter((s) => (show === "open" ? s.id !== "done" : s.id === show)).map((s) => ({ ...s, list: at(s.id) }));
  const empty = groups.every((g) => !g.list.length);

  return (
    <section
      aria-label="Duet cards"
      className="absolute inset-0 z-20 bg-night flex flex-col min-h-0"
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.nativeEvent.isComposing) return;
        e.stopPropagation();
        onClose();
      }}
    >
      <header className="shrink-0 px-6 pt-6 pb-3 border-b border-line">
        <div className="max-w-3xl mx-auto">
          <div className="flex items-center gap-2">
            <label className="flex-1 min-w-0 flex items-center gap-2.5 h-10 px-3 rounded-xl bg-panel border border-line focus-within:border-gold">
              <Search size={16} className="shrink-0 text-faint" />
              <input ref={input} value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Find a Duet card" aria-label="Find a Duet card" spellCheck={false} className="flex-1 min-w-0 bg-transparent text-[15px] focus:outline-none placeholder:text-faint" />
            </label>
            <button onClick={() => void look()} disabled={!chats} title="Look through the chats again" aria-label="Look through the chats again" className="w-10 h-10 grid place-items-center rounded-xl text-dim hover:text-moon hover:bg-raise disabled:opacity-40">
              <RefreshCw size={16} className={clsx(!chats && "animate-spin")} />
            </button>
            <button onClick={onClose} title="Close (Esc)" aria-label="Close the Duet cards" className="w-10 h-10 grid place-items-center rounded-xl text-dim hover:text-moon hover:bg-raise">
              <X size={17} />
            </button>
          </div>
          <div role="group" aria-label="Show" className="mt-2.5 flex flex-wrap gap-1.5">
            {chips.map((c) => (
              <button key={c.id} aria-pressed={show === c.id} onClick={() => setShow(c.id)} className={clsx("h-7 px-3 rounded-full border text-[12.5px]", show === c.id ? "border-gold bg-gold/10 text-moon" : "border-line text-dim hover:text-moon")}>
                {c.name} <span className="num text-faint">{c.n}</span>
              </button>
            ))}
          </div>
        </div>
      </header>
      <div className="flex-1 min-h-0 overflow-y-auto px-6 py-4">
        <div className="max-w-3xl mx-auto space-y-5">
          <p className="text-[13px] text-dim">Tasks your chats suggested for Claude Duet. Show a card to send it, or open its chat to pull the result in.</p>
          {err && <p role="alert" className="text-[13px] text-bad">{err}</p>}
          {!chats && <p role="status" className="text-[13px] text-dim">Reading your chats. The first time can take a minute…</p>}
          {chats && empty && !err && <p className="text-[13.5px] text-dim">{query ? "No card matches." : show === "open" ? "No open cards. When a chat suggests a task for Duet, it shows up here." : "Nothing here."}</p>}
          {groups.map((g) =>
            g.list.length ? (
              <section key={g.id} aria-label={g.name}>
                <h3 className="mb-2 text-[12.5px] text-faint">
                  <span className="text-dim font-medium">{g.name}</span> {g.hint}
                </h3>
                <div className="space-y-2">
                  {g.list.map((c) => (
                    <Card key={c.id} c={c} onOpen={onOpen} onSave={(change) => save(c.id, change)} />
                  ))}
                </div>
              </section>
            ) : null,
          )}
        </div>
      </div>
    </section>
  );
}

function Card({ c, onOpen, onSave }: { c: BoardCard; onOpen: (chat: SearchChat, hit: SearchHit) => void; onSave: (change: DuetChange) => void }) {
  const [open, setOpen] = useState(false);
  const { state, from, body } = c;
  const title = cardTitle(c);
  const stage = stageOf(state);
  const day = state.done ?? state.pulled ?? state.sent ?? state.at;
  const btn = "h-7 px-2.5 rounded-md text-[12.5px] text-dim hover:text-moon hover:bg-raise flex items-center gap-1.5";
  return (
    <article aria-label={title} className={clsx("rounded-xl bg-panel border border-line px-3.5 py-2.5", (stage === "done" || state.hidden) && "opacity-70")}>
      <h4 className="text-[14px] font-medium leading-snug [overflow-wrap:anywhere]">{title}</h4>
      <p className="mt-0.5 text-[12px] text-faint [overflow-wrap:anywhere]">
        <span className="font-mono">[Duet {c.id}]</span>
        {state.chat && <> · {state.chat}</>}
        {day && <> · {stage === "ready" ? "written" : stage} {dayLabel(new Date(day).toISOString()).replace(/^[TY]/, (x) => x.toLowerCase())}</>}
        {state.account && <> · {state.account}</>}
      </p>
      {c.why && <p className="mt-1 text-[12.5px] text-dim">{c.why}</p>}
      <div className="mt-1.5 -ml-2.5 flex flex-wrap items-center gap-1">
        {from ? (
          <button onClick={() => onOpen(from.chat, from.hit)} className={btn} title="Go to the message this card is in">
            <MessageSquare size={13} /> Open the chat
          </button>
        ) : (
          <span className="px-2.5 text-[12px] text-faint">Its chat isn't on this PC anymore</span>
        )}
        {body && (
          <button onClick={() => setOpen(!open)} aria-expanded={open} className={btn}>
            <ChevronDown size={13} className={clsx(!open && "-rotate-90")} /> {open ? "Hide the card" : "Show the card"}
          </button>
        )}
        <span className="flex-1" />
        {state.hidden ? (
          <button onClick={() => onSave({ hidden: null })} className={btn}>
            <RotateCcw size={13} /> Put back
          </button>
        ) : (
          <>
            {stage === "done" ? (
              <button onClick={() => onSave({ done: null })} className={btn}>
                <RotateCcw size={13} /> Not done
              </button>
            ) : (
              <button onClick={() => onSave({ done: Date.now() })} className={btn}>
                <Check size={13} /> Mark done
              </button>
            )}
            <button onClick={() => onSave({ hidden: Date.now() })} className={btn} title="Take it off the board. It stays under Hidden.">
              <EyeOff size={13} /> Hide
            </button>
          </>
        )}
      </div>
      {open && body && <DuetCard body={body} />}
    </article>
  );
}
