import { useSyncExternalStore } from "react";

export type CodexProfile = 1 | 2;
const listeners = new Set<() => void>();
let selected: CodexProfile = 1;
try {
  if (localStorage.getItem("codex.profile") === "2") selected = 2;
} catch { /* Continue in memory. */ }

export function chooseProfile(profile: CodexProfile) {
  if (selected === profile) return;
  selected = profile;
  try { localStorage.setItem("codex.profile", String(profile)); } catch { /* Session only. */ }
  listeners.forEach(fn => fn());
}

export function useCodexProfile() {
  return useSyncExternalStore(fn => {
    listeners.add(fn);
    return () => { listeners.delete(fn); };
  }, () => selected);
}

export function profileForChat(id: string): CodexProfile | null {
  return id.startsWith("codex:2-") ? 2 : id.startsWith("codex:1-") ? 1 : null;
}
