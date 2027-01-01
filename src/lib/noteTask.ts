// "Make it a task" on a note: what the task form starts with.
import type { Note } from "./types";

export interface TaskStart {
  title: string;
  project: string;
  notes: string;
}

/** The note's first line is the title, the rest becomes the task's notes. */
export function taskFromNote(n: Pick<Note, "text" | "project">): TaskStart {
  const lines = n.text.split("\n");
  const first = lines.findIndex((l) => l.trim());
  return { title: first < 0 ? "" : lines[first].trim(), project: n.project, notes: first < 0 ? "" : lines.slice(first + 1).join("\n").trim() };
}

let waiting: TaskStart | null = null;

/** From a notes board outside the Tasks page (a pane in Chats): the page picks it up as it opens. */
export const handOver = (t: TaskStart) => void (waiting = t);
export function takeOver(): TaskStart | null {
  const t = waiting;
  waiting = null;
  return t;
}
