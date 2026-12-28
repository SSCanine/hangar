import { useState } from "react";
import { meterKey, readMeterPrefs, showBar } from "../lib/usageLimits";

/** Each mounted meter owns one local profile. Preferences never go over Crew. */
export function useMeterBars(engine: "claude" | "codex", profile = "") {
  const storage = meterKey(engine, profile);
  const [prefs, setPrefs] = useState(() => {
    try { return readMeterPrefs(localStorage.getItem(storage)); }
    catch { return {}; }
  });
  const [temporary, setTemporary] = useState(false);
  return {
    temporary,
    visible: (key: string, initial = true) => showBar(prefs, key, initial),
    set(key: string, checked: boolean) {
      const next = { ...prefs, [key]: checked };
      setPrefs(next);
      try { localStorage.setItem(storage, JSON.stringify(next)); setTemporary(false); }
      catch { setTemporary(true); }
    },
  };
}
export type MeterBars = ReturnType<typeof useMeterBars>;

export function MeterCheck({ bars, metric, label, initial = true }: {
  bars: MeterBars; metric: string; label: string; initial?: boolean;
}) {
  return (
    <label className="inline-flex gap-1.5 items-center cursor-pointer min-w-0 text-dim hover:text-moon" title={"Show " + label + " in the title bar"}>
      <input type="checkbox" className="shrink-0 cursor-pointer accent-gold" checked={bars.visible(metric, initial)}
        aria-label={"Show " + label + " in the title bar"} onChange={(e) => bars.set(metric, e.target.checked)} />
      <span className="truncate">{label}</span>
    </label>
  );
}

export function MeterHint({ bars }: { bars: MeterBars }) {
  return <p className={"mb-2 text-xs " + (bars.temporary ? "text-warn" : "text-faint")}>
    {bars.temporary ? "Couldn’t save your choices. They apply until you close the app." : "Check the bars to show at the top of the window."}
  </p>;
}
