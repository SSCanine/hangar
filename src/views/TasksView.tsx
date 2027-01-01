import clsx from "clsx";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { Bot, Check, ChevronDown, ChevronRight, Flag, FolderOpen, ListTodo, MessageSquarePlus, Pencil, Play, Plus, RotateCcw, StickyNote, User, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errText, inTauri, type ChatMode } from "../lib/api";
import { refreshTasks } from "../lib/actions";
import { takeOver, type TaskStart } from "../lib/noteTask";
import { useStore } from "../lib/store";
import { NotesView } from "./NotesView";
import { TASK_TABS, isFolder, projectLabel, runChatName, tabCounts, tabTasks, taskChatPrompt, workThroughPrompt, type Task, type TaskFields, type TaskPriority, type TaskTab, type TaskWho } from "../lib/tasks";

const PRIS: [TaskPriority, string][] = [["high", "High"], ["normal", "Normal"], ["low", "Low"]];
const WHOS: [TaskWho, string][] = [["me", "Me"], ["claude", "Claude"]];
const MODE_NAME: Record<ChatMode, string> = { default: "Ask me", acceptEdits: "Allow edits", bypassPermissions: "Never ask" };

const ms = (iso: string) => Date.parse(iso) || 0;
function ago(iso: string) {
  const s = Math.max(0, (Date.now() - ms(iso)) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return new Date(ms(iso)).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

const input = "h-9 px-3 rounded-lg bg-night border border-line placeholder:text-faint focus:outline-none focus:border-gold text-[13.5px]";
const chip = (on: boolean) => clsx("h-7 px-3 rounded-full border text-[12.5px]", on ? "bg-raise border-faint text-moon" : "bg-panel border-line text-dim hover:text-moon");
const small = "h-7 px-2.5 rounded-md text-[12.5px] flex items-center gap-1.5";

/** Two or three choices side by side (who, priority). */
function Segmented<T extends string>({ value, options, onChange, label }: { value: T; options: [T, string][]; onChange: (v: T) => void; label: string }) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex h-9 rounded-lg border border-line bg-night p-0.5">
      {options.map(([v, name]) => (
        <button
          key={v}
          role="radio"
          aria-checked={value === v}
          onClick={() => onChange(v)}
          className={clsx("px-3 rounded-md text-[13px]", value === v ? "bg-raise text-moon" : "text-dim hover:text-moon")}
        >
          {name}
        </button>
      ))}
    </div>
  );
}

/** A project box: type a name or a folder, or pick a folder. */
function ProjectInput({ value, onChange, projects }: { value: string; onChange: (v: string) => void; projects: string[] }) {
  return (
    <div className="flex items-center gap-1 h-9 pl-3 pr-1 rounded-lg bg-night border border-line focus-within:border-gold flex-1 min-w-0">
      <input
        value={value}
        list="task-projects"
        onChange={(e) => onChange(e.target.value)}
        placeholder="Project: a name or a folder (optional)"
        spellCheck={false}
        className="flex-1 min-w-0 bg-transparent text-[13.5px] focus:outline-none placeholder:text-faint"
      />
      <datalist id="task-projects">
        {projects.map((p) => (
          <option key={p} value={p} />
        ))}
      </datalist>
      {inTauri && (
        <button
          title="Pick a folder"
          onClick={() => void pickFolder({ directory: true, defaultPath: isFolder(value) ? value : undefined }).then((d) => typeof d === "string" && onChange(d))}
          className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise"
        >
          <FolderOpen size={14} />
        </button>
      )}
    </div>
  );
}

/** Starts a new Hangar chat and shows it in Chats. A task's folder is used when it exists; otherwise the normal start folder. */
async function startChat(cwd: string, name: string, prompt: string) {
  const s = useStore.getState();
  const id = await api.chatsNew(cwd, name, prompt);
  s.set({ chatFocus: { id, name }, view: { type: "chats" } });
}

