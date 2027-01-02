// The rules behind the Notifications page: what each kind is called, which sound and Windows
// notification one event gives, quiet hours, and the list with its read marks. Everything Hangar
// itself notices goes through noticeBook().raise, the only place in Hangar that decides on a sound.
// Claude Code replies and waits are the exception: hooks/hangar_notify.py announces those, also while
// Hangar is closed, with the same rules (tests/notices-cases.json checks both sides).
// No runtime imports: tests/notices.test.ts runs this file straight under Node.

export type Kind =
  | "claude-done" | "claude-waiting" | "codex-done" | "codex-waiting" | "assistant"
  | "calendar" | "crew-message" | "crew-request" | "chat-request" | "tool-stopped" | "update";

/** What the hook announces. Hangar only lists these, so they can't sound twice. */
export type HookKind = "claude-done" | "claude-waiting";
export type OwnKind = Exclude<Kind, HookKind>;

export type Group = "chats" | "calendar" | "crew" | "tools";
export const GROUPS: { id: Group; name: string }[] = [
  { id: "chats", name: "Chats" },
  { id: "calendar", name: "Calendar" },
  { id: "crew", name: "Crew" },
  { id: "tools", name: "Tools and updates" },
];

export interface KindInfo {
  id: Kind;
  group: Group;
  name: string;
  hint: string;
  /** Which of the two chimes of your chime style is its usual sound. */
  usual: "done" | "waiting";
}

export const KINDS: KindInfo[] = [
  { id: "claude-done", group: "chats", name: "Claude finished", hint: "A Claude Code chat finished its reply, also while Hangar is closed.", usual: "done" },
  { id: "claude-waiting", group: "chats", name: "Claude is waiting", hint: "A permission prompt or a question, also while Hangar is closed.", usual: "waiting" },
  { id: "codex-done", group: "chats", name: "Codex finished", hint: "A Codex chat in Hangar finished its turn, or couldn't.", usual: "done" },
  { id: "codex-waiting", group: "chats", name: "Codex is waiting", hint: "Codex needs your yes before it goes on.", usual: "waiting" },
  { id: "chat-request", group: "chats", name: "Chat requests", hint: "A chat asks Hangar to start a chat, send a message or update.", usual: "waiting" },
  { id: "assistant", group: "chats", name: "Assistant replied", hint: "Hangar's assistant, when you are in another window.", usual: "done" },
  { id: "calendar", group: "calendar", name: "Calendar reminders", hint: "An event's reminder is due.", usual: "waiting" },
  { id: "crew-message", group: "crew", name: "Crew messages", hint: "A friend wrote in a room you don't have open.", usual: "waiting" },
  { id: "crew-request", group: "crew", name: "Crew requests", hint: "A message, a proposal or a linked assistant waits for you.", usual: "waiting" },
  { id: "tool-stopped", group: "tools", name: "A tool stopped", hint: "It stopped answering and you didn't stop it in Hangar. Desktop apps don't count.", usual: "waiting" },
  { id: "update", group: "tools", name: "Hangar updates", hint: "An update is ready to restart into, or didn't install.", usual: "done" },
];
export const kindInfo = (id: Kind): KindInfo => KINDS.find((k) => k.id === id)!;

// ---- settings ----

export interface KindSettings {
  /** A sound id (lib/chatSounds.ts), "none", or null for the usual chime. */
  sound: string | null;
  /** 0 to 100. */
  volume: number;
  muted: boolean;
  /** Shows a Windows notification. */
  popup: boolean;
  /** Goes to paired phones that turned alerts on. Only kinds in PHONE_KINDS can. */
  phone: boolean;
}

/** What a phone can get an alert for (src-tauri/src/notices.rs knows the same four). */
export const PHONE_KINDS: Kind[] = ["claude-done", "claude-waiting", "codex-done", "codex-waiting"];

export interface Quiet {
  on: boolean;
  /** "HH:MM" on this PC's clock. An end before the start is the next morning. */
  from: string;
  to: string;
  /** "Quiet for 1 hour": until when (ms), 0 = off. */
  until: number;
}

export interface NoticeSettings {
  kinds: Record<Kind, KindSettings>;
  quiet: Quiet;
}

/** The switches from before this page: the starting point until something is changed here. */
export interface OldChoices {
  chime: boolean;
  chimeWaiting: boolean;
  popups: boolean;
}

export const HOUR = 3_600_000;

