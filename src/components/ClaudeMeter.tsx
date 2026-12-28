import { useMeterBars } from "./MeterBars";
import { liveModels, modelKey } from "../lib/usageLimits";
import { invoke } from "@tauri-apps/api/core";
import { MeterBox, MeterCell, toneAt } from "./MiniMeter";
import { fresher, type UsageLimits } from "../lib/usageLimits";
import { useEffect, useState } from "react";
import { inTauri } from "../lib/api";
import { UsagePanel } from "./UsagePanel";

// Reads %APPDATA%\app.hangar.desktop\claude-usage.json (written by tools/claude-usage-statusline.mjs
// from Claude Code's status line). Read-only: no credentials, no usage API.

interface UsageWindow {
  pct: number;
  resets_at?: number | null;
}
interface ClaudeUsage {
  five_hour?: UsageWindow | null;
  seven_day?: UsageWindow | null;
  updated_at?: number | null;
  age_secs: number;
}

const fetchLimitsSaved = (): Promise<UsageLimits | null> => (inTauri ? invoke<UsageLimits | null>("claude_usage_limits_saved") : Promise.resolve(null));

const POLL_MS = 30_000;
const STALE_SECS = 30 * 60;

/** Browser preview: ?usage=87,5 (weekly, 5-hour; "-" = unknown), ?usage=stale, ?usage=none. */
function mockUsage(): ClaudeUsage | null {
  const q = new URLSearchParams(location.search).get("usage") ?? "87,5";
  if (q === "none") return null;
  const now = Date.now() / 1000;
  const [wk, fh] = (q === "stale" ? "87,5" : q).split(",");
  const win = (v: string | undefined, hours: number) => (v && v !== "-" ? { pct: Number(v), resets_at: Math.floor(now + hours * 3600) } : null);
  const age = q === "stale" ? 3 * 3600 : 120;
  return { seven_day: win(wk, 60), five_hour: win(fh, 3), updated_at: Math.floor(now - age), age_secs: age };
}

const fetchUsage = (): Promise<ClaudeUsage | null> => (inTauri ? invoke<ClaudeUsage | null>("claude_usage") : Promise.resolve(mockUsage()));

/** A window whose reset time has passed is unknown until the next status line update. */
function live(w: UsageWindow | null | undefined, now: number) {
  if (!w || typeof w.pct !== "number") return null;
  if (w.resets_at && w.resets_at <= now) return null;
  return w;
}

function resetText(epoch: number | null | undefined, withDay: boolean) {
  if (!epoch) return "";
  const d = new Date(epoch * 1000);
  const time = d.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
  const sameDay = d.toDateString() === new Date().toDateString();
  return ` (resets ${withDay || !sameDay ? d.toLocaleDateString("en-US", { weekday: "short" }) + " " : ""}${time})`;
}

function agoText(secs: number) {
  if (secs < 60) return "just now";
  const m = Math.round(secs / 60);
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  return h < 48 ? `${h} h ago` : `${Math.round(h / 24)} days ago`;
}

const pctText = (w: UsageWindow | null) => (w ? `${Math.round(w.pct)}%` : "--");

/** Title-bar Claude usage: weekly and five-hour usage from local snapshots. */
export function ClaudeMeter() {
  const [usage, setUsage] = useState<ClaudeUsage | null>(null);
  const bars = useMeterBars("claude");
  const [loaded, setLoaded] = useState(false);
  const [open, setOpen] = useState(false);
  const [limits, setLimits] = useState<UsageLimits | null>(null);
  const [, setTick] = useState(0);

  useEffect(() => {
    let alive = true;
    const tick = () => {
      if (document.hidden) return;
      void fetchLimitsSaved().then((l) => { if (alive && l) setLimits((prev) => prev && prev.at >= l.at ? prev : l); }).catch(() => {});
      fetchUsage()
        .then((u) => {
          if (!alive) return;
          // Keep the last values when the file vanishes; it is shown dimmed as stale.
          setUsage((prev) => u ?? (prev ? { ...prev, age_secs: Number.MAX_SAFE_INTEGER } : null));
          setLoaded(true);
          setTick((n) => n + 1);
        })
        .catch(() => alive && setLoaded(true));
    };
    tick();
    const t = setInterval(tick, POLL_MS);
    document.addEventListener("visibilitychange", tick);
    return () => {
      alive = false;
      clearInterval(t);
      document.removeEventListener("visibilitychange", tick);
    };
  }, []);

  const now = Date.now() / 1000;
  const week = fresher(limits?.seven_day, live(usage?.seven_day, now), now);
  const five = fresher(limits?.five_hour, live(usage?.five_hour, now), now);
  const limitsAge = limits ? Math.max(0, now - limits.at) : Number.MAX_SAFE_INTEGER;
  const stale = (!usage || usage.age_secs > STALE_SECS) && limitsAge > STALE_SECS;
  const age = Math.min(usage?.age_secs ?? Number.MAX_SAFE_INTEGER, limitsAge);

  const models = liveModels(limits, now);
  const cells = [
    { key: "week", label: "Week", w: week },
    ...models.map((m) => ({ key: modelKey(m.name), label: m.name, w: m })),
    { key: "five", label: "5h", w: five },
  ].filter((c) => bars.visible(c.key, !c.key.startsWith("model:")));
  const lines = [
    ...models.map((m) => m.name + " weekly " + pctText(m) + resetText(m.resets_at, true)),
    `Weekly: ${pctText(week)}${week ? resetText(week.resets_at, true) : ""}`,
    `5-hour: ${pctText(five)}${five ? resetText(five.resets_at, false) : ""}`,
    age < Number.MAX_SAFE_INTEGER ? `updated ${agoText(age)}` : "",
  ].filter(Boolean);
  const title = !loaded
    ? "Claude usage: reading"
    : stale
      ? `No fresh Claude usage reading${usage || limits ? `\nLast seen: ${lines.join(" / ")}` : ""}`
      : lines.join(" / ");

  return (
    <>
    <MeterBox
      id="hangar-claude-meter"
      label="Claude"
      dot="#d97757"
      onClick={() => setOpen((o) => !o)}
      active={open}
      dim={stale}
      title={`${title}\nClick for model details and a fresh reading`}
    >
      {cells.map(({ key, label, w }) => (
        <MeterCell key={key} label={label} value={pctText(w)} pct={w?.pct ?? 0}
          tone={stale ? null : toneAt(w?.pct, 70, 90)} dim={key.startsWith("model:") && limitsAge > STALE_SECS} />
      ))}
      {!cells.length && <span className="px-1.5 text-xs text-dim"><span className="min-[1600px]:hidden">Claude </span>▾</span>}
    </MeterBox>
    {open && (
      <UsagePanel
        bars={bars}
        limits={limits}
        keep={(l) => setLimits((prev) => prev && prev.at > l.at ? prev : l)}
        week={week}
        five={five}
        anchor="hangar-claude-meter"
        onClose={() => {
          setOpen(false);
          void fetchLimitsSaved().then((l) => l && setLimits((prev) => (prev && prev.at >= l.at ? prev : l))).catch(() => {});
        }}
      />
    )}
    </>
  );
}
