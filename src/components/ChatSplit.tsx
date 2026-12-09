import clsx from "clsx";
import { ChevronDown, Columns2, GripVertical, Grid2x2, LayoutPanelLeft, Maximize2, MessageSquare, NotebookPen, Square, Users, X, type LucideIcon } from "lucide-react";
import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { crew } from "../lib/crew";
import { colorOf } from "../lib/chatColors";
import { useStore } from "../lib/store";
import type { ChatSession } from "../lib/types";
import { CrewChatBody } from "../views/CrewView";
import { openMenu, type MenuEntry } from "./ContextMenu";
import { STAGES, stageOf } from "./ChatCards";

import { calmMotion } from "../lib/appearance";
import {
  EMPTY,
  applyDrop,
  clampFrac,
  edgeAt,
  hasTwoCols,
  hasTwoRows,
  normalize,
  parseSplit,
  sideCount,
  slots,
  snapFrac,
  visible,
  type Drop,
  type Item,
  type Layout,
  type PaneSpec,
  type Split,
} from "../lib/chatSplit";

export { sideCount, type Item, type Layout, type PaneSpec };

/** The "1 & 2" icon, mirrored: one tall pane on the right. */
const LayoutPanelRight = ((p: React.ComponentProps<LucideIcon>) => <LayoutPanelLeft {...p} style={{ transform: "scaleX(-1)" }} />) as unknown as LucideIcon;
const LAYOUT_MENU: { l: Layout; label: string; icon: LucideIcon }[] = [
  { l: 1, label: "One pane", icon: Square },
  { l: 2, label: "Two side by side", icon: Columns2 },
  { l: "1+2", label: "1 & 2: chat left, two stacked right", icon: LayoutPanelLeft },
  { l: "2+1", label: "2 & 1: two stacked left, one right", icon: LayoutPanelRight },
  { l: 4, label: "Four (2 × 2)", icon: Grid2x2 },
];

const KEY = "hangar.chatSplit";
/** The drag type of a chat dragged out of the list (its id). */
export const CHAT_DRAG = "application/x-hangar-chat";
const EASE = "cubic-bezier(.2,.8,.2,1)";

/** The split, remembered between visits. */
export function useSplit() {
  const [split, setSplit] = useState<Split>(() => parseSplit(localStorage.getItem(KEY)));
  useEffect(() => {
    try {
      localStorage.setItem(KEY, JSON.stringify(split));
    } catch {
      // Not remembered this time; the split still works.
    }
  }, [split]);
  const setLayout = (layout: Layout) => setSplit((s) => ({ ...s, layout, order: normalize(s.order, layout) }));
  const setPane = (i: number, spec: PaneSpec) => setSplit((s) => ({ ...s, panes: s.panes.map((p, j) => (j === i ? spec : p)) }));
  /** Puts something in a side pane: the first empty one showing, else the first showing; opens two panes if there was one. */
  const openBeside = (spec: PaneSpec) =>
    setSplit((s) => {
      const layout: Layout = s.layout === 1 ? 2 : s.layout;
      const order = normalize(s.order, layout);
      const shown = visible({ layout, order }).filter((x): x is 0 | 1 | 2 => x !== -1);
      const i = shown.find((x) => s.panes[x].kind === "empty") ?? shown[0];
      return { ...s, layout, order, panes: s.panes.map((p, j) => (j === i ? spec : p)) };
    });
  /** A chat moved to a new session: the panes showing it follow. */
  const renameChat = (from: string, to: string) =>
    setSplit((s) => ({ ...s, panes: s.panes.map((p) => (p.kind === "chat" && p.id === from ? { kind: "chat", id: to } : p)) }));
  const drop = (item: Item, d: Drop) => setSplit((s) => ({ ...s, ...applyDrop(s, item, d) }));
  const setSize = (which: "cols" | "rows", f: number) => setSplit((s) => ({ ...s, [which]: clampFrac(f) }));
  return { ...split, setLayout, setPane, openBeside, renameChat, drop, setSize };
}

export type SplitState = ReturnType<typeof useSplit>;

