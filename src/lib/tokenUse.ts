// The Tokens page's sums: what each chat and project used, from the counts Rust makes (tokens.rs).

export interface Tokens {
  /** New input: what was sent, and what was put in the cache. */
  fresh: number;
  output: number;
  /** Read again from the cache: the chat so far, sent along with every message. */
  reread: number;
}

export interface ChatUse {
  /** What Chats opens; empty = it can't be opened there. */
  id: string;
  /** Finished: it is under Past chats. */
  done: boolean;
  session: string;
  codex: boolean;
  name: string;
  cwd: string;
  project: string;
  /** Last used, epoch ms. */
  last: number;
  /** Number of the day -> tokens. */
  days: Record<string, Tokens>;
}

export interface TokenUse {
  at: number;
  chats: ChatUse[];
}

export const DAYS = 30;

/** When each of the last `n` days began on this PC's clock (also when the clocks change), oldest first. */
export function dayStarts(now: number, n = DAYS): number[] {
  const d = new Date(now);
  return Array.from({ length: n }, (_, i) => new Date(d.getFullYear(), d.getMonth(), d.getDate() - (n - 1 - i)).getTime());
}

export const none = (): Tokens => ({ fresh: 0, output: 0, reread: 0 });
export const plus = (a: Tokens, b: Tokens): Tokens => ({ fresh: a.fresh + b.fresh, output: a.output + b.output, reread: a.reread + b.reread });
/** What everything is compared by: new tokens. Re-read ones cost a small part of that and would drown the rest. */
export const used = (t: Tokens) => t.fresh + t.output;

/** A chat's tokens from day number `from` on. */
export const since = (c: ChatUse, from: number): Tokens =>
  Object.entries(c.days).reduce((sum, [day, t]) => (Number(day) >= from ? plus(sum, t) : sum), none());

const lastPart = (path: string) => path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;

export interface Group {
  key: string;
  name: string;
  /** Not a project Hangar knows: named after the folder the chats started in. */
  folder: boolean;
}

/** Where a chat is counted: its project, else the folder it started in. */
export function groupOf(c: ChatUse): Group {
  if (c.project) return { key: `p:${c.project}`, name: c.project, folder: false };
  if (!c.cwd) return { key: "", name: "No project", folder: false };
  const path = c.cwd.replace(/[\\/]+$/, "");
  return { key: `f:${path.replace(/\\/g, "/").toLowerCase()}`, name: lastPart(path), folder: true };
}

export interface Row<T> {
  item: T;
  tokens: Tokens;
  claude: number;
  codex: number;
}

export interface ProjectRow extends Row<Group> {
  chats: number;
}

const biggest = <T>(a: Row<T>, b: Row<T>) => used(b.tokens) - used(a.tokens) || b.tokens.reread - a.tokens.reread;

/** Every chat used since day `from`, the biggest first. */
export function chatRows(chats: ChatUse[], from: number): Row<ChatUse>[] {
  return chats
    .map((c) => {
      const tokens = since(c, from);
      return { item: c, tokens, claude: c.codex ? 0 : used(tokens), codex: c.codex ? used(tokens) : 0 };
    })
    .filter((r) => used(r.tokens) + r.tokens.reread > 0)
    .sort(biggest);
}

/** The same, added up per project. */
export function projectRows(rows: Row<ChatUse>[]): ProjectRow[] {
  const out = new Map<string, ProjectRow>();
  for (const r of rows) {
    const g = groupOf(r.item);
    const p = out.get(g.key) ?? { item: g, tokens: none(), claude: 0, codex: 0, chats: 0 };
    out.set(g.key, { ...p, tokens: plus(p.tokens, r.tokens), claude: p.claude + r.claude, codex: p.codex + r.codex, chats: p.chats + 1 });
  }
  return [...out.values()].sort(biggest);
}

export interface Day {
  start: number;
  claude: Tokens;
  codex: Tokens;
}

/** What each day from `from` on used. */
export function dayRows(chats: ChatUse[], starts: number[], from: number): Day[] {
  const days = starts.map((start) => ({ start, claude: none(), codex: none() }));
  for (const c of chats) {
    for (const [n, t] of Object.entries(c.days)) {
      const d = days[Number(n)];
      if (!d) continue;
      if (c.codex) d.codex = plus(d.codex, t);
      else d.claude = plus(d.claude, t);
    }
  }
  return days.slice(from);
}

/** A round number at or above `max`, for the top of the chart. */
export function roundUp(max: number): number {
  if (!(max > 0)) return 1;
  const p = 10 ** Math.floor(Math.log10(max));
  return ([1, 2, 2.5, 5, 10].find((m) => m * p >= max) ?? 10) * p;
}

/** A chat's name, or where it ran when it never got one. */
export const chatName = (c: ChatUse) => c.name || `Unnamed chat${c.cwd ? ` in ${lastPart(c.cwd)}` : ""}`;
