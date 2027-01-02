import { GasSwitch } from "./GasSaving";
import { MeterCheck, MeterHint, type MeterBars } from "./MeterBars";
import { modelKey } from "../lib/usageLimits";
import { FriendsUsage } from "./FriendsUsage";
import { invoke } from "@tauri-apps/api/core";
import { RefreshCw, X } from "lucide-react";
import { useEffect, useLayoutEffect, useState } from "react";
import { errText, inTauri } from "../lib/api";
import { useStore } from "../lib/store";
import { liveModels, type UsageLimits } from "../lib/usageLimits";
import { estimateSplit, type FamilyBuckets, type UsagePoint } from "../lib/usageSplit";

// The panel behind the title-bar Claude meter: the account's limits (all models, then each model
// with its own weekly limit, such as Fable), then where this week's tokens went, machine by machine. Each machine counts its own Claude Code transcripts
// (tools/claude-usage-scan.mjs, run by Rust `claude_usage_machines`).

export interface UsageWindow {
  pct: number;
  resets_at?: number | null;
}

interface Tokens {
  messages: number;
  input: number;
  output: number;
  cache_write: number;
  cache_read: number;
  /** What these tokens cost at Claude's list prices, in dollars (the scan works it out). */
  weight?: number;
}
interface Scan extends Tokens {
  /** This PC only: cost per model family per 10 minutes, family -> start epoch seconds -> dollars. */
  buckets?: FamilyBuckets;
  /** Cost per model family in the window, in dollars. */
  families?: Record<string, number>;
  host: string;
  sessions: number;
  last_at: number;
  models: Record<string, Tokens>;
}
interface Machine {
  id: string;
  name: string;
  data: Scan | null;
  error: string;
}
interface Machines {
  since: number;
  exact: boolean;
  at: number;
  machines: Machine[];
  history?: UsagePoint[];
}

const PANEL_W = 560;

/** What a count of tokens cost, to compare machines and models with each other. The scan prices
 * each reply; the fallback (Fable's list prices per token) is only for a count without one. */
export const weight = (t: Tokens) => t.weight ?? (8 * t.input + 40 * t.output + 14 * t.cache_write + 0.2 * t.cache_read) / 1e6;

export function tokens(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(2)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(n >= 1e8 ? 0 : 1)}M`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(n >= 1e5 ? 0 : 1)}k`;
  return String(Math.round(n));
}

const modelName = (id: string) => id.replace(/^claude-/, "").replace(/-(\d+)-(\d+)$/, " $1.$2").replace(/^./, (c) => c.toUpperCase());

function when(epoch: number, withDay = true) {
  const d = new Date(epoch * 1000);
  const time = d.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
  return withDay ? `${d.toLocaleDateString("en-US", { weekday: "short", month: "short", day: "numeric" })}, ${time}` : time;
}

function mockMachines(): Machines {
  const now = Math.floor(Date.now() / 1000);
  // ?split=learning shows the panel before enough readings are logged.
  const learning = new URLSearchParams(location.search).get("split") === "learning";
  const reset = now + 86400;
  const history: UsagePoint[] = learning
    ? [{ t: now - 3000, pct: 76, resets_at: reset }, { t: now - 600, pct: 78, resets_at: reset }]
    : [{ t: now - 6000, pct: 60, resets_at: reset }, { t: now - 3000, pct: 66, resets_at: reset }, { t: now - 600, pct: 78, resets_at: reset }];
  const buckets = { fable: Object.fromEntries(Array.from({ length: 10 }, (_, i) => [String(Math.floor((now - 6000 + i * 600) / 600) * 600), 15])) };
  const t = (messages: number, output: number): Tokens => ({ messages, input: messages * 2, output, cache_write: output * 5, cache_read: output * 280 });
  return {
    since: now - 6 * 86400,
    exact: true,
    at: now,
    history,
    machines: [
      { id: "pc", name: "This PC", error: "", data: { host: "my-pc", sessions: 414, last_at: now - 60, buckets, families: { fable: 600, opus: 60 }, ...t(5739, 7_457_221), weight: 660, models: { "claude-opus-5-5": t(3777, 5_648_141), "claude-fable-5-2": t(1545, 1_692_241), "claude-haiku-5-5": t(400, 107_352) } } },
    ],
  };
}

