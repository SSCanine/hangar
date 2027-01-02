import { useEffect, useState, useCallback, useLayoutEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { matchingTasks, type TaskCard } from "./taskContext";

type Rows = Parameters<typeof matchingTasks>[0];
export function TaskPicker({ load, selected, choose, planning }: {
  load: () => Promise<Rows>; selected: TaskCard | null;
  choose: (value: TaskCard | null) => void; planning: boolean;
}) {
  const [open, show] = useState(false);
  const [rows, setRows] = useState<Rows | null>();
  const [query, search] = useState("");
  useEffect(() => {
    if (!open) return;
    let active = true;
    load().then(items => active && setRows(items), () => active && setRows(null));
    return () => { active = false; };
  }, [open, load]);
  const matches = matchingTasks(rows ?? [], query);
  const button = "rounded-md px-2 py-1 text-xs hover:bg-raise hover:text-gold";
  if (selected) return <div className="w-full text-xs rounded-lg bg-raise p-2">
    <button type="button" className={button + " float-right"} onClick={() => choose(null)}>Remove task</button>
    <strong>#{selected.id} {selected.title}</strong>
    <div className="whitespace-pre-wrap break-words max-h-24 overflow-auto">{selected.next}</div>
    <span className="text-gold">{planning ? "Remove the task to send this." : "Send includes only the task details shown above."}</span>
  </div>;
  if (!open) return <button type="button" className={button} disabled={planning}
    onClick={() => { search(""); setRows(undefined); show(true); }}>Attach task</button>;
  return <div className="w-full bg-raise rounded-lg p-2 text-sm" role="group" aria-label="Task List"
    onKeyDown={e => {
      e.stopPropagation();
      if (e.key === "Escape") show(false);
    }}>
    <div className="flex gap-2">
      <input autoFocus aria-label="Search open tasks" placeholder="Search by task, project or #"
        className="flex-1 min-w-0 bg-night rounded px-2 py-1" value={query} onChange={e => search(e.target.value)} />
      <button type="button" className={button} onClick={() => show(false)}>Cancel</button>
    </div>
    <div className="max-h-40 overflow-auto">
      {rows === undefined ? "Loading…" : rows === null ? "Could not read the Task List." :
        !matches.length ? "No matching open tasks." : matches.map(task =>
          <button type="button" key={task.id} className={button + " block w-full text-left hover:bg-night"}
            onClick={() => { choose(task); show(false); }}>#{task.id} {task.title}</button>)}
    </div>
  </div>;
}

type Chat = { id: string; session_id?: string | null };
/** Asks the app's own records, so it also works while Crew is off. Rejects when they can't be read. */
export async function isPrivateChat(chat: Chat): Promise<boolean> {
  if (!("__TAURI_INTERNALS__" in window)) return true;
  try {
    await invoke("voice_private", { id: chat.id, session: chat.session_id ?? "" });
    return true;
  } catch (e) {
    if (String(e).includes("personal chats only")) return false;
    throw e;
  }
}
export function useTaskAttachment(chat: Chat, list: () => Promise<Rows>, draft: string, files: string[], planning: boolean, shared: boolean) {
  const [task, choose] = useState<TaskCard | null>(null);
  const [error, warn] = useState("");
  const version = useRef(0);
  const checking = useRef(false);
  useLayoutEffect(() => {
    if (shared) choose(null);
    return () => { version.current++; };
  }, [chat.id, chat.session_id, draft, files, planning, shared, task]);
  const load = useCallback(async () => {
    if (!await isPrivateChat(chat)) throw Error("Shared chat");
    return list();
  }, [chat.id, chat.session_id, list]);
  async function confirmSend() {
    if (checking.current || shared || planning) return false;
    const start = version.current;
    checking.current = true;
    try {
      if (await isPrivateChat(chat) && start === version.current) return true;
    } catch { /* A failed privacy check must leave the draft untouched. */ }
    finally { checking.current = false; }
    warn("Could not confirm a private chat and unchanged draft. Review before sending again.");
    return false;
  }
  const picker = shared ? null : <>
    <TaskPicker load={load} selected={task} choose={value => { warn(""); choose(value); }} planning={planning} />
    {task && error && <span role="alert" className="text-xs text-warn">{error}</span>}
  </>;
  return { task, picker, confirmSend, attach: choose, clear: () => choose(null) };
}
