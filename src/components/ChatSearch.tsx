// Chats > Search all chats: type a word and get every chat where you or the assistant said it. A
// result opens that chat at the message; one that isn't in the list opens here, to read only.
import clsx from "clsx";
import { ArrowDown, ArrowLeft, ArrowUp, ChevronDown, Search, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, errText } from "../lib/api";
import { dayLabel, listedChat, markParts, saidBy, searchWords, summary, whenLabel, type SaidAt, type SearchChat, type SearchFound, type SearchHit, type Who } from "../lib/chatSearchCore";
import { useStore } from "../lib/store";
import type { ChatSession } from "../lib/types";

/** Matching messages shown per chat before "Show more". */
const FIRST = 3;
/** Messages read at a time around the one that was found. */
const STEP = 40;

const WHO: { id: Who; label: string }[] = [
  { id: "", label: "Anyone" },
  { id: "you", label: "You" },
  { id: "claude", label: "Claude" },
  { id: "codex", label: "Codex" },
];

const ROLE: Record<SearchHit["role"], string> = { user: "text-gold", assistant: "text-live", note: "text-dim" };

/** Why a chat can only be read, for its tag. */
function readOnly(c: SearchChat): { tag: string; why: string } {
  if (c.place === "note") return { tag: "Wiped, note only", why: "This chat was wiped. Only this short note of it is left." };
  if (c.place === "archived") return { tag: "Archived", why: "You finished this chat with Done. You can still read it here." };
  if (c.place === "other") return { tag: "Read only", why: "This chat was not started in Hangar. You can read it here, and write in it where you started it." };
  return { tag: "Not in your list", why: "This chat is still on this PC but not in the Chats list, for example an old terminal session. You can read it here." };
}

function Marked({ text, words }: { text: string; words: string[] }) {
  const parts = useMemo(() => markParts(text, words), [text, words]);
  return parts.map((p, i) => (p.hit ? <mark key={i} className="bg-gold/25 text-moon rounded-[3px]">{p.text}</mark> : <span key={i}>{p.text}</span>));
}

/** The button in the chat list that opens the search; it shows what you last looked for. */
export function ChatSearchButton({ query, active, onOpen }: { query: string; active: boolean; onOpen: () => void }) {
  return (
    <button
      onClick={onOpen}
      aria-pressed={active}
      title="Find what was said in any chat on this PC (Ctrl Shift F)"
      className={clsx("w-full h-8 px-2.5 rounded-lg border flex items-center gap-2 text-[13px] text-left", active ? "bg-raise border-gold text-moon" : "bg-night border-line text-dim hover:text-moon")}
    >
      <Search size={13} className="shrink-0" />
      <span className="flex-1 truncate">{query || "Search all chats"}</span>
    </button>
  );
}

