import clsx from "clsx";
import type { CSSProperties, ReactNode } from "react";

// The title bar's condensed meters, each reading is a small
// label and a clear number on one line with a thin bar under it, and related readings sit together in
// one outlined box (Claude, Codex, CPU + RAM, GPU + VRAM). Bars ease to each new reading
// (.meter-fill); a bar keeps its own colour until the reading nears a limit, then turns amber or red.

export type Tone = "warn" | "bad" | null;

export const clampPct = (v: number) => Math.max(0, Math.min(100, Number.isFinite(v) ? v : 0));

/** Amber at `amber`, red at `red`, otherwise null. */
export const toneAt = (v: number | null | undefined, amber: number, red: number): Tone =>
  v === null || v === undefined ? null : v >= red ? "bad" : v >= amber ? "warn" : null;

const TONE_COLOR = { warn: "var(--color-warn)", bad: "var(--color-bad)" } as const;

/** Bars with no hue of their own (Claude and Codex usage). */
export const NEUTRAL_BAR = "color-mix(in srgb, var(--color-moon) 72%, var(--color-dim))";

/** "4.2/24": GB used, then the total in GB, smaller and faint. */
export function GbOf({ used, total }: { used: number; total: number }) {
  return (
    <>
      {(used / 1024).toFixed(1)}
      <span className="text-[10.5px] font-normal text-faint">/{(total / 1024).toFixed(0)}</span>
    </>
  );
}

interface CellProps {
  label: ReactNode;
  value: ReactNode;
  /** Bar fill, 0-100. */
  pct: number;
  /** The bar's own colour while the reading is not near a limit. */
  color?: string;
  tone?: Tone;
  /** Fixed width in px for values whose length changes (GB figures). Others fit their label, and the
   *  number keeps a minimum width so the strip doesn't shift as it changes. */
  width?: number;
  title?: string;
  id?: string;
  active?: boolean;
  dim?: boolean;
  onClick?: () => void;
}

/** One reading: label and number on top, a thin bar under them. A button when it has onClick. */
export function MeterCell({ label, value, pct, color = NEUTRAL_BAR, tone = null, width, title, id, active, dim, onClick }: CellProps) {
  const hue = tone ? TONE_COLOR[tone] : null;
  const style: CSSProperties | undefined = width ? { width } : undefined;
  const body = (
    <>
      <span className="flex items-baseline justify-between gap-2 leading-none">
        <span className="text-[11px] text-dim whitespace-nowrap truncate max-w-[96px]">{label}</span>
        <span className="min-w-[2.6em] text-right text-[13px] font-semibold num whitespace-nowrap" style={{ color: hue ?? "var(--color-moon)" }}>
          {value}
        </span>
      </span>
      <span className="block h-1 rounded-full bg-raise overflow-hidden">
        <span className="transition-[width,background-color] duration-700 block h-full rounded-full" style={{ width: `${clampPct(pct)}%`, background: hue ?? color }} />
      </span>
    </>
  );
  const cls = clsx(
    "h-8 flex flex-col justify-center gap-[5px] px-1.5 rounded-md text-left shrink-0 transition-[opacity,background-color]",
    onClick && "hover:bg-raise",
    active && "bg-raise",
    dim && "opacity-50",
  );
  return onClick ? (
    <button id={id} title={title} onClick={onClick} className={cls} style={style}>
      {body}
    </button>
  ) : (
    <span id={id} title={title} className={cls} style={style}>
      {body}
    </span>
  );
}

interface BoxProps {
  /** Small caps name on the left, for boxes whose cells don't name themselves (Claude, Codex). */
  label?: string;
  /** Below 1600 px the name gives way to a dot in this colour, to keep the title bar from overflowing. */
  dot?: string;
  children: ReactNode;
  title?: string;
  id?: string;
  active?: boolean;
  dim?: boolean;
  /** The whole box is one button (Claude opens its usage panel). */
  onClick?: () => void;
  advanced?: boolean;
  className?: string;
}

/** An outlined group of related readings. */
export function MeterBox({ label, dot, children, title, id, active, dim, onClick, advanced, className }: BoxProps) {
  const cls = clsx(
    "flex items-center h-9 px-0.5 rounded-lg border border-line bg-night/50 shrink-0 transition-[opacity,background-color]",
    onClick && "hover:bg-raise/50",
    active && "bg-raise/60",
    dim && "opacity-50",
    className,
  );
  const inner = (
    <>
      {label && (
        <span className={clsx("bar-label pl-1.5 pr-0.5 text-[9.5px] font-semibold uppercase tracking-[.12em] text-faint select-none", dot && "inline")}>
          {label}
        </span>
      )}
      {dot && <span aria-hidden className="bar-dot ml-1.5 mr-0.5 w-1.5 h-1.5 rounded-full shrink-0 min-[1600px]:hidden" style={{ background: dot }} />}
      {children}
    </>
  );
  return onClick ? (
    <button id={id} aria-label={label ? `${label} usage. ${title ?? ""}` : undefined} aria-expanded={active} title={title} onClick={onClick} className={cls} data-advanced={advanced || undefined}>
      {inner}
    </button>
  ) : (
    <div id={id} title={title} className={cls} data-advanced={advanced || undefined}>
      {inner}
    </div>
  );
}
