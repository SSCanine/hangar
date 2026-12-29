import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Archive, FolderOpen, X } from "lucide-react";
import { errText } from "../lib/api";
import type { ChatSession } from "../lib/types";

type Review = {
  path: string; top: string[]; files: number; bytes: number; fingerprint: string;
  terminals: boolean; blocked: string; notes: string; haiku: boolean; recovery: string;
};

export function CodexClose({ chat, cancel, finished, check, lastReply }: {
  chat: ChatSession; cancel: () => void; finished: (message: string) => void; check: () => string; lastReply: () => Promise<string>;
}) {
  const modal = useRef<HTMLDialogElement>(null);
  const [plan, setPlan] = useState<Review>();
  const [typed, setTyped] = useState(false);
  const [note, setNote] = useState("");
  const [recycle, setRecycle] = useState(false);
  const [terminals, setTerminals] = useState(false);
  const [error, setError] = useState("");
  const [drafting, setDrafting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [attempt, retry] = useState(0);
  useEffect(() => {
    const d = modal.current!;
    d.showModal();
    return () => d.close();
  }, []);
  useEffect(() => {
    let alive = true;
    setPlan(undefined);
    setRecycle(false);
    setTerminals(false);
    setError("");
    void invoke<Review>("codex_close_plan", { id: chat.id })
      .then((result) => { if (alive) { setPlan(result); if (!result.haiku) setTyped(true); } })
      .catch((e) => { if (alive) setError(errText(e)); });
    return () => { alive = false; };
  }, [chat.id, attempt]);

  const listOnly = plan?.recovery === "missing";

  async function draft() {
     setDrafting(true);
     try {
       const text = (await lastReply()).trim();
       if (!text) throw new Error("No assistant reply found. Type a handoff instead.");
       setNote(text.length > 3000 ? text.slice(0, 2980) + "... [shortened]" : text);
     } catch (e) {
       setError(errText(e));
     } finally {
       setDrafting(false);
     }
   }

   async function apply() {
    if (!plan || busy || error) return;
    const problem = check();
    if (problem) return setError(problem);
    setBusy(true);
    try {
      await invoke<string>("codex_close_apply", {
        id: chat.id, approval: { fingerprint: plan.fingerprint, note, typed, recycle, terminals },
      });
      finished(listOnly ? "Removed from the list. Your note is in Past chats." : "Closed. Note saved in Past chats." + (recycle ? " Build sent to the Recycle Bin." : " Build files kept."));
    } catch (e) {
      setBusy(false);
      setError(errText(e));
    }
  }

  return <dialog ref={modal} aria-labelledby="codex-close-title"
    onCancel={(e) => { e.preventDefault(); if (!busy) cancel(); }}
    className="m-auto w-[520px] max-w-[94vw] max-h-[88vh] overflow-auto rounded-2xl bg-panel text-moon border border-line shadow-2xl backdrop:bg-black/65 p-0">
    <div className="p-5 space-y-4 text-sm bg-panel">
      <header className="flex items-center gap-3">
        <Archive size={20} className="text-accent" />
        <h2 className="font-semibold text-lg flex-1" id="codex-close-title">Close &amp; wipe</h2>
        <button aria-label="Cancel" disabled={busy} onClick={cancel} className="p-1 text-dim hover:text-moon"><X size={18} /></button>
      </header>
      <div>
        <div className="font-semibold break-words">{chat.name || chat.id}</div>
        <p className="text-dim mt-1">{listOnly
          ? "The Codex transcript is gone. Your note stays in Past chats. This will only remove the chat from the list. All remaining files stay."
          : plan?.recovery === "finish"
            ? "Your note is saved. Only the remaining chat copy, if present, will go to the Recycle Bin. Project files stay."
            : plan?.recovery === "saved"
              ? "Your note is saved. Both transcripts will go to the Recycle Bin. Links to them will stop working. Project files stay."
              : "First we save a local note in Past chats. Then the chat copy and its Codex transcript go to the Recycle Bin. Project files stay. A newer chat that links to this transcript will lose that link."}</p>
      </div>
      {!plan && !error && <p role="status">Checking this chat and its build folder...</p>}
      {plan && !listOnly && <>
        {!plan.recovery && <div>
          {plan.haiku ? <label className="flex gap-2 mb-2">
            <input type="checkbox" checked={typed} disabled={busy || drafting} onChange={e => { setTyped(e.target.checked); setError(""); }} />
            Write the note myself
          </label> : <p className="mb-2 text-dim">Claude Code is unavailable. Write your own note to continue.</p>}
          {!typed && <p className="mb-2 text-dim">Haiku will read the conversation through Claude Code and write the note. Long chats are shortened. If Claude is not signed in, choose to write the note yourself.</p>}
          <div className="flex items-center justify-between gap-2 mb-1">
             <label htmlFor="handoff">{typed ? "Your note" : "Add a line (optional)"}</label>
             {typed && <button className="underline disabled:opacity-40" disabled={busy || drafting || !!note} onClick={() => void draft()}>
               {drafting ? "Reading..." : "Use last reply"}
             </button>}
           </div>
          <textarea id="handoff" value={note} maxLength={3000} disabled={busy || drafting} onChange={e => setNote(e.target.value)}
            className="block mt-2 w-full min-h-20 px-3 py-2 bg-black/20 rounded-lg border border-line"
            placeholder="What finished, where it lives and what is still open. Leave out private details." />
          <small className="block text-dim break-all">Review for private details before saving to {plan.notes} and Past chats.</small>
        </div>}
        <section className="p-3 rounded-xl border border-line space-y-2">
          <div className="flex items-center gap-2 font-medium"><FolderOpen size={16} /> Disposable builds</div>
          {plan.blocked ? <p className="text-amber-400">{plan.blocked}</p> : plan.files > 0 ?
            <label className="flex gap-2 items-start cursor-pointer">
              <input type="checkbox" className="mt-1" checked={recycle} disabled={busy} onChange={e => setRecycle(e.target.checked)} />
              <span>Send this entire folder to the Recycle Bin
                <strong className="block">{plan.files.toLocaleString()} files &middot; {plan.bytes.toLocaleString()} bytes</strong>
                <span className="block break-all text-dim">{plan.path}</span>
                <span className="block break-all text-dim">{plan.top.join(", ")}</span>
              </span>
            </label> :
            <p className="text-dim">No dedicated build files found for this chat. Shared and older build folders stay untouched.</p>}
          {recycle && <p className="text-amber-400">Confirm no build is using this folder. Space stays occupied until the bin is emptied.</p>}
        </section>
        {plan.terminals && <label className="flex gap-2 items-start">
          <input type="checkbox" checked={terminals} disabled={busy} onChange={e => setTerminals(e.target.checked)} className="mt-1" />
          <span>Stop background terminals managed by this Codex thread. This may interrupt a server or build.</span>
        </label>}
        <p className="text-dim">Shared services and detached programs are left running.</p>
      </>}
      {error && <div role="alert" className="text-amber-400 break-words">{error} <button className="underline" onClick={() => retry(n => n + 1)}>Review again</button></div>}
      <div className="flex items-center justify-end gap-3">
        <button disabled={busy} onClick={cancel} className="px-3 py-2 rounded-lg hover:bg-raise">Cancel</button>
        <button disabled={busy || drafting || !plan || !!error || (!plan.recovery && typed && !note.trim())} onClick={() => void apply()}
          className="px-4 py-2 rounded-lg bg-moon text-black font-semibold disabled:opacity-50">
          {busy ? "Closing…" : listOnly ? "Take off the list" : plan?.recovery ? "Finish closing" : "Save note, close & wipe"}
        </button>
      </div>
    </div>
  </dialog>;
}
