import clsx from "clsx";
import { ChevronDown, ChevronRight, Copy, Eraser, FileText, History } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useMemo, useState } from "react";
import { api, errText, inTauri, type PastChat, type WipePlanRow } from "../lib/api";
import { useStore } from "../lib/store";
import { copyText } from "../lib/clipboard";
import { openMenu } from "./ContextMenu";

const FOLD_KEY = "hangar.pastChats.open";

export const gb = (b: number) => (b >= 1e9 ? `${(b / 1e9).toFixed(1)} GB` : b >= 1e6 ? `${Math.round(b / 1e6)} MB` : `${Math.max(1, Math.round(b / 1e3))} KB`);

/** A note marked done on the Handoffs page is in the "done" folder next to where it was. */
const showNote = (note: string) =>
  api.revealPath(note).catch((err) => api.revealPath(note.replace(/([\\/])([^\\/]+)$/, "$1done$1$2")).catch(() => Promise.reject(err)));

/**
 * Chats finished with Done & wipe: the name, date and short note kept of each, so an old chat
 * stays findable after its files are gone. Searched with the Chats list's own search box.
 */
/** `dense`: listed in the side menu, where it lines up with the chats above it. */
export function PastChats({ q, reloadKey, dense }: { q: string; reloadKey: number; dense?: boolean }) {
  const toast = useStore((s) => s.toast);
  const [rows, setRows] = useState<PastChat[] | null>(null);
  const [open, setOpen] = useState(() => localStorage.getItem(FOLD_KEY) === "1");
  const [shown, setShown] = useState<string | null>(null);
  const [cleanup, setCleanup] = useState(false);

  const load = () => void api.chatsPast().then(setRows).catch(() => setRows([]));
  useEffect(load, [reloadKey]);

  const hits = useMemo(() => {
    const s = q.trim().toLowerCase();
    if (!rows) return [];
    return s ? rows.filter((r) => `${r.name} ${r.text} ${r.cwd} ${r.date} ${r.id}`.toLowerCase().includes(s)) : rows;
  }, [rows, q]);

  function toggle() {
    localStorage.setItem(FOLD_KEY, open ? "0" : "1");
    setOpen(!open);
  }

  const searching = q.trim().length > 0;
  const visible = open || (searching && hits.length > 0);
  return (
    <section className="mt-3">
      <button onClick={toggle} className={clsx("w-full py-1.5 text-[12px] text-faint flex items-center gap-1.5 hover:text-dim", dense ? "px-1" : "px-5")}>
        {visible ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
        <History size={12} /> Past chats
        <span className="num">{rows ? (searching ? `${hits.length} of ${rows.length}` : rows.length) : ""}</span>
      </button>
      {visible && (
        <>
          {hits.slice(0, searching ? 100 : 60).map((r) => (
            <div key={r.id} className={dense ? undefined : "px-3"}>
              <button
                onClick={() => setShown(shown === r.id ? null : r.id)}
                onContextMenu={(e) =>
                  openMenu(e, [
                    { label: "Copy the note", icon: Copy, onClick: () => copyText(`${r.name || r.id} (${r.date})\n${r.text}`, "Note copied") },
                    r.note && { label: "Show the note file", icon: FileText, onClick: () => void showNote(r.note).catch((err) => toast(errText(err), "bad")) },
                    r.session_id && { label: "Copy session id", icon: Copy, onClick: () => copyText(r.session_id, "Session id copied") },
                  ])
                }
                className={clsx("w-full text-left px-2 py-1.5 rounded-lg hover:bg-raise/50", shown === r.id && "bg-raise/40")}
              >
                <span className="flex items-baseline gap-2">
                  <span className="flex-1 truncate text-[13px]">{r.name || `Chat ${r.id}`}</span>
                  <span className="text-[11.5px] text-faint num shrink-0">{r.date}</span>
                </span>
                {shown !== r.id && <span className="block truncate text-[11.5px] text-faint">{r.text.split("\n")[0]?.replace(/^- /, "")}</span>}
              </button>
              {shown === r.id && (
                <div className="mx-2 mb-2 mt-0.5 text-[12.5px] text-dim whitespace-pre-wrap selectable leading-relaxed">
                  {r.text}
                  {r.cwd && <div className="mt-1 text-[11.5px] text-faint truncate">{r.cwd}</div>}
                </div>
              )}
            </div>
          ))}
          {rows && !hits.length && <p className={clsx("py-1 text-[12.5px] text-faint", dense ? "px-1" : "px-5")}>{searching ? "No match." : "Chats you finish with Done & wipe show up here."}</p>}
          {inTauri && (
            <button onClick={() => setCleanup(true)} className={clsx("mt-1.5 text-[12px] text-faint hover:text-gold flex items-center gap-1.5", dense ? "mx-1" : "mx-5")}>
              <Eraser size={12} /> Clean up archived chats…
            </button>
          )}
        </>
      )}
      {cleanup && <CleanupModal onClose={() => (setCleanup(false), load())} />}
    </section>
  );
}

/** The one-time catch-up: lists every archived chat not wiped yet with its size, and wipes them only after a yes. */
function CleanupModal({ onClose }: { onClose: () => void }) {
  const [plan, setPlan] = useState<WipePlanRow[] | null>(null);
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number; freed: number; failed: number } | null>(null);

  useEffect(() => {
    void api.chatsWipePlan().then(setPlan).catch((e) => setErr(errText(e)));
  }, []);

  const total = plan?.reduce((s, r) => s + r.bytes, 0) ?? 0;

  async function go() {
    if (!plan?.length) return;
    setBusy(true);
    setProgress({ done: 0, total: plan.length, freed: 0, failed: 0 });
    const un = await listen<{ done: number; total: number; freed: number; error: string }>("hangar://wipe", (e) =>
      setProgress((p) => ({ done: e.payload.done, total: e.payload.total, freed: (p?.freed ?? 0) + e.payload.freed, failed: (p?.failed ?? 0) + (e.payload.error ? 1 : 0) })),
    );
    try {
      await api.chatsWipeArchived(plan.map((r) => r.folder));
    } catch (e) {
      setErr(errText(e));
    } finally {
      un();
      setBusy(false);
      setPlan(null);
    }
  }

  const finished = progress && !busy;
  return (
    <div className="fixed inset-0 z-[60] bg-night/70 grid place-items-center" onMouseDown={busy ? undefined : onClose}>
      <div role="dialog" aria-modal className="w-[680px] max-w-[94vw] rounded-2xl bg-panel border border-line p-6" onMouseDown={(e) => e.stopPropagation()}>
        <h2 className="text-[18px] font-semibold">Clean up archived chats</h2>
        <p className="mt-2 text-[13.5px] text-dim">
          Each chat below gets what Done &amp; wipe does: Haiku writes a short note of it (kept in Past chats and as a file in Hangar's data folder, under chat-notes), its
          usage numbers are kept so the usage panel stays right, and its files go to the Recycle Bin, where you can restore them until it is emptied.
        </p>
        {!plan && !err && !progress && <p className="mt-4 text-[13.5px] text-dim">Measuring the chat archive… (a minute for a big one)</p>}
        {plan && !progress && (
          <>
            <p className="mt-4 text-[13.5px] text-moon num">
              {plan.length} chats, {gb(total)}
            </p>
            <div className="mt-2 max-h-[42vh] overflow-y-auto rounded-lg border border-line divide-y divide-line/60">
              {plan.map((r) => (
                <div key={r.folder} className="flex items-baseline gap-3 px-3 py-1.5 text-[12.5px]">
                  <span className="text-faint num shrink-0">{r.date}</span>
                  <span className="flex-1 truncate">{r.name || r.id}</span>
                  {!r.has_text && <span className="text-[11.5px] text-faint shrink-0">no text left</span>}
                  <span className="num text-dim shrink-0">{gb(r.bytes)}</span>
                </div>
              ))}
            </div>
            {!plan.length && <p className="mt-2 text-[13px] text-faint">Nothing left to clean up.</p>}
          </>
        )}
        {progress && (
          <p className="mt-4 text-[13.5px] text-moon num">
            {finished ? "Done: " : "Working: "}
            {progress.done} of {progress.total} chats, {gb(progress.freed)} to the Recycle Bin
            {progress.failed > 0 && <span className="text-warn">, {progress.failed} left as they were</span>}
            {!finished && " (Haiku takes a few seconds per chat)"}
          </p>
        )}
        {err && <p className="mt-3 text-bad text-[13px] selectable">{err}</p>}
        <div className="flex justify-end gap-2 mt-6">
          <button autoFocus onClick={onClose} disabled={busy} className="h-9 px-4 rounded-lg text-dim hover:text-moon hover:bg-raise disabled:opacity-40">
            {finished ? "Close" : "Not now"}
          </button>
          {!progress && (
            <button onClick={() => void go()} disabled={!plan?.length || busy} className="h-9 px-4 rounded-lg bg-bad text-night font-medium disabled:opacity-40">
              Wipe {plan?.length ?? ""} chats
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