/** The button that picks one, two or four panes. */
export function LayoutButton({ layout, onPick }: { layout: Layout; onPick: (l: Layout) => void }) {
  const Icon = LAYOUT_MENU.find((m) => m.l === layout)?.icon ?? Square;
  return (
    <button
      title="Split view: show chats, notes or a friend's chat side by side"
      aria-pressed={layout !== 1}
      onClick={(e) => openMenu(e, LAYOUT_MENU.map((m) => ({ label: m.label, icon: m.icon, checked: layout === m.l, onClick: () => onPick(m.l) })))}
      className={clsx("w-8 h-8 grid place-items-center rounded-lg hover:bg-raise", layout !== 1 ? "text-gold bg-raise" : "text-dim hover:text-moon")}
    >
      <Icon size={15} />
    </button>
  );
}

export type Shared = { peer: string; owner: string; share: string; title: string; auto: boolean; /** The owner lets guests link their Claude (undefined: their app is older). */ partner?: boolean };

/** Chats your Crew friends share with you, asked for when the pane picker opens. */
export async function sharedWithMe(): Promise<{ shared: Shared[]; note?: string }> {
  try {
    const st = await crew.status();
    if (!st.enabled) return { shared: [], note: "Crew is off (turn it on in Crew)" };
    const peers = (await crew.peers()).filter((p) => p.confirmed);
    if (!peers.length) return { shared: [], note: "No friends paired yet" };
    const lists = await Promise.all(
      peers.map((p) =>
        Promise.race([crew.remoteShares(p.id), new Promise<null>((r) => setTimeout(() => r(null), 5000))])
          .then((l) => (l ? l.shares.filter((s) => s.kind === "chat").map((s) => ({ peer: p.id, owner: l.owner || p.name, share: s.id, title: s.title, auto: s.auto, partner: l.partner })) : []))
          .catch(() => [] as Shared[]),
      ),
    );
    const shared = lists.flat();
    return { shared, note: shared.length ? undefined : "Nothing shared with you right now" };
  } catch {
    return { shared: [], note: "Crew isn't available" };
  }
}

type At = { clientX: number; clientY: number; preventDefault(): void; stopPropagation(): void };

/** Opens the "what goes in this pane" menu at the click. */
async function pickFor(e: React.MouseEvent, chats: ChatSession[], current: PaneSpec, onPick: (p: PaneSpec) => void) {
  const at: At = { clientX: e.clientX, clientY: e.clientY, preventDefault() {}, stopPropagation() {} };
  e.preventDefault();
  const { shared, note } = await sharedWithMe();
  const colors = useStore.getState().chatColors;
  const chatItem = (c: ChatSession): MenuEntry => ({
    label: c.name || c.id,
    swatch: colorOf(colors, c)?.hex,
    hint: c.running ? STAGES[stageOf(c)].title : undefined,
    checked: current.kind === "chat" && current.id === c.id,
    onClick: () => onPick({ kind: "chat", id: c.id }),
  });
  const running = chats.filter((c) => c.running);
  const past = chats.filter((c) => !c.running).sort((a, b) => b.updated - a.updated).slice(0, 20);
  openMenu(at, [
    ...running.slice(0, 14).map(chatItem),
    past.length > 0 && { label: running.length ? "Earlier chats" : "Chats", icon: MessageSquare, items: past.map(chatItem) },
    "-",
    { label: "Notes board", icon: NotebookPen, checked: current.kind === "notes", onClick: () => onPick({ kind: "notes" }) },
    {
      label: "A friend's shared chat",
      icon: Users,
      disabled: !shared.length,
      hint: note,
      items: shared.map((s) => ({
        label: s.title,
        hint: s.owner,
        checked: current.kind === "crew" && current.peer === s.peer && current.share === s.share,
        onClick: () => onPick({ kind: "crew", peer: s.peer, share: s.share, owner: s.owner, title: s.title }),
      })),
    },
    current.kind !== "empty" && "-",
    current.kind !== "empty" && { label: "Empty this pane", icon: X, onClick: () => onPick(EMPTY) },
  ]);
}

