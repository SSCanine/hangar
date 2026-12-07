// Split view in Chats (components/ChatSplit.tsx): what the side panes show, and reading it back.

/** What one side pane shows: another chat, the notes board, or a chat a Crew friend shares with you. */
export type PaneSpec =
  | { kind: "empty" }
  | { kind: "chat"; id: string }
  | { kind: "notes" }
  | { kind: "crew"; peer: string; share: string; owner: string; title: string };

/** One pane (the chat as before), two side by side, or four in a 2x2 grid. */
export type Layout = 1 | 2 | 4;

export interface Split {
  layout: Layout;
  /** The side panes: [right] for two, [top right, bottom left, bottom right] for four. */
  panes: PaneSpec[];
}

export const EMPTY: PaneSpec = { kind: "empty" };

function valid(p: unknown): p is PaneSpec {
  const x = p as PaneSpec | null;
  if (!x || typeof x !== "object") return false;
  if (x.kind === "empty" || x.kind === "notes") return true;
  if (x.kind === "chat") return typeof x.id === "string";
  if (x.kind === "crew") return typeof x.peer === "string" && typeof x.share === "string";
  return false;
}

export function parseSplit(raw: string | null): Split {
  try {
    const j = JSON.parse(raw || "{}") as Partial<Split>;
    const layout: Layout = j.layout === 2 || j.layout === 4 ? j.layout : 1;
    const panes = [0, 1, 2].map((i) => (valid(j.panes?.[i]) ? j.panes![i] : EMPTY));
    return { layout, panes };
  } catch {
    return { layout: 1, panes: [EMPTY, EMPTY, EMPTY] };
  }
}

/** How many side panes a layout shows. */
export const sideCount = (l: Layout) => l - 1;
