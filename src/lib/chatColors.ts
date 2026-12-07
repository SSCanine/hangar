// Color tags for Claude chats: seven colors you give a chat from its right-click menu, to tell
// chats apart at a glance (priority, project, whatever you like). What a color means is up to you.

export interface ChatColor {
  id: string;
  name: string;
  /** Picked to read on the dark panel and stay apart from the status lights. */
  hex: string;
}

export const CHAT_COLORS: ChatColor[] = [
  { id: "red", name: "Red", hex: "#ff6b6b" },
  { id: "orange", name: "Orange", hex: "#ff9f4a" },
  { id: "yellow", name: "Yellow", hex: "#f5dc4d" },
  { id: "green", name: "Green", hex: "#4fd67f" },
  { id: "blue", name: "Blue", hex: "#5aaeff" },
  { id: "purple", name: "Purple", hex: "#a98bff" },
  { id: "pink", name: "Pink", hex: "#ff7fc4" },
];

const BY_ID = new Map(CHAT_COLORS.map((c) => [c.id, c]));

type Keyed = { id: string; session_id: string };

/** Colors are saved under the session id (it survives a chat being stopped and reopened); a chat
 * that has no session id yet is saved under its job id until it gets one. */
export function colorOf(colors: Record<string, string>, c: Keyed): ChatColor | undefined {
  return BY_ID.get((c.session_id && colors[c.session_id]) || colors[c.id] || "");
}

/** The saved colors with this chat set to `color` (null takes its color off). */
export function withColor(colors: Record<string, string>, c: Keyed, color: string | null): Record<string, string> {
  const next = { ...colors };
  delete next[c.id];
  if (c.session_id) delete next[c.session_id];
  if (color && BY_ID.has(color)) next[c.session_id || c.id] = color;
  return next;
}

/** A chat that continued under a new id keeps its color. */
export function carryColor(colors: Record<string, string>, from: Keyed, to: Keyed): Record<string, string> {
  const color = colorOf(colors, from);
  return color ? withColor(withColor(colors, from, null), to, color.id) : colors;
}
