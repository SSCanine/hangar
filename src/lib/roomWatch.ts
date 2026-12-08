// Watches every Crew room (chats you share and chats friends share with you) for new messages
// from the other people, so they reach you even when the room isn't on screen: a toast first,
// then a pulsing badge in the title bar that opens the room in a window.
//
// A small store of its own (not the app store), read with useRoomAlerts().

import { useSyncExternalStore } from "react";
import { crew } from "./crew";
import { sharedWithMe } from "../components/ChatSplit";
import { playChime } from "./speech";
import { useStore } from "./store";

export interface Room {
  /** "<peer or me>/<share>", the same key the Chats page uses. */
  key: string;
  share: string;
  /** The friend who shares it; null = a chat I share. */
  peer: string | null;
  title: string;
  /** Whose chat it is ("You" for mine). */
  owner: string;
}

export interface RoomAlert {
  room: Room;
  /** Who wrote the newest unseen message, and its start. */
  name: string;
  text: string;
  at: number;
  /** Unseen messages in this room. */
  count: number;
}

interface State {
  rooms: Room[];
  /** One per room with unseen messages, newest first. */
  alerts: RoomAlert[];
  /** The alert showing as a toast (null = none). */
  toast: RoomAlert | null;
  /** The room open in the window (null = closed). */
  open: string | null;
  /** Friends' shared chats I marked finished ("<peer>/<share>"): hidden from Chats, no notices. */
  finished: string[];
}

const FINISHED_KEY = "crew.finishedShared";
function loadFinished(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(FINISHED_KEY) || "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
}

let state: State = { rooms: [], alerts: [], toast: null, open: null, finished: loadFinished() };
const subs = new Set<() => void>();
function setState(p: Partial<State>) {
  state = { ...state, ...p };
  subs.forEach((f) => f());
}
const subscribe = (f: () => void) => (subs.add(f), () => void subs.delete(f));

export function useRoomAlerts(): State {
  return useSyncExternalStore(subscribe, () => state);
}

// ---- what has been seen ----

const SEEN_KEY = "crew.roomSeen";
function loadSeen(): Record<string, number> {
  try {
    return JSON.parse(localStorage.getItem(SEEN_KEY) || "{}");
  } catch {
    return {};
  }
}
const seen = loadSeen();
function saveSeen() {
  try {
    localStorage.setItem(SEEN_KEY, JSON.stringify(seen));
  } catch {
    // Not remembered this time; the next start may show a message again.
  }
}

/** Rooms on screen right now (a CrewRoom is mounted for them): no alerts for those. */
const visible = new Map<string, number>();

/** A CrewRoom calls this while it is shown. Its messages count as seen. Returns the cleanup. */
export function roomShown(key: string): () => void {
  visible.set(key, (visible.get(key) ?? 0) + 1);
  dismiss(key);
  return () => {
    const n = (visible.get(key) ?? 1) - 1;
    if (n > 0) visible.set(key, n);
    else visible.delete(key);
  };
}

/** Clears a room's alert (opened, or waved away). */
export function dismiss(key: string) {
  const alerts = state.alerts.filter((a) => a.room.key !== key);
  const toast = state.toast?.room.key === key ? null : state.toast;
  if (alerts.length !== state.alerts.length || toast !== state.toast) setState({ alerts, toast });
}

export function hideToast() {
  if (state.toast) setState({ toast: null });
}

/** Opens a room in the window (null closes it). Pass a Room to open one not listed yet. */
export function openRoom(which: string | Room | null) {
  const key = typeof which === "string" || which === null ? which : which.key;
  const rooms = which && typeof which !== "string" && !state.rooms.some((r) => r.key === key) ? [...state.rooms, which] : state.rooms;
  setState({ open: key, rooms, toast: key && state.toast?.room.key === key ? null : state.toast });
}

/** Marks a friend's shared chat finished (archived on my side only), or brings it back. */
export function setFinished(key: string, on: boolean) {
  const finished = on ? [...new Set([...state.finished, key])] : state.finished.filter((k) => k !== key);
  try {
    localStorage.setItem(FINISHED_KEY, JSON.stringify(finished));
  } catch {
    // Not remembered after a restart this time.
  }
  setState({ finished, rooms: on ? state.rooms.filter((r) => r.key !== key) : state.rooms });
  if (on) dismiss(key);
  refreshRooms();
}

/** Looks the room list up again on the next check (after sharing, leaving or finishing). */
export function refreshRooms() {
  roomsAt = 0;
}

/** Adds (or freshens) a room's alert and shows it as the toast. Exported for tests. */
export function notify(room: Room, name: string, text: string, newCount: number) {
  const old = state.alerts.find((a) => a.room.key === room.key);
  const alert: RoomAlert = { room, name, text, at: Date.now(), count: (old?.count ?? 0) + newCount };
  setState({ alerts: [alert, ...state.alerts.filter((a) => a.room.key !== room.key)], toast: alert });
  const s = useStore.getState();
  if (s.chime) playChime("waiting");
}

// ---- polling ----

const POLL_MS = 4000;
const ROOMS_MS = 30000;
let started = false;
let roomsAt = 0;
let busy = false;

async function listRooms(): Promise<Room[]> {
  const st = await crew.status().catch(() => null);
  if (!st?.enabled) return [];
  const [mine, theirs] = await Promise.all([crew.shares().catch(() => []), sharedWithMe().then((r) => r.shared)]);
  return [
    ...(mine ?? []).filter((s) => s.kind === "chat").map((s) => ({ key: `me/${s.id}`, share: s.id, peer: null, title: s.title, owner: "You" })),
    ...theirs.filter((s) => !state.finished.includes(`${s.peer}/${s.share}`)).map((s) => ({ key: `${s.peer}/${s.share}`, share: s.share, peer: s.peer, title: s.title, owner: s.owner })),
  ];
}

async function poll() {
  if (busy) return;
  busy = true;
  try {
    if (Date.now() - roomsAt > ROOMS_MS || !state.rooms.length) {
      roomsAt = Date.now();
      const rooms = await listRooms();
      if (JSON.stringify(rooms) !== JSON.stringify(state.rooms)) setState({ rooms });
    }
    await Promise.all(
      state.rooms.map(async (room) => {
        const first = seen[room.key] === undefined;
        // First sight: learn how long the room is without showing its history.
        const page = await crew.talkRead(room.share, room.peer, first ? 1e9 : seen[room.key]).catch(() => null);
        if (!page) return;
        if (page.total < (seen[room.key] ?? 0)) {
          seen[room.key] = page.total; // the room was cleared or shortened
          saveSeen();
          return;
        }
        const fresh = first ? [] : page.lines.filter((l) => !l.mine);
        if (seen[room.key] !== page.total) {
          seen[room.key] = page.total;
          saveSeen();
        }
        if (!fresh.length || visible.has(room.key) || state.open === room.key) return;
        const last = fresh[fresh.length - 1];
        notify(room, last.name, last.text || (last.picture ? "sent a picture" : ""), fresh.length);
      }),
    );
  } finally {
    busy = false;
  }
}

/** Starts watching (once per app). */
export function startRoomWatch() {
  if (started) return;
  started = true;
  void poll();
  setInterval(() => void poll(), POLL_MS);
}
