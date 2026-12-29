import { Channel, invoke } from "@tauri-apps/api/core";
import { useSyncExternalStore } from "react";
import { context, restore, row, type Device, type Thread, type Turn } from "./core.ts";

const listeners = new Set<() => void>();
const subscribe = (f: () => void) => { listeners.add(f); return () => { listeners.delete(f); }; };
const threads = new Map<string, Thread>();
let rows: ReturnType<typeof row>[] = [];
let fault = "";
const runs = new Map<string, { id: string; text: string; stopped: boolean }>();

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

export async function changeLocal(id: string, patch: { name?: string; done?: boolean }) {
  const t = threads.get(id);
  if (!t || t.pending) return;
  const next = { ...t, ...patch };
  publish(next);
  try { await save(next); }
  catch { if (threads.get(id) === next) publish(t); throw Error("Couldn't save that change."); }
}

async function answer(t: Thread, picture?: string) {
  const run = { id: crypto.randomUUID(), text: "", stopped: false };
  runs.set(t.id, run);
  const output = new Channel<string>();
  output.onmessage = delta => {
    if (runs.get(t.id) !== run || run.stopped) return;
    run.text += delta;
    listeners.forEach(f => f());
  };
  let error = "";
  try {
    const final = await invoke<string>("local_reply", {
      output, id: run.id, device: t.device, model: t.model, messages: context(t.turns), picture: picture ?? null,
    });
    if (final) run.text = final;
    if (!run.text.trim()) error = "The model returned an empty reply.";
  } catch (e) { error = String(e); }
  if (run.stopped) error = "Reply stopped.";
  runs.delete(t.id);
  const turns: Turn[] = [...t.turns];
  if (run.text.trim()) turns.push({role: "assistant", content: run.text, incomplete: !!error});
  const next = { ...t, turns, pending: false, updated: Date.now(), error };
  publish(next);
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

export async function sendLocal(target: string | { name: string; device: Device; model: string }, text: string, picture?: string, retry = false) {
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
  void answer(t, picture);
  return t.id;
}
