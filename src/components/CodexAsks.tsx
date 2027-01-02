// Codex works in its sandbox and asks before it does one thing outside of it (Settings > Chat
// permissions and workspace > Codex > Ask me). This is that question. The chat waits for the answer.
import clsx from "clsx";
import { ShieldQuestion } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { api, errText, inTauri } from "../lib/api";
import { askWords, changeWord, type CodexAsk } from "../lib/codexAsk";
import { chatSoundOf, syncNotices } from "../lib/notices";
import { useReadAll } from "../lib/readAll";
import { useStore } from "../lib/store";
import { useOtherCard } from "./CrewHeld";

const btn = "h-9 px-4 rounded-lg text-[13.5px] font-medium disabled:opacity-40";

export function CodexAsks() {
  const toast = useStore((s) => s.toast);
  const set = useStore((s) => s.set);
  const [asks, setAsks] = useState<CodexAsk[]>([]);
  const [busy, setBusy] = useState(false);
  // A card that slides in under the pointer must not take a click meant for something else.
  const [armed, setArmed] = useState(false);
  const look = () =>
    void api.codexAsks().then((l) => {
      setAsks(l);
      syncNotices("codex-ask:", l.map((a) => ({ kind: "codex-waiting", key: `codex-ask:${a.id}`, title: a.name || "A Codex chat", text: askWords(a).title, open: { to: "chat", id: a.chat, name: a.name, cwd: a.cwd }, ...chatSoundOf(a.chat) })));
    }, () => {});
  useEffect(() => {
    look();
    if (!inTauri) return;
    const un = listen("hangar://codex-asks", look);
    // One that came just before the listening began, and a look now and then: a chat stands still
    // until its question is seen.
    void un.then(look);
    const t = setInterval(look, 5000);
    return () => {
      clearInterval(t);
      void un.then((f) => f());
    };
  }, []);
  const ask = asks[0];
  const all = useReadAll(ask?.id);
  useEffect(() => useOtherCard.setState({ codex: !!ask }), [ask]);
  useEffect(() => {
    setArmed(false);
    if (!ask?.id) return;
    const t = setTimeout(() => setArmed(true), 1000);
    return () => clearTimeout(t);
  }, [ask?.id]);
  if (!ask) return null;

  async function answer(yes: boolean) {
    if (busy) return;
    setBusy(true);
    try {
      await api.codexAskAnswer(ask.id, yes);
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setAsks((l) => l.filter((a) => a.id !== ask.id));
      look();
      setBusy(false);
    }
  }
  const { title, means } = askWords(ask);
  return (
    <div role="dialog" aria-label={title} className="room-dialog fixed z-[65] bottom-6 inset-x-0 mx-auto w-[min(600px,calc(100vw-32px))] rounded-2xl border border-warn/60 bg-panel shadow-2xl p-5 text-[13.5px]">
      <h2 className="text-[16px] font-semibold flex items-center gap-2">
        <ShieldQuestion size={17} className="text-warn" /> {title}
      </h2>
      <p className="text-dim mt-1">
        In{" "}
        <button className="text-gold underline underline-offset-2" onClick={() => set({ view: { type: "chats" }, chatFocus: { id: ask.chat, session_id: ask.chat, name: ask.name } })}>
          {ask.name || "a Codex chat"}
        </button>
        {ask.cwd && <>, folder <span className="font-mono text-[12.5px] break-all">{ask.cwd}</span></>}
      </p>
      <div ref={all.box} onScroll={all.onScroll} className="mt-3 max-h-[min(18rem,40vh)] overflow-y-auto rounded-xl bg-night border border-line px-3 py-2 font-mono text-[12.5px] whitespace-pre-wrap break-words selectable">
        {ask.text}
        {ask.changes.map((c, i) => (
          <div key={i} className={clsx(i > 0 && "mt-3 pt-3 border-t border-line")}>
            <div className={c.kind === "delete" ? "text-bad" : "text-gold"}>{changeWord(c.kind)}: {c.path}</div>
            {c.diff && <div className="mt-1">{c.diff}</div>}
          </div>
        ))}
      </div>
      {all.long && <p className={clsx("text-[12.5px] mt-1.5", all.read ? "text-faint" : "text-warn")}>{all.read ? "You have seen all of it." : "There is more: scroll to the end before you can allow it."}</p>}
      {ask.reason && <p className="mt-3 break-words"><span className="text-faint">Codex says:</span> {ask.reason}</p>}
      <p className="text-dim mt-2">{means} Allow counts for this one time.</p>
      <div className="flex items-center justify-end gap-2 mt-4">
        {asks.length > 1 && <span className="mr-auto text-faint">{asks.length - 1} more waiting</span>}
        <button className={clsx(btn, "bg-raise text-moon hover:text-gold")} disabled={busy} onClick={() => void answer(false)}>
          Deny
        </button>
        <button className={clsx(btn, "bg-gold text-night")} disabled={!armed || busy || !all.read} onClick={() => void answer(true)}>
          Allow
        </button>
      </div>
    </div>
  );
}
