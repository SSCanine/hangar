export type Device = "pc" | "mac";
export type Model = { name: string; bytes: number; params?: string; quant?: string; resident?: number; gpu?: number };
export type Guide = { task: string; note: string };
export type Turn = { role: "user" | "assistant"; content: string; picture?: boolean; incomplete?: boolean };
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
  if (/coder|devstral|codegemma|starcoder/.test(n)) return { task: "Coding", note: "Explain errors, review a snippet or draft a function. Paste the code you want to discuss." };
  if (/vision|moondream|llava|[-_]vl\b/.test(n)) return { task: "Image descriptions", note: "Ask about a picture or draft a literal caption. Check small details and names." };
  if (/roleplay|story|fiction/.test(n)) return { task: "Creative writing", note: "Try character dialogue, scene continuations or rewriting a paragraph in a different voice." };
  if (/reason|deepseek-r1|qwq/.test(n)) return { task: "Reasoning", note: "Work through a problem or compare plans. Allow extra time for a reply." };
  if (/gemma|llama|qwen|mistral|phi/.test(n)) return { task: "Everyday chat", note: "Try summaries, rewrites and short questions. Smaller variants usually answer sooner." };
  return { task: "General chat", note: "No specific guidance for this model yet. Try a short prompt first." };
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
