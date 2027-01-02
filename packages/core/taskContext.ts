export type TaskCard = { id: number; title: string; next: string };
type Row = TaskCard & { project: string; status: string };
export function matchingTasks(rows: Row[], query: string): TaskCard[] {
  const words = query.toLowerCase().trim().split(/\s+/);
  return rows.filter(t => t.status === "open" && words.every(w =>
    [t.project, "#" + t.id, t.title, t.next].some(v => v?.toLowerCase().includes(w))))
    .map(({ id, title, next }) => ({ id, title, next }));
}

const prefix = "Attached task (context only): ";
export function withTask(text: string, task: TaskCard | null) {
  if (!task) return text;
  const { id, title, next } = task;
  return prefix + JSON.stringify({ id, title, next }) + (text ? "\n" + text : "");
}
export function withoutTask(text: string) {
  return text.startsWith(prefix) ? text.split("\n").slice(1).join("\n") : text;
}
