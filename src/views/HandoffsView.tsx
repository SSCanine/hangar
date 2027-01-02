// Handoffs: notes that let a new chat go on with older work. Read one, pick a project folder, and
// New chat opens filled in for you to check and send.
import clsx from "clsx";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { Check, FileText, FolderOpen, FolderPlus, MessageSquarePlus, RefreshCw, ScrollText, Search, Trash2, Undo2, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import ReactMarkdown, { type Options } from "react-markdown";
import { useShallow } from "zustand/react/shallow";
import { api, errText, inTauri } from "../lib/api";
import { draftOf, putDraft } from "../lib/drafts";
import { handoffPrompt, visible, type HandoffNote } from "../lib/handoffs";
import { handoffs, type Loaded } from "../lib/handoffsApi";
import { mdShared } from "../lib/markdown";
import { startIn } from "../lib/newChatStart";
import { useStore } from "../lib/store";

const btn = "px-3 h-8 rounded-lg text-[13px] hover:bg-raise border border-line inline-flex gap-1.5 items-center justify-center shrink-0 disabled:opacity-40";
const primary = "inline-flex items-center justify-center gap-1.5 rounded-lg bg-gold text-night px-3 h-8 text-[13px] font-semibold shrink-0 disabled:opacity-40";
const tail = (p: string) => p.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || p;

// A note is text from a file: links open in the browser, pictures are named instead of loaded
// (loading one tells its server you read this), and no hand-off cards are drawn from it.
const noteMd: Options = {
  remarkPlugins: mdShared.remarkPlugins,
  components: { a: mdShared.components?.a, img: ({ alt }) => <span className="text-faint">[picture{alt ? `: ${alt}` : ""}]</span> },
};

export function HandoffsView() {
  const toast = useStore((s) => s.toast);
  const chatFolders = useStore(useShallow((s) => [...new Set(s.claudeChats.map((c) => c.cwd).filter(Boolean))].slice(0, 20)));
  const [data, setData] = useState<Loaded | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [q, setQ] = useState("");
  const [showDone, setShowDone] = useState(false);
  const [open, setOpen] = useState<HandoffNote | null>(null);
  const [text, setText] = useState<string | null>(null);
  const [project, setProject] = useState("");
  const asked = useRef("");

  async function load() {
    try {
      setData(await handoffs.load());
      setError("");
    } catch (e) {
      setError(errText(e));
    }
  }
  useEffect(() => void load(), []);

  async function act(f: () => Promise<unknown>, said?: string) {
    setBusy(true);
    try {
      await f();
      if (said) toast(said, "ok");
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      await load();
      setBusy(false);
    }
  }

  const src = data?.sources;
  const setSources = (folders: string[], closing: boolean) => act(async () => {
    await handoffs.setSources(folders, closing);
    close();
  });
  async function addFolder() {
    const dir = inTauri ? await pickFolder({ directory: true, title: "A folder with handoff notes" }).catch(() => null) : "D:\\Notes\\handoffs";
    if (typeof dir === "string" && src) void setSources([...src.folders, dir], src.closing);
  }

  function close() {
    asked.current = "";
    setOpen(null);
    setText(null);
  }
  async function show(n: HandoffNote) {
    asked.current = n.path;
    setOpen(n);
    setText(null);
    setProject(n.project);
    try {
      const t = await handoffs.read(n.path);
      if (asked.current === n.path) setText(visible(t));
    } catch (e) {
      if (asked.current !== n.path) return;
      close();
      toast(errText(e), "bad");
      void load();
    }
  }

  function startChat(n: HandoffNote, note: string) {
    const fill = (before: string) => {
      putDraft("new-chat", { text: before + handoffPrompt(n, note) });
      if (!draftOf("new-chat:name")?.text) putDraft("new-chat:name", { text: visible(n.title).slice(0, 48).trim() });
      startIn(project.trim());
      useStore.getState().go({ type: "chats" });
    };
    const before = draftOf("new-chat")?.text.trim();
    if (!before) return fill("");
    useStore.getState().set({
      confirm: {
        title: "New chat already has a message you haven't sent",
        body: "The handoff is added below it, and nothing is sent. You can edit both there.",
        action: "Add it below",
        onYes: () => fill(`${before}\n\n`),
      },
    });
  }

  function remove(n: HandoffNote) {
    useStore.getState().set({
      confirm: {
        title: "Move this note to the Recycle Bin?",
        body: n.path,
        action: "Move to Recycle Bin",
        danger: true,
        onYes: () => void act(async () => {
          await handoffs.remove(n.path);
          close();
        }, "Note moved to the Recycle Bin."),
      },
    });
  }

  const shown = useMemo(() => {
    const words = q.toLowerCase().split(/\s+/).filter(Boolean);
    return (data?.notes ?? []).filter((n) => n.done === showDone && words.every((w) => `${n.title} ${n.about} ${n.path}`.toLowerCase().includes(w)));
  }, [data, q, showDone]);
  const counts = useMemo(() => {
    const done = (data?.notes ?? []).filter((n) => n.done).length;
    return { done, open: (data?.notes.length ?? 0) - done };
  }, [data]);
  const any = !!src && (src.folders.length > 0 || src.closing);

  return (
    <div className="absolute inset-0 overflow-auto px-5 py-6 lg:px-8">
      <div className="max-w-6xl mx-auto text-[13.5px]">
        <header className="flex items-center gap-3 flex-wrap mb-2">
          <ScrollText size={22} className="text-gold" />
          <h1 className="text-2xl font-semibold flex-1">Handoffs</h1>
          {any && <button className={btn} disabled={busy} onClick={() => void load()}><RefreshCw size={13} /> Refresh</button>}
        </header>
        <p className="text-dim max-w-3xl mb-4">
          Notes that let a new chat go on with older work. Ask a chat to “write a handoff note” in one of your folders before you close it. Later, open the note here and start a new chat from it.
        </p>
        {error && <p role="alert" className="text-bad mb-4">{error}</p>}

        {src && (
          <section aria-label="Where to look" className="mb-5 p-4 rounded-2xl border border-line bg-panel space-y-2.5">
            <h2 className="font-semibold">Where to look</h2>
            {!any && <p className="text-dim">Nowhere yet. Pick a folder with Markdown notes (.md), and Hangar lists the ones right in it. It looks in no other folder.</p>}
            {src.folders.map((f) => (
              <div key={f} className="flex items-center gap-2">
                <FolderOpen size={14} className="text-gold shrink-0" />
                <span className="font-mono text-[12.5px] truncate" title={f}>{f}</span>
                {data.missing.includes(f) && <span className="text-warn text-xs shrink-0">can't be read now</span>}
                <button aria-label={`Stop looking in ${f}`} title="Stop looking here. The notes stay." disabled={busy} className="size-7 grid place-items-center rounded-md text-faint hover:text-moon hover:bg-raise shrink-0"
                  onClick={() => void setSources(src.folders.filter((x) => x !== f), src.closing)}><X size={13} /></button>
              </div>
            ))}
            <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
              <button className={any ? btn : primary} disabled={busy} onClick={() => void addFolder()}><FolderPlus size={14} /> Add a folder</button>
              <label className="flex items-center gap-2 text-dim">
                <input type="checkbox" className="accent-gold" checked={src.closing} disabled={busy} onChange={(e) => void setSources(src.folders, e.target.checked)} />
                Also the short notes Hangar writes when you finish a chat with Done &amp; wipe
              </label>
            </div>
          </section>
        )}

        {any && (
          <div className="grid gap-5 lg:grid-cols-[minmax(0,340px)_minmax(0,1fr)]">
            <section aria-label="Notes" className="min-w-0">
              <div className="flex gap-1 mb-2" role="group" aria-label="Which notes">
                {[false, true].map((d) => (
                  <button key={String(d)} aria-pressed={showDone === d} onClick={() => setShowDone(d)} className={clsx("h-8 px-3 rounded-lg text-[13px]", showDone === d ? "bg-raise text-moon" : "text-dim hover:text-moon")}>
                    {d ? "Done" : "To continue"} <span className="num text-faint">{d ? counts.done : counts.open}</span>
                  </button>
                ))}
              </div>
              <label className="flex items-center gap-2 h-9 px-2.5 mb-2 rounded-lg bg-night border border-line focus-within:border-gold">
                <Search size={14} className="text-faint" />
                <input aria-label="Search notes" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search notes" className="flex-1 min-w-0 bg-transparent focus:outline-none" />
              </label>
              <div className="space-y-1">
                {shown.map((n) => (
                  <button key={n.path} aria-current={open?.path === n.path} onClick={() => void show(n)} className={clsx("w-full text-left p-2.5 rounded-xl", open?.path === n.path ? "bg-raise ring-1 ring-inset ring-gold" : "hover:bg-raise/50")}>
                    <span className="block font-medium truncate">{visible(n.title)}</span>
                    {n.about && <span className="block text-dim text-xs truncate">{visible(n.about)}</span>}
                    <span className="block text-faint text-[11.5px] truncate">{new Date(n.modified).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })} · {n.folder ? tail(n.folder) : "Finished chat"}</span>
                  </button>
                ))}
                {!shown.length && <p className="text-dim py-3">{q.trim() ? "No note matches." : showDone ? "Nothing marked done yet." : "No notes here yet."}</p>}
                {data.more && <p className="text-faint text-xs pt-2">There are more notes than Hangar lists. The newest are shown.</p>}
              </div>
            </section>

            <section aria-label="The note" className="min-w-0">
              {!open ? <p className="text-dim p-4">Pick a note to read it.</p> : (
                <div className="p-5 rounded-2xl border border-line bg-panel">
                  <div className="flex flex-wrap items-center gap-2 mb-3">
                    <span className="flex-1 min-w-40 truncate font-mono text-[12px] text-faint" title={open.path}>{open.path}</span>
                    <button className={btn} onClick={() => void api.revealPath(open.path).catch((e) => toast(errText(e), "bad"))}><FileText size={13} /> Show file</button>
                    <button className={btn} disabled={busy} title={open.done ? "Move it back out of the done folder" : "Move it to a “done” folder next to it"}
                      onClick={() => void act(async () => {
                        await handoffs.done(open.path, !open.done);
                        close();
                      }, open.done ? "Note put back." : "Note marked done.")}>
                      {open.done ? <><Undo2 size={13} /> Not done</> : <><Check size={13} /> Mark done</>}
                    </button>
                    <button className={clsx(btn, "hover:text-bad")} disabled={busy} onClick={() => remove(open)}><Trash2 size={13} /> Delete</button>
                  </div>
                  <div className="mb-4 p-3 rounded-xl bg-night/60 border border-line">
                    <div className="flex flex-wrap items-center gap-2">
                      <label className="flex items-center gap-2 h-8 pl-2.5 pr-1 rounded-lg bg-night border border-line focus-within:border-gold flex-1 min-w-56">
                        <span className="text-faint shrink-0">Project folder</span>
                        <input list="handoff-projects" value={project} onChange={(e) => setProject(e.target.value)} placeholder="Where the new chat works" className="flex-1 min-w-0 bg-transparent font-mono text-[12.5px] focus:outline-none" />
                      </label>
                      <datalist id="handoff-projects">{chatFolders.map((f) => <option key={f} value={f} />)}</datalist>
                      <button className={btn} aria-label="Pick the project folder" title="Pick a folder"
                        onClick={() => void pickFolder({ directory: true, defaultPath: project || undefined }).then((d) => typeof d === "string" && setProject(d), () => {})}><FolderOpen size={14} /></button>
                      <button className={primary} disabled={text === null || !project.trim()} onClick={() => text !== null && startChat(open, text)}><MessageSquarePlus size={14} /> Start a new chat</button>
                    </div>
                    <p className="mt-1.5 text-faint text-xs">Opens New chat with this note filled in. Nothing is sent until you press Start chat there.</p>
                  </div>
                  {text === null ? <p className="text-dim">Loading…</p> : (
                    <div className="md selectable text-[14px] leading-relaxed [overflow-wrap:anywhere]"><ReactMarkdown {...noteMd}>{text}</ReactMarkdown></div>
                  )}
                </div>
              )}
            </section>
          </div>
        )}
      </div>
    </div>
  );
}
