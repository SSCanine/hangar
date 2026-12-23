// Shared folders: the words for what differs between my copy and the owner's folder. No app
// imports, so the tests can load it.

export type FolderWhat = "get" | "remove" | "send" | "send_remove" | "clash";

export interface FolderItem {
  path: string;
  what: FolderWhat;
  size: number;
  /** Their version ("" = they have none). */
  hash: string;
  /** A program, script or file Claude obeys: only comes with a click, and can't be sent. */
  needs_ok: boolean;
}

export interface FolderMember {
  peer: string;
  name: string;
  can_send: boolean;
}

/** A folder I share. */
export interface SharedFolder {
  id: string;
  title: string;
  path: string;
  /** The folder exists right now. */
  there: boolean;
  members: FolderMember[];
  /** Where replaced and deleted files are kept; "" while there are none. */
  old: string;
}

/** My copy of a folder a friend shares. */
export interface FolderCopy {
  peer: string;
  owner: string;
  share: string;
  title: string;
  path: string;
  auto: boolean;
  /** My changes go to the owner by themselves too. */
  auto_send: boolean;
  can_send: boolean;
  checked: number;
  error: string;
  note: string;
  items: FolderItem[];
  /** Differences beyond the ones listed. */
  more: number;
  files: number;
  total: number;
  /** [done, of] while files are moving. */
  moving: [number, number] | null;
  /** The same in bytes. */
  bytes: [number, number];
  /** Files over the size limit, mine or theirs: left out. */
  over: number;
  /** Big files that aren't ready on their side yet. */
  busy: number;
  old: string;
}

export interface FolderLog {
  at: number;
  share: string;
  title: string;
  who: string;
  kind: "got" | "sent" | "from";
  count: number;
  files: string[];
}

export interface CrewFolders {
  home: string;
  /** Largest file sent or taken on this PC, in bytes. */
  max_file: number;
  mine: SharedFolder[];
  copies: FolderCopy[];
  log: FolderLog[];
}

const n = (count: number, one: string, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

export interface Counts {
  /** Updates a click on Get updates brings. */
  get: number;
  /** Of those, the ones automatic updates leave for a click. */
  waiting: number;
  /** Changes of mine a click on Send changes sends. */
  send: number;
  /** Changes of mine that stay here. */
  mine: number;
  clash: number;
}

export function counts(c: Pick<FolderCopy, "items" | "can_send">): Counts {
  const r: Counts = { get: 0, waiting: 0, send: 0, mine: 0, clash: 0 };
  for (const i of c.items) {
    if (i.what === "clash") r.clash++;
    else if (i.what === "get" || i.what === "remove") {
      r.get++;
      if (i.needs_ok) r.waiting++;
    } else if (c.can_send && !i.needs_ok) r.send++;
    else r.mine++;
  }
  return r;
}

/** One line on how a copy stands. */
export function summary(c: FolderCopy): { text: string; tone: "ok" | "busy" | "warn" | "bad" } {
  if (c.moving) {
    const [done, all] = c.bytes;
    return { text: `Updating ${c.moving[0]} of ${c.moving[1]}…${all >= 20 * 1024 * 1024 ? ` ${size(done)} of ${size(all)}` : ""}`, tone: "busy" };
  }
  if (c.error) return { text: c.error, tone: "bad" };
  if (!c.checked) return { text: "Comparing…", tone: "busy" };
  const k = counts(c);
  const parts: string[] = [];
  if (k.clash) parts.push(`${n(k.clash, "file")} changed on both sides`);
  if (k.get) parts.push(n(k.get, "update"));
  if (k.send) parts.push(`${n(k.send, "change")} to send`);
  if (k.mine) parts.push(`${n(k.mine, "change")} only here`);
  if (c.busy) parts.push(`${n(c.busy, "big file")} being prepared on ${c.owner}'s PC`);
  if (!parts.length) return { text: "Up to date", tone: "ok" };
  return { text: parts.join(" · "), tone: k.clash ? "warn" : "busy" };
}

/** What one difference means, in words. */
export function itemLabel(i: FolderItem, owner: string, canSend: boolean): string {
  switch (i.what) {
    case "get":
      return i.needs_ok ? "waits for your click (a program, script or Claude file)" : `new version from ${owner}`;
    case "remove":
      return `${owner} deleted it`;
    case "send":
      return canSend && !i.needs_ok ? "your change, not sent yet" : "your change, stays here";
    case "send_remove":
      return canSend && !i.needs_ok ? "you deleted it, not sent yet" : "you deleted it here";
    case "clash":
      return `you and ${owner} both changed it`;
  }
}

/** One line of the activity list. */
export function logText(l: FolderLog): string {
  const names = l.files.slice(0, 3).map((f) => f.split("/").pop());
  const list = names.join(", ") + (l.count > names.length ? ` and ${l.count - names.length} more` : "");
  return l.kind === "got" ? `Got ${list} from ${l.who}` : l.kind === "sent" ? `Sent ${list} to ${l.who}` : `${l.who} changed ${list}`;
}

/** What *Largest file* offers. */
export const LIMITS = [256, 1024, 2048, 5120, 10240].map((mb) => mb * 1024 * 1024);

export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const u = ["KB", "MB", "GB"];
  let v = bytes / 1024;
  let i = 0;
  while (v >= 1024 && i < 2) {
    v /= 1024;
    i++;
  }
  return `${v < 10 && !Number.isInteger(v) ? v.toFixed(1) : Math.round(v)} ${u[i]}`;
}
