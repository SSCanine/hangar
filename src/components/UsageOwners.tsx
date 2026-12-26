import clsx from "clsx";
import { useMemo, useState } from "react";
import type { OwnerKind } from "../lib/procmatch";
import { useStore } from "../lib/store";
import { byMinute, colorsFor, leaders, OTHER, peaks, useUsage, type Use, type UsageOwner } from "../lib/usageOwners";

// "Who's using the PC": a stacked minute-by-minute chart of the last hour, what's busy right now,
// and the busy moments. Fed by the System page's readings.

const KIND: Record<OwnerKind, string> = { tool: "Tool", project: "Project folder", script: "Script", other: "Program" };
const pct = (v: number) => (v < 0.5 ? "<1%" : `${Math.round(v)}%`);
const clock = (t: number) => new Date(t).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });

/** Which tools, projects and programs are using the CPU or GPU, now and over the last hour. */
export function UsageOwnersCard() {
  const r = useUsage();
  const set = useStore((s) => s.set);
  const [metric, setMetric] = useState<"cpu" | "gpu">("cpu");
  const [hover, setHover] = useState<number | null>(null);
  const names = useMemo(() => new Map(r.owners.map((o) => [o.key, o])), [r.owners]);
  const series = useMemo(() => leaders(r.history, metric, 6), [r.history, metric]);
  const colors = useMemo(() => colorsFor(series), [series]);
  const minutes = useMemo(() => byMinute(r.history, metric), [r.history, metric]);
  const busy = useMemo(() => peaks(r.history, metric).slice(0, 6), [r.history, metric]);
  const nameOf = (k: string) => names.get(k)?.name ?? "Ended";
  const colorOf = (k: string) => colors.get(k) ?? OTHER;
  const now = [...r.now].sort((a, b) => b[metric] - a[metric]).filter((u) => u[metric] >= 0.5).slice(0, 8);
  const open = () => set({ procPanel: metric });

  const H = 140;
  const shown = hover !== null ? minutes[hover] : null;
  return (
    <section data-usage-owners className="rounded-xl border border-line bg-panel/50 p-4 min-w-0">
      <div className="flex flex-wrap items-center gap-3 mb-4">
        <h2 className="text-[13.5px] font-medium flex-1 min-w-[200px]">Who's using the PC</h2>
        <div className="flex items-center gap-0.5 p-0.5 rounded-lg bg-night/60 border border-line" role="tablist">
          {(["cpu", "gpu"] as const).map((m) => (
            <button key={m} role="tab" aria-selected={metric === m} onClick={() => setMetric(m)} className={clsx("h-6 px-2.5 rounded-md text-[12.5px]", metric === m ? "bg-raise text-moon" : "text-dim hover:text-moon")}>
              {m.toUpperCase()}
            </button>
          ))}
        </div>
      </div>

      {r.history.length < 2 ? (
        <p className="text-dim text-[13px]">Collecting: the first readings show in a few seconds, and the chart fills over the next hour while this page is open.</p>
      ) : (
        <>
          {/* Legend: always shown, so a color never has to carry the name alone. */}
          <div className="flex flex-wrap gap-x-4 gap-y-1 mb-2 text-[12px] text-dim">
            {series.map((k) => (
              <span key={k} className="flex items-center gap-1.5">
                <i className="w-2.5 h-2.5 rounded-sm" style={{ background: colorOf(k) }} />
                {nameOf(k)}
              </span>
            ))}
            <span className="flex items-center gap-1.5">
              <i className="w-2.5 h-2.5 rounded-sm" style={{ background: OTHER }} />
              Everything else
            </span>
          </div>
          <div className="relative" onMouseLeave={() => setHover(null)}>
            <div className="absolute inset-x-0 top-0 border-t border-line/60 pointer-events-none" />
            <div className="absolute inset-x-0 border-t border-line/40 pointer-events-none" style={{ top: H / 2 }} />
            <span className="absolute -top-2 right-0 text-[10.5px] text-faint num bg-panel pl-1 pointer-events-none">100%</span>
            <span className="absolute right-0 text-[10.5px] text-faint num bg-panel pl-1 pointer-events-none" style={{ top: H / 2 - 7 }}>
              50%
            </span>
            <div className="flex items-end gap-px" style={{ height: H }}>
              {minutes.map((m, i) => {
                // GPU loads are per engine, so owners can add up past 100%: scale them to fit.
                const raw = series.map((k) => ({ k, v: m.parts.get(k) ?? 0 }));
                const sum = raw.reduce((n, x) => n + x.v, 0);
                const named = sum > 100 ? raw.map((x) => ({ k: x.k, v: (x.v * 100) / sum })) : raw;
                const rest = Math.max(0, m.total - sum);
                return (
                  <div key={m.t} onMouseEnter={() => setHover(i)} className={clsx("flex-1 h-full flex flex-col-reverse gap-px cursor-default", hover === i && "bg-white/5")}>
                    {named.map(({ k, v }) => v > 0 && <div key={k} style={{ height: `${Math.min(100, v)}%`, background: colorOf(k) }} className="first:rounded-b-[2px] last:rounded-t-[2px]" />)}
                    {rest > 0.2 && <div style={{ height: `${Math.min(100, rest)}%`, background: OTHER }} className="rounded-t-[2px]" />}
                  </div>
                );
              })}
            </div>
            <div className="flex justify-between text-[10.5px] text-faint num mt-1">
              <span>{clock(minutes[0].t)}</span>
              <span>now</span>
            </div>
            {shown && (
              <div className="absolute z-10 top-2 rounded-lg border border-line bg-night/95 px-3 py-2 text-[12px] shadow-xl pointer-events-none min-w-[220px]" style={{ left: `min(calc(${(hover! / Math.max(1, minutes.length)) * 100}% + 8px), calc(100% - 240px))` }}>
                <div className="text-dim num mb-1">
                  {clock(shown.t)} · {metric.toUpperCase()} {shown.parts.size ? pct(shown.total) : "not recorded"}
                </div>
                {[...shown.parts.entries()]
                  .filter(([, v]) => v > 0)
                  .sort((a, b) => b[1] - a[1])
                  .slice(0, 5)
                  .map(([k, v]) => (
                    <div key={k} className="flex items-center gap-2">
                      <i className="w-2 h-2 rounded-sm shrink-0" style={{ background: series.includes(k) ? colorOf(k) : OTHER }} />
                      <span className="flex-1 truncate text-moon">{nameOf(k)}</span>
                      <span className="num text-dim">{pct(v)}</span>
                    </div>
                  ))}
              </div>
            )}
          </div>
        </>
      )}

      <div className="grid md:grid-cols-2 gap-6 mt-5">
        <div>
          <h3 className="text-[12px] uppercase tracking-[.12em] text-faint mb-2">Right now</h3>
          {now.length === 0 && <p className="text-dim text-[13px]">Nothing is using the {metric.toUpperCase()} much.</p>}
          <ul className="space-y-1">
            {now.map((u) => (
              <OwnerRow key={u.key} u={u} o={names.get(u.key)} metric={metric} onOpen={open} />
            ))}
          </ul>
        </div>
        <div>
          <h3 className="text-[12px] uppercase tracking-[.12em] text-faint mb-2">Busy moments, last hour</h3>
          {busy.length === 0 && <p className="text-dim text-[13px]">The {metric.toUpperCase()} hasn't gone over 70% in the last hour.</p>}
          <ul className="space-y-1.5 text-[12.5px]">
            {busy.map((p) => (
              <li key={p.t} className="num">
                <span className="text-moon">{clock(p.t)}</span> <span className="text-dim">· {pct(p.total)} ·</span>{" "}
                {p.who.map((w, i) => (
                  <span key={w.key} className="text-dim">
                    {i > 0 && ", "}
                    <span className="text-moon">{nameOf(w.key)}</span> {pct(w[metric])}
                  </span>
                ))}
              </li>
            ))}
          </ul>
        </div>
      </div>
    </section>
  );
}

function OwnerRow({ u, o, metric, onOpen }: { u: Use; o?: UsageOwner; metric: "cpu" | "gpu"; onOpen: () => void }) {
  const v = u[metric];
  return (
    <li>
      <button onClick={onOpen} title={[o?.detail, "Click to see its processes"].filter(Boolean).join("\n")} className="w-full text-left flex items-center gap-2 rounded-md px-1.5 py-1 text-[12.5px] hover:bg-raise">
        <span className="flex-1 min-w-0 truncate">
          <span className="text-moon">{o?.name ?? "Ended"}</span>{" "}
          <span className="text-faint text-[11px]">
            {o ? KIND[o.kind] : ""}
            {u.procs > 1 ? ` · ${u.procs} processes` : ""}
          </span>
        </span>
        <span className="w-24 h-1.5 rounded-full bg-line overflow-hidden shrink-0">
          <span className="block h-full rounded-full bg-dim" style={{ width: `${Math.min(100, v)}%` }} />
        </span>
        <span className="num text-dim w-10 text-right shrink-0">{pct(v)}</span>
        {metric === "gpu" && u.vram > 0 && <span className="num text-faint w-16 text-right shrink-0">{(u.vram / 1024).toFixed(1)} GB</span>}
      </button>
    </li>
  );
}
