import { Channel, invoke } from "@tauri-apps/api/core";
import { useSyncExternalStore } from "react";
import { context, restore, row, withModel, type Device, type Thread, type Turn } from "./core.ts";

const listeners = new Set<() => void>();
const subscribe = (f: () => void) => { listeners.add(f); return () => { listeners.delete(f); }; };
const threads = new Map<string, Thread>();
let rows: ReturnType<typeof row>[] = [];
let fault = "";
type Run = { id: string; text: string; stopped: boolean; cut?: boolean; over?: Promise<void> };
const runs = new Map<string, Run>();

/** Follows the answer to something you said in a call. */
export type Listener = {
  /** The answer so far. */
  text(all: string): void;
  /** The whole answer, and what went wrong if anything did. Also called for one you spoke over. */
  end(all: string, problem: string): void;
};

// Scoped to the app's origin. No attachments, tools, agent logs or remote sync.
let db: Promise<IDBDatabase> | undefined;
function open() {
  return db ??= new Promise<IDBDatabase>((resolve, reject) => {
    const r = indexedDB.open("local-conversations", 1);
    r.onupgradeneeded = () => r.result.createObjectStore("threads", { keyPath: "id" });
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}
async function save(t: Thread) {
  const d = await open();
  await new Promise<void>((resolve, reject) => {
    const tx = d.transaction("threads", "readwrite");
    tx.oncomplete = () => resolve();
    tx.onabort = () => reject(tx.error);
    tx.objectStore("threads").put(t);
  });
}
function publish(t?: Thread) {
  if (t) threads.set(t.id, t);
  rows = Array.from(threads.values(), row).sort((a, b) => b.updated - a.updated);
  listeners.forEach(f => f());
}
let loading: Promise<void> | undefined;
function load() {
  return loading ??= open().then(d => new Promise<void>((resolve, reject) => {
    const r = d.transaction("threads").objectStore("threads").getAll();
    r.onsuccess = () => {
      for (const t of r.result as Thread[]) threads.set(t.id, restore(t));
      publish();
      resolve();
    };
    r.onerror = () => reject(r.error);
  })).catch(() => { fault = "Can't open local history. Check app storage."; publish(); });
}
export function useLocalRows() {
  void load();
  return useSyncExternalStore(subscribe, () => rows);
}
export function useLocalThread(id: string) {
  return useSyncExternalStore(subscribe, () => threads.get(id));
}
export function useReply(id: string) {
  return useSyncExternalStore(subscribe, () => runs.get(id)?.text ?? "");
}
export function storageError() { return fault; }
export function isLocal(c: {kind: string}) { return c.kind === "local"; }

export async function changeLocal(id: string, patch: { name?: string; done?: boolean; model?: string }) {
  const t = threads.get(id);
  if (!t || t.pending) return;
  const { model, ...rest } = patch;
  const next = { ...(model ? withModel(t, model) : t), ...rest };
  publish(next);
  try { await save(next); }
  catch { if (threads.get(id) === next) publish(t); throw Error("Couldn't save that change."); }
}

async function answer(t: Thread, run: Run, picture?: string, heard?: Listener) {
  const output = new Channel<string>();
  output.onmessage = delta => {
    if (runs.get(t.id) !== run || run.stopped) return;
    run.text += delta;
    heard?.text(run.text);
    listeners.forEach(f => f());
  };
  let error = "";
  try {
    const final = await invoke<string>("local_reply", {
      output, id: run.id, device: t.device, model: t.model, messages: context(t.turns), picture: picture ?? null, spoken: !!heard,
    });
    if (final) run.text = final;
    if (!run.text.trim()) error = "The model returned an empty reply.";
  } catch (e) { error = String(e); }
  if (run.cut) error = "";
  else if (run.stopped) error = "Reply stopped.";
  runs.delete(t.id);
  const turns: Turn[] = [...t.turns];
  if (run.text.trim()) turns.push({role: "assistant", content: run.text, incomplete: !!error, ...(run.cut && {cut: true})});
  const next = { ...t, turns, pending: false, updated: Date.now(), error };
  publish(next);
  heard?.end(run.text, error);
  try { await save(next); }
  catch {
    fault = "Couldn't save the latest reply. Copy it before closing the app.";
    publish();
  }
}

export async function stopLocal(id: string) {
  const run = runs.get(id);
  if (!run) return;
  run.stopped = true;
  try { await invoke("local_stop", { id: run.id }); }
  catch (e) { run.stopped = false; throw e; }
}

export async function sendLocal(target: string | { name: string; device: Device; model: string }, text: string, picture?: string, retry = false, heard?: Listener) {
  await load();
  if (fault) throw Error(fault);
  const previous: Thread | undefined = typeof target === "string" ? threads.get(target) : {
    ...target, id: "local-" + crypto.randomUUID(), name: target.name.trim() || text.trim().split("\n")[0].slice(0, 48),
    turns: [], pending: false, updated: Date.now(), done: false,
  };
  if (!previous || previous.pending) throw Error("Wait for this reply to finish.");
  const turns = [...previous.turns];
  if (retry) {
    if (turns.at(-1)?.incomplete) turns.pop();
    if (turns.at(-1)?.role !== "user" || turns.at(-1)?.picture) throw Error("Attach the picture again and send a new message.");
  } else {
    if (!text.trim()) throw Error("Write a message first.");
    turns.push({ role: "user", content: text.trim(), picture: !!picture });
  }
  const t = { ...previous, updated: Date.now(), done: false, pending: true, error: "", turns };
  threads.set(t.id, t);
  try { await save(t); }
  catch {
    if (typeof target === "string") threads.set(t.id, previous);
    else threads.delete(t.id);
    throw Error("Couldn't save the message. Nothing was sent.");
  }
  publish(t);
  const run: Run = { id: crypto.randomUUID(), text: "", stopped: false };
  runs.set(t.id, run);
  run.over = answer(t, run, picture, heard);
  return t.id;
}

/** Ends the answer that is being written, because you said something else. */
async function speakOver(id: string) {
  for (let run = runs.get(id); run; run = runs.get(id)) {
    run.cut = run.stopped = true;
    await invoke("local_stop", { id: run.id }).catch(() => {});
    // Asked again when it goes on: the stop can arrive before the request it is for.
    await Promise.race([run.over, new Promise(r => setTimeout(r, 1000))]);
  }
}

const said = new Map<string, Promise<unknown>>();

/** Says something in a call. It goes at once, also while an answer is still being written. What is said
 *  in quick succession keeps its order. */
export function talkLocal(id: string, text: string, heard: Listener): Promise<unknown> {
  const mine = (said.get(id) ?? Promise.resolve()).catch(() => {})
    .then(() => speakOver(id)).then(() => sendLocal(id, text, undefined, false, heard));
  said.set(id, mine);
  return mine;
}