/** The Tasks page: what is waiting on you, what Claude can pick up, and a way to let Claude work through its queue. */
export function TasksView({ start }: { start?: "notes" }) {
  const toast = useStore((s) => s.toast);
  const tasks = useStore((s) => s.tasks);
  const [tab, setTab] = useState<TaskTab | "notes">(start ?? "mine");
  // A note that becomes a task, to check before it is added.
  const [from, setFrom] = useState<TaskStart | null>(null);
  const [notes, setNotes] = useState<number | null>(null);
  const writing = useRef(false);
  const makeTask = useCallback((t: TaskStart) => {
    if (writing.current) return toast("Finish or close the task you are writing first.");
    setFrom(t);
    setAdding(true);
    document.getElementById("tasks-page")?.scrollTo({ top: 0 });
  }, [toast]);
  const [q, setQ] = useState("");
  const [adding, setAdding] = useState(false);
  const [running, setRunning] = useState(false);
  const [cli, setCli] = useState("");

  useEffect(() => {
    void refreshTasks();
    void api.tasksCli().then(setCli).catch(() => {});
    void api.notesList().then((l) => setNotes(l.filter((n) => !n.deleted).length)).catch(() => {});
    const t = takeOver();
    if (t) makeTask(t);
  }, [makeTask]);

  const all = tasks ?? [];
  const counts = tabCounts(all);
  const needle = q.trim().toLowerCase();
  const rows = tab === "notes" ? [] : tabTasks(all, tab).filter((t) => !needle || `${t.title} ${t.project} ${t.next} ${t.notes}`.toLowerCase().includes(needle));
  const projects = [...new Set(all.map((t) => t.project).filter(Boolean))].sort((a, b) => a.localeCompare(b));
  const claudeOpen = tabTasks(all, "claude");

  const keep = (t: Task) => {
    const s = useStore.getState();
    s.set({ tasks: (s.tasks ?? []).map((o) => (o.id === t.id ? t : o)).concat(s.tasks?.some((o) => o.id === t.id) ? [] : [t]) });
  };
  const act = async (fn: () => Promise<Task>, said?: string) => {
    try {
      keep(await fn());
      if (said) toast(said, "ok");
    } catch (e) {
      toast(errText(e), "bad");
    }
  };

  return (
    <div id="tasks-page" className="h-full overflow-y-auto">
      <div className={clsx("mx-auto px-10 pt-10 pb-16", tab === "notes" ? "max-w-[1100px]" : "max-w-[980px]")}>
        <header className="flex items-end gap-3 mb-6">
          <div className="flex-1">
            <h1 className="text-[34px] leading-none font-semibold tracking-[-0.02em]" style={{ fontVariationSettings: '"wdth" 90' }}>
              Tasks
            </h1>
            <p className="text-dim mt-2">Things left open after a piece of work. Claude chats add them as they finish, and you can hand Claude a whole list when you have usage to spare.</p>
          </div>
          <button
            disabled={!claudeOpen.length}
            onClick={() => setRunning(true)}
            title={claudeOpen.length ? "Start one chat that works through Claude's queue" : "Claude's queue is empty"}
            className="h-9 px-3.5 rounded-lg bg-raise border border-line text-moon hover:border-faint text-[13.5px] flex items-center gap-1.5 disabled:opacity-40"
          >
            <Play size={14} /> Work through tasks
          </button>
          <button onClick={() => (setFrom(null), setAdding(!adding))} className="h-9 px-3.5 rounded-lg bg-gold text-night font-medium text-[13.5px] flex items-center gap-1.5">
            <Plus size={15} /> New task
          </button>
        </header>

        {adding && (
          <AddForm
            key={from ? `${from.title}\n${from.notes}` : ""}
            from={from}
            writing={writing}
            projects={projects}
            onClose={() => (setAdding(false), setFrom(null))}
            onAdded={(t) => (keep(t), from ? (setAdding(false), setFrom(null)) : setTab(t.who === "me" ? "mine" : "claude"))}
          />
        )}

        <div className="flex flex-wrap items-center gap-1.5 mb-5">
          {TASK_TABS.map((t) => (
            <button key={t.id} onClick={() => setTab(t.id)} className={chip(tab === t.id)}>
              {t.name}
              <span className="num ml-1.5 text-faint">{counts[t.id]}</span>
            </button>
          ))}
          <button onClick={() => setTab("notes")} className={clsx(chip(tab === "notes"), "flex items-center gap-1.5")}>
            <StickyNote size={12} /> Notes
            {notes !== null && <span className="num text-faint">{notes}</span>}
          </button>
          <span className="flex-1" />
          {tab === "claude" && claudeOpen.length > 0 && (
            <button onClick={() => setRunning(true)} className="h-7 px-3 rounded-full bg-gold/15 border border-gold/40 text-gold text-[12.5px] flex items-center gap-1.5 hover:bg-gold/25">
              <Play size={12} /> Work through these
            </button>
          )}
          {tab !== "notes" && <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search tasks" className="h-8 w-52 px-3 rounded-lg bg-panel border border-line placeholder:text-faint focus:outline-none focus:border-gold text-[13px]" />}
        </div>

        {tab === "notes" ? (
          <NotesView inTasks={makeTask} onCount={setNotes} />
        ) : tasks === null ? (
          <p className="text-dim">Loading…</p>
        ) : rows.length === 0 ? (
          <div className="text-center text-dim py-16">
            <ListTodo size={28} className="mx-auto mb-3 text-faint" />
            <div className="text-moon font-medium mb-1">{needle ? "No tasks match" : tab === "mine" ? "Nothing is waiting on you" : tab === "claude" ? "Claude's queue is empty" : tab === "done" ? "Nothing finished yet" : "No open tasks"}</div>
            {!needle && tab !== "done" && "Claude chats add tasks here when they leave something open. You can add your own with New task."}
          </div>
        ) : (
          <div className="space-y-2.5">
            {rows.map((t) => (
              <TaskCard
                key={t.id}
                task={t}
                projects={projects}
                onChange={(f, said) => void act(() => api.tasksUpdate(t.id, f), said)}
                onDone={(note) => void act(() => api.tasksDone(t.id, note), `Marked #${t.id} done`)}
                onDrop={() => void act(() => api.tasksDrop(t.id, ""), `Dropped #${t.id}`)}
                onNote={(text) => void act(() => api.tasksNote(t.id, text))}
                onChat={async () => {
                  try {
                    await startChat(isFolder(t.project) ? t.project : "", `Task #${t.id}: ${t.title}`.slice(0, 48), taskChatPrompt(t, cli));
                    void api.tasksNote(t.id, "Started a chat on this").then(keep, () => {});
                  } catch (e) {
                    toast(errText(e), "bad");
                  }
                }}
              />
            ))}
          </div>
        )}
      </div>
      {running && <WorkDialog tasks={claudeOpen} cli={cli} onClose={() => setRunning(false)} />}
    </div>
  );
}

function AddForm({ from, writing, projects, onClose, onAdded }: { from: TaskStart | null; writing: { current: boolean }; projects: string[]; onClose: () => void; onAdded: (t: Task) => void }) {
  const toast = useStore((s) => s.toast);
  const [title, setTitle] = useState(from?.title ?? "");
  const [project, setProject] = useState(from?.project ?? "");
  const [notes, setNotes] = useState(from?.notes ?? "");
  const [who, setWho] = useState<TaskWho>("me");
  const [priority, setPriority] = useState<TaskPriority>("normal");
  const [next, setNext] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    writing.current = title !== (from?.title ?? "") || notes !== (from?.notes ?? "") || !!next.trim();
    return () => void (writing.current = false);
  }, [writing, from, title, notes, next]);
  async function add() {
    if (!title.trim() || busy) return;
    setBusy(true);
    try {
      const r = await api.tasksAdd({ title, project, who, priority, next, ...(notes.trim() ? { notes } : {}) });
      toast(r.existing ? `That task is already open as #${r.task.id}. Added a note to it.` : `Added #${r.task.id}`, "ok");
      onAdded(r.task);
      setTitle("");
      setNext("");
      setNotes("");
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="rounded-2xl border border-line bg-panel/60 p-4 mb-5 space-y-2.5">
      <input autoFocus value={title} onChange={(e) => setTitle(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void add()} placeholder="What needs doing?" className={clsx(input, "w-full")} />
      <div className="flex flex-wrap items-center gap-2">
        <ProjectInput value={project} onChange={setProject} projects={projects} />
        <Segmented label="Who" value={who} options={WHOS} onChange={setWho} />
        <Segmented label="Priority" value={priority} options={PRIS} onChange={setPriority} />
      </div>
      <input value={next} onChange={(e) => setNext(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void add()} placeholder="Next step: one concrete thing to do (optional)" className={clsx(input, "w-full")} />
      {from && (
        <>
          <textarea
            value={notes}
            onChange={(e) => setNotes(e.target.value)}
            placeholder="Notes"
            aria-label="Notes"
            rows={3}
            className="w-full px-3 py-2 rounded-lg bg-night border border-line placeholder:text-faint focus:outline-none focus:border-gold text-[13.5px] resize-y"
          />
          <p className="text-[12.5px] text-faint">Check it and press Add task. The note stays until you delete it.</p>
        </>
      )}
      <div className="flex justify-end gap-2">
        <button onClick={onClose} className="h-9 px-4 rounded-lg text-dim hover:text-moon hover:bg-raise">
          Close
        </button>
        <button disabled={!title.trim() || busy} onClick={() => void add()} className="h-9 px-4 rounded-lg bg-gold text-night font-medium disabled:opacity-40">
          Add task
        </button>
      </div>
    </section>
  );
}

function TaskCard(props: {
  task: Task;
  projects: string[];
  onChange: (f: TaskFields, said?: string) => void;
  onDone: (note: string) => void;
  onDrop: () => void;
  onNote: (text: string) => void;
  onChat: () => Promise<void>;
}) {
  const t = props.task;
  const open = t.status === "open";
  const [more, setMore] = useState(false);
  const [editing, setEditing] = useState(false);
  const [finishing, setFinishing] = useState(false);
  const [doneNote, setDoneNote] = useState("");
  const [note, setNote] = useState("");
  const [starting, setStarting] = useState(false);
  const [draft, setDraft] = useState<TaskFields>({});
  const startEdit = () => {
    setDraft({ title: t.title, project: t.project, who: t.who, priority: t.priority, next: t.next, notes: t.notes });
    setEditing(true);
  };
  const save = () => {
    const changed = Object.fromEntries(Object.entries(draft).filter(([k, v]) => v !== t[k as keyof Task])) as TaskFields;
    if (changed.title !== undefined && !changed.title.trim()) return;
    if (Object.keys(changed).length) props.onChange(changed);
    setEditing(false);
  };

  return (
    <div
      className={clsx("rounded-xl border bg-panel/60 transition-colors", open ? "border-line" : "border-line/60")}
      style={t.priority === "high" && open ? { boxShadow: "inset 3px 0 0 var(--color-bad)" } : undefined}
    >
      {editing ? (
        <div className="p-3.5 space-y-2">
          <input autoFocus value={draft.title ?? ""} onChange={(e) => setDraft({ ...draft, title: e.target.value })} aria-label="Title" className={clsx(input, "w-full font-medium")} />
          <div className="flex flex-wrap items-center gap-2">
            <ProjectInput value={draft.project ?? ""} onChange={(v) => setDraft({ ...draft, project: v })} projects={props.projects} />
            <Segmented label="Who" value={draft.who ?? "me"} options={WHOS} onChange={(v) => setDraft({ ...draft, who: v })} />
            <Segmented label="Priority" value={draft.priority ?? "normal"} options={PRIS} onChange={(v) => setDraft({ ...draft, priority: v })} />
          </div>
          <input value={draft.next ?? ""} onChange={(e) => setDraft({ ...draft, next: e.target.value })} placeholder="Next step" aria-label="Next step" className={clsx(input, "w-full")} />
          <textarea
            value={draft.notes ?? ""}
            onChange={(e) => setDraft({ ...draft, notes: e.target.value })}
            placeholder="Notes"
            aria-label="Notes"
            rows={3}
            className="w-full px-3 py-2 rounded-lg bg-night border border-line placeholder:text-faint focus:outline-none focus:border-gold text-[13.5px] resize-y"
          />
          <div className="flex justify-end gap-2">
            <button onClick={() => setEditing(false)} className="h-8 px-3.5 rounded-lg text-dim hover:text-moon hover:bg-raise text-[13px]">
              Cancel
            </button>
            <button onClick={save} className="h-8 px-3.5 rounded-lg bg-gold text-night font-medium text-[13px]">
              Save
            </button>
          </div>
        </div>
      ) : (
        <div className="p-3.5">
          <div className="flex items-start gap-2.5">
            <button onClick={() => setMore(!more)} aria-label={more ? "Hide details" : "Show details"} className="mt-0.5 w-5 h-5 grid place-items-center rounded text-faint hover:text-moon shrink-0">
              {more ? <ChevronDown size={15} /> : <ChevronRight size={15} />}
            </button>
            <div className="flex-1 min-w-0">
              <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                <span className="num text-[12px] text-faint">#{t.id}</span>
                <span className={clsx("text-[14.5px] font-medium break-words", !open && "text-dim", t.status === "dropped" && "line-through")}>{t.title}</span>
                {t.priority !== "normal" && (
                  <span className={clsx("h-5 px-1.5 rounded-md text-[11.5px] font-semibold flex items-center gap-1", t.priority === "high" ? "text-bad bg-bad/15" : "text-faint bg-raise")}>
                    <Flag size={11} /> {t.priority === "high" ? "High" : "Low"}
                  </span>
                )}
                {t.project && (
                  <span title={t.project} className="h-5 px-2 rounded-full bg-raise text-[11.5px] text-dim max-w-[260px] truncate">
                    {projectLabel(t.project)}
                  </span>
                )}
                <span className={clsx("h-5 px-1.5 rounded-md text-[11.5px] flex items-center gap-1", t.who === "claude" ? "text-gold bg-gold/12" : "text-dim bg-raise")}>
                  {t.who === "claude" ? <Bot size={11} /> : <User size={11} />} {t.who === "claude" ? "Claude" : "You"}
                </span>
                {!open && <span className="text-[11.5px] text-faint">{t.status === "done" ? "Done" : "Dropped"} {ago(t.updated)}</span>}
              </div>
              {t.next && open && (
                <div className="text-[13px] text-dim mt-1">
                  <span className="text-faint">Next:</span> {t.next}
                </div>
              )}
              {t.done_note && <div className="text-[13px] text-dim mt-1">{t.done_note}</div>}
              {more && (
                <div className="mt-2 space-y-2 text-[13px]">
                  {t.notes && <div className="whitespace-pre-wrap break-words text-dim selectable">{t.notes}</div>}
                  {t.project && <div className="text-faint selectable">Project: {t.project}</div>}
                  <div className="text-faint">
                    Added {ago(t.created)}
                    {t.chat && <> by a Claude chat</>}
                  </div>
                  {t.log.length > 0 && (
                    <ul className="border-l border-line pl-3 space-y-1">
                      {t.log.map((l, i) => (
                        <li key={i} className="text-dim">
                          <span className="text-faint text-[12px] mr-2" title={new Date(ms(l.at)).toLocaleString()}>
                            {ago(l.at)}
                          </span>
                          <span className="whitespace-pre-wrap break-words selectable">{l.text}</span>
                        </li>
                      ))}
                    </ul>
                  )}
                  <div className="flex gap-2">
                    <input
                      value={note}
                      onChange={(e) => setNote(e.target.value)}
                      onKeyDown={(e) => e.key === "Enter" && note.trim() && (props.onNote(note), setNote(""))}
                      placeholder="Add a note to the log"
                      className="flex-1 h-8 px-3 rounded-lg bg-night border border-line placeholder:text-faint focus:outline-none focus:border-gold text-[13px]"
                    />
                    <button disabled={!note.trim()} onClick={() => (props.onNote(note), setNote(""))} className="h-8 px-3 rounded-lg bg-raise text-moon hover:bg-line text-[13px] disabled:opacity-40">
                      Add note
                    </button>
                  </div>
                </div>
              )}
            </div>
          </div>

          {finishing ? (
            <div className="flex items-center gap-2 mt-3 pl-7">
              <input
                autoFocus
                value={doneNote}
                onChange={(e) => setDoneNote(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") (props.onDone(doneNote), setFinishing(false));
                  if (e.key === "Escape") setFinishing(false);
                }}
                placeholder="What was done? (optional)"
                className="flex-1 h-8 px-3 rounded-lg bg-night border border-line placeholder:text-faint focus:outline-none focus:border-gold text-[13px]"
              />
              <button onClick={() => setFinishing(false)} className="h-8 px-3 rounded-lg text-dim hover:text-moon hover:bg-raise text-[13px]">
                Cancel
              </button>
              <button onClick={() => (props.onDone(doneNote), setFinishing(false))} className="h-8 px-3 rounded-lg bg-live text-night font-medium text-[13px] flex items-center gap-1.5">
                <Check size={14} /> Mark done
              </button>
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-1 mt-2.5 pl-7">
              {open ? (
                <>
                  <button onClick={() => (setDoneNote(""), setFinishing(true))} className={clsx(small, "bg-raise text-moon hover:bg-line")}>
                    <Check size={13} /> Done
                  </button>
                  <button
                    onClick={() => props.onChange({ who: t.who === "me" ? "claude" : "me" }, t.who === "me" ? `Handed #${t.id} to Claude` : `#${t.id} is back with you`)}
                    className={clsx(small, "text-dim hover:text-moon hover:bg-raise")}
                  >
                    {t.who === "me" ? <Bot size={13} /> : <User size={13} />} {t.who === "me" ? "Hand to Claude" : "Take it back"}
                  </button>
                  <button
                    disabled={starting}
                    onClick={async () => {
                      setStarting(true);
                      await props.onChat();
                      setStarting(false);
                    }}
                    title={isFolder(t.project) ? `Starts in ${t.project} when that folder exists` : "Starts in your usual chat folder"}
                    className={clsx(small, "text-dim hover:text-moon hover:bg-raise disabled:opacity-40")}
                  >
                    <MessageSquarePlus size={13} /> {starting ? "Starting…" : "Start a chat on this"}
                  </button>
                  <span className="flex-1" />
                  <button onClick={startEdit} className={clsx(small, "text-faint hover:text-moon hover:bg-raise")}>
                    <Pencil size={12} /> Edit
                  </button>
                  <button onClick={props.onDrop} title="Drop it: it moves to Done, and you can reopen it" className={clsx(small, "text-faint hover:text-bad hover:bg-raise")}>
                    <X size={13} /> Drop
                  </button>
                </>
              ) : (
                <button onClick={() => props.onChange({ status: "open" }, `Reopened #${t.id}`)} className={clsx(small, "text-dim hover:text-moon hover:bg-raise")}>
                  <RotateCcw size={13} /> Reopen
                </button>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/** Pick Claude's tasks and start ONE chat that works through them. */
function WorkDialog({ tasks, cli, onClose }: { tasks: Task[]; cli: string; onClose: () => void }) {
  const toast = useStore((s) => s.toast);
  const [picked, setPicked] = useState<Set<number>>(() => new Set(tasks.map((t) => t.id)));
  const [parallel, setParallel] = useState(true);
  const [note, setNote] = useState("");
  const [mode, setMode] = useState<ChatMode | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => void api.chatModeGet().then(setMode).catch(() => {}), []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  const chosen = tasks.filter((t) => picked.has(t.id));
  const toggle = (id: number) => setPicked((old) => {
    const n = new Set(old);
    if (n.has(id)) n.delete(id);
    else n.add(id);
    return n;
  });

  async function go() {
    if (!chosen.length || busy) return;
    setBusy(true);
    try {
      await startChat("", runChatName(chosen), workThroughPrompt(chosen, cli, { parallel, note }));
      for (const t of chosen) void api.tasksNote(t.id, "Picked up by a chat working through the list").catch(() => {});
      void refreshTasks();
      onClose();
    } catch (e) {
      toast(errText(e), "bad");
      setBusy(false);
    }
  }

  return (
    <div className="fixed inset-0 z-[60] bg-night/70 grid place-items-center" onMouseDown={onClose}>
      <div role="dialog" aria-modal aria-label="Work through tasks" className="w-[600px] max-w-[94vw] max-h-[88vh] flex flex-col rounded-2xl bg-panel border border-line p-6" onMouseDown={(e) => e.stopPropagation()}>
        <h2 className="text-[18px] font-semibold">Work through Claude's queue</h2>
        <p className="text-dim mt-1 text-[13.5px]">Starts one new chat in your usual chat folder that works through the tasks you tick, marks each one done and hands back anything that needs you.</p>
        <div className="mt-4 flex items-center gap-3 text-[12.5px] text-faint">
          <span className="flex-1">
            {chosen.length} of {tasks.length} picked
          </span>
          <button onClick={() => setPicked(new Set(tasks.map((t) => t.id)))} className="hover:text-moon">
            All
          </button>
          <button onClick={() => setPicked(new Set())} className="hover:text-moon">
            None
          </button>
        </div>
        <ul className="mt-1.5 flex-1 min-h-0 overflow-y-auto rounded-xl border border-line divide-y divide-line">
          {tasks.map((t) => (
            <li key={t.id}>
              <label className="flex items-start gap-3 px-3 py-2.5 cursor-pointer hover:bg-raise/40">
                <input type="checkbox" checked={picked.has(t.id)} onChange={() => toggle(t.id)} className="mt-1 accent-[var(--color-gold)]" />
                <span className="min-w-0">
                  <span className="block text-[13.5px]">
                    <span className="num text-faint mr-1.5">#{t.id}</span>
                    {t.title}
                    {t.priority === "high" && <span className="ml-2 text-[11.5px] text-bad font-semibold">High</span>}
                  </span>
                  {(t.project || t.next) && (
                    <span className="block text-[12.5px] text-dim truncate">
                      {t.project && projectLabel(t.project)}
                      {t.project && t.next && " · "}
                      {t.next}
                    </span>
                  )}
                </span>
              </label>
            </li>
          ))}
        </ul>
        <label className="flex items-start gap-3 mt-4 cursor-pointer">
          <button
            role="switch"
            aria-checked={parallel}
            onClick={() => setParallel(!parallel)}
            className={clsx("mt-0.5 w-9 h-5 rounded-full relative transition-colors shrink-0", parallel ? "bg-gold" : "bg-line")}
          >
            <span className={clsx("absolute top-0.5 w-4 h-4 rounded-full bg-night transition-all", parallel ? "left-[18px]" : "left-0.5")} />
          </button>
          <span className="text-[14px]">Use agents in parallel (faster, uses more of your usage)</span>
        </label>
        <textarea
          value={note}
          onChange={(e) => setNote(e.target.value)}
          rows={2}
          placeholder="A note for Claude (optional), like: I'm going to bed, keep going until the list is done."
          className="mt-3 w-full px-3 py-2 rounded-lg bg-night border border-line placeholder:text-faint focus:outline-none focus:border-gold text-[13.5px] resize-none"
        />
        <p className="text-[12.5px] text-dim mt-2">
          Chats use the permission mode from Settings &gt; Claude chats{mode ? ` (now: ${MODE_NAME[mode]})` : ""}, so an unattended run may stop and wait for you to answer a question.
        </p>
        <div className="flex justify-end gap-2 mt-5">
          <button onClick={onClose} className="h-9 px-4 rounded-lg text-dim hover:text-moon hover:bg-raise">
            Not now
          </button>
          <button disabled={!chosen.length || busy} onClick={() => void go()} className="h-9 px-4 rounded-lg bg-gold text-night font-medium flex items-center gap-1.5 disabled:opacity-40">
            <Play size={14} /> {busy ? "Starting…" : `Start (${chosen.length})`}
          </button>
        </div>
      </div>
    </div>
  );
}
