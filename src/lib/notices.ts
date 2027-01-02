// The Notifications page's list and settings, as Hangar keeps them (the rules are in noticesCore.ts).
// Every part of Hangar that notices something calls raiseNotice or syncNotices; nothing else plays a
// sound for it. The list and the settings are in this window's own storage, and what the hook needs
// goes to notify.json (App.tsx). Opening what a notice is about: noticeOpen.ts.
import { useSyncExternalStore } from "react";
import { create } from "zustand";
import { api, type InboxItem } from "./api";
import { PLAIN, SOUNDS } from "./chatSounds";
import { fromInbox, HOUR, inboxIsRead, isQuiet, kindInfo, noticeBook, readSettings, type Kind, type KindSettings, type Notice, type NoticeSettings, type Quiet } from "./noticesCore";
import { playChime, playSound } from "./speech";
import { useStore } from "./store";

const LIST = "hangar.notices.v1";
const SETTINGS = "hangar.notices.settings.v1";
const READ = "hangar.notices.inboxRead.v1";

const load = (key: string) => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const keep = (key: string, value: unknown) => {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Storage is full: it still works until Hangar closes.
  }
};

// ---- settings ----

interface SettingsStore extends NoticeSettings {
  setKind: (kind: Kind, p: Partial<KindSettings>) => void;
  setQuiet: (p: Partial<Quiet>) => void;
}

export const useNoticeSettings = create<SettingsStore>()((set, get) => {
  const save = (next: NoticeSettings) => {
    set(next);
    keep(SETTINGS, next);
  };
  return {
    ...readSettings(load(SETTINGS), useStore.getState(), SOUNDS.map((s) => s.id)),
    setKind: (kind, p) => save({ kinds: { ...get().kinds, [kind]: { ...get().kinds[kind], ...p } }, quiet: get().quiet }),
    setQuiet: (p) => save({ kinds: get().kinds, quiet: { ...get().quiet, ...p } }),
  };
});

export const quietNow = () => isQuiet(useNoticeSettings.getState().quiet, Date.now());
export const quietForAnHour = () => useNoticeSettings.getState().setQuiet({ until: Date.now() + HOUR });

/** Plays a sound the rules chose. */
export function playNotice(sound: string, usual: "done" | "waiting", volume: number) {
  if (sound === "usual") playChime(usual, undefined, volume);
  else playSound(sound, volume);
}

// ---- the list ----

const book = noticeBook({
  saved: load(LIST),
  save: (list) => keep(LIST, list),
  settings: () => useNoticeSettings.getState(),
  now: Date.now,
  newId: () => crypto.randomUUID(),
  looking: () => document.hasFocus(),
  play: playNotice,
  popup: (n) => void api.noticePopup(n.id, n.title, n.text, kindInfo(n.kind).name).catch(() => {}),
});

export const raiseNotice = book.raise;
export const syncNotices = book.sync;
export const settleNotices = book.settle;

/** The sounds of a chat's color and of chats without one (Settings > Chat sounds). */
export function chatSoundOf(id: string): { own: string | null; plain: string | null } {
  const { chatColors, colorSounds } = useStore.getState();
  const color = chatColors[id];
  return { own: (color && colorSounds[color]) || null, plain: color ? null : (colorSounds[PLAIN] ?? null) };
}

// Claude's messages read one by one, on top of "everything up to inboxSeenAt".
const readIds = (): string[] => {
  try {
    const v: unknown = JSON.parse(load(READ) ?? "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
};
const useRead = create<{ ids: string[] }>(() => ({ ids: readIds() }));
const setRead = (ids: string[]) => {
  useRead.setState({ ids });
  keep(READ, ids);
};

/** Whether one of Claude's messages is new, for the bell. */
export function useInboxNew(): (m: InboxItem) => boolean {
  const seenAt = useStore((s) => s.inboxSeenAt);
  const ids = useRead((s) => s.ids);
  return (m) => !inboxIsRead(m, seenAt, ids);
}

const useOwn = () => useSyncExternalStore(book.on, book.get);

/** Everything, newest first. */
export function useNotices(): Notice[] {
  const own = useOwn();
  const inbox = useStore((s) => s.inbox);
  const seenAt = useStore((s) => s.inboxSeenAt);
  const ids = useRead((s) => s.ids);
  return [...own, ...inbox.map((m) => fromInbox(m, seenAt, ids))].sort((a, b) => b.at - a.at);
}

/** How many are unread, how many of those aren't Claude's messages, and whether one waits on you. */
export function useUnread(): { all: number; others: number; waiting: boolean } {
  const own = useOwn().filter((n) => !n.read);
  const isNew = useInboxNew();
  const inbox = useStore((s) => s.inbox).filter(isNew);
  return { all: own.length + inbox.length, others: own.length, waiting: inbox.some((m) => m.kind === "waiting") || own.some((n) => kindInfo(n.kind).usual === "waiting") };
}

/** One of the page's list by its id, also Claude's. */
export function findNotice(id: string): Notice | undefined {
  const s = useStore.getState();
  const mail = s.inbox.find((m) => m.id === id);
  return book.get().find((n) => n.id === id) ?? (mail && fromInbox(mail, s.inboxSeenAt, useRead.getState().ids));
}

export function markRead(id: string) {
  const { inbox, inboxSeenAt } = useStore.getState();
  const mail = inbox.find((m) => m.id === id);
  if (!mail) return book.read(id);
  const ids = useRead.getState().ids;
  if (!inboxIsRead(mail, inboxSeenAt, ids)) setRead([...ids, id].slice(-400));
}

export function markAllRead() {
  book.readAll();
  const { inbox, inboxSeenAt, set } = useStore.getState();
  const newest = inbox[inbox.length - 1]?.at ?? 0;
  if (newest > inboxSeenAt) set({ inboxSeenAt: newest });
  if (useRead.getState().ids.length) setRead([]);
}
