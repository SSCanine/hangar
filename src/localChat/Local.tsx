import { invoke } from "@tauri-apps/api/core";
import { Archive, Check, Cpu, ImagePlus, RefreshCw, Send, Square, X } from "lucide-react";
import { useEffect, useId, useRef, useState, type ComponentType } from "react";
import { countTasks, deviceName, gib, guide, matchModels, memory, primary, shortName, type Device, type Guide, type Model } from "./core.ts";
import { changeLocal, sendLocal, stopLocal, storageError, useLocalThread, useReply } from "./store.ts";

export { changeLocal, isLocal, useLocalRows } from "./store.ts";

const field = "rounded-lg bg-night border border-line px-3 py-2 text-moon min-w-0 focus:border-gold";
const chip = "inline-flex items-center gap-1.5 text-sky-300 shrink-0 text-[12px] font-medium";

export function LocalButton({ open }: { open: () => void }) {
  return <button onClick={open} className={chip + " border border-sky-400/40 hover:bg-raise px-3 h-9 rounded-lg"}>
    <Cpu size={15}/> Local model
  </button>;
}

export function LocalBadge({ id }: {id: string}) {
  const t = useLocalThread(id);
  return t ? <span className={chip} title={t.model}><Cpu size={13}/> Local · {deviceName(t.device)}</span> : null;
}

export function LocalHeader({ id }: {id: string}) {
  const t = useLocalThread(id);
  const [error, setError] = useState("");
  if (!t) return null;
  return <>
    <LocalBadge id={id}/>
    <span className="text-dim text-xs truncate" title={t.model}>{shortName(t.model)}</span>
    {!t.pending && !t.done && <button className="inline-flex items-center gap-1.5 text-dim hover:text-moon text-xs"
      onClick={() => void changeLocal(id, {done:true}).catch(e => setError(String(e)))}><Archive size={14}/> Done</button>}
    {error && <span role="alert" className="text-bad">{error}</span>}
  </>;
}

function useVision(device: Device, model: string) {
  const [verified, setVerified] = useState("");
  useEffect(() => {
    let alive = true;
    setVerified("");
    if (device === "pc" && model) {
      void invoke<boolean>("local_vision", { device, model }).then(ok => {
        if (alive && ok) setVerified(model);
      }).catch(() => {});
    }
    return () => { alive = false; };
  }, [device, model]);
  return device === "pc" && !!model && verified === model;
}

/** The app's own voice controls for a chat. */
export type VoiceControls = ComponentType<{
  id: string;
  /** Puts words that weren't sent in the message box. */
  keep: (text: string) => void;
  /** Your words while you talk; "" = none. */
  caption: (text: string) => void;
}>;

// Keep unsent text across navigation in this window, isolated by thread and device.
const drafts = new Map<string, string>();

