import { open } from "@tauri-apps/plugin-dialog";
import { crew } from "../lib/crew";
import { useStore } from "../lib/store";
import { errText } from "../lib/api";
import { sharedReference } from "../lib/crewFile";

export function CrewFile({onPick,local=false}:{onPick:(text:string)=>void;local?:boolean}) {
  const toast=useStore(s=>s.toast);
  async function choose(){
    try {
      const f=await crew.folders();
      const roots=[...f.mine,...f.copies];
      if(!roots.length) return toast("First share or follow a folder in Crew.","bad");
      const path=await open({multiple:false,directory:false,defaultPath:roots[0].path,title:"Choose a file from a Crew folder"});
      if(typeof path!=="string")return;
      const ref=sharedReference(path,roots);
      if(!ref)return toast("Choose a shareable file inside an existing Crew folder.","bad");
      onPick(local?ref+"\nAttached files:\n- "+path:ref);
    }catch(e){toast(errText(e),"bad")}
  }
  return <button type="button" className="shrink-0 rounded-md px-1.5 py-1 text-xs text-dim hover:text-gold hover:bg-raise" onClick={()=>void choose()} title={local?"Put a synced file in this draft. Check access before sending.":"Reference a file in a shared folder. Only people who follow that folder have the file."}>Crew file</button>
}