export function defaults(old: OldChoices): NoticeSettings {
  const one = (k: KindInfo): [Kind, KindSettings] => [
    k.id,
    { sound: null, volume: 100, muted: !old.chime || (k.id === "claude-waiting" && !old.chimeWaiting), popup: old.popups && k.id !== "assistant", phone: true },
  ];
  return { kinds: Object.fromEntries(KINDS.map(one)) as Record<Kind, KindSettings>, quiet: { on: false, from: "22:00", to: "07:00", until: 0 } };
}

const record = (v: unknown): Record<string, unknown> => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {});
const bool = (v: unknown, or: boolean) => (typeof v === "boolean" ? v : or);
const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;
const clock = (v: unknown, or: string) => (typeof v === "string" && TIME.test(v) ? v : or);

/** Saved settings, each damaged or missing part replaced by its starting value. `known` = the sound ids. */
export function readSettings(raw: string | null, old: OldChoices, known: string[]): NoticeSettings {
  const base = defaults(old);
  let saved: Record<string, unknown>;
  try {
    saved = record(JSON.parse(raw ?? "null"));
  } catch {
    return base;
  }
  const kinds = record(saved.kinds);
  for (const { id } of KINDS) {
    const k = record(kinds[id]);
    const b = base.kinds[id];
    base.kinds[id] = {
      sound: k.sound === "none" || (typeof k.sound === "string" && known.includes(k.sound)) ? k.sound : null,
      volume: typeof k.volume === "number" && Number.isFinite(k.volume) ? Math.min(100, Math.max(0, Math.round(k.volume))) : b.volume,
      muted: bool(k.muted, b.muted),
      popup: bool(k.popup, b.popup),
      phone: bool(k.phone, b.phone),
    };
  }
  const q = record(saved.quiet);
  base.quiet = {
    on: bool(q.on, false),
    from: clock(q.from, base.quiet.from),
    to: clock(q.to, base.quiet.to),
    until: typeof q.until === "number" && Number.isFinite(q.until) ? q.until : 0,
  };
  return base;
}

/** What notify.json holds. The first five are all that a hook from before this page knows; `phone` is for
 *  alerts on paired phones (src-tauri/src/notices.rs). */
export function hookSettings(s: NoticeSettings, style: string, colors: Record<string, string>) {
  const { "claude-done": done, "claude-waiting": waiting } = s.kinds;
  return { chime: !done.muted, chime_waiting: !waiting.muted, style, toast: done.popup, colors, kinds: { done, waiting }, quiet: s.quiet, phone: Object.fromEntries(PHONE_KINDS.map((k) => [k, s.kinds[k].phone])) };
}

const minutes = (t: string) => Number(t.slice(0, 2)) * 60 + Number(t.slice(3));

/** The hour of quiet is running. An end further ahead than that is damage or a changed clock. */
export const resting = (q: Quiet, now: number): boolean => q.until > now && q.until - now <= HOUR;

/** Nothing sounds or pops up now. The same start and end is no quiet time at all. */
export function isQuiet(q: Quiet, now: number): boolean {
  if (resting(q, now)) return true;
  if (!q.on) return false;
  const d = new Date(now);
  const at = d.getHours() * 60 + d.getMinutes();
  const [from, to] = [minutes(q.from), minutes(q.to)];
  return from <= to ? at >= from && at < to : at >= from || at < to;
}

export interface Decision {
  /** "" = no sound, "usual" = the chime of your style, else a sound id. */
  sound: string;
  volume: number;
  popup: boolean;
}

/** What one event gives. `own` is the chat color's or the friend's sound and wins; `plain` is the one
 *  for chats without a color, used when the kind has none of its own. */
export function decide(kind: Kind, s: NoticeSettings, now: number, own?: string | null, plain?: string | null): Decision {
  const k = s.kinds[kind];
  if (isQuiet(s.quiet, now)) return { sound: "", volume: 0, popup: false };
  const sound = own ?? k.sound ?? plain ?? "usual";
  return { sound: k.muted || k.volume === 0 || sound === "none" ? "" : sound, volume: k.volume, popup: k.popup };
}

// ---- the list ----

const TARGETS = ["chat", "conversation", "room", "crew", "calendar", "tool", "update", "assistant"] as const;

/** What a click opens. */
export interface Target {
  to: (typeof TARGETS)[number];
  id?: string;
  name?: string;
  cwd?: string;
}

export interface Notice {
  id: string;
  /** One per event: an event that comes by again is not news. */
  key: string;
  kind: Kind;
  /** In ms. */
  at: number;
  title: string;
  text: string;
  open: Target;
  read: boolean;
}

export interface NewNotice {
  kind: OwnKind;
  key: string;
  title: string;
  text: string;
  open: Target;
  /** The sound of the chat's color or of the friend. */
  own?: string | null;
  plain?: string | null;
  /** Takes the place of unread ones whose key starts with this (a room's newest message). */
  replaces?: string;
}

