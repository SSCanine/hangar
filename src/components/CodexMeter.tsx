import { ProfileAddress } from "./AssistantAccounts";
import { MeterCheck, MeterHint, useMeterBars } from "./MeterBars";
import { windowKey } from "../lib/usageLimits";
import { CodexDevices } from "./CodexDevices";
import { useCodexProfile, type CodexProfile } from "../lib/codexProfile";
import { invoke } from "@tauri-apps/api/core";
import { RefreshCw, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { inTauri } from "../lib/api";
import { useStore } from "../lib/store";
import { MeterBox, MeterCell, toneAt } from "./MiniMeter";

interface WindowLimit {
  minutes: number;
  pct: number;
  resets_at: number;
}

interface Usage {
  at: number;
  windows: WindowLimit[];
}

const label = (m: number) => m === 10080 ? "Week" : m % 1440 === 0 ? `${m / 1440}d` : m % 60 === 0 ? `${m / 60}h` : `${m}m`;
const when = (s: number) => new Date(s * 1000).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" });
const read = (profile: CodexProfile): Promise<Usage | null> => {
  if (inTauri) return invoke("codex_usage", { profile });
  const at = Math.floor(Date.now() / 1000);
  return Promise.resolve(new URLSearchParams(location.search).get("codex") === "none" ? null : {
    at, windows: [{ minutes: 10080, pct: 36, resets_at: at + 86400 }, { minutes: 300, pct: 18, resets_at: at + 7200 }],
  });
};

export function CodexMeter() {
  const profile = useCodexProfile();
  return <AccountMeter key={profile} profile={profile} />;
}

function AccountMeter({profile}: {profile: CodexProfile}) {
  const bars = useMeterBars("codex", String(profile));
  const go = useStore((s) => s.go);
  const root = useRef<HTMLDivElement>(null);
  const pending = useRef(false);
  const [revision, setRevision] = useState(0);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [usage, setUsage] = useState<Usage | null>(null);
  const [error, setError] = useState(false);
  const [now, setNow] = useState(() => Date.now() / 1000);
  const refresh = useCallback(async () => {
    if (pending.current || document.hidden) return;
    pending.current = true;
    setBusy(true);
    try {
      setUsage(await read(profile));
      setError(false);
    } catch {
      setError(true);
    } finally {
      pending.current = false;
      setNow(Date.now() / 1000);
      setBusy(false);
    }
  }, [profile]);

  useEffect(() => {
    void refresh();
    const timer = setInterval(refresh, 60_000);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [refresh]);

  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setOpen(false);
        root.current?.querySelector("button")?.focus();
      }
    };
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);

  const stale = error || !usage || now - usage.at > 1800;
  const slots = usage?.windows.length ? usage.windows : [{ minutes: 10080 }, { minutes: 300 }];
  const readings = slots.map((slot) => {
    const current = "resets_at" in slot && slot.resets_at > now ? slot : null;
    return {
      key: windowKey(slot.minutes),
      name: label(slot.minutes),
      pct: current?.pct,
      text: current ? `${Math.round(current.pct)}%` : "--",
      reset: current ? `Resets ${when(current.resets_at)}` : "Awaiting a reading",
    };
  });
  const visible = readings.filter((w) => bars.visible(w.key));
  const status = error ? "Cannot read local usage" : usage
    ? `${stale ? "Last seen" : "Updated"} ${when(usage.at)}`
    : "No recent Codex limits on this PC";
  const title = [status, ...readings.map((w) => `${w.name} ${w.text} · ${w.reset}`)].join("\n");
  return (
    <div className="relative shrink-0" ref={root}>
      <MeterBox id="hangar-codex-meter" label={`Codex ${profile}`} dot="#10a37f" title={title}
        active={open} dim={stale} onClick={() => { if (!open) void refresh(); setOpen(!open); }}>
        {!visible.length && <span className="px-1.5 text-xs text-dim"><span className="min-[1600px]:hidden">Codex {profile} </span>▾</span>}
        {visible.map((w) => (
          <MeterCell key={w.key} label={w.name} value={w.text} pct={w.pct ?? 0}
            tone={stale ? null : toneAt(w.pct, 70, 90)} />
        ))}
      </MeterBox>
      {open && (
        <section role="dialog" aria-label="Codex usage" className="absolute top-full left-1/2 -translate-x-1/2 mt-2 z-[90] w-[330px] max-h-[80vh] overflow-y-auto bg-panel rounded-xl shadow-xl border border-line p-4 text-[13px]">
          <div className="flex items-center gap-3 mb-3">
            <b className="flex-1 text-moon">Codex {profile} usage</b>
            <button onClick={() => { setRevision((n) => n + 1); void refresh(); }} disabled={busy} title="Read latest local usage" aria-label="Refresh local usage">
              <RefreshCw size={15} className={busy ? "animate-spin" : ""} />
            </button>
            <button onClick={() => setOpen(false)} aria-label="Close Codex usage"><X size={16} /></button>
          </div>
          <ProfileAddress key={revision} profile={profile} />
          <MeterHint bars={bars} />
          {readings.map((w) => (
            <div key={w.name} className="flex flex-wrap gap-2 items-center py-2 border-t border-line">
              <MeterCheck bars={bars} metric={w.key} label={w.name} /><b className="num">{w.text}</b>
              <span className="ml-auto text-dim text-[12px]">{w.reset}</span>
              {w.pct != null && <div role="meter" aria-label={w.name + " used"} aria-valuenow={w.pct}
                aria-valuemin={0} aria-valuemax={100} className="basis-full rounded-full h-1.5 bg-raise overflow-hidden">
                <div className="bg-gold h-full" style={{width: w.pct + "%"}} />
              </div>}
            </div>
          ))}
          <p className="text-dim mt-2">{status}</p>
          <p className="text-dim mt-1">Based on recent local sessions for this account.</p>
          <CodexDevices profile={String(profile)} />
          <button className="text-gold mt-3" onClick={() => { setOpen(false); go({ type: "settings" }); }}>Open settings</button>
        </section>
      )}
    </div>
  );
}
