import { LocalBadge, isLocal } from "../localChat/Local.tsx";
// How Claude chats are sorted and drawn, shared by the Chats list and the board:
// the four stages (Needs you, Working, Idle, Done), a chat's picture tile, the section
// heading that divides the stages, and the board of picture cards.

import clsx from "clsx";
import { BellRing, ChevronDown, CircleCheck, Flame, FolderKanban, ImagePlus, Moon, Star, type LucideIcon } from "lucide-react";
import { useEffect, useState } from "react";
import type { ChatColor } from "../lib/chatColors";
import { ChatSpeaker } from "./Reading";
import { imageUrl } from "../lib/chatImages";
import { byProject, groupColor, type ChatProject, type ChatProjects } from "../lib/chatProjects";
import type { ChatSession } from "../lib/types";
import { PictureImg } from "./Picture";
import { useLibrary } from "../lib/pictures";
import { PixelFlame } from "./PixelFlame";

export type StageId = "needs" | "working" | "idle" | "done";

export interface Stage {
  id: StageId;
  title: string;
  /** What the stage means, for the heading's tooltip. */
  hint: string;
  /** Accent for the heading, the divider and the cards of this stage. */
  hex: string;
  icon: LucideIcon;
}

export const STAGES: Record<StageId, Stage> = {
  needs: { id: "needs", title: "Needs you", hint: "Claude asked something or is waiting on an answer from you", hex: "var(--color-warn)", icon: BellRing },
  working: { id: "working", title: "Working", hint: "Claude is working on these right now", hex: "#ff7d45", icon: Flame },
  idle: { id: "idle", title: "Idle", hint: "Open and ready; nothing running, nothing asked", hex: "var(--color-live)", icon: Moon },
  done: { id: "done", title: "Done", hint: "Finished or stopped. Open one to read it; type to pick it back up", hex: "var(--color-faint)", icon: CircleCheck },
};

export const needsYou = (c: ChatSession) => c.running && (c.state === "blocked" || c.status === "waiting");

export function stageOf(c: ChatSession): StageId {
  if (!c.running) return "done";
  if (needsYou(c)) return "needs";
  return c.status === "busy" ? "working" : "idle";
}

export function ago(ms: number): string {
  if (!ms) return "";
  const m = Math.max(0, (Date.now() - ms) / 60000);
  if (m < 1) return "now";
  if (m < 60) return `${Math.floor(m)}m`;
  if (m < 48 * 60) return `${Math.floor(m / 60)}h`;
  return `${Math.floor(m / 1440)}d`;
}

/** Last part of the chat's folder, as its project name. */
export const folderName = (cwd: string) => cwd.split(/[\\/]/).filter(Boolean).pop() ?? "";

/** The object URL of a chat picture ("" until it is read, or when there is none). */
function usePictureUrl(path?: string): string {
  const [url, setUrl] = useState("");
  useEffect(() => {
    let live = true;
    setUrl("");
    if (path) imageUrl(path).then((u) => live && setUrl(u), () => {});
    return () => { live = false; };
  }, [path]);
  return url;
}

/** A chat's picture as a square tile; without one, the stage's icon on a quiet tile. */
export function ChatThumb({ path, stage, size, className }: { path?: string; stage: StageId; size: number; className?: string }) {
  const url = usePictureUrl(path);
  const moving = useLibrary((l) => (path ? l.moving[path] : undefined));
  const s = STAGES[stage];
  const Icon = s.icon;
  return (
    <span className={clsx("relative shrink-0 grid place-items-center overflow-hidden bg-night", className)} style={{ width: size, height: size }}>
      {url ? <PictureImg src={url} moving={moving} className="w-full h-full object-cover" /> : <Icon size={Math.round(size * 0.42)} style={{ color: s.hex }} className={stage === "done" ? "opacity-70" : undefined} />}
    </span>
  );
}

/** A divider: a colored title, how many chats, and a line across. Click folds what is under it. */
export function GroupHead({ title, hint, hex, icon: Icon, count, open, onToggle, sticky, plain }: { title: string; hint: string; hex: string; icon: LucideIcon; count: number; open: boolean; onToggle: () => void; sticky?: boolean; plain?: boolean }) {
  return (
    <button
      onClick={onToggle}
      aria-expanded={open}
      title={`${hint}. Click to ${open ? "fold" : "unfold"}.`}
      className={clsx("group w-full flex items-center gap-2 px-4 py-2 text-left", sticky && "sticky top-0 z-20 bg-night/95 backdrop-blur")}
    >
      <ChevronDown size={13} className={clsx("text-faint transition-transform", !open && "-rotate-90")} />
      <Icon size={13} style={{ color: hex }} />
      <span className={clsx("text-[12.5px] font-semibold", !plain && "tracking-wide uppercase")} style={{ color: hex }}>{title}</span>
      <span className="min-w-5 h-[18px] px-1.5 rounded-full grid place-items-center text-[11px] num text-moon" style={{ background: `color-mix(in srgb, ${hex} 22%, transparent)` }}>{count}</span>
      <span className="flex-1 h-px" style={{ background: `color-mix(in srgb, ${hex} 35%, transparent)` }} />
    </button>
  );
}