/** Browser preview: ?limits=61 (Fable's weekly %), ?limits=none (no per-model limit), ?limits=fail. */
function mockLimits(): UsageLimits {
  const q = new URLSearchParams(location.search).get("limits") ?? "61";
  if (q === "fail") throw new Error("Claude Code took too long to report the limits");
  const now = Math.floor(Date.now() / 1000);
  return { at: now, models: q === "none" ? [] : [{ name: "Fable", pct: Number(q), resets_at: now + 60 * 3600 }] };
}

const fetchLimits = (force: boolean): Promise<UsageLimits> => (inTauri ? invoke<UsageLimits>("claude_usage_limits", { force }) : new Promise((r, no) => setTimeout(() => { try { r(mockLimits()); } catch (e) { no(e); } }, 900)));
const fetchLimitsSaved = (): Promise<UsageLimits | null> => (inTauri ? invoke<UsageLimits | null>("claude_usage_limits_saved") : Promise.resolve(null));

const fetchMachines = (force: boolean): Promise<Machines> => (inTauri ? invoke<Machines>("claude_usage_machines", { force }) : new Promise((r) => setTimeout(() => r(mockMachines()), 400)));

function Limit({ label, w, withDay, note, title, bars, metric }: { bars?: MeterBars; metric?: string; label: string; w: UsageWindow | null; withDay: boolean; note?: string; title?: string }) {
  const pct = w ? Math.max(0, Math.min(100, w.pct)) : 0;
  const tone = pct >= 90 ? "var(--color-bad)" : pct >= 70 ? "var(--color-warn)" : "var(--color-live)";
  return (
    <div className="flex-1 min-w-0" title={title}>
      <div className="flex flex-col gap-0.5 text-[12px]">
        {bars && metric
          ? <MeterCheck bars={bars} metric={metric} label={label} initial={!metric.startsWith("model:")} />
          : <span className="text-faint truncate">{label}</span>}
        <span className="text-[20px] font-semibold num">{w ? `${Math.round(w.pct)}%` : "--"}</span>
      </div>
      <div className="mt-1 h-1.5 rounded-full bg-raise overflow-hidden">
        <div className="h-full rounded-full" style={{ width: `${pct}%`, background: tone }} />
      </div>
      <div className="mt-1 text-[11.5px] text-faint truncate">{w?.resets_at ? `Resets ${when(w.resets_at, withDay)}` : w ? "" : (note ?? "Not reported right now")}</div>
    </div>
  );
}

function Stat({ label, value, title }: { label: string; value: string; title?: string }) {
  return (
    <div title={title} className="min-w-0">
      <div className="text-[11px] text-faint truncate">{label}</div>
      <div className="text-[13.5px] num">{value}</div>
    </div>
  );
}

function MachineCard({ m, share }: { m: Machine; share: number | null }) {
  const d = m.data;
  const models = d ? Object.entries(d.models).sort((a, b) => weight(b[1]) - weight(a[1])) : [];
  const mine = d ? weight(d) : 0;
  return (
    <div className="rounded-xl border border-line bg-night/60 px-3.5 py-3">
      <div className="flex items-baseline gap-2">
        <span className="font-medium">{m.name}</span>
        {d && <span className="text-[11.5px] text-faint truncate">{d.host}</span>}
        <span className="flex-1" />
        {d && share !== null && (
          <span className="text-[13px] num" title="This machine's part of the tokens counted across the machines listed here, weighted by what each kind of token costs">
            <span className="text-[17px] font-semibold">{Math.round(share * 100)}%</span> <span className="text-faint">of counted use</span>
          </span>
        )}
      </div>
      {m.error && <p className="mt-1.5 text-[12.5px] text-warn">{m.error}</p>}
      {d && d.messages === 0 && <p className="mt-1.5 text-[12.5px] text-dim">No Claude Code replies here in this window.</p>}
      {d && d.messages > 0 && (
        <>
          {share !== null && (
            <div className="mt-2 h-1.5 rounded-full bg-raise overflow-hidden">
              <div className="h-full rounded-full bg-gold" style={{ width: `${Math.max(1, share * 100)}%` }} />
            </div>
          )}
          <div className="mt-2.5 grid grid-cols-5 gap-2">
            <Stat label="Output" value={tokens(d.output)} title={`${d.output.toLocaleString()} tokens Claude wrote`} />
            <Stat label="Input" value={tokens(d.input)} title={`${d.input.toLocaleString()} fresh input tokens`} />
            <Stat label="Cache written" value={tokens(d.cache_write)} title={`${d.cache_write.toLocaleString()} tokens saved to the prompt cache`} />
            <Stat label="Cache read" value={tokens(d.cache_read)} title={`${d.cache_read.toLocaleString()} tokens re-read from the prompt cache (the conversation so far, each turn)`} />
            <Stat label="Replies" value={`${d.messages.toLocaleString()}`} title={`${d.sessions} sessions, last reply ${when(d.last_at)}`} />
          </div>
          {models.length > 0 && (
            <div className="mt-2.5 space-y-1">
              {models.map(([id, t]) => (
                <div key={id} className="flex items-center gap-2 text-[12px]">
                  <span className="w-24 truncate text-dim">{modelName(id)}</span>
                  <div className="flex-1 h-1 rounded-full bg-raise overflow-hidden">
                    <div className="h-full rounded-full bg-dim" style={{ width: `${mine ? Math.max(1, (weight(t) / mine) * 100) : 0}%` }} />
                  </div>
                  <span className="w-28 text-right num text-faint">
                    {tokens(t.output)} out · {t.messages.toLocaleString()}
                  </span>
                </div>
              ))}
            </div>
          )}
        </>
      )}
    </div>
  );
}

