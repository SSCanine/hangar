// Tasks: things left open after a piece of work (src-tauri/src/tasks.rs keeps them in tasks.json).
// Pure helpers for the Tasks page: tab filters, sorting and the prompts for chats that work on tasks.

export type TaskWho = "me" | "claude";
export type TaskStatus = "open" | "done" | "dropped";
export type TaskPriority = "high" | "normal" | "low";

export interface TaskLog {
  at: string;
  text: string;
}

export interface Task {
  id: number;
  title: string;
  /** A folder path or a project name ("" = none). */
  project: string;
  /** "me": waiting on you. "claude": a later Claude session can do it. */
  who: TaskWho;
  status: TaskStatus;
  priority: TaskPriority;
  /** One concrete next step. */
  next: string;
  notes: string;
  log: TaskLog[];
  created: string;
  updated: string;
  /** What was done (or why it was dropped). */
  done_note: string;
  /** Session id of the chat that made it ("" = none). */
  chat: string;
}

export interface TaskFields {
  title?: string;
  project?: string;
  who?: TaskWho;
  priority?: TaskPriority;
  next?: string;
  notes?: string;
  chat?: string;
  status?: TaskStatus;
}

export type TaskTab = "mine" | "claude" | "open" | "done";

export const TASK_TABS: { id: TaskTab; name: string }[] = [
  { id: "mine", name: "Your turn" },
  { id: "claude", name: "Claude's queue" },
  { id: "open", name: "All open" },
  { id: "done", name: "Done" },
];

const PRI: Record<TaskPriority, number> = { high: 0, normal: 1, low: 2 };
const ms = (iso: string) => Date.parse(iso) || 0;

/** The tasks a tab shows, in its order: open tabs by priority then newest first; Done (done or
 * dropped) by when it was finished, newest first. */
export function tabTasks(tasks: Task[], tab: TaskTab): Task[] {
  if (tab === "done") return tasks.filter((t) => t.status !== "open").sort((a, b) => ms(b.updated) - ms(a.updated) || b.id - a.id);
  return tasks
    .filter((t) => t.status === "open" && (tab === "open" || (tab === "mine" ? t.who === "me" : t.who === "claude")))
    .sort((a, b) => PRI[a.priority] - PRI[b.priority] || ms(b.created) - ms(a.created) || b.id - a.id);
}

export function tabCounts(tasks: Task[]): Record<TaskTab, number> {
  return { mine: tabTasks(tasks, "mine").length, claude: tabTasks(tasks, "claude").length, open: tabTasks(tasks, "open").length, done: tabTasks(tasks, "done").length };
}

/** Open tasks waiting on you: the rail badge. */
export function waitingOnYou(tasks: Task[]): number {
  return tasks.filter((t) => t.status === "open" && t.who === "me").length;
}

/** Whether a project looks like a folder path rather than a name. */
export function isFolder(project: string): boolean {
  return /^[a-z]:[\\/]/i.test(project) || project.startsWith("\\\\") || project.startsWith("/");
}

/** A short label for a project chip: a folder's last part, or the name as written. */
export function projectLabel(project: string): string {
  const p = project.trim().replace(/[\\/]+$/, "");
  if (!isFolder(p)) return p;
  return p.split(/[\\/]/).pop() || p;
}

/** The task CLI as typed in a shell: quoted, with forward slashes (bash, PowerShell and cmd all take it). */
export function cliCommand(cli: string): string {
  const c = (cli || "hangar.exe").replace(/\\/g, "/");
  return `"${c}" task`;
}

function describe(t: Task): string[] {
  const lines = [`#${t.id}: ${t.title}`];
  if (t.project) lines.push(`  Project: ${t.project}`);
  if (t.priority !== "normal") lines.push(`  Priority: ${t.priority}`);
  if (t.next) lines.push(`  Next step: ${t.next}`);
  if (t.notes) lines.push(`  Notes: ${t.notes.replace(/\n/g, "\n    ")}`);
  return lines;
}

/** The first message of a chat started from one task ("Start a chat on this"). */
export function taskChatPrompt(t: Task, cli: string): string {
  const cmd = cliCommand(cli);
  return [
    `Please work on this task from my Hangar task list.`,
    "",
    ...describe(t),
    "",
    `When it is finished, mark it done with: ${cmd} done ${t.id} -m "<what was done>"`,
    `If it needs me (an approval, a test or a decision), hand it back with: ${cmd} update ${t.id} -w me, then add a note saying what you need with: ${cmd} note ${t.id} "<what you need>"`,
  ].join("\n");
}

export interface RunOptions {
  /** Let Claude use subagents for tasks that don't depend on each other. */
  parallel: boolean;
  /** Anything the owner adds, like "I'm going to bed, keep going until the list is done". */
  note?: string;
}

/** The first message of one chat that works through a list of Claude's tasks. */
export function workThroughPrompt(tasks: Task[], cli: string, opts: RunOptions): string {
  const cmd = cliCommand(cli);
  const out = [`Please work through ${tasks.length === 1 ? "this task" : `these ${tasks.length} tasks`} from my Hangar task list.`, ""];
  for (const t of tasks) out.push(...describe(t), "");
  out.push("How to go about it:");
  out.push(
    opts.parallel
      ? "- Work through them all. For tasks that don't depend on each other, spawn subagents with the Agent tool so they run in parallel, and do dependent ones in order."
      : "- Work through them one at a time, in the order listed.",
  );
  out.push(`- When a task is finished, mark it done and say what was done: ${cmd} done <id> -m "<what was done>"`);
  out.push(`- If a task needs me (an approval, a test, a login or a decision), hand it to me with ${cmd} update <id> -w me and explain why with ${cmd} note <id> "<what you need>", then move on to the next one.`);
  out.push("- Never do anything destructive, paid or irreversible without me. Leave it as my task instead.");
  out.push("- Finish with a short summary: what got done, and what is waiting on me.");
  const note = opts.note?.trim();
  if (note) out.push("", `A note from me: ${note}`);
  return out.join("\n");
}

/** A short chat name for a run. */
export function runChatName(tasks: Task[]): string {
  return tasks.length === 1 ? `Task #${tasks[0].id}: ${tasks[0].title}`.slice(0, 48) : `Tasks: ${tasks.map((t) => `#${t.id}`).join(" ")}`.slice(0, 48);
}