/** The divider between stages. */
export function SectionHead({ stage, count, open, onToggle, sticky }: { stage: StageId; count: number; open: boolean; onToggle: () => void; sticky?: boolean }) {
  const s = STAGES[stage];
  return <GroupHead title={s.title} hint={s.hint} hex={s.hex} icon={s.icon} count={count} open={open} onToggle={onToggle} sticky={sticky} />;
}

/** The heading of the starred chats, above the stages. */
export const StarredHead = (p: { count: number; open: boolean; onToggle: () => void; sticky?: boolean }) => (
  <GroupHead title="Starred" hint="Chats you keep on top. Right-click a chat to star it" hex="var(--color-gold)" icon={Star} {...p} />
);

/** The heading of a group in the list or on the board. */
export const StageHead = ({ stage, ...p }: { stage: StageId | "starred"; count: number; open: boolean; onToggle: () => void; sticky?: boolean }) =>
  stage === "starred" ? <StarredHead {...p} /> : <SectionHead stage={stage} {...p} />;

/** The chat's project as a small tag, in the color of its group. */
export function ProjectChip({ project, className }: { project: ChatProject; className?: string }) {
  const hex = groupColor(project.group);
  return (
    <span
      title={`${project.name} (${project.group})${project.manual ? ", picked by you" : ", worked out from the folders this chat used"}`}
      className={clsx("inline-flex items-center gap-1 max-w-[46%] shrink-0 h-[17px] px-1.5 rounded-md text-[10.5px] leading-none", className)}
      style={{ color: hex, background: `color-mix(in srgb, ${hex} 16%, transparent)` }}
    >
      <span className="w-1.5 h-1.5 rounded-full shrink-0" style={{ background: hex }} />
      <span className="truncate">{project.name}</span>
    </span>
  );
}

export interface BoardGroup {
  /** "starred" holds the starred chats of every stage. */
  stage: StageId | "starred";
  items: ChatSession[];
}

function Card({ c, stage, starred, thumb, color, project, onOpen, onMenu, onPicture }: { c: ChatSession; stage: StageId; starred: boolean; thumb?: string; color?: ChatColor; project?: ChatProject; onOpen: () => void; onMenu: (e: React.MouseEvent) => void; onPicture: () => void }) {
  const s = STAGES[stage];
  const Icon = s.icon;
  const url = usePictureUrl(thumb);
  return (
    <div
      role="button"
      tabIndex={0}
      onClick={onOpen}
      onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), onOpen())}
      onContextMenu={onMenu}
      title="Open this chat. Right-click for more."
      className="group relative text-left rounded-xl overflow-hidden bg-panel border cursor-pointer transition hover:-translate-y-0.5 hover:shadow-lg hover:shadow-black/30 focus-visible:outline-2"
      style={{ borderColor: stage === "done" || stage === "idle" ? "var(--color-line)" : `color-mix(in srgb, ${s.hex} 55%, var(--color-line))` }}
    >
      <div className="relative h-[128px] bg-night overflow-hidden">
        {url ? (
          <img src={url} alt="" draggable={false} className={clsx("w-full h-full object-cover", stage === "done" && "opacity-70 saturate-[.6]")} />
        ) : (
          <div className="w-full h-full grid place-items-center" style={{ background: `radial-gradient(circle at 50% 120%, color-mix(in srgb, ${s.hex} 26%, transparent), transparent 70%)` }}>
            <Icon size={34} style={{ color: s.hex }} className="opacity-60" />
          </div>
        )}
        {stage === "working" && <PixelFlame height={36} className="opacity-90" />}
        {color && <span className="absolute left-0 top-0 bottom-0 w-1" style={{ background: color.hex }} title={`${color.name} chat`} />}
        {!thumb && (
          <button
            title="Give this chat a picture"
            onClick={(e) => (e.stopPropagation(), onPicture())}
            className="absolute top-2 right-2 w-7 h-7 grid place-items-center rounded-lg bg-night/70 text-dim opacity-0 group-hover:opacity-100 focus-visible:opacity-100 hover:text-gold transition"
          >
            <ImagePlus size={14} />
          </button>
        )}
      </div>
      <div className="px-3 pt-2.5 pb-3">
        <div className="flex items-center gap-1.5 text-[11.5px]" style={{ color: s.hex }}>
          <Icon size={12} />
          <span className="font-medium">{s.title}</span>
          {starred && <Star size={11} className="text-gold" fill="currentColor" role="img" aria-label="Starred" />}
          {isLocal(c) ? <LocalBadge id={c.id}/> : <ChatSpeaker c={c} className="ml-1" />}
          <span className="ml-auto text-faint num">{ago(c.updated)}</span>
        </div>
        <div className="mt-1 text-[14px] leading-snug font-medium text-moon line-clamp-2" style={color ? { color: color.hex } : undefined}>{c.name || c.id}</div>
        <div className="mt-0.5 text-[12px] text-dim truncate">{c.detail || (c.kind === "interactive" ? "Terminal / VS Code session" : " ")}</div>
        {project ? <ProjectChip project={project} className="mt-1.5 !max-w-full" /> : c.cwd && <div className="mt-1 text-[11.5px] text-faint truncate" title={c.cwd}>{folderName(c.cwd)}</div>}
      </div>
    </div>
  );
}