export function UsagePanel({ week, five, anchor, onClose, bars, limits, keep }: { bars: MeterBars; limits: UsageLimits | null; keep: (limits: UsageLimits) => void; week: UsageWindow | null; five: UsageWindow | null; anchor: string; onClose: () => void }) {
  const [data, setData] = useState<Machines | null>(null);
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const [limitsErr, setLimitsErr] = useState("");
  const [limitsBusy, setLimitsBusy] = useState(false);
  const [left, setLeft] = useState(240);

  useLayoutEffect(() => {
    const r = document.getElementById(anchor)?.getBoundingClientRect();
    const w = Math.min(PANEL_W, window.innerWidth - 24);
    if (r) setLeft(Math.max(12, Math.min(r.left - 8, window.innerWidth - w - 12)));
  }, [anchor]);

  // Claude Code is asked for the limits (about 5 seconds); the last answer shows meanwhile.
  async function loadLimits(force: boolean) {
    setLimitsBusy(true);
    setLimitsErr("");
    try {
      keep(await fetchLimits(force));
    } catch (e) {
      setLimitsErr(errText(e));
    } finally {
      setLimitsBusy(false);
    }
  }

  async function load(force: boolean) {
    void loadLimits(force);
    setBusy(true);
    setErr("");
    try {
      setData(await fetchMachines(force));
    } catch (e) {
      setErr(errText(e));
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => {
    void fetchLimitsSaved().then((l) => l && keep(l)).catch(() => {});
    void load(false);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const now = Date.now() / 1000;
  // The parent has already reconciled the live and saved windows.
  const weekNow = week;
  const fiveNow = five;
  const models = liveModels(limits, now);
  const counted = (data?.machines ?? []).reduce((n, m) => n + (m.data ? weight(m.data) : 0), 0);
  const pc = data?.machines.find((m) => m.id === "pc")?.data;
  const split = data && pc && weekNow ? estimateSplit(data.history ?? [], pc.buckets ?? {}, weekNow.pct, pc.families ?? {}) : null;

  return (
    <div className="fixed inset-0 z-40" onMouseDown={onClose}>
      <div
        onMouseDown={(e) => e.stopPropagation()}
        style={{ left, width: PANEL_W }}
        className="absolute top-12 max-w-[calc(100vw-24px)] max-h-[82vh] flex flex-col rounded-2xl border border-line bg-panel shadow-[0_24px_80px_-20px_rgba(0,0,0,.75)] overflow-hidden text-moon text-[13px]"
      >
        <div className="flex items-center gap-2 px-4 h-12 border-b border-line shrink-0">
          <span className="font-medium flex-1">Claude usage</span>
          <button
            title="What each project and chat used, Claude and Codex"
            onClick={() => {
              onClose();
              useStore.getState().go({ type: "tokens" });
            }}
            className="h-7 px-2.5 rounded-md text-[12.5px] text-gold hover:bg-raise"
          >
            By project and chat
          </button>
          <button title="Count again" disabled={busy || limitsBusy} onClick={() => void load(true)} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise disabled:opacity-40">
            <RefreshCw size={14} className={busy || limitsBusy ? "animate-spin" : undefined} />
          </button>
          <button title="Close" onClick={onClose} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise">
            <X size={15} />
          </button>
        </div>
        <div className="overflow-y-auto px-4 py-3.5 space-y-3.5">
          <div>
            <MeterHint bars={bars} />
            <div className="grid gap-3" style={{gridTemplateColumns: "repeat(auto-fit, minmax(124px, 1fr))"}}>
              <Limit bars={bars} metric="week" label="Week · all models" w={weekNow} withDay title="Everything you use on any model this week" />
              {models.map((m) => (
                <Limit bars={bars} metric={modelKey(m.name)} key={m.name} label={`Week · ${m.name}`} w={m} withDay title={`${m.name} has its own weekly limit, counted separately from the all-models one`} />
              ))}
              {models.length === 0 && limitsBusy && <Limit label="Week · by model" w={null} withDay note="Asking Claude Code…" />}
              <Limit bars={bars} metric="five" label="5 hours" w={fiveNow} withDay={false} />
            </div>
            <p className="mt-2 text-[12px] text-faint">
              These are your whole Claude account: every machine, the phone app and claude.ai together.
              {models.length > 0 && ` ${models.map((m) => m.name).join(" and ")} also ${models.length > 1 ? "have their" : "has its"} own weekly limit, shown next to the all-models one.`}
            </p>
            {limitsErr && <p className="mt-1 text-[12px] text-warn">Couldn't refresh the per-model limit{limits ? ` (showing the reading from ${when(limits.at)})` : ""}: {limitsErr}</p>}
          </div>
          {split && weekNow && (
            <div className="border-t border-line pt-3">
              <div className="font-medium">This PC vs everything else</div>
              {split.ready ? (
                <>
                  <div className="mt-2 flex h-2.5 rounded-full bg-raise overflow-hidden" title="The filled part is this week's use so far; the rest of the bar is what's left of the weekly limit">
                    <div className="h-full bg-gold" style={{ width: `${split.pc}%` }} />
                    <div className="h-full bg-[#5aaeff]" style={{ width: `${split.other}%` }} />
                  </div>
                  <div className="mt-2 flex gap-5 text-[13px]">
                    <span className="flex items-center gap-1.5">
                      <span className="w-2 h-2 rounded-full bg-gold" /> This PC <span className="font-semibold num">about {Math.round(split.pc)}%</span>
                    </span>
                    <span className="flex items-center gap-1.5">
                      <span className="w-2 h-2 rounded-full bg-[#5aaeff]" /> Everything else <span className="font-semibold num">about {Math.round(split.other)}%</span>
                    </span>
                  </div>
                  <p className="mt-1.5 text-[12px] text-faint">
                    An estimate out of this week's {Math.round(weekNow.pct)}%. Hangar compares how far the weekly number rose with what this PC used at the same time, model by model; what this PC can't account for is your other machines, the Claude phone and desktop apps and claude.ai. Chats you send from your phone through Hangar run here, so they count as this PC.
                  </p>
                </>
              ) : (
                <p className="mt-1.5 text-[12.5px] text-dim">
                  Still learning. Hangar needs to see the weekly number rise {split.need} points inside one week while it logs this PC's use{split.rise > 0 ? ` (${Math.round(split.rise)} so far)` : " (logging has just started)"}. After that it can say how much of the {Math.round(weekNow.pct)}% is this PC and how much is everything else.
                </p>
              )}
            </div>
          )}
          <GasSwitch className="border-t border-line pt-3" />
          <div className="border-t border-line pt-3">
            <div className="flex items-baseline gap-2">
              <span className="font-medium">By machine</span>
              {data && <span className="text-[12px] text-faint">{data.exact ? `this week, since ${when(data.since)}` : `last 7 days (the week's start isn't known right now)`}</span>}
            </div>
            <p className="mt-1 text-[12px] text-faint">Tokens counted from each machine's own Claude Code sessions. Claude reports only one % for the account, so the split below is Hangar's count, not Anthropic's.</p>
          </div>
          {!data && !err && <p className="text-dim">Counting tokens on each machine…</p>}
          {err && <p className="text-warn">{err}</p>}
          {data?.machines.map((m) => <MachineCard key={m.id} m={m} share={m.data && counted > 0 ? weight(m.data) / counted : null} />)}
          {data && <p className="text-[11.5px] text-faint">Counted {when(data.at, false)}. Not counted: the Claude phone and desktop apps, claude.ai, and any machine Hangar can't reach.</p>}
          <FriendsUsage
            mine={{
              week_pct: weekNow?.pct,
              five_hour_pct: fiveNow?.pct,
              since: data?.since,
              at: data?.at,
              output: pc?.output,
              messages: pc?.messages,
              models: Object.fromEntries(Object.entries(pc?.models ?? {}).map(([k, v]) => [k, v.output])),
            }}
          />
        </div>
      </div>
    </div>
  );
}
