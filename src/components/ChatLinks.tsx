import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ArrowRightLeft, MessagesSquare, CornerUpLeft } from "lucide-react";
import { api, errText, inTauri } from "../lib/api";
import { useStore } from "../lib/store";
import { accountName, currentTarget, linkedMessage, type Target } from "../lib/linkedChat";
import type { ChatSession } from "../lib/types";

export function focusChat(id: string) {
  useStore.getState().set({ view: {type:"chats"}, chatFocus: { id, session_id: id.startsWith("codex:") ? id : undefined } });
}

export function LinkedCard({ message }: {message: NonNullable<ReturnType<typeof linkedMessage>>}) {
  const history = message.kind === "continue";
  const Icon = history ? ArrowRightLeft : message.kind === "reply" ? CornerUpLeft : MessagesSquare;
  const title = history ? "Continued from" : message.kind === "reply" ? "Reply from" : message.kind === "ask" ? "Question from" : "Message from";
  return <div className="space-y-2">
    <section className="rounded-xl border border-gold/30 bg-panel overflow-hidden text-[13px]">
      <div className="flex gap-2 items-center px-3 py-2 bg-gold/5">
        <Icon className="text-gold shrink-0" size={16}/>
        <div className="min-w-0 flex-1">
          <div className="truncate text-dim">{title} <bdi className="font-medium text-moon">{message.name || message.id}</bdi></div>
          <div className="text-xs text-faint truncate" title={message.cwd}>{accountName(currentTarget(message.id), [])} · <bdi>{message.cwd}</bdi></div>
        </div>
        <button className="text-gold hover:underline" onClick={()=>focusChat(message.id)}>Open chat</button>
      </div>
      {history ? <details className="px-3 py-2 text-dim"><summary className="cursor-pointer">{message.count} previous messages</summary>
        <div className="selectable whitespace-pre-wrap max-h-72 overflow-auto mt-2 break-words">{message.earlier}</div>
      </details> : <div className="px-3 py-3 selectable whitespace-pre-wrap break-words">{message.text}</div>}
    </section>
    {history && <div className="ml-auto w-fit max-w-[85%] rounded-xl bg-raise px-3 py-2 selectable whitespace-pre-wrap break-words">{message.text}</div>}
  </div>;
}

export function usePlans(active: boolean) {
  const [plans, set] = useState<(string|undefined)[]>([]);
  useEffect(() => {
    if (!active || !inTauri) return;
    let alive = true;
    void Promise.all([1,2].map(profile => invoke<{plan?:string}|null>("codex_usage",{profile})
      .then(r => r?.plan).catch(()=>undefined))).then(values => { if (alive) set(values); });
    return () => { alive=false; };
  },[active]);
  return plans;
}

export const inputStyle = "min-w-0 max-w-full h-8 bg-night px-2 rounded-lg border border-line text-moon disabled:opacity-50";
export function TargetPicker({target, pick, plans, disabled}: {
  target: Target; pick: (next:Target)=>void; plans:(string|undefined)[]; disabled:boolean;
}) {
  return <label className="flex gap-1.5 items-center text-dim text-xs">
    <ArrowRightLeft size={14} />
    <select aria-label="Continue with" className={inputStyle} value={target} disabled={disabled}
      onChange={e => pick(e.target.value as Target)}>
      {(["claude","codex1","codex2"] as const).map(t=><option key={t} value={t}>{accountName(t,plans)}</option>)}
    </select>
  </label>;
}

export function usePersonalChats(key?: string) {
  const [items, set] = useState<ChatSession[]>([]);
  const [error, fail] = useState("");
  useEffect(() => {
    set([]); fail("");
    if (!key) return;
    let active = true;
    const load = inTauri ? invoke<ChatSession[]>("personal_chats") : api.chatsList(true);
    void load.then(result=>{ if(active) set(result); },err=>{ if(active) fail(errText(err)); });
    return ()=>{active=false;};
  }, [key]);
  return {items,error};
}
export function Destination({items, source, value, pick}: {
  items: ChatSession[]; source: string; value: string; pick: (id: string)=>void;
}) {
  const options = items.filter(c=>c.id !== source && c.kind==="background");
  return <select aria-label="Destination chat" value={value} onChange={e=>pick(e.target.value)} className={inputStyle + " w-full"}>
    <option value="">{options.length ? "Choose a personal chat" : "No other personal chats available"}</option>
    {options.map(c=><option key={c.id} value={c.id} disabled={c.status==="busy" || c.status==="waiting" || c.state==="working" || (c.id.startsWith("codex:") && c.state==="blocked")}>
      {c.name || c.id} · {accountName(currentTarget(c.id),[])} · {c.cwd}{c.status==="busy" ? " (busy)" : ""}
    </option>)}
  </select>;
}

export function AskChat({chat, close}: {chat: ChatSession; close:()=>void}) {
  const {items,error} = usePersonalChats(chat.id);
  const [id, pick] = useState("");
  const [text, edit] = useState("");
  const [busy, setBusy] = useState(false);
  const [ask, returnReply] = useState(true);
  const dest = items.find(c=>c.id === id);
  async function send() {
    if (!dest || busy || !text.trim()) return;
    setBusy(true);
    try {
      await invoke("ask_chat",{ source:chat.id, session:chat.session_id, target:id, destination:dest.session_id, text, ask });
      useStore.getState().toast(ask ? "Question sent. Keep Hangar open for the reply." : "Message sent.","ok");
      close();
    } catch (e) { useStore.getState().toast(errText(e),"bad"); setBusy(false); }
  }
  return <div className="w-full space-y-2 bg-panel border border-line rounded-xl p-3 text-[13px]">
    <Destination items={items} source={chat.id} value={id} pick={pick}/>
    {error && <p role="alert" className="text-bad">{error}</p>}
    <textarea className="w-full resize-none bg-night p-2 rounded-lg border border-line" rows={3} value={text} disabled={busy}
      onChange={e=>edit(e.target.value)} maxLength={12000} placeholder="What should the other assistant do?" />
    <label className="flex items-center gap-2"><input type="checkbox" checked={ask} onChange={e=>returnReply(e.target.checked)} />Send its reply back to this chat</label>
    <div className="flex gap-2 items-center flex-wrap">
      <span className="flex-1 text-dim text-xs">Each message includes the sending chat’s name, ID and folder and can start a turn.</span>
      <button disabled={busy} onClick={close}>Cancel</button>
      <button disabled={busy || !dest || !text.trim()} onClick={()=>void send()} className="px-3 h-8 rounded-lg bg-gold text-night disabled:opacity-50">
        {busy ? "Sending…" : ask ? "Ask and return reply" : "Send message"}
      </button>
    </div>
  </div>;
}
