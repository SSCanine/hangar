// Which project a Claude chat belongs to. Hangar works it out from the folders the chat worked in
// (chat_projects.rs); you can also pick one by hand.

export interface ChatProject {
  name: string;
  /** The project's group on the Projects tab ("Audio & DJ", ...). */
  group: string;
  /** The project's folder. */
  path: string;
  /** Picked by hand, so Hangar leaves it alone. */
  manual: boolean;
}

export interface ProjectRef {
  name: string;
  group: string;
  path: string;
}

/** Session id (or job id) -> project. Chats with no project are not in it. */
export type ChatProjects = Record<string, ChatProject>;

type Keyed = { id: string; session_id: string };

export const projectKeyOf = (c: Keyed) => c.session_id || c.id;
export const projectOf = (m: ChatProjects, c: Keyed): ChatProject | undefined => (c.session_id && m[c.session_id]) || m[c.id] || undefined;

// One color per group of the Projects tab, so a project's chip says what kind of work it is.
const GROUP_COLORS: Record<string, string> = {
  "Money & Business": "#6ee7a8",
  "Trading & Crypto": "#f2c66d",
  "AI Infrastructure": "#8ab4ff",
  "Creative & VJ": "#ff8fd0",
  "Dev Tools & Utilities": "#9fb0d8",
  "Image & Video AI": "#c59bff",
  "Audio & DJ": "#ff9d6b",
  Done: "#8b93b5",
};
const SPARE = ["#7fd6e0", "#e0d27f", "#b0e07f", "#e07f9c"];

export function groupColor(group: string): string {
  if (GROUP_COLORS[group]) return GROUP_COLORS[group];
  let h = 0;
  for (const ch of group) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return SPARE[h % SPARE.length];
}

/** The projects as menu sections: one per group, long groups cut into parts so a menu fits the screen. */
export function menuSections(list: ProjectRef[], most = 14): { title: string; items: ProjectRef[] }[] {
  const groups = new Map<string, ProjectRef[]>();
  for (const p of list) groups.set(p.group, [...(groups.get(p.group) ?? []), p]);
  const out: { title: string; items: ProjectRef[] }[] = [];
  for (const [group, all] of groups) {
    const items = [...all].sort((a, b) => a.name.localeCompare(b.name));
    if (items.length <= most) {
      out.push({ title: group, items });
      continue;
    }
    const parts = Math.ceil(items.length / most);
    const size = Math.ceil(items.length / parts);
    for (let i = 0; i < items.length; i += size) {
      const part = items.slice(i, i + size);
      out.push({ title: `${group} (${part[0].name[0].toUpperCase()} to ${part[part.length - 1].name[0].toUpperCase()})`, items: part });
    }
  }
  return out;
}

/** Chats grouped by project, the project worked on most recently first; chats with none come last. */
export function byProject<T extends Keyed & { updated: number }>(chats: T[], m: ChatProjects): { project?: ChatProject; items: T[] }[] {
  const groups = new Map<string, { project?: ChatProject; items: T[] }>();
  for (const c of chats) {
    const p = projectOf(m, c);
    const key = p?.name ?? "";
    if (!groups.has(key)) groups.set(key, { project: p, items: [] });
    groups.get(key)!.items.push(c);
  }
  const newest = (g: { items: T[] }) => Math.max(...g.items.map((c) => c.updated || 0));
  return [...groups.values()].sort((a, b) => (a.project ? 0 : 1) - (b.project ? 0 : 1) || newest(b) - newest(a));
}