type BoardBy = "stage" | "project";

/** Every chat as a picture card, sorted by stage or by project. */
export function ChatBoard({ groups, projects, thumbOf, colorOf, onOpen, onMenu, onPicture }: {
  groups: BoardGroup[];
  projects: ChatProjects;
  thumbOf: (c: ChatSession) => string | undefined;
  colorOf: (c: ChatSession) => ChatColor | undefined;
  onOpen: (c: ChatSession) => void;
  onMenu: (e: React.MouseEvent, c: ChatSession) => void;
  onPicture: (c: ChatSession) => void;
}) {
  const [folded, setFolded] = useState<Record<string, boolean>>({});
  const [by, setBy] = useState<BoardBy>(() => (localStorage.getItem("hangar.boardBy") === "project" ? "project" : "stage"));
  const pick = (b: BoardBy) => {
    setBy(b);
    try {
      localStorage.setItem("hangar.boardBy", b);
    } catch {
      // Not remembered this time.
    }
  };
  const starred = new Set(groups.find((g) => g.stage === "starred")?.items.map((c) => c.id));
  const total = groups.reduce((n, g) => n + g.items.length, 0);
  const card = (c: ChatSession) => (
    <Card key={c.id} c={c} stage={stageOf(c)} starred={starred.has(c.id)} thumb={thumbOf(c)} color={colorOf(c)} project={(c.session_id && projects[c.session_id]) || projects[c.id]} onOpen={() => onOpen(c)} onMenu={(e) => onMenu(e, c)} onPicture={() => onPicture(c)} />
  );
  const grid = (items: ChatSession[]) => (
    <div className="mt-1 grid gap-3" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(210px, 1fr))" }}>{items.map(card)}</div>
  );
  const toggle = (key: string) => setFolded((f) => ({ ...f, [key]: !f[key] }));
  // By project: starred chats, then chats that need you or are working come first inside each project.
  const rank: Record<StageId, number> = { needs: 0, working: 1, idle: 2, done: 3 };
  const sections =
    by === "stage"
      ? groups.filter((g) => g.items.length).map((g) => ({ key: g.stage, head: <StageHead stage={g.stage} count={g.items.length} open={!folded[g.stage]} onToggle={() => toggle(g.stage)} />, items: g.items }))
      : byProject(groups.flatMap((g) => g.items), projects).map((g) => {
          const key = "p:" + (g.project?.name ?? "");
          const items = [...g.items].sort((a, b) => Number(starred.has(b.id)) - Number(starred.has(a.id)) || rank[stageOf(a)] - rank[stageOf(b)] || b.updated - a.updated);
          return {
            key,
            head: (
              <GroupHead
                plain
                title={g.project?.name ?? "No project"}
                hint={g.project ? `${g.project.group}. ${g.project.path}` : "Chats that are not about one of your projects"}
                hex={g.project ? groupColor(g.project.group) : "var(--color-faint)"}
                icon={FolderKanban}
                count={items.length}
                open={!folded[key]}
                onToggle={() => toggle(key)}
              />
            ),
            items,
          };
        });
  return (
    <div className="h-full overflow-y-auto">
      <div className="px-6 pt-8 pb-8 max-w-[1400px]">
        <div className="flex items-end gap-3 px-1 mb-3">
          <h2 className="text-[26px] leading-none font-semibold tracking-[-0.02em]" style={{ fontVariationSettings: '"wdth" 90' }}>Board</h2>
          <p className="flex-1 min-w-0 truncate text-dim text-[13px] pb-0.5">{total ? "Everything Claude has on the go, at a glance. Click a card to open its chat." : "No chats yet. Start one with New chat."}</p>
          <div className="flex shrink-0 rounded-lg border border-line overflow-hidden text-[12.5px]" role="group" aria-label="Sort the board">
            {(["stage", "project"] as const).map((b) => (
              <button key={b} aria-pressed={by === b} onClick={() => pick(b)} title={b === "stage" ? "Sort by what each chat is doing" : "Sort by the project each chat is about"} className={clsx("h-7 px-3", by === b ? "bg-raise text-gold" : "text-dim hover:text-moon")}>
                {b === "stage" ? "By stage" : "By project"}
              </button>
            ))}
          </div>
        </div>
        {sections.map((sec) => (
          <section key={sec.key} className="mb-4">
            <div className="-mx-3">{sec.head}</div>
            {!folded[sec.key] && grid(sec.items)}
          </section>
        ))}
        <p className="px-1 pt-2 text-faint text-[12.5px]">Right-click a chat for its project, picture, color and name. Hangar works out the project from the folders a chat worked in; a project's picture shows on all of its chats.</p>
      </div>
    </div>
  );
}
