// The Sessions panel's own small window (src-tauri/src/panel.rs): a global key opens it over
// whatever you are doing. 1-9 or the arrows pick a session, type to reply, R reads its last
// answer aloud, Esc goes back to where you were.
import clsx from "clsx";
import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errText, inTauri, type InboxItem } from "../lib/api";
import { readInbox } from "../lib/brief";
import { stop as stopSpeech } from "../lib/speech";
import { keyAction, rowState, rowWhen, type PanelSession } from "../lib/sessionsPanel";

export function SessionsPanel() {
  const [sessions, setSessions] = useState<PanelSession[]>([]);
  const [loading, setLoading] = useState(true);
  const [sel, setSel] = useState(0);
  const [text, setText] = useState("");
  const [note, setNote] = useState<{ text: string; bad?: boolean } | null>(null);
  const [inbox, setInbox] = useState<InboxItem[]>([]);
  const input = useRef<HTMLInputElement>(null);
  const sending = useRef(false);

  async function load() {
    setLoading(true);
    setNote(null);
    setText("");
    setSel(0);
    const [list, ib] = await Promise.all([api.panelSessions().catch(() => [] as PanelSession[]), api.inboxRead(null).catch(() => null)]);
    setSessions(list);
    setInbox(ib?.items ?? []);
    setLoading(false);
    input.current?.focus();
  }

  function close() {
    stopSpeech();
    void api.panelClose();
  }

  async function send() {
    const s = sessions[sel];
    const t = text.trim();
    if (!s || !t || sending.current) return;
    sending.current = true;
    setNote({ text: "Sending…" });
    try {
      const res = await api.panelSend(s, t);
      setNote({ text: `${res} → ${s.label}` });
      setText("");
      setTimeout(close, 700);
    } catch (e) {
      setNote({ text: errText(e), bad: true });
    } finally {
      sending.current = false;
    }
  }

  function readAloud() {
    const s = sessions[sel];
    if (!s) return;
    const item = [...inbox].reverse().find((m) => m.session_id === s.session_id);
    if (!item) return setNote({ text: "Nothing from that session to read yet." });
    setNote({ text: `Reading ${s.label}…` });
    void readInbox(item).catch((e) => setNote({ text: errText(e), bad: true }));
  }

  useEffect(() => {
    // The window is see-through around the rounded panel.
    document.documentElement.style.background = "transparent";
    document.body.style.background = "transparent";
    void load();
    if (!inTauri) return;
    const un = listen("panel://open", () => void load());
    return () => {
      void un.then((f) => f());
    };
  }, []);

  function onKey(e: React.KeyboardEvent) {
    const a = keyAction(e, { typed: text, count: sessions.length, sel });
    if (a.do === "type") return;
    e.preventDefault();
    if (a.do === "close") close();
    else if (a.do === "send") void send();
    else if (a.do === "pick") setSel(a.index);
    else readAloud();
  }

  const cur = sessions[sel];
  const now = Date.now();

  return (
    <div className="h-screen w-screen p-3 select-none overflow-hidden" onKeyDown={onKey}>
      <div className="h-full flex flex-col rounded-2xl border border-line shadow-2xl bg-[color-mix(in_srgb,var(--color-night)_94%,transparent)]">
        <div className="px-5 pt-4 pb-3 border-b border-line">
          <div className="flex items-center gap-2">
            <h1 className="text-[16px] font-semibold">Sessions</h1>
            <span className="ml-auto text-[12px] text-faint">
              <b className="text-dim">1-9</b> pick · <b className="text-dim">R</b> read aloud · <b className="text-dim">Esc</b> go back
            </span>
          </div>
        </div>

        <div className="flex-1 overflow-y-auto px-2 py-2">
          {loading ? (
            <div className="p-4 text-dim text-[14px]">Loading your sessions…</div>
          ) : sessions.length === 0 ? (
            <div className="p-4 text-dim text-[14px]">No recent sessions yet. Chats you start in Hangar show up here once they reply.</div>
          ) : (
            sessions.map((s, i) => {
              const st = rowState(s);
              const when = rowWhen(s, now);
              return (
                <button
                  key={s.session_id}
                  onClick={() => {
                    setSel(i);
                    input.current?.focus();
                  }}
                  className={clsx(
                    "w-full text-left flex gap-3 items-start rounded-xl px-3 py-2.5 mb-1 border",
                    i === sel ? "border-gold bg-gold/10" : "border-transparent hover:bg-raise/60",
                  )}
                >
                  <span className={clsx("mt-0.5 w-6 h-6 rounded-md grid place-items-center text-[13px] font-semibold shrink-0", i === sel ? "bg-gold text-night" : "bg-raise text-dim")}>
                    {i + 1}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="flex items-center gap-2">
                      <span className={clsx("led", st.cls)} />
                      <span className="text-[14.5px] font-medium truncate">{s.label}</span>
                      <span className="ml-auto text-[12px] text-faint shrink-0">
                        {st.text}
                        {when ? ` · ${when}` : ""}
                      </span>
                    </span>
                    {s.snippet && <span className="block text-[12.5px] text-dim truncate mt-0.5">{s.snippet}</span>}
                  </span>
                </button>
              );
            })
          )}
        </div>

        <div className="px-4 pb-4 pt-2 border-t border-line">
          <div className="text-[12px] text-dim mb-1.5 truncate">
            {cur ? (
              <>
                Replying to <b className="text-gold">{cur.label}</b>: type and press Enter
              </>
            ) : (
              " "
            )}
          </div>
          <input
            ref={input}
            autoFocus
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder={cur ? `Reply to ${cur.label}…` : "No session to reply to"}
            aria-label="Reply"
            className="w-full rounded-xl border border-line bg-night px-3.5 py-2.5 text-[15px] outline-none focus:border-gold"
          />
          {note && <div className={clsx("mt-1.5 text-[12.5px]", note.bad ? "text-bad" : "text-live")}>{note.text}</div>}
        </div>
      </div>
    </div>
  );
}
