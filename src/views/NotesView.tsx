import clsx from "clsx";
import { Pin, Plus, RotateCcw, StickyNote, Trash2 } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { openMenu } from "../components/ContextMenu";
import { api, errText } from "../lib/api";
import { useStore } from "../lib/store";
import type { Note } from "../lib/types";

const COLORS = ["", "gold", "green", "blue", "purple", "red"] as const;
const COLOR_NAME: Record<string, string> = { "": "Plain", gold: "Gold", green: "Green", blue: "Blue", purple: "Purple", red: "Red" };
/** Accent per color; the card is tinted with it. */
const COLOR_VAR: Record<string, string> = {
  "": "var(--color-line)",
  gold: "var(--color-gold)",
  green: "var(--color-live)",
  blue: "#6cb6ff",
  purple: "#a99bff",
  red: "var(--color-bad)",
};

const ms = (iso: string | null | undefined) => (iso ? Date.parse(iso) || 0 : 0);

function ago(iso: string) {
  const s = Math.max(0, (Date.now() - ms(iso)) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return new Date(ms(iso)).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

/** The notepad: sticky notes for ideas that aren't tasks. Each saves itself as you type; the phone page shows the same notes. */
export function NotesView() {
  const toast = useStore((s) => s.toast);
  const [notes, setNotes] = useState<Note[] | null>(null);
  const [q, setQ] = useState("");
  const [project, setProject] = useState("");
  const [showDeleted, setShowDeleted] = useState(false);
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
      const n = await api.notesAdd({ text: "", project });
      setShowDeleted(false);
      keep(n);
      setFocusId(n.id);
    } catch (e) {
      toast(errText(e), "bad");
    }
  }

  async function change(n: Note, fields: Partial<Pick<Note, "color" | "pinned" | "project">>) {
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
  const gone = all.filter((n) => n.deleted);
  const projects = [...new Set(live.map((n) => n.project).filter(Boolean))].sort((a, b) => a.localeCompare(b));
  const needle = q.trim().toLowerCase();
  const rows = (showDeleted ? gone : live)
    .filter((n) => (!project || n.project === project) && (!needle || `${n.text} ${n.project}`.toLowerCase().includes(needle)))
    .sort((a, b) => (showDeleted ? ms(b.deleted) - ms(a.deleted) : Number(b.pinned) - Number(a.pinned) || ms(b.created) - ms(a.created)));

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[1100px] mx-auto px-10 pt-10 pb-16">
        <header className="flex items-end gap-4 mb-6">
          <div className="flex-1">
            <h1 className="text-[34px] leading-none font-semibold tracking-[-0.02em]" style={{ fontVariationSettings: '"wdth" 90' }}>
              Notes
            </h1>
            <p className="text-dim mt-2">Ideas, reminders and half-thoughts. Each note saves itself as you type, and your phone page shows the same notes.</p>
          </div>
          <input
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Search notes"
            className="h-9 w-56 px-3 rounded-lg bg-panel border border-line placeholder:text-faint focus:outline-none focus:border-gold"
          />
          <button onClick={() => void add()} className="h-9 px-3.5 rounded-lg bg-gold text-night font-medium text-[13.5px] flex items-center gap-1.5">
            <Plus size={15} /> New note
          </button>
        </header>

        {(projects.length > 0 || project) && (
          <div className="flex flex-wrap gap-1.5 mb-5">
            {["", ...new Set([...projects, ...(project ? [project] : [])])].map((p) => (
              <button
                key={p || "all"}
                onClick={() => setProject(p)}
                className={clsx(
                  "h-7 px-3 rounded-full border text-[12.5px]",
                  project === p ? "bg-raise border-faint text-moon" : "bg-panel border-line text-dim hover:text-moon",
                )}
              >
                {p || "All notes"}
                {p && <span className="num ml-1.5 text-faint">{live.filter((n) => n.project === p).length}</span>}
              </button>
            ))}
          </div>
        )}

        {notes === null ? (
          <p className="text-dim">Loading…</p>
        ) : rows.length === 0 ? (
          <div className="text-center text-dim py-16">
            <StickyNote size={28} className="mx-auto mb-3 text-faint" />
            <div className="text-moon font-medium mb-1">{showDeleted ? "Nothing deleted" : needle || project ? "No notes match" : "No notes yet"}</div>
            {showDeleted ? "Deleted notes wait here until you restore them." : !needle && !project && "Jot ideas here without making them into anything bigger. Press New note."}
          </div>
        ) : (
          <div className="grid gap-3 items-start" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(250px, 1fr))" }}>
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
  onChange: (f: Partial<Pick<Note, "color" | "pinned" | "project">>) => void;
  onDelete: () => void;
}) {
  const { note, dirty } = props;
  const [text, setText] = useState(note.text);
  const [state, setState] = useState<"" | "saving" | "saved" | "failed">("");
  const [proj, setProj] = useState(note.project);
  const ta = useRef<HTMLTextAreaElement>(null);
  const timer = useRef<number>(0);
  const chain = useRef<Promise<void>>(Promise.resolve());
  const latest = useRef(note);
  latest.current = note;
  const cb = useRef(props);
  cb.current = props;

  // Another device changed it (and nothing is typed here): show its text.
  useEffect(() => {
    if (!dirty.has(note.id)) setText(note.text);
  }, [note.text, note.id, dirty]);
  useEffect(() => setProj(note.project), [note.project]);

  useLayoutEffect(() => {
    const el = ta.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight + 2, 460)}px`;
  }, [text]);

  useEffect(() => {
    if (props.autoFocus) ta.current?.focus();
  }, [props.autoFocus]);

  const flush = useCallback(() => {
    window.clearTimeout(timer.current);
    if (!dirty.has(note.id)) return chain.current;
    const value = ta.current?.value ?? "";
    chain.current = chain.current.then(async () => {
      try {
        const r = await api.notesUpdate(note.id, { text: value, base: latest.current.updated });
        if ((ta.current?.value ?? value) === value) dirty.delete(note.id);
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
      className="rounded-xl border flex flex-col transition-colors"
      style={{
        borderColor: `color-mix(in srgb, ${COLOR_VAR[note.color] ?? COLOR_VAR[""]} 45%, var(--color-line))`,
        background: `color-mix(in srgb, ${COLOR_VAR[note.color] ?? COLOR_VAR[""]} 9%, var(--color-panel))`,
        boxShadow: note.pinned ? `inset 0 3px 0 ${note.color ? COLOR_VAR[note.color] : "var(--color-gold)"}` : undefined,
      }}
    >
      <textarea
        ref={ta}
        value={text}
        aria-label="Note"
        placeholder="Write it down. The first line is the title."
        onChange={(e) => {
          setText(e.target.value);
          dirty.add(note.id);
          setState("saving");
          window.clearTimeout(timer.current);
          timer.current = window.setTimeout(() => void flush(), 600);
        }}
        onBlur={() => void flush()}
        onKeyDown={(e) => e.key === "Escape" && e.currentTarget.blur()}
        className="w-full min-h-24 max-h-[460px] resize-none bg-transparent px-3.5 pt-3 pb-1.5 text-[13.5px] leading-relaxed focus:outline-none placeholder:text-faint"
      />
      <div className="flex items-center gap-1.5 px-2.5 pb-2">
        <button
          title={`Color: ${COLOR_NAME[note.color] ?? "Plain"}`}
          aria-label="Color"
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            openMenu(
              { preventDefault() {}, stopPropagation() {}, clientX: r.left, clientY: r.bottom + 4 },
              COLORS.map((c) => ({ label: COLOR_NAME[c], checked: note.color === c, onClick: () => props.onChange({ color: c }) })),
            );
          }}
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
          title={note.pinned ? "Unpin" : "Pin to the top"}
          onClick={() => props.onChange({ pinned: !note.pinned })}
          className={clsx("w-6 h-6 grid place-items-center rounded-md hover:bg-raise", note.pinned ? "text-gold" : "text-faint hover:text-moon")}
        >
          <Pin size={14} />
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
