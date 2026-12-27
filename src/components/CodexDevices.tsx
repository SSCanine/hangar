import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errText, inTauri } from "../lib/api";

type Numbers = { input?: number; output?: number; at?: number };
type Device = { name: string; peer: string; i_share: boolean; shared: boolean; usage?: Numbers; error: string };
type Summary = { mine: Numbers; peers: Device[] };
function count(n?: Numbers | null) {
  return n?.input != null && n.output != null ? n.input+n.output : null;
}

export function CodexDevices() {
  const [data,setData]=useState<Summary>();
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState("");
  async function load(peer?:Device) {
    setBusy(true); setError("");
    try {
      if(peer) await invoke("crew_share_codex",{peer:peer.peer,on:!peer.i_share});
      const next = inTauri ? await invoke<Summary>("crew_codex_numbers") : {mine:{},peers:[]};
      setData(next);
    } catch(e){setError(errText(e))}
    finally{setBusy(false)}
  }
  const rows:Device[]=data?[{name:"This PC",peer:"",shared:true,i_share:false,usage:data.mine,error:""},...data.peers]:[];
  rows.sort((a,b)=>(count(b.usage)??-1)-(count(a.usage)??-1));
  return <div className="mt-3 pt-2 border-t border-line">
    <button type="button" className="text-gold text-left" disabled={busy} onClick={()=>void load()}>{busy?"Checking devices…":data?"Refresh device totals":"Compare Codex usage with Crew"}</button>
    {error&&<p role="alert" className="text-bad">{error}</p>}
    {data&&<>
      <p className="mt-2 text-dim text-xs">Last 24 hours across all local Codex profiles. Input includes cached tokens. Only recorded sessions count.</p>
      {rows.map(r=>{
        const total=count(r.usage);
        return <div key={r.peer} className="mt-2 border-t border-line pt-1">
          <div className="flex gap-2"><span className="flex-1 truncate">{r.name}</span><b className="num">{total===null?(r.error?"Unavailable":r.shared?"No readings":"Private"):total.toLocaleString()+" tokens"}</b></div>
          {total!==null&&<div className="text-faint text-xs">{r.usage?.input?.toLocaleString()} in · {r.usage?.output?.toLocaleString()} out</div>}
          {r.peer&&<button type="button" disabled={busy} className="text-gold text-xs" onClick={()=>void load(r)}>{r.i_share?"Stop sharing my device totals":"Share my device totals with "+r.name}</button>}
        </div>
      })}
      {!data.peers.length&&<p className="mt-2 text-dim text-xs">Enable Crew and pair a device to compare totals.</p>}
    </>}
  </div>
}
