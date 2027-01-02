// Which chats the side menu lists: the ones that are open. Starred ones first, then what needs you.
import { starFirst } from "./starred.ts";
import type { ChatSession } from "./types";

export const RAIL_CHATS = 8;

type Listed = Pick<ChatSession, "id" | "session_id" | "name" | "updated" | "running">;

export function currentChats<T extends Listed>(chats: T[], names: Record<string, string>, stageOf: (c: T) => string, stars: string[] = []): { shown: T[]; more: number } {
  const order = ["needs", "working", "idle"];
  const starred = starFirst(stars);
  const open = chats
    .filter((c) => c.running)
    .sort((a, b) => starred(a, b) || order.indexOf(stageOf(a)) - order.indexOf(stageOf(b)) || b.updated - a.updated)
    // The name you gave it in Hangar, as the Chats page shows it.
    .map((c) => ({ ...c, name: (c.session_id && names[c.session_id]) || names[c.id] || c.name }));
  return { shown: open.slice(0, RAIL_CHATS), more: Math.max(0, open.length - RAIL_CHATS) };
}
