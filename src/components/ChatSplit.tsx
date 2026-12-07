import clsx from "clsx";
import { ChevronDown, Columns2, Grid2x2, LayoutPanelLeft, Maximize2, MessageSquare, NotebookPen, Square, Users, X, type LucideIcon } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { crew } from "../lib/crew";
import { colorOf } from "../lib/chatColors";
import { useStore } from "../lib/store";
import type { ChatSession } from "../lib/types";
import { CrewChatBody } from "../views/CrewView";
import { openMenu, type MenuEntry } from "./ContextMenu";
import { STAGES, stageOf } from "./ChatCards";

import { EMPTY, parseSplit, placement, sideCount, type Layout, type PaneSpec } from "../lib/chatSplit";

export { placement, sideCount, type Layout, type PaneSpec };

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

type Split = ReturnType<typeof parseSplit>;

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
  const setLayout = (layout: Layout) => setSplit((s) => ({ ...s, layout }));
  const setPane = (i: number, spec: PaneSpec) => setSplit((s) => ({ ...s, panes: s.panes.map((p, j) => (j === i ? spec : p)) }));
  /** Puts something in a side pane: the first empty one showing, else the first; opens two panes if there was one. */
  const openBeside = (spec: PaneSpec) =>
    setSplit((s) => {
      const layout: Layout = s.layout === 1 ? 2 : s.layout;
      const shown = s.panes.slice(0, sideCount(layout));
      let i = shown.findIndex((p) => p.kind === "empty");
      if (i < 0) i = 0;
      return { layout, panes: s.panes.map((p, j) => (j === i ? spec : p)) };
    });
  /** A chat moved to a new session: the panes showing it follow. */
  const renameChat = (from: string, to: string) =>
    setSplit((s) => ({ ...s, panes: s.panes.map((p) => (p.kind === "chat" && p.id === from ? { kind: "chat", id: to } : p)) }));
  return { ...split, setLayout, setPane, openBeside, renameChat };
}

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

type Shared = { peer: string; owner: string; share: string; title: string; auto: boolean };

/** Chats your Crew friends share with you, asked for when the pane picker opens. */
async function sharedWithMe(): Promise<{ shared: Shared[]; note?: string }> {
  try {
    const st = await crew.status();
    if (!st.enabled) return { shared: [], note: "Crew is off (turn it on in Crew)" };
    const peers = (await crew.peers()).filter((p) => p.confirmed);
    if (!peers.length) return { shared: [], note: "No friends paired yet" };
    const lists = await Promise.all(
      peers.map((p) =>
        Promise.race([crew.remoteShares(p.id), new Promise<null>((r) => setTimeout(() => r(null), 5000))])
          .then((l) => (l ? l.shares.filter((s) => s.kind === "chat").map((s) => ({ peer: p.id, owner: l.owner || p.name, share: s.id, title: s.title, auto: s.auto })) : []))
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
  spec,
  chats,
  onPick,
  onFocus,
  renderChat,
  renderNotes,
  className,
}: {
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