/** One side pane: its own small header (what it shows, change it, open it big, empty it) and the content. */
export function SidePane({
  item,
  spec,
  chats,
  onPick,
  onFocus,
  renderChat,
  renderNotes,
  className,
}: {
  item: Item;
  spec: PaneSpec;
  chats: ChatSession[];
  onPick: (p: PaneSpec) => void;
  /** Open this chat in the main pane, with everything (terminal, menus). */
  onFocus: (c: ChatSession) => void;
  renderChat: (c: ChatSession) => ReactNode;
  renderNotes: () => ReactNode;
  className?: string;
}) {
  const colors = useStore((s) => s.chatColors);
  const chat = spec.kind === "chat" ? chats.find((c) => c.id === spec.id) : undefined;
  const iconBtn = "w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise shrink-0";

  let title: ReactNode;
  let body: ReactNode;
  if (spec.kind === "chat") {
    title = chat ? (
      <>
        <span title={STAGES[stageOf(chat)].title} className="w-2 h-2 rounded-full shrink-0" style={{ background: STAGES[stageOf(chat)].hex }} />
        <span className="font-medium truncate" style={{ color: colorOf(colors, chat)?.hex }}>
          {chat.name || chat.id}
        </span>
      </>
    ) : (
      <span className="text-dim truncate">Chat not found</span>
    );
    body = chat ? renderChat(chat) : <Blank text="That chat isn't on the list any more (archived or closed). Pick another." />;
  } else if (spec.kind === "notes") {
    title = (
      <>
        <NotebookPen size={14} className="text-gold shrink-0" />
        <span className="font-medium">Notes</span>
      </>
    );
    body = renderNotes();
  } else if (spec.kind === "crew") {
    title = (
      <>
        <Users size={14} className="text-gold shrink-0" />
        <span className="font-medium truncate">{spec.title}</span>
        <span className="text-[12px] text-faint truncate">{spec.owner}'s chat</span>
      </>
    );
    body = (
      <div className="absolute inset-0 flex flex-col min-h-0">
        <CrewChatBody key={`${spec.peer}/${spec.share}`} peer={spec.peer} share={{ id: spec.share }} owner={spec.owner} />
      </div>
    );
  } else {
    title = <span className="text-dim">Empty pane</span>;
    body = (
      <div className="absolute inset-0 grid place-items-center p-6">
        <div className="text-center space-y-3">
          <p className="text-dim text-[13.5px]">Put another chat here, your notes, or a chat a Crew friend shares with you.</p>
          <div className="flex flex-wrap justify-center gap-2">
            <button onClick={(e) => void pickFor(e, chats, spec, onPick)} className="h-8 px-3 rounded-lg bg-raise text-moon hover:text-gold text-[13px] flex items-center gap-1.5">
              <MessageSquare size={13} /> Pick…
            </button>
            <button onClick={() => onPick({ kind: "notes" })} className="h-8 px-3 rounded-lg bg-raise text-moon hover:text-gold text-[13px] flex items-center gap-1.5">
              <NotebookPen size={13} /> Notes
            </button>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className={clsx("min-w-0 min-h-0 flex flex-col", className)}>
      <div className="flex items-center gap-2 px-3 h-11 border-b border-line shrink-0 text-[13.5px]">
        <PaneGrip item={item} label={spec.kind === "chat" ? (chat?.name || "Chat") : spec.kind === "notes" ? "Notes" : spec.kind === "crew" ? spec.title : "Empty pane"} />
        <button onClick={(e) => void pickFor(e, chats, spec, onPick)} title="Change what this pane shows" className="min-w-0 flex items-center gap-2 h-8 px-2 -ml-1 rounded-md hover:bg-raise">
          {title}
          <ChevronDown size={13} className="text-faint shrink-0" />
        </button>
        <span className="flex-1" />
        {chat && (
          <button title="Open it in the main pane (terminal, menus)" onClick={() => onFocus(chat)} className={iconBtn}>
            <Maximize2 size={13} />
          </button>
        )}
        {spec.kind !== "empty" && (
          <button title="Empty this pane" onClick={() => onPick(EMPTY)} className={iconBtn}>
            <X size={14} />
          </button>
        )}
      </div>
      <div className="relative flex-1 min-h-0">{body}</div>
    </div>
  );
}

function Blank({ text }: { text: string }) {
  return <p className="p-6 text-dim text-[13.5px]">{text}</p>;
}

/* ---------------- the grid: drag panes to swap or snap, drag the lines to resize ---------------- */

const GripCtx = createContext<((item: Item, label: string, e: React.PointerEvent<HTMLElement>) => void) | null>(null);

/** The handle a pane is dragged by. Shows only while the view is split. */
export function PaneGrip({ item, label }: { item: Item; label: string }) {
  const start = useContext(GripCtx);
  if (!start) return null;
  return (
    <span
      role="button"
      aria-label="Move this pane"
      title="Drag to move this pane: drop it on another pane to swap them, or (with three panes) on the far left or right edge to snap it there"
      onPointerDown={(e) => start(item, label, e)}
      className="w-5 h-7 -ml-1.5 grid place-items-center rounded-md text-faint hover:text-moon hover:bg-raise cursor-grab active:cursor-grabbing shrink-0 touch-none"
    >
      <GripVertical size={14} />
    </span>
  );
}

type Box = { left: number; top: number; width: number; height: number };
type Target = { box: Box; drop?: Drop; into?: Item; beside?: boolean; verb: string };

/** The panes in their slots, with everything that moves them. Each pane stays mounted while it moves
 * (its chat, terminal or notes keep their place); moves animate from where it was (FLIP). */
export function SplitGrid({
  split,
  main,
  side,
  onDropChat,
}: {
  split: SplitState;
  main: ReactNode;
  side: (i: 0 | 1 | 2) => ReactNode;
  /** A chat dragged from the list was dropped on a pane (`beside`: on the right of a single pane). */
  onDropChat: (id: string, into: Item | "beside") => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const els = useRef(new Map<Item, HTMLDivElement>());
  const [drag, setDrag] = useState<{ item: Item; label: string; x: number; y: number; target: Target | null } | null>(null);
  const [chatOver, setChatOver] = useState<Target | null>(null);
  const [chatDragging, setChatDragging] = useState(false);
  const [resizing, setResizing] = useState<"cols" | "rows" | null>(null);
  const [snapping, setSnapping] = useState(false);
  const calm = calmMotion();
  const { layout, cols, rows } = split;
  const shown = visible(split);
  const place = slots(layout);

  // Moves animate from the old spot (FLIP): remember where every pane was after each render.
  const prev = useRef<{ key: string; rects: Map<Item, DOMRect> }>({ key: "", rects: new Map() });
  useLayoutEffect(() => {
    const key = `${layout}|${split.order.join()}`;
    const now = new Map<Item, DOMRect>();
    for (const [i, el] of els.current) now.set(i, el.getBoundingClientRect());
    if (prev.current.key && key !== prev.current.key && !calmMotion()) {
      for (const [i, b] of now) {
        const el = els.current.get(i)!;
        const a = prev.current.rects.get(i);
        if (a && a.width > 0 && b.width > 0) {
          const t = `translate(${a.left - b.left}px, ${a.top - b.top}px) scale(${a.width / b.width}, ${a.height / b.height})`;
          if (t !== "translate(0px, 0px) scale(1, 1)")
            el.animate([{ transformOrigin: "0 0", transform: t }, { transformOrigin: "0 0", transform: "none" }], { duration: 320, easing: EASE });
        } else {
          el.animate([{ opacity: 0, transform: "scale(.96)" }, { opacity: 1, transform: "none" }], { duration: 260, easing: EASE });
        }
      }
    }
    prev.current = { key, rects: now };
  });

  // A chat dragged out of the list: show where it can go.
  useEffect(() => {
    const on = (e: DragEvent) => e.dataTransfer?.types.includes(CHAT_DRAG) && setChatDragging(true);
    const off = () => (setChatDragging(false), setChatOver(null));
    window.addEventListener("dragstart", on);
    window.addEventListener("dragend", off);
    window.addEventListener("drop", off);
    return () => {
      window.removeEventListener("dragstart", on);
      window.removeEventListener("dragend", off);
      window.removeEventListener("drop", off);
    };
  }, []);

  const rel = (r: DOMRect, inset = 6): Box => {
    const o = box.current!.getBoundingClientRect();
    return { left: r.left - o.left + inset, top: r.top - o.top + inset, width: r.width - inset * 2, height: r.height - inset * 2 };
  };
  const paneAt = (x: number, y: number) => {
    for (const i of shown) {
      const r = els.current.get(i)?.getBoundingClientRect();
      if (r && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) return { i, r };
    }
    return null;
  };

  /** Where a pane being dragged would land. */
  function aim(item: Item, x: number, y: number): Target | null {
    const o = box.current?.getBoundingClientRect();
    if (!o || x < o.left || x > o.right || y < o.top || y > o.bottom) return null;
    const edge = edgeAt(layout, (x - o.left) / o.width, o.width);
    if (edge) {
      const next = applyDrop(split, item, { kind: "edge", side: edge });
      if (next.layout === layout && next.order.join() === split.order.join()) return null;
      const w = edge === "left" ? cols * o.width : (1 - cols) * o.width;
      const r = new DOMRect(edge === "left" ? o.left : o.left + cols * o.width, o.top, w, o.height);
      return { box: rel(r), drop: { kind: "edge", side: edge }, verb: edge === "left" ? "snap left" : "snap right" };
    }
    const hit = paneAt(x, y);
    if (!hit || hit.i === item) return null;
    return { box: rel(hit.r), drop: { kind: "swap", with: hit.i }, verb: "swap" };
  }

  function startDrag(item: Item, label: string, e: React.PointerEvent<HTMLElement>) {
    if (e.button !== 0) return;
    e.preventDefault();
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const sx = e.clientX;
    const sy = e.clientY;
    let started = false;
    let target: Target | null = null;
    const move = (ev: PointerEvent) => {
      if (!started && Math.hypot(ev.clientX - sx, ev.clientY - sy) < 5) return;
      started = true;
      target = aim(item, ev.clientX, ev.clientY);
      setDrag({ item, label, x: ev.clientX, y: ev.clientY, target });
    };
    const end = (ok: boolean) => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", esc);
      setDrag(null);
      if (ok && started && target?.drop) split.drop(item, target.drop);
    };
    const up = () => end(true);
    const cancel = () => end(false);
    const esc = (k: KeyboardEvent) => k.key === "Escape" && end(false);
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", esc);
  }

  function startResize(which: "cols" | "rows", e: React.PointerEvent<HTMLElement>) {
    if (e.button !== 0) return;
    e.preventDefault();
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    setResizing(which);
    setSnapping(false);
    const frac = (ev: PointerEvent) => {
      const o = box.current!.getBoundingClientRect();
      return which === "cols" ? (ev.clientX - o.left) / o.width : (ev.clientY - o.top) / o.height;
    };
    const move = (ev: PointerEvent) => split.setSize(which, frac(ev));
    const up = (ev: PointerEvent) => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      setResizing(null);
      // Let go near a third or the middle: glide onto it.
      setSnapping(true);
      split.setSize(which, snapFrac(frac(ev)));
      window.setTimeout(() => setSnapping(false), 340);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  }

  function resetSize(which: "cols" | "rows") {
    setSnapping(true);
    split.setSize(which, 0.5);
    window.setTimeout(() => setSnapping(false), 340);
  }

  /** Where a chat dragged out of the list would go. */
  function aimChat(x: number, y: number): Target | null {
    const o = box.current?.getBoundingClientRect();
    if (!o) return null;
    if (layout === 1 && (x - o.left) / o.width > 0.6) {
      return { box: rel(new DOMRect(o.left + o.width / 2, o.top, o.width / 2, o.height)), beside: true, verb: "open beside" };
    }
    const hit = paneAt(x, y);
    return hit ? { box: rel(hit.r), into: hit.i, verb: "open here" } : null;
  }

  const glide = snapping && !calm ? `280ms ${EASE}` : undefined;
  const template = (two: boolean, f: number) => (two ? `minmax(0, ${f}fr) minmax(0, ${1 - f}fr)` : "minmax(0, 1fr)");
  const aimed = drag?.target ?? chatOver;
  const busy = !!drag || !!resizing || chatDragging;

  return (
    <div
      ref={box}
      className={clsx("relative flex-1 min-w-0 min-h-0 grid", busy && "select-none")}
      style={{
        gridTemplateColumns: template(hasTwoCols(layout), cols),
        gridTemplateRows: template(hasTwoRows(layout), rows),
        transition: glide && `grid-template-columns ${glide}, grid-template-rows ${glide}`,
        cursor: resizing === "cols" ? "col-resize" : resizing === "rows" ? "row-resize" : undefined,
      }}
    >
      <GripCtx.Provider value={layout === 1 ? null : startDrag}>
        {([-1, 0, 1, 2] as Item[]).map((item) => {
          const pos = shown.indexOf(item);
          if (pos < 0) return null;
          const at = place[pos];
          return (
            <div
              key={item}
              ref={(el) => {
                if (el) els.current.set(item, el);
                else els.current.delete(item);
              }}
              style={{ gridColumn: at.col, gridRow: at.row }}
              className={clsx(
                "relative min-w-0 min-h-0 flex flex-col overflow-hidden bg-night transition-[opacity,filter] duration-200",
                at.col === "2" && "border-l border-line",
                at.row.startsWith("2") && "border-t border-line",
                drag?.item === item && "opacity-40 saturate-50",
              )}
            >
              {item === -1 ? main : side(item)}
            </div>
          );
        })}
      </GripCtx.Provider>

      {/* The lines between panes: drag to resize, double-click for half and half. */}
      {hasTwoCols(layout) && (
        <Divider dir="cols" style={{ left: `calc(${cols * 100}% - 4px)`, top: 0, bottom: 0, transition: glide && `left ${glide}` }} active={resizing === "cols"} onDown={(e) => startResize("cols", e)} onReset={() => resetSize("cols")} />
      )}
      {hasTwoRows(layout) && (
        <Divider
          dir="rows"
          style={{
            top: `calc(${rows * 100}% - 4px)`,
            left: layout === "1+2" ? `${cols * 100}%` : 0,
            right: layout === "2+1" ? `${(1 - cols) * 100}%` : 0,
            transition: glide && `top ${glide}, left ${glide}, right ${glide}`,
          }}
          active={resizing === "rows"}
          onDown={(e) => startResize("rows", e)}
          onReset={() => resetSize("rows")}
        />
      )}

      {/* While dragging: a cover so frames (notes) don't swallow the pointer, and the snap preview. */}
      {(drag || resizing || chatDragging) && (
        <div
          className="absolute inset-0 z-30"
          onDragOver={(e) => {
            if (!chatDragging) return;
            e.preventDefault();
            e.dataTransfer.dropEffect = "copy";
            const t = aimChat(e.clientX, e.clientY);
            setChatOver((old) => (old && t && old.verb === t.verb && old.box.left === t.box.left && old.box.top === t.box.top ? old : t));
          }}
          onDragLeave={(e) => e.currentTarget === e.target && setChatOver(null)}
          onDrop={(e) => {
            e.preventDefault();
            const id = e.dataTransfer.getData(CHAT_DRAG);
            const t = aimChat(e.clientX, e.clientY);
            setChatOver(null);
            setChatDragging(false);
            if (id && t) onDropChat(id, t.beside ? "beside" : t.into!);
          }}
        />
      )}
      <div
        aria-hidden
        className="absolute z-40 pointer-events-none rounded-xl border-2 border-gold"
        style={{
          ...(aimed?.box ?? {}),
          opacity: aimed ? 1 : 0,
          background: "color-mix(in srgb, var(--color-gold) 10%, transparent)",
          boxShadow: "0 0 0 1px color-mix(in srgb, var(--color-gold) 30%, transparent), 0 0 48px -10px var(--color-gold)",
          transition: calm ? "opacity 120ms" : `left 200ms ${EASE}, top 200ms ${EASE}, width 200ms ${EASE}, height 200ms ${EASE}, opacity 160ms`,
        }}
      />
      {drag && (
        <div className="fixed z-50 pointer-events-none flex items-center gap-2 h-9 px-3 rounded-xl bg-raise border border-gold/60 shadow-2xl text-[13px]" style={{ left: drag.x + 14, top: drag.y + 12 }}>
          <GripVertical size={13} className="text-gold" />
          <span className="max-w-[220px] truncate">{drag.label}</span>
          {drag.target && <span className="text-gold text-[12px]">{drag.target.verb}</span>}
        </div>
      )}
    </div>
  );
}

function Divider({ dir, style, active, onDown, onReset }: { dir: "cols" | "rows"; style: React.CSSProperties; active: boolean; onDown: (e: React.PointerEvent<HTMLElement>) => void; onReset: () => void }) {
  const v = dir === "cols";
  return (
    <div
      role="separator"
      aria-orientation={v ? "vertical" : "horizontal"}
      title="Drag to resize (snaps to thirds and half). Double-click for half and half."
      onPointerDown={onDown}
      onDoubleClick={onReset}
      className={clsx("group absolute z-20 touch-none", v ? "w-2 cursor-col-resize" : "h-2 cursor-row-resize")}
      style={style}
    >
      <span
        className={clsx(
          "absolute rounded-full bg-gold transition-opacity duration-150",
          v ? "inset-y-0 left-1/2 w-[2px] -translate-x-1/2" : "inset-x-0 top-1/2 h-[2px] -translate-y-1/2",
          active ? "opacity-90" : "opacity-0 group-hover:opacity-50",
        )}
      />
    </div>
  );
}
