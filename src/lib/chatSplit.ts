// Split view in Chats (components/ChatSplit.tsx): what the side panes show, and reading it back.

/** What one side pane shows: another chat, the notes board, or a chat a Crew friend shares with you. */
export type PaneSpec =
  | { kind: "empty" }
  | { kind: "chat"; id: string }
  | { kind: "notes" }
  | { kind: "crew"; peer: string; share: string; owner: string; title: string };

/** One pane (the chat as before), two side by side, three ("1+2": the main pane tall on the left and
 * two stacked on the right; "2+1": two stacked on the left and one tall on the right), or four in a 2x2 grid. */
export type Layout = 1 | 2 | "1+2" | "2+1" | 4;

export const LAYOUTS: Layout[] = [1, 2, "1+2", "2+1", 4];

export interface Split {
  layout: Layout;
  /** The side panes, in the order `placement` puts them on screen. */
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
    const layout: Layout = LAYOUTS.includes(j.layout as Layout) ? (j.layout as Layout) : 1;
    const panes = [0, 1, 2].map((i) => (valid(j.panes?.[i]) ? j.panes![i] : EMPTY));
    return { layout, panes };
  } catch {
    return { layout: 1, panes: [EMPTY, EMPTY, EMPTY] };
  }
}

/** How many side panes a layout shows. */
export const sideCount = (l: Layout) => (l === 1 ? 0 : l === 2 ? 1 : l === 4 ? 3 : 2);

/** Where the panes sit (Tailwind classes): the grid, the main pane, and each side pane in order. */
export function placement(l: Layout): { grid: string; main: string; panes: string[] } {
  const side = "border-line";
  switch (l) {
    case 2:
      return { grid: "grid-cols-2 grid-rows-1", main: "", panes: [`border-l ${side}`] };
    case "1+2":
      return { grid: "grid-cols-2 grid-rows-2", main: "row-span-2", panes: [`border-l ${side}`, `border-l border-t ${side}`] };
    case "2+1":
      return {
        grid: "grid-cols-2 grid-rows-2",
        main: "col-start-1 row-start-1",
        panes: [`col-start-1 row-start-2 border-t ${side}`, `col-start-2 row-start-1 row-span-2 border-l ${side}`],
      };
    case 4:
      return { grid: "grid-cols-2 grid-rows-2", main: "", panes: [`border-l ${side}`, `border-t ${side}`, `border-l border-t ${side}`] };
    default:
      return { grid: "grid-rows-1", main: "", panes: [] };
  }
}