export function ChatSearch({ query, onQuery, chats, onOpen, onClose }: {
  query: string;
  onQuery: (q: string) => void;
  /** The chats in the list: those open as usual. */
  chats: ChatSession[];
  onOpen: (c: ChatSession, hit: SearchHit) => void;
  onClose: () => void;
}) {
  const [who, setWho] = useState<Who>("");
  const [found, setFound] = useState<SearchFound | null>(null);
  const [busy, setBusy] = useState(true);
  const [err, setErr] = useState("");
  const [reading, setReading] = useState<{ chat: SearchChat; n: number } | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const words = useMemo(() => searchWords(query), [query]);

  // Ready to type when it opens; back from reading a chat, the keyboard is here again.
  const isReading = !!reading;
  useEffect(() => {
    if (!isReading) input.current?.focus();
  }, [isReading]);
  useEffect(() => input.current?.select(), []);

  // Searches a moment after you stop typing. Opening it searches too, with nothing typed yet: that
  // gets the PC to read new chats, so the first word is answered at once.
  const first = useRef(true);
  useEffect(() => {
    let current = true;
    setBusy(true);
    setReading(null);
    const t = setTimeout(() => {
      api
        .chatSearch(query, who)
        .then((f) => current && (setFound(f), setErr("")), (e) => current && setErr(errText(e)))
        .finally(() => current && setBusy(false));
    }, first.current ? 0 : 250);
    first.current = false;
    return () => {
      current = false;
      clearTimeout(t);
    };
  }, [query, who]);

  function open(chat: SearchChat, hit: SearchHit) {
    const l = listedChat(chat, chats);
    if (l) onOpen(l, hit);
    else setReading({ chat, n: hit.n });
  }

  return (
    <section
      aria-label="Search all chats"
      className="absolute inset-0 z-20 bg-night flex flex-col min-h-0"
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.nativeEvent.isComposing) return;
        e.stopPropagation();
        if (reading) setReading(null);
        else onClose();
      }}
    >
      <header className="shrink-0 px-6 pt-6 pb-3 border-b border-line">
        <div className="max-w-3xl mx-auto">
          <div className="flex items-center gap-2">
            <label className="flex-1 min-w-0 flex items-center gap-2.5 h-10 px-3 rounded-xl bg-panel border border-line focus-within:border-gold">
              <Search size={16} className="shrink-0 text-faint" />
              <input
                ref={input}
                value={query}
                onChange={(e) => onQuery(e.target.value)}
                placeholder="What was said?"
                aria-label="Search all chats"
                spellCheck={false}
                className="flex-1 min-w-0 bg-transparent text-[15px] focus:outline-none placeholder:text-faint"
              />
            </label>
            <button onClick={onClose} title="Close the search (Esc)" aria-label="Close the search" className="w-10 h-10 grid place-items-center rounded-xl text-dim hover:text-moon hover:bg-raise">
              <X size={17} />
            </button>
          </div>
          <div className="mt-2.5 flex flex-wrap items-center gap-3">
            <div role="group" aria-label="Who said it" className="flex rounded-lg bg-panel border border-line p-0.5 text-[12.5px]">
              {WHO.map((w) => (
                <button key={w.id} aria-pressed={who === w.id} onClick={() => setWho(w.id)} className={clsx("h-6 px-2.5 rounded-md", who === w.id ? "bg-raise text-moon" : "text-dim hover:text-moon")}>
                  {w.label}
                </button>
              ))}
            </div>
            <p role="status" className={clsx("text-[12.5px] num", err ? "text-bad" : "text-dim")}>{err || summary(found, query, busy)}</p>
          </div>
        </div>
      </header>
      {reading ? (
        <Reader key={`${reading.chat.key}#${reading.n}`} chat={reading.chat} n={reading.n} words={words} onBack={() => setReading(null)} />
      ) : (
        <div className="flex-1 min-h-0 overflow-y-auto px-6 py-4">
          <div className="max-w-3xl mx-auto space-y-3">
            {!words.length && (
              <div className="pt-4 text-[13.5px] text-dim space-y-2">
                <p className="text-moon text-[15px] font-medium">Find the chat where something was said.</p>
                <p>Type a word or two: every word has to be in the same message. Put a phrase in quotes to find exactly that.</p>
                <p>It looks through your Claude and Codex chats on this PC, finished ones too. Of a wiped chat only its note is left to find. Chats with a local model are not searched.</p>
                <p>The search stays on this PC.</p>
              </div>
            )}
            {words.length > 0 && !busy && found && !found.chats.length && <p className="pt-4 text-[13.5px] text-dim">No chat has that. Try fewer words, or part of a word.</p>}
            {words.length > 0 && found?.chats.map((c) => <Result key={c.key} c={c} words={words} listed={listedChat(c, chats)} onOpen={(h) => open(c, h)} />)}
            {words.length > 0 && found && found.chats.length >= 80 && <p className="text-[12.5px] text-faint">These are the 80 newest. Add a word to narrow it down.</p>}
          </div>
        </div>
      )}
    </section>
  );
}

function useTitle(c: SearchChat, listed?: ChatSession): string {
  const names = useStore((s) => s.chatNames);
  return listed?.name || names[c.session_id] || c.title || "Untitled chat";
}

function Tag({ chat }: { chat: SearchChat }) {
  const { tag, why } = readOnly(chat);
  return <span title={why} className="shrink-0 h-5 px-1.5 rounded-md text-[11px] grid place-items-center bg-raise text-dim">{tag}</span>;
}

/** One chat with the messages that match. */
function Result({ c, words, listed, onOpen }: { c: SearchChat; words: string[]; listed?: ChatSession; onOpen: (h: SearchHit) => void }) {
  const [all, setAll] = useState(false);
  const title = useTitle(c, listed);
  return (
    <section aria-label={title} className="rounded-xl bg-panel border border-line overflow-hidden">
      <h3 className="flex items-center gap-2.5 px-3.5 h-10 border-b border-line/70">
        <span className="min-w-0 truncate font-medium text-[14px]" title={c.cwd}><Marked text={title} words={words} /></span>
        {c.engine === "codex" && <span className="shrink-0 text-[11px] text-gold">Codex</span>}
        {!listed && <Tag chat={c} />}
        <span className="ml-auto shrink-0 text-[12px] text-faint num">{dayLabel(c.last_at)}</span>
      </h3>
      {(all ? c.hits : c.hits.slice(0, FIRST)).map((h) => (
        <button
          key={h.n}
          onClick={() => onOpen(h)}
          title={listed ? "Open the chat at this message" : "Read the chat at this message"}
          className="block w-full text-left px-3.5 py-2 hover:bg-raise/50 border-b border-line/40 last:border-b-0"
        >
          <span className="flex items-baseline gap-2 text-[11.5px]">
            <span className={clsx("font-medium", ROLE[h.role])}>{saidBy(h.role, c.engine)}</span>
            <span className="text-faint num">{whenLabel(h.at)}</span>
          </span>
          <span className="block text-[13px] text-dim leading-snug line-clamp-2 [overflow-wrap:anywhere]"><Marked text={h.snippet} words={words} /></span>
        </button>
      ))}
      {c.hits.length > FIRST && (
        <button onClick={() => setAll(!all)} aria-expanded={all} className="w-full h-8 text-[12.5px] text-dim hover:text-moon hover:bg-raise/40 flex items-center justify-center gap-1.5">
          <ChevronDown size={13} className={clsx(all && "rotate-180")} />
          {all ? `Show fewer${c.total > c.hits.length ? ` (these are the newest ${c.hits.length} of ${c.total})` : ""}` : `Show ${c.hits.length - FIRST} more`}
        </button>
      )}
    </section>
  );
}