/** The start of a reply on one line, without markdown signs. */
export const plainText = (s: string, max = 600): string =>
  s.slice(0, max * 2).replace(/\[([^\]]+)\]\([^)]*\)/g, "$1").replace(/^\s*(#+ |> |[-*] |```.*)/gm, "").replace(/\*\*|`/g, "").replace(/\s+/g, " ").trim().slice(0, max);

const KEEP = 200;
/** Several at once (a PC waking up) make one sound, not a pile of them. */
const GAP = 700;

/** The saved list without anything damaged. */
export function readNotices(raw: string | null): Notice[] {
  try {
    const list: unknown = JSON.parse(raw ?? "[]");
    if (!Array.isArray(list)) return [];
    const text = (v: unknown) => typeof v === "string";
    return list
      .filter((n) => n && text(n.id) && text(n.key) && text(n.title) && text(n.text) && Number.isFinite(n.at) && KINDS.some((k) => k.id === n.kind) && TARGETS.includes(n.open?.to))
      .map((n) => ({ ...n, read: n.read === true }) as Notice)
      .slice(0, KEEP);
  } catch {
    return [];
  }
}

export interface Deps {
  saved: string | null;
  save: (list: Notice[]) => void;
  settings: () => NoticeSettings;
  now: () => number;
  newId: () => string;
  /** You have Hangar in front of you: no Windows notification on top of its own cards. */
  looking: () => boolean;
  play: (sound: string, usual: "done" | "waiting", volume: number) => void;
  popup: (n: Notice) => void;
}

export function noticeBook(d: Deps) {
  let list = readNotices(d.saved);
  let played = -Infinity;
  const heard = new Set<() => void>();
  const put = (next: Notice[]) => {
    list = next;
    d.save(list);
    heard.forEach((f) => f());
  };
  const mark = (which: (n: Notice) => boolean) => {
    if (list.some((n) => !n.read && which(n))) put(list.map((n) => (!n.read && which(n) ? { ...n, read: true } : n)));
  };

  /** Lists one event, with at most one sound and one Windows notification. False when it was known. */
  function raise(n: NewNotice): boolean {
    if (list.some((x) => x.key === n.key)) return false;
    const now = d.now();
    const notice: Notice = { id: d.newId(), key: n.key, kind: n.kind, at: now, title: n.title.slice(0, 200), text: plainText(n.text), open: n.open, read: false };
    put([notice, ...list.filter((x) => x.read || !n.replaces || !x.key.startsWith(n.replaces))].slice(0, KEEP));
    const what = decide(n.kind, d.settings(), now, n.own, n.plain);
    if (what.sound && Math.abs(now - played) >= GAP) {
      played = now;
      d.play(what.sound, kindInfo(n.kind).usual, what.volume);
    }
    if (what.popup && !d.looking()) d.popup(notice);
    return true;
  }

  return {
    get: () => list,
    on: (f: () => void) => (heard.add(f), () => void heard.delete(f)),
    raise,
    /** Everything of one sort that waits now (keys start with `prefix`): new ones are raised, and
     *  ones that are gone were dealt with, so they are read. */
    sync(prefix: string, waiting: NewNotice[]) {
      const keys = new Set(waiting.map((n) => n.key));
      mark((n) => n.key.startsWith(prefix) && !keys.has(n.key));
      waiting.forEach(raise);
    },
    /** Dealt with somewhere else, such as a room that was opened. */
    settle: (prefix: string) => mark((n) => n.key.startsWith(prefix)),
    read: (id: string) => mark((n) => n.id === id),
    readAll: () => mark(() => true),
  };
}

// ---- Claude Code's messages (inbox.jsonl) in the same list ----

export interface InboxLike {
  id: string;
  /** In seconds. */
  at: number;
  kind: string;
  session_id: string;
  cwd: string;
  project: string;
  title?: string;
  text: string;
}

/** Read up to `seenAt` (seconds), or one by one. */
export const inboxIsRead = (m: Pick<InboxLike, "id" | "at">, seenAt: number, readIds: string[]): boolean => m.at <= seenAt || readIds.includes(m.id);

export const fromInbox = (m: InboxLike, seenAt: number, readIds: string[]): Notice => ({
  id: m.id,
  key: `inbox:${m.id}`,
  kind: m.kind === "waiting" ? "claude-waiting" : "claude-done",
  at: m.at * 1000,
  title: m.title || m.project || "Claude",
  text: plainText(m.text),
  open: { to: "conversation", id: m.session_id, name: m.title, cwd: m.cwd },
  read: inboxIsRead(m, seenAt, readIds),
});
