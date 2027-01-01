import clsx from "clsx";
import { Flag, ListTodo, Maximize2, Pin, Plus, RotateCcw, StickyNote, Trash2 } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { openMenu } from "../components/ContextMenu";
import { api, errText } from "../lib/api";
import { handOver, taskFromNote, type TaskStart } from "../lib/noteTask";
import { useStore } from "../lib/store";
import type { Note } from "../lib/types";

const COLORS = ["", "gold", "orange", "red", "pink", "purple", "blue", "teal", "green", "gray"] as const;
const COLOR_NAME: Record<string, string> = { "": "Plain", gold: "Gold", orange: "Orange", red: "Red", pink: "Pink", purple: "Purple", blue: "Blue", teal: "Teal", green: "Green", gray: "Gray" };
type Pri = NonNullable<Note["priority"]>;
type Size = NonNullable<Note["size"]>;
const PRIS: [Pri, string][] = [["high", "High"], ["normal", "Normal"], ["low", "Low"]];
const PRI_ORDER: Record<Pri, number> = { high: 0, normal: 1, low: 2 };
const SIZES: [Size, string][] = [["s", "Small"], ["m", "Medium"], ["l", "Large"], ["w", "Wide (whole row)"]];
const priOf = (n: Note): Pri => n.priority ?? "normal";
const sizeOf = (n: Note): Size => n.size ?? "m";
type Change = Partial<Pick<Note, "color" | "pinned" | "project" | "priority" | "size">>;
/** Accent per color; the card is tinted with it. */
const COLOR_VAR: Record<string, string> = {
  "": "var(--color-line)",
  gold: "var(--color-gold)",
  green: "var(--color-live)",
  orange: "#ff9f5a",
  red: "var(--color-bad)",
  pink: "#ff8fd0",
  purple: "#a99bff",
  blue: "#6cb6ff",
  teal: "#4fd6c8",
  gray: "#8e93b4",
};

const ms = (iso: string | null | undefined) => (iso ? Date.parse(iso) || 0 : 0);