function Composer({ id, device, model, name = "", onStart, blocked, voice: Voice, caption }: {
  voice?: VoiceControls; caption?: (text: string) => void;
  id?: string; device: Device; model: string; name?: string; onStart?: (id: string) => void; blocked?: boolean;
}) {
  const key = id ?? "new-" + device;
  const [draft, edit] = useState(() => drafts.get(key) ?? "");
  function setDraft(text: string) {
    if (text) drafts.set(key, text);
    else drafts.delete(key);
    edit(text);
  }
  const [image, setImage] = useState<File>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const box = useRef<HTMLTextAreaElement>(null);
  const vision = useVision(device, model);
  const locked = !model || blocked || busy;
  useEffect(() => { setImage(undefined); setError(""); }, [device, model]);
  async function send() {
    if (locked || !draft.trim()) return;
    setBusy(true);
    setError("");
    try {
      let data: string | undefined;
      if (image) {
        if (!vision || !/^image\/(png|jpeg|webp)$/.test(image.type) || image.size > 8 * 1024 ** 2) {
          throw Error("Choose a JPG, PNG or WebP up to 8 MiB for a vision model on this PC.");
        }
        data = await new Promise<string>((resolve, reject) => {
          const reader = new FileReader();
          reader.onload = () => resolve(String(reader.result).split(",")[1]);
          reader.onerror = () => reject(Error("Couldn't read this picture."));
          reader.readAsDataURL(image);
        });
      }
      const threadId = await sendLocal(id ?? { device, model, name }, draft, data);
      setDraft("");
      setImage(undefined);
      onStart?.(threadId);
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); box.current?.focus(); }
  }
  return <div className="space-y-2">
    {Voice && id && caption && <Voice id={id} caption={caption}
      keep={text => setDraft([drafts.get(key)?.trim(), text].filter(Boolean).join("\n\n"))}/>}
    {vision && image && <button className="flex gap-2 items-center text-dim text-xs" onClick={() => setImage(undefined)}>
      Picture for this message only · Remove <X size={13}/>
    </button>}
    <textarea ref={box} value={draft} rows={3} disabled={busy} autoFocus={!!id}
      className={field + " w-full resize-y block text-[14px]"} placeholder={model ? "Message " + shortName(model) : "Choose a model above"}
      onChange={e => setDraft(e.target.value)}
      onKeyDown={e => {
        if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); void send(); }
      }}/>
    <div className="flex flex-wrap items-center gap-2 text-[12px] text-dim">
      {vision && <label className="inline-flex gap-1.5 items-center cursor-pointer text-sky-300 focus-within:outline">
        <ImagePlus size={15}/> Add picture
        <input type="file" className="sr-only" accept="image/png,image/jpeg,image/webp" onChange={e => { setImage(e.target.files?.[0]); e.target.value = ""; }}/>
      </label>}
      <span className="min-w-0 flex-1">{device === "mac" ? "Text goes to your Mac." : "Runs on this PC."} {id ? "Recent messages included." : "First send loads the model."}</span>
      {blocked && id ? <button className={field + " flex items-center gap-2"} onClick={() => void stopLocal(id).catch(e => setError(String(e)))}><Square size={13}/> Stop</button> :
        <button disabled={locked || !draft.trim()} onClick={() => void send()} className="inline-flex items-center gap-2 rounded-lg px-4 h-9 bg-gold text-night font-medium disabled:opacity-40 text-[13px]">
          <Send size={14}/> {id ? "Send" : "Start chat"}
        </button>}
    </div>
    {(error || storageError()) && <p role="alert" className="text-bad">{error || storageError()}</p>}
  </div>;
}

function TaskMenu({ counts, groups, value, change }: {
  counts: Map<string, number>; groups: Record<string, string[]>; value: string; change: (task: string) => void;
}) {
  const grouped = new Set(Object.values(groups).flat());
  const others = [...counts.keys()].filter(task => !grouped.has(task)).sort();
  const option = (task: string) => <option key={task} value={task}>{task} ({counts.get(task)})</option>;
  return <label className="flex items-center gap-2 min-w-0">
    Task
    <select className={field + " flex-1 truncate"} value={value} onChange={e => change(e.target.value)}>
      <option value="">All tasks</option>
      {Object.entries(groups).map(([name, tasks]) => {
        const present = tasks.filter(task => counts.has(task));
        return present.length > 0 && <optgroup label={name} key={name}>{present.map(option)}</optgroup>;
      })}
      {others.map(option)}
    </select>
  </label>;
}

