export type Device = "pc" | "mac";
export type Model = { name: string; bytes: number; params?: string; quant?: string; resident?: number; gpu?: number };
export type Guide = {
  task: string;
  note: string;
  best?: string[];
  also?: string[];
  caution?: string;
};

export type Entry = { model: Model; info: Guide };
export const primary = (info: Guide) => info.best ?? [info.task];

export function countTasks(entries: Entry[]) {
  const counts = new Map<string, number>();
  for (const { info } of entries) {
    for (const task of new Set([...primary(info), ...info.also ?? []])) {
      counts.set(task, (counts.get(task) ?? 0) + 1);
    }
  }
  return counts;
}

export function matchModels(entries: Entry[], task: string, query: string) {
  const words = query.trim().toLowerCase().split(/\s+/);
  const matches = entries.filter(({model, info}) => {
    const tasks = [...primary(info), ...info.also ?? []];
    if (task && !tasks.includes(task)) return false;
    const text = [model.name, info.task, info.note, ...tasks].join(" ").toLowerCase();
    return words.every(word => text.includes(word));
  });
  // Keep inventory order for ties, including the unfiltered list.
  if (task) matches.sort((a, b) => Number(primary(b.info).includes(task)) - Number(primary(a.info).includes(task)));
  return matches;
}
export type Turn = { role: "user" | "assistant"; content: string; picture?: boolean; incomplete?: boolean;
  /** Who wrote it, once the chat has changed models. */
  model?: string;
  /** You spoke over it: it stops there, and the next answer still knows what it said. */
  cut?: boolean;
};
export type Thread = {
  id: string; name: string; device: Device; model: string; updated: number;
  done: boolean; pending: boolean; turns: Turn[]; error?: string;
};

export const deviceName = (d: Device) => d === "pc" ? "PC" : "Mac";
export const shortName = (name: string) => name.split("/").pop()!.replace(/:latest$/i, "").replace(/-GGUF/i, "");
export const gib = (bytes: number) => (bytes / 2 ** 30).toFixed(1) + " GiB";

// A planning range at 8k context. Weight format, architecture, image encoding and
// attention cache can move a particular runtime outside this range.
export function memory(m: Model) {
  if (m.resident) return gib(m.resident) + " loaded";
  const weights = m.bytes / 2 ** 30;
  return "~" + (weights + 0.6).toFixed(1) + "–" + (weights * 1.12 + 2.5).toFixed(1) + " GiB";
}

export function guide(name: string): Guide {
  const n = name.toLowerCase();
  if (/embed|rerank/.test(n)) return { task: "Search", note: "For organizing or matching text." };
  if (/coder|devstral|codegemma|starcoder/.test(n)) return { task: "Coding", best: ["Coding", "Debugging"], also: ["Code review"], caution: "Check proposed fixes with your own tests.", note: "Explain errors, review a snippet or draft a function. Paste the code you want to discuss." };
  if (/vision|moondream|llava|[-_]vl\b/.test(n)) return { task: "Image descriptions", also: ["Photo captions"], note: "Ask about a picture or draft a literal caption. Check small details and names." };
  if (/roleplay|story|fiction/.test(n)) return { task: "Creative writing", best: ["Creative writing", "Roleplay"], also: ["Rewriting"], note: "Try character dialogue, scene continuations or rewriting a paragraph in a different voice." };
  if (/reason|deepseek-r1|qwq/.test(n)) return { task: "Reasoning", also: ["Planning", "Debugging"], note: "Work through a problem or compare plans. Allow extra time for a reply." };
  if (/gemma|llama|qwen|mistral|phi/.test(n)) return { task: "Everyday chat", also: ["Summaries", "Rewriting", "Planning"], note: "Try summaries, rewrites and short questions. Smaller variants usually answer sooner." };
  return { task: "General chat", note: "No specific guidance for this model yet. Try a short prompt first." };
}

// In a call the wait matters most. A model under this size answers quickly on most graphics cards, and
// the largest of those still talks the most sense.
const QUICK_BYTES = 4 * 2 ** 30;
const TALKS = ["Everyday chat", "General chat"];

/** The installed model to offer for quicker answers in a call; undefined when the chat has one already. */
export function quickModel(models: Model[], current: string): Model | undefined {
  const now = models.find(m => m.name === current);
  if (now && now.bytes <= QUICK_BYTES) return undefined;
  return models.filter(m => m.bytes <= QUICK_BYTES && TALKS.includes(guide(m.name).task))
    .sort((a, b) => b.bytes - a.bytes)[0];
}

/** The chat goes on with another model. What was said before keeps the name of who said it. */
export function withModel(t: Thread, model: string): Thread {
  if (model === t.model) return t;
  return { ...t, model, turns: t.turns.map(m => m.role === "assistant" && !m.model ? { ...m, model: t.model } : m) };
}

export function context(turns: Turn[]) {
  return turns.filter(t => !t.incomplete && t.content.trim()).slice(-30)
    .map(({role, content}) => ({role, content}));
}

export function row(t: Thread) {
  return {
    id: t.id, name: t.name, kind: "local", session_id: "", cwd: "", updated: t.updated,
    status: t.pending ? "busy" : "idle", state: t.pending ? "working" : t.done ? "done" : "idle",
    running: !t.done, detail: deviceName(t.device) + " · " + shortName(t.model),
  };
}

export function restore(t: Thread): Thread {
  return t.pending ? { ...t, pending: false, error: "Reply interrupted when the app closed." } : t;
}