function ago(iso: string) {
  const s = Math.max(0, (Date.now() - ms(iso)) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return new Date(ms(iso)).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

/** The notepad: sticky notes for ideas that aren't tasks. Each saves itself as you type; the phone page shows the same notes.
 * `embedded`: shown in a side pane of Chats (split view), so no page title and tighter spacing.
 * `inTasks`: the Notes tab of the Tasks page, which has the title and takes a note made into a task. */
export function NotesView({ embedded = false, inTasks, onCount }: { embedded?: boolean; inTasks?: (t: TaskStart) => void; onCount?: (n: number) => void }) {
  const toast = useStore((s) => s.toast);
  const [notes, setNotes] = useState<Note[] | null>(null);
  const [q, setQ] = useState("");
  const [project, setProject] = useState("");
  const [showDeleted, setShowDeleted] = useState(false);
  const [pri, setPri] = useState<Pri | "">("");
  const [focusId, setFocusId] = useState<string | null>(null);
  // Notes with typing not yet saved keep this page's copy when the list reloads.
  const dirty = useRef(new Set<string>());

  const load = useCallback(async () => {
    try {
      const fresh = await api.notesList();
      setNotes((old) => fresh.map((n) => (dirty.current.has(n.id) ? (old?.find((o) => o.id === n.id) ?? n) : n)));
    } catch (e) {
      toast(errText(e), "bad");
    }
  }, [toast]);

  useEffect(() => {
    void load();
    // Picks up notes written on the phone.
    const t = setInterval(() => !document.hidden && void load(), 4000);
    return () => clearInterval(t);
  }, [load]);

  const keep = (n: Note) => setNotes((old) => (old ?? []).map((o) => (o.id === n.id ? n : o)).concat(old?.some((o) => o.id === n.id) ? [] : [n]));

  async function add() {
    try {
      const n = await api.notesAdd({ text: "", project, priority: pri || "normal" });
      setShowDeleted(false);
      keep(n);
      setFocusId(n.id);
    } catch (e) {
      toast(errText(e), "bad");
    }
  }

  async function change(n: Note, fields: Change) {
    try {
      keep((await api.notesUpdate(n.id, { ...fields, base: n.updated })).note);
    } catch (e) {
      toast(errText(e), "bad");
    }
  }

  async function setDeleted(n: Note, deleted: boolean) {
    try {
      keep(await api.notesDelete(n.id, deleted));
      toast(deleted ? "Note deleted. Restore it from Deleted notes." : "Note restored");
    } catch (e) {
      toast(errText(e), "bad");
    }
  }

  const all = notes ?? [];
  const live = all.filter((n) => !n.deleted);
  useEffect(() => {
    if (notes) onCount?.(live.length);
  }, [notes, live.length, onCount]);
  function makeTask(n: Note) {
    const t = taskFromNote(n);
    if (!t.title) return toast("Write something in the note first.");
    if (inTasks) return inTasks(t);
    handOver(t);
    useStore.getState().set({ view: { type: "tasks" } });
  }
  const gone = all.filter((n) => n.deleted);
  const projects = [...new Set(live.map((n) => n.project).filter(Boolean))].sort((a, b) => a.localeCompare(b));
  const needle = q.trim().toLowerCase();
  const rows = (showDeleted ? gone : live)
    .filter((n) => (!project || n.project === project) && (!pri || showDeleted || priOf(n) === pri) && (!needle || `${n.text} ${n.project}`.toLowerCase().includes(needle)))
    .sort((a, b) =>
      showDeleted ? ms(b.deleted) - ms(a.deleted) : Number(b.pinned) - Number(a.pinned) || PRI_ORDER[priOf(a)] - PRI_ORDER[priOf(b)] || ms(b.created) - ms(a.created),
    );
  const priCount = (p: Pri) => live.filter((n) => priOf(n) === p).length;
  const chip = (on: boolean) => clsx("h-7 px-3 rounded-full border text-[12.5px] disabled:opacity-40", on ? "bg-raise border-faint text-moon" : "bg-panel border-line text-dim hover:text-moon");

  return (
    <div className={clsx(!inTasks && "h-full overflow-y-auto", embedded && "absolute inset-0")}>
      <div className={inTasks ? "" : embedded ? "px-4 pt-3 pb-10" : "max-w-[1100px] mx-auto px-10 pt-10 pb-16"}>
        <header className={clsx("flex items-end gap-4", embedded ? "mb-3" : inTasks ? "mb-4" : "mb-6")}>
          <div className="flex-1">
            {!embedded && !inTasks && (
              <>
                <h1 className="text-[34px] leading-none font-semibold tracking-[-0.02em]" style={{ fontVariationSettings: '"wdth" 90' }}>
                  Notes
                </h1>
                <p className="text-dim mt-2">Ideas, reminders and half-thoughts. Each note saves itself as you type, and your phone page shows the same notes.</p>
              </>
            )}
          </div>
          <input
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Search notes"
            className={clsx("h-9 px-3 rounded-lg bg-panel border border-line placeholder:text-faint focus:outline-none focus:border-gold", embedded ? "min-w-0 flex-[2]" : "w-56")}
          />
          <button onClick={() => void add()} className="h-9 px-3.5 rounded-lg bg-gold text-night font-medium text-[13.5px] flex items-center gap-1.5">
            <Plus size={15} /> New note
          </button>
        </header>

        <div className={clsx("flex flex-wrap items-center gap-1.5", embedded ? "mb-3" : "mb-5")}>
          <button onClick={() => setPri("")} className={chip(!pri)}>
            All
          </button>
          {PRIS.map(([p, name]) => (
            <button key={p} disabled={!priCount(p) && pri !== p} onClick={() => setPri(p)} className={clsx(chip(pri === p), p === "high" && pri === p && "!border-bad !text-bad")}>
              {name}
              <span className="num ml-1.5 text-faint">{priCount(p)}</span>
            </button>
          ))}
          {(projects.length > 0 || project) && <span className="w-px self-stretch bg-line mx-1" />}
          {(projects.length > 0 || project) &&
            ["", ...new Set([...projects, ...(project ? [project] : [])])].map((p) => (
              <button key={p || "all"} onClick={() => setProject(p)} className={chip(project === p)}>
                {p || "All projects"}
                {p && <span className="num ml-1.5 text-faint">{live.filter((n) => n.project === p).length}</span>}
              </button>
            ))}
        </div>

        {notes === null ? (
          <p className="text-dim">Loading…</p>
        ) : rows.length === 0 ? (
          <div className="text-center text-dim py-16">
            <StickyNote size={28} className="mx-auto mb-3 text-faint" />
            <div className="text-moon font-medium mb-1">{showDeleted ? "Nothing deleted" : needle || project || pri ? "No notes match" : "No notes yet"}</div>
            {showDeleted ? "Deleted notes wait here until you restore them." : !needle && !project && !pri && "Jot ideas here without making them into anything bigger. Press New note."}
          </div>
        ) : (
          <div className="notes-grid grid gap-3 items-start" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(250px, 1fr))", gridAutoFlow: "row dense" }}>
            {rows.map((n) =>
              n.deleted ? (
                <DeletedCard key={n.id} note={n} onRestore={() => void setDeleted(n, false)} />
              ) : (
                <NoteCard
                  key={n.id}
                  note={n}
                  projects={projects}
                  autoFocus={focusId === n.id}
                  dirty={dirty.current}
                  onSaved={(saved, conflict) => {
                    keep(saved);
                    if (conflict) {
                      toast("This note changed on your phone. Your version is kept as a new note.");
                      void load();
                    }
                  }}
                  onError={(e) => toast(errText(e), "bad")}
                  onChange={(f) => void change(n, f)}
                  onDelete={() => void setDeleted(n, true)}
                  onTask={(text) => makeTask({ ...n, text })}
                />
              ),
            )}
          </div>
        )}

        {(gone.length > 0 || showDeleted) && (
          <button onClick={() => setShowDeleted(!showDeleted)} className="mt-6 h-8 px-3 rounded-lg text-dim hover:text-moon hover:bg-raise text-[13px]">
            {showDeleted ? "Back to notes" : `Deleted notes (${gone.length})`}
          </button>
        )}
      </div>
    </div>
  );
}

function DeletedCard({ note, onRestore }: { note: Note; onRestore: () => void }) {
  return (
    <div className="rounded-xl border border-line bg-panel/60 p-3">
      <div className="text-[13px] text-dim whitespace-pre-wrap break-words line-clamp-6">{note.text || "Empty note"}</div>
      <div className="flex items-center mt-2 text-[12px] text-faint">
        <span className="flex-1">Deleted {ago(note.deleted ?? "")}</span>
        <button onClick={onRestore} className="h-7 px-2.5 rounded-md bg-raise text-moon hover:bg-line flex items-center gap-1.5">
          <RotateCcw size={13} /> Restore
        </button>
      </div>
    </div>
  );
}

function NoteCard(props: {
  note: Note;
  projects: string[];
  autoFocus: boolean;
  dirty: Set<string>;
  onSaved: (n: Note, conflict: boolean) => void;
  onError: (e: unknown) => void;
  onChange: (f: Change) => void;
  onDelete: () => void;
  onTask: (text: string) => void;
}) {
  const { note, dirty } = props;
  const [text, setText] = useState(note.text);
  const [state, setState] = useState<"" | "saving" | "saved" | "failed">("");
  const [proj, setProj] = useState(note.project);
  const ta = useRef<HTMLTextAreaElement>(null);
  // The box itself is gone by the time the last save runs as the page closes.
  const typed = useRef(note.text);
  const timer = useRef<number>(0);
  const chain = useRef<Promise<void>>(Promise.resolve());
  const latest = useRef(note);
  latest.current = note;
  const cb = useRef(props);
  cb.current = props;

  // Another device changed it (and nothing is typed here): show its text.
  useEffect(() => {
    if (!dirty.has(note.id)) {
      typed.current = note.text;
      setText(note.text);
    }
  }, [note.text, note.id, dirty]);
  useEffect(() => setProj(note.project), [note.project]);

  const size = sizeOf(note);
  const pri = priOf(note);
  const maxH = size === "s" ? 150 : size === "m" ? 460 : 720;
  useLayoutEffect(() => {
    const el = ta.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight + 2, maxH)}px`;
  }, [text, maxH]);
  const menuAt = (e: React.MouseEvent<HTMLElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    return { preventDefault() {}, stopPropagation() {}, clientX: r.left, clientY: r.bottom + 4 };
  };

  useEffect(() => {
    if (props.autoFocus) ta.current?.focus();
  }, [props.autoFocus]);

  const flush = useCallback(() => {
    window.clearTimeout(timer.current);
    if (!dirty.has(note.id)) return chain.current;
    const value = typed.current;
    chain.current = chain.current.then(async () => {
      try {
        const r = await api.notesUpdate(note.id, { text: value, base: latest.current.updated });
        if (typed.current === value) dirty.delete(note.id);
        setState(dirty.has(note.id) ? "saving" : "saved");
        cb.current.onSaved(r.note, !!r.conflict);
      } catch (e) {
        setState("failed");
        cb.current.onError(e);
      }
    });
    return chain.current;
  }, [note.id, dirty]);

  // Save on the way out (another page, Hangar closing).
  const flushRef = useRef(flush);
  flushRef.current = flush;
  useEffect(() => () => void flushRef.current(), []);

  return (
    <div
      className={clsx("rounded-xl border flex flex-col transition-colors", size === "l" && "note-l", size === "w" && "col-span-full")}
      style={{
        borderColor: `color-mix(in srgb, ${COLOR_VAR[note.color] ?? COLOR_VAR[""]} 45%, var(--color-line))`,
        background: `color-mix(in srgb, ${COLOR_VAR[note.color] ?? COLOR_VAR[""]} 9%, var(--color-panel))`,
        boxShadow:
          [pri === "high" && "inset 3px 0 0 var(--color-bad)", note.pinned && `inset 0 3px 0 ${note.color ? COLOR_VAR[note.color] : "var(--color-gold)"}`].filter(Boolean).join(", ") ||
          undefined,
      }}
    >
      <textarea
        ref={ta}
        value={text}
        aria-label="Note"
        placeholder="Write it down. The first line is the title."
        onChange={(e) => {
          typed.current = e.target.value;
          setText(e.target.value);
          dirty.add(note.id);
          setState("saving");
          window.clearTimeout(timer.current);
          timer.current = window.setTimeout(() => void flush(), 600);
        }}
        onBlur={() => void flush()}
        onKeyDown={(e) => e.key === "Escape" && e.currentTarget.blur()}
        style={{ maxHeight: maxH }}
        className={clsx(
          "w-full resize-none bg-transparent px-3.5 pt-3 pb-1.5 text-[13.5px] leading-relaxed focus:outline-none placeholder:text-faint",
          size === "s" ? "min-h-14" : size === "m" ? "min-h-24" : size === "l" ? "min-h-48" : "min-h-36",
          pri === "low" && "text-dim",
        )}
      />
      <div className="flex items-center gap-1.5 px-2.5 pb-2">
        <button
          title={`Color: ${COLOR_NAME[note.color] ?? "Plain"}`}
          aria-label="Color"
          onClick={(e) =>
            openMenu(
              menuAt(e),
              COLORS.map((c) => ({ label: COLOR_NAME[c], swatch: c ? COLOR_VAR[c] : "var(--color-raise)", checked: note.color === c, onClick: () => props.onChange({ color: c }) })),
            )
          }
          className="w-4 h-4 rounded-full shrink-0 border-2 hover:outline-2 hover:outline-faint hover:outline-offset-1"
          style={{ background: note.color ? COLOR_VAR[note.color] : "var(--color-raise)", borderColor: note.color ? "transparent" : "var(--color-faint)" }}
        />
        <input
          value={proj}
          list="note-projects"
          placeholder="Project"
          aria-label="Project"
          onChange={(e) => setProj(e.target.value)}
          onBlur={() => proj.trim() !== note.project && props.onChange({ project: proj.trim() })}
          onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
          className="flex-1 min-w-0 h-6 px-1.5 rounded-md bg-transparent border border-transparent text-[12px] text-dim hover:border-line focus:border-line focus:text-moon focus:outline-none placeholder:text-faint"
        />
        <datalist id="note-projects">
          {props.projects.map((p) => (
            <option key={p} value={p} />
          ))}
        </datalist>
        <span className="text-[11.5px] text-faint" title={`Edited ${new Date(ms(note.updated)).toLocaleString()}`}>
          {state === "saving" ? "Saving…" : state === "saved" ? "Saved" : state === "failed" ? "Not saved" : ""}
        </span>
        <button
          title={`Priority: ${pri}. Click to change.`}
          onClick={(e) => openMenu(menuAt(e), PRIS.map(([p, name]) => ({ label: name, checked: pri === p, onClick: () => props.onChange({ priority: p }) })))}
          className={clsx(
            "h-6 px-1.5 rounded-md flex items-center gap-1 text-[11.5px] font-semibold",
            pri === "high" ? "text-bad bg-bad/15" : "text-faint hover:text-moon hover:bg-raise",
          )}
        >
          <Flag size={12} />
          {pri === "high" ? "High" : pri === "low" ? "Low" : ""}
        </button>
        <button
          title="Card size"
          onClick={(e) => openMenu(menuAt(e), SIZES.map(([s, name]) => ({ label: name, checked: size === s, onClick: () => props.onChange({ size: s }) })))}
          className="w-6 h-6 grid place-items-center rounded-md text-faint hover:text-moon hover:bg-raise"
        >
          <Maximize2 size={13} />
        </button>
        <button
          title={note.pinned ? "Unpin" : "Pin to the top"}
          onClick={() => props.onChange({ pinned: !note.pinned })}
          className={clsx("w-6 h-6 grid place-items-center rounded-md hover:bg-raise", note.pinned ? "text-gold" : "text-faint hover:text-moon")}
        >
          <Pin size={14} />
        </button>
        <button
          title="Make it a task"
          aria-label="Make it a task"
          onClick={async () => {
            const now = typed.current;
            await flush();
            props.onTask(now);
          }}
          className="w-6 h-6 grid place-items-center rounded-md text-faint hover:text-moon hover:bg-raise"
        >
          <ListTodo size={14} />
        </button>
        <button
          title="Delete (you can restore it)"
          onClick={async () => {
            await flush();
            props.onDelete();
          }}
          className="w-6 h-6 grid place-items-center rounded-md text-faint hover:text-bad hover:bg-raise"
        >
          <Trash2 size={14} />
        </button>
      </div>
    </div>
  );
}
