import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errText, inTauri } from "../lib/api";

type Numbers = {
  input?: number;
  output?: number;
  at?: number;
  models?: Record<string, [number, number]>;
  latest?: string;
  last_at?: number;
};
type Device = {
  name: string;
  peer: string;
  i_share: boolean;
  i_share_models?: boolean;
  shared: boolean;
  usage?: Numbers;
  error: string;
};
type Summary = { mine: Numbers & { profiles?: Record<string, Numbers> }; peers: Device[] };

function count(n?: Numbers) {
  return n?.input != null && n.output != null ? n.input + n.output : null;
}

function Breakdown({ usage }: { usage: Numbers }) {
  const models = Object.entries(usage.models ?? {}).map(([model, [i, o]]) => ({ model, i, o, total: i + o }));
  if (!models.length) return null;
  return (
    <details className="mt-1 text-xs">
      <summary className="cursor-pointer text-gold">By model</summary>
      {models.sort((a, b) => b.total - a.total).map(({ model, i, o, total }) => (
        <div key={model} className="mt-1 text-dim">
          <div className="flex gap-1"><span className="flex-1 truncate" title={model}>{model === "unknown" ? "Unattributed" : model}</span>
            <span className="num">{total.toLocaleString()}</span></div>
          <div className="text-faint">{i.toLocaleString()} in · {o.toLocaleString()} out</div>
        </div>
      ))}
    </details>
  );
}

export function CodexDevices({ profile }: { profile: string }) {
  const [data, setData] = useState<Summary>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function load(peer?: Device, models?: boolean) {
    setBusy(true);
    setError("");
    try {
      if (peer) {
        const on = models === undefined ? !peer.i_share : peer.i_share;
        await invoke("crew_share_codex", { peer: peer.peer, on, models: on && !!models });
        setData(d => d && ({ ...d, peers: d.peers.map(p => p.peer !== peer.peer ? p : { ...p, i_share: on, i_share_models: on && !!models }) }));
      }
      const next = inTauri ? await invoke<Summary>("crew_codex_numbers") : { mine: {}, peers: [] };
      setData(next);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  }
  const rows: Device[] = data ? [{ name: "This PC", peer: "", shared: true, i_share: false, usage: data.mine, error: "" }, ...data.peers] : [];
  rows.sort((a, b) => (count(b.usage) ?? -1) - (count(a.usage) ?? -1));
  const local = data?.mine.profiles?.[profile];
  return (
    <div className="mt-3 pt-2 border-t border-line">
      <button type="button" className="text-gold text-left" disabled={busy} onClick={() => void load()}>
        {busy ? "Checking devices…" : data ? "Refresh device totals" : "Compare Codex usage with Crew"}
      </button>
      {error && <p role="alert" className="text-bad">{error}</p>}
      {data && <>
        <p className="mt-2 text-dim text-xs">Last 24 hours of recorded Codex sessions. Input includes cached tokens. ChatGPT website and mobile activity are outside these totals.</p>
        {local && <div className="rounded-md bg-raise p-2 my-2">
          <div className="flex justify-between gap-2"><span>This local profile</span><b className="num">{count(local)?.toLocaleString() ?? "No readings"}</b></div>
          {local.last_at && <div className="text-xs text-dim">Last recorded · {local.latest === "unknown" ? "Unattributed" : local.latest} · {new Date(local.last_at).toLocaleTimeString([], {hour:"2-digit",minute:"2-digit"})}</div>}
          <Breakdown usage={local} />
        </div>}
        <p className="mt-2 font-medium">Devices · all Codex profiles</p>
        {rows.map(r => {
          const total = count(r.usage);
          return <div key={r.peer} className="mt-2 border-t border-line pt-1">
            <div className="flex gap-2">
              <span className="flex-1 truncate">{r.name}</span>
              <b className="num">{total === null ? (r.error ? "Unavailable" : r.shared ? "No readings" : "Private") : total.toLocaleString() + " tokens"}</b>
            </div>
            {total !== null && r.usage && <>
              <div className="text-faint text-xs">{r.usage.input?.toLocaleString()} in · {r.usage.output?.toLocaleString()} out</div>
              <Breakdown usage={r.usage} />
            </>}
            {r.peer && <>
              <button type="button" disabled={busy} className="text-gold text-xs text-left" onClick={() => void load(r)}>
                {r.i_share ? "Stop sharing my device totals" : "Share my device totals with " + r.name}
              </button>
              {r.i_share && <label className="flex gap-2 items-start mt-1 text-xs text-dim">
                <input type="checkbox" checked={!!r.i_share_models} disabled={busy} onChange={e => void load(r, e.target.checked)} />
                Include model names and token totals across this PC for {r.name}
              </label>}
            </>}
          </div>;
        })}
        {!data.peers.length && <p className="mt-2 text-dim text-xs">Enable Crew and pair a device to compare totals.</p>}
      </>}
    </div>
  );
}
