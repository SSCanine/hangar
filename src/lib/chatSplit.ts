// Split view in Chats (components/ChatSplit.tsx): what the panes show, where they sit, how big they
// are, and reading that back. Pure functions, so the drag-and-snap rules can be tested.

/** What one side pane shows: another chat, the notes board, or a chat a Crew friend shares with you. */
export type PaneSpec =
  | { kind: "empty" }
  | { kind: "chat"; id: string }
  | { kind: "notes" }
  | { kind: "crew"; peer: string; share: string; owner: string; title: string };

/** One pane (the chat as before), two side by side, three ("1+2": one tall on the left and two
 * stacked on the right; "2+1": two stacked on the left and one tall on the right), or four in a 2x2 grid. */
export type Layout = 1 | 2 | "1+2" | "2+1" | 4;

export const LAYOUTS: Layout[] = [1, 2, "1+2", "2+1", 4];

/** A pane: -1 is the main pane (the chat picked in the list); 0, 1, 2 are the side panes. */
export type Item = -1 | 0 | 1 | 2;

export interface Split {
  layout: Layout;
  /** What each side pane shows. */
  panes: PaneSpec[];
  /** Which pane sits in which slot, slot by slot; the first `slotCount(layout)` are on screen. */
  order: Item[];
  /** Share of the width the left column gets, and of the height the top row gets (0.2 to 0.8). */
  cols: number;
  rows: number;
}

export const EMPTY: PaneSpec = { kind: "empty" };
const DEFAULT_ORDER: Item[] = [-1, 0, 1, 2];

function valid(p: unknown): p is PaneSpec {
  const x = p as PaneSpec | null;
  if (!x || typeof x !== "object") return false;
  if (x.kind === "empty" || x.kind === "notes") return true;
  if (x.kind === "chat") return typeof x.id === "string";
  if (x.kind === "crew") return typeof x.peer === "string" && typeof x.share === "string";
  return false;
}

const MIN = 0.2;
const MAX = 0.8;
export const clampFrac = (f: number) => Math.min(MAX, Math.max(MIN, Number.isFinite(f) ? f : 0.5));

export function parseSplit(raw: string | null): Split {
  try {
    const j = JSON.parse(raw || "{}") as Partial<Split>;
    const layout: Layout = LAYOUTS.includes(j.layout as Layout) ? (j.layout as Layout) : 1;
    const panes = [0, 1, 2].map((i) => (valid(j.panes?.[i]) ? j.panes![i] : EMPTY));
    const o = j.order;
    const order = Array.isArray(o) && o.length === 4 && DEFAULT_ORDER.every((x) => o.includes(x)) ? (o as Item[]) : DEFAULT_ORDER;
    return { layout, panes, order: normalize(order, layout), cols: clampFrac(j.cols ?? 0.5), rows: clampFrac(j.rows ?? 0.5) };
  } catch {
    return { layout: 1, panes: [EMPTY, EMPTY, EMPTY], order: DEFAULT_ORDER, cols: 0.5, rows: 0.5 };
  }
}

/** How many panes a layout shows, and how many of them are side panes. */
export const slotCount = (l: Layout) => (l === 1 ? 1 : l === 2 ? 2 : l === 4 ? 4 : 3);
export const sideCount = (l: Layout) => slotCount(l) - 1;
export const hasTwoCols = (l: Layout) => l !== 1;
export const hasTwoRows = (l: Layout) => l === "1+2" || l === "2+1" || l === 4;

/** The main pane is always on screen: if a layout would hide it, it takes the last slot shown. */
export function normalize(order: Item[], l: Layout): Item[] {
  const n = slotCount(l);
  const at = order.indexOf(-1);
  if (at < n) return order;
  const out = [...order];
  [out[at], out[n - 1]] = [out[n - 1], out[at]];
  return out;
}

/** The panes on screen, slot by slot. */
export const visible = (s: Pick<Split, "layout" | "order">) => s.order.slice(0, slotCount(s.layout));

/** Where each slot sits in the grid (CSS grid-column / grid-row). */
export function slots(l: Layout): { col: string; row: string }[] {
  switch (l) {
    case 2:
      return [
        { col: "1", row: "1" },
        { col: "2", row: "1" },
      ];
    case "1+2":
      return [
        { col: "1", row: "1 / 3" },
        { col: "2", row: "1" },
        { col: "2", row: "2" },
      ];
    case "2+1":
      return [
        { col: "1", row: "1" },
        { col: "1", row: "2" },
        { col: "2", row: "1 / 3" },
      ];
    case 4:
      return [
        { col: "1", row: "1" },
        { col: "2", row: "1" },
        { col: "1", row: "2" },
        { col: "2", row: "2" },
      ];
    default:
      return [{ col: "1", row: "1" }];
  }
}

/** Divider positions snap to thirds and the middle when dropped close to them. */
export const SNAPS = [1 / 3, 1 / 2, 2 / 3];
export function snapFrac(f: number): number {
  const c = clampFrac(f);
  for (const p of SNAPS) if (Math.abs(c - p) < 0.04) return p;
  return c;
}

/** Two panes trade places. */
export function swap(order: Item[], a: Item, b: Item): Item[] {
  const out = [...order];
  const i = out.indexOf(a);
  const j = out.indexOf(b);
  if (i < 0 || j < 0) return order;
  [out[i], out[j]] = [out[j], out[i]];
  return out;
}

/** Where a dragged pane lands: on another pane (they swap), or, with three panes, on the left or
 * right edge (it becomes the tall pane on that side). */
export type Drop = { kind: "swap"; with: Item } | { kind: "edge"; side: "left" | "right" };

/** The layout and order after dropping `item`. */
export function applyDrop(s: Pick<Split, "layout" | "order">, item: Item, drop: Drop): { layout: Layout; order: Item[] } {
  if (drop.kind === "swap") return { layout: s.layout, order: swap(s.order, item, drop.with) };
  const shown = visible(s);
  if (shown.length !== 3 || !shown.includes(item)) return { layout: s.layout, order: s.order };
  const others = shown.filter((x) => x !== item);
  const rest = s.order.slice(3);
  return drop.side === "left" ? { layout: "1+2", order: [item, ...others, ...rest] } : { layout: "2+1", order: [...others, item, ...rest] };
}

/** Which edge zone (if any) a pointer at `x` (0..1 across the panes) is in, for a layout that has them. */
export function edgeAt(l: Layout, x: number, widthPx: number): "left" | "right" | null {
  if (slotCount(l) !== 3) return null;
  const zone = Math.min(0.12, 64 / Math.max(1, widthPx));
  return x < zone ? "left" : x > 1 - zone ? "right" : null;
}