export function NewLocal({ close, onDone, mac = false, describe = guide, groups = {} }: {
  close: () => void; onDone: (id: string) => void; mac?: boolean;
  describe?: (name: string, device: Device) => Guide; groups?: Record<string, string[]>;
}) {
  const [device, setDevice] = useState<Device>("pc");
  const [refresh, reload] = useState(0);
  const [models, setModels] = useState<Model[]>();
  const [name, setName] = useState("");
  const [model, pick] = useState("");
  const [error, setError] = useState("");
  const [query, filter] = useState("");
  const [task, setTask] = useState("");
  const guideId = useId();
  const [preview, inspect] = useState("");
  const entries = (models ?? []).map(model => ({model, info: describe(model.name, device)}));
  const shown = matchModels(entries, task, query);
  const chosen = shown.find(e => e.model.name === model)?.model;
  const detail = shown.find(e => e.model.name === (preview || chosen?.name)) ?? shown[0];
  function reset(d: Device) {
    setModels(undefined); pick(""); inspect(""); filter(""); setTask(""); setError(""); setDevice(d); reload(n => n + 1);
  }
  useEffect(() => {
    let active = true;
    void invoke<Model[]>("local_models", { device }).then(list => {
      if (active) setModels(list);
    }, e => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, [device, refresh]);
  return <div className="absolute inset-0 overflow-y-auto">
    <div className="max-w-2xl mx-auto px-5 py-6 space-y-3 text-[13px]">
      <div className="flex gap-2 items-center">
        <Cpu size={19} className="text-sky-300"/><h2 className="text-lg font-semibold flex-1">Local model</h2>
        <button onClick={close} className="text-dim hover:text-moon">Back to New chat</button>
      </div>
      <div className="flex flex-wrap gap-2 items-center">
        {mac ? <label className="flex items-center gap-2">Run on
          <select className={field} value={device} onChange={e => reset(e.target.value as Device)}>
            <option value="pc">PC</option><option value="mac">Mac</option>
          </select></label> : <span>Ollama · This PC</span>}
        <input type="search" className={field + " flex-1 basis-44"} aria-label="Search models and tasks" placeholder="Find a model or task" value={query} onChange={e => { inspect(""); filter(e.target.value); }} />
        <button className="h-9 w-9 grid place-items-center hover:bg-raise rounded-lg" title="Refresh installed models" onClick={() => reset(device)}><RefreshCw size={15}/></button>
      </div>
      {!!entries.length && <TaskMenu counts={countTasks(entries)} groups={groups} value={task}
        change={next => { inspect(""); setTask(next); }}/>}
      <div className="rounded-lg border border-line overflow-hidden">
        <div className="flex justify-between gap-2 text-xs text-dim px-3 py-2 bg-panel">
          <span>{models ? shown.length + (shown.length === 1 ? " model" : " models") : "Ollama"} · {deviceName(device)}</span>
          <span>{device === "mac" ? "Unified memory" : "GPU + system memory"}</span>
        </div>
        <div className="max-h-[32vh] overflow-y-auto divide-y divide-line" role="group" aria-label="Installed models"
          onPointerLeave={() => inspect("")} onBlur={() => inspect("")}
          onKeyDown={e => { if (e.key === "Escape") inspect(""); }}>
          {error ? <p role="alert" className="p-4 text-bad">{error} <button onClick={() => reset(device)} className="underline">Try again</button></p> :
            !models ? <p className="p-4">Checking installed models…</p> :
            !shown.length ? <p className="p-4">{models.length ? "No matches. Try another task or name." : "No local chat models found on this device."}</p> :
            shown.map(({model: m, info: g}) => {
              const fit = primary(g).includes(task);
              return <button key={m.name} aria-pressed={chosen === m}
                aria-describedby={detail?.model === m ? guideId : undefined}
                onPointerEnter={e => { if (e.pointerType !== "touch") inspect(m.name); }}
                onFocus={() => inspect(m.name)}
                className="block w-full text-left px-3 py-2.5 hover:bg-raise focus-visible:outline-offset-[-2px] aria-pressed:bg-sky-400/10"
                onClick={() => { inspect(""); pick(m.name); }}>
                <span className="flex justify-between flex-wrap gap-x-2 items-center">
                  <span className="font-medium break-all">{shortName(m.name)} {chosen === m && <Check size={14} className="inline text-sky-300"/>}</span>
                  <span className="tabular-nums text-xs">{memory(m)}</span>
                </span>
                <span className="block mt-0.5 text-xs text-dim">
                  {task && <span className={fit ? "text-gold" : "text-dim"}>{fit ? "Best fit" : "Also try"} &middot; </span>}
                  <span className="text-sky-300">{g.task}</span>
                </span>
              </button>;
            })}
        </div>
      </div>
      {detail && <section id={guideId} aria-label="Model guide" className="rounded-lg border border-line bg-panel p-3 space-y-1.5 text-[13px]">
        <p className="flex items-baseline gap-2">
          <span className="text-sky-300 text-xs">{detail.model === chosen ? "Selected" : "Preview"}</span>
          <strong className="break-all">{shortName(detail.model.name)}</strong>
        </p>
        <p>{detail.info.note}</p>
        <dl className="grid grid-cols-[max-content_minmax(0,1fr)] gap-x-3 gap-y-1 border-t border-line pt-2">
          <dt className="text-sky-300">Best for</dt>
          <dd>{primary(detail.info).join(" \u00b7 ")}</dd>
          {!!detail.info.also?.length && <>
            <dt className="text-dim">Also try</dt>
            <dd>{detail.info.also.join(" \u00b7 ")}</dd>
          </>}
          {detail.info.caution && <>
            <dt className="text-gold">Tip</dt>
            <dd>{detail.info.caution}</dd>
          </>}
        </dl>
        <p className="text-xs text-dim">Suggestions only. Hover or focus to preview. Click or tap to select.</p>
      </section>}
      <p className="text-xs text-dim">Estimates include room for 8K context. Actual use varies by model and image size. Loaded sizes come from Ollama.</p>
      {chosen && <div className="text-xs break-all">
        <p className="font-medium">Chat with {chosen.name}</p>
        <p className="text-dim">{[chosen.params, chosen.quant, gib(chosen.bytes) + " on disk", chosen.gpu != null && device === "pc" && gib(chosen.gpu) + " in VRAM"].filter(Boolean).join(" \u00b7 ")}</p>
      </div>}
      <input className={field + " w-full"} value={name} maxLength={80} onChange={e => setName(e.target.value)} placeholder="Chat name (optional)"/>
      <Composer key={device} device={device} model={chosen?.name ?? ""} name={name} onStart={onDone}/>
    </div>
  </div>;
}

export function LocalPane({id, voice}: {id:string; voice?: VoiceControls}) {
  const [saying, setSaying] = useState("");
  const t = useLocalThread(id);
  const text = useReply(id);
  const scroller = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const [error, setError] = useState("");
  useEffect(() => {
    const el = scroller.current;
    if (follow.current && el) el.scrollTop = el.scrollHeight;
  }, [text, t, saying]);
  if (!t) return null;
  const lastUser = t.turns.filter(m => m.role === "user").at(-1);
  return <div className="absolute inset-0 flex flex-col text-[14px]">
    <div ref={scroller} onScroll={e => {
      const el = e.currentTarget;
      follow.current = el.scrollHeight - el.clientHeight - el.scrollTop < 64;
    }} className="flex-1 overflow-y-auto">
      <div className="mx-auto max-w-3xl p-4 space-y-5">
        {t.turns.map((m, i) => <div key={i} className={m.role === "user" ? "bg-raise rounded-xl p-3 ml-auto w-fit max-w-[90%]" : ""}>
          <div className="text-xs text-dim mb-1 break-all">{m.role === "user" ? "You" : shortName(m.model ?? t.model)}{m.picture && " · Picture sent on PC, not saved"}{m.incomplete && " · Incomplete"}{m.cut && " · You spoke over it"}</div>
          <p className="whitespace-pre-wrap break-words leading-relaxed">{m.content}</p>
        </div>)}
        {t.pending && <p className="whitespace-pre-wrap break-words">{text || "Waiting for " + shortName(t.model) + " on " + deviceName(t.device) + "…"}</p>}
        {saying && <div className="bg-raise/60 rounded-xl p-3 ml-auto w-fit max-w-[90%]">
          <div className="text-xs text-dim mb-1">You, speaking</div>
          <p className="whitespace-pre-wrap break-words leading-relaxed">{saying}</p>
        </div>}
        {(t.error || error) && <div role="alert" className="text-dim">{error || t.error} {lastUser?.picture ? "Attach the picture again to retry." :
          <button className="text-gold" onClick={() => { setError(""); void sendLocal(id, "", undefined, true).catch(e => setError(String(e))); }}>Retry</button>}</div>}
      </div>
    </div>
    <div className="mx-auto max-w-3xl w-full p-4 border-t border-line">
      <Composer device={t.device} model={t.model} id={id} blocked={t.pending} voice={voice} caption={setSaying}/>
    </div>
  </div>;
}
