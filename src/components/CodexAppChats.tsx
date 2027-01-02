// The chats you had in the Codex app or its terminal, folded under the list in Chats. Hangar only
// reads them (chat_search.rs), so there is nothing here that sends, renames or closes.
import { ChevronDown, ChevronRight, SquareTerminal } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errText } from "../lib/api";
import { dayLabel, type SearchChat } from "../lib/chatSearchCore";
import { folderName } from "./ChatCards";

const FOLD_KEY = "hangar.codexAppChats.open";
/** Older ones are found with Search all chats. */
const SHOW = 60;

/** `reading`: the key of the one that is open. */
export function CodexAppChats({ reading, onRead }: { reading?: string; onRead: (c: SearchChat) => void }) {
  const [open, setOpen] = useState(() => localStorage.getItem(FOLD_KEY) === "1");
  const [rows, setRows] = useState<SearchChat[] | null>(null);
  const [err, setErr] = useState("");
  // Read when you unfold it, not before: the first time, every chat on the PC is gone through.
  useEffect(() => {
    if (!open) return;
    let here = true;
    api.codexAppChats().then((r) => here && (setRows(r), setErr("")), (e) => here && setErr(errText(e)));
    return () => {
      here = false;
    };
  }, [open]);

  function toggle() {
    localStorage.setItem(FOLD_KEY, open ? "0" : "1");
    setOpen(!open);
  }

  return (
    <section aria-label="Codex app and terminal" className="mt-3">
      <button onClick={toggle} aria-expanded={open} title="Chats you had in the Codex app or its terminal. You can read them here." className="w-full px-5 py-1.5 text-[12px] text-faint flex items-center gap-1.5 hover:text-dim">
        {open ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
        <SquareTerminal size={12} /> Codex app and terminal
        {rows && <span className="num">{rows.length}</span>}
      </button>
      {open && (
        <>
          <p className="px-5 pb-1 text-[12px] text-faint">Read only. To write in one, open it in Codex.</p>
          {err && <p role="alert" className="px-5 py-1 text-[12.5px] text-bad">{err}</p>}
          {!rows && !err && <p role="status" className="px-5 py-1 text-[12.5px] text-faint">Reading your chats…</p>}
          {rows?.slice(0, SHOW).map((c) => (
            <div key={c.key} className="px-3">
              <button onClick={() => onRead(c)} aria-current={reading === c.key || undefined} title={c.cwd} className={`w-full text-left px-2 py-1.5 rounded-lg hover:bg-raise/50 ${reading === c.key ? "bg-raise/60" : ""}`}>
                <span className="flex items-baseline gap-2">
                  <span className="flex-1 truncate text-[13px]">{c.title || "Untitled chat"}</span>
                  <span className="text-[11.5px] text-faint num shrink-0">{dayLabel(c.last_at)}</span>
                </span>
                {c.cwd && <span className="block truncate text-[11.5px] text-faint">{folderName(c.cwd)}</span>}
              </button>
            </div>
          ))}
          {rows && rows.length > SHOW && <p className="px-5 py-1 text-[12.5px] text-faint">These are the {SHOW} newest. Search all chats finds the rest.</p>}
          {rows && !rows.length && <p className="px-5 py-1 text-[12.5px] text-faint">None on this PC.</p>}
        </>
      )}
    </section>
  );
}