/** The same reader on its own, for a chat that another list leads to. */
export function ChatReader({ chat, n, back, onClose }: { chat: SearchChat; n: number; back: string; onClose: () => void }) {
  return (
    <section
      aria-label="Read a chat"
      className="absolute inset-0 z-20 bg-night flex flex-col min-h-0"
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.nativeEvent.isComposing) return;
        e.stopPropagation();
        onClose();
      }}
    >
      <Reader key={`${chat.key}#${n}`} chat={chat} n={n} words={[]} back={back} onBack={onClose} />
    </section>
  );
}

/** A chat that isn't in the list, from the search's own copy. There is nothing to write in here. */
function Reader({ chat, n, words, back = "Results", onBack }: { chat: SearchChat; n: number; words: string[]; back?: string; onBack: () => void }) {
  const [span, setSpan] = useState({ before: STEP, after: STEP });
  const [said, setSaid] = useState<SaidAt[] | null>(null);
  const [err, setErr] = useState("");
  const scroller = useRef<HTMLDivElement>(null);
  const title = useTitle(chat);
  useEffect(() => scroller.current?.focus({ preventScroll: true }), []);

  useEffect(() => {
    let alive = true;
    // One more each way than is shown, to know whether there is more to read.
    api.chatSearchSaid(chat.key, n, span.before + 1, span.after + 1).then(
      (s) => alive && (setSaid(s), setErr(s.length ? "" : "This chat isn't on this PC anymore.")),
      (e) => alive && setErr(errText(e)),
    );
    return () => {
      alive = false;
    };
  }, [chat.key, n, span]);

  // Start at the message that was found; loading earlier ones keeps what you were reading in place.
  const height = useRef(0);
  const shownFrom = useRef<number | null>(null);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !said?.length) return;
    const from = Math.max(said[0].n, n - span.before);
    if (shownFrom.current === null) el.querySelector("[data-found]")?.scrollIntoView({ block: "center" });
    else if (from < shownFrom.current) el.scrollTop += el.scrollHeight - height.current;
    shownFrom.current = from;
    height.current = el.scrollHeight;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [said]);

  const shown = said?.filter((s) => s.n >= n - span.before && s.n <= n + span.after) ?? [];
  const more = "h-7 px-2.5 rounded-md text-[12.5px] text-dim hover:text-moon hover:bg-raise flex items-center gap-1.5";
  return (
    <>
      <div className="shrink-0 px-6 py-2.5 border-b border-line">
        <div className="max-w-3xl mx-auto">
          <div className="flex items-center gap-2.5">
            <button onClick={onBack} className={more}><ArrowLeft size={13} /> {back}</button>
            <h3 className="min-w-0 truncate font-medium">{title}</h3>
            <Tag chat={chat} />
            {chat.engine === "claude" && chat.place === "open" && (
              <button onClick={() => useStore.getState().set({ conversation: { sessionId: chat.session_id, cwd: chat.cwd, title } })} title="See it with the button that resumes it in a terminal" className={clsx(more, "ml-auto shrink-0")}>
                Pick it back up
              </button>
            )}
          </div>
          <p className="mt-1 px-2.5 text-[12.5px] text-dim">{readOnly(chat).why}</p>
        </div>
      </div>
      <div ref={scroller} tabIndex={0} aria-label={title} className="flex-1 min-h-0 overflow-y-auto px-6 py-4 [overflow-anchor:none] focus:outline-none">
        <div className="max-w-3xl mx-auto space-y-2.5">
          {err && <p className="text-[13px] text-bad">{err}</p>}
          {!said && !err && <p className="text-[13px] text-dim">Reading the chat…</p>}
          {said?.some((s) => s.n < n - span.before) && <button onClick={() => setSpan((s) => ({ ...s, before: s.before + STEP * 2 }))} className={more}><ArrowUp size={12} /> Earlier</button>}
          {shown.map((s) => (
            <div key={s.n} data-found={s.n === n || undefined} className={clsx("rounded-xl border px-3.5 py-2.5", s.n === n ? "border-gold bg-panel" : "border-line/60 bg-panel/50")}>
              <div className="flex items-baseline gap-2 text-[11.5px] mb-1">
                <span className={clsx("font-medium", ROLE[s.role])}>{saidBy(s.role, chat.engine)}</span>
                <span className="text-faint num">{whenLabel(s.at)}</span>
              </div>
              <div className="selectable text-[13.5px] leading-relaxed whitespace-pre-wrap [overflow-wrap:anywhere]"><Marked text={s.text} words={words} /></div>
            </div>
          ))}
          {said?.some((s) => s.n > n + span.after) && <button onClick={() => setSpan((s) => ({ ...s, after: s.after + STEP * 2 }))} className={more}><ArrowDown size={12} /> Later</button>}
        </div>
      </div>
    </>
  );
}
