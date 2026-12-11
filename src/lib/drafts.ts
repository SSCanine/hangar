// What you had started to type, kept per message box in localStorage (lib/draftsCore.ts), so
// switching chats, pages or tabs, closing a window or restarting Hangar never wipes it.

import { useCallback, useState } from "react";
import { type Draft, type Drafts, movedDraft, parseDrafts, withDraft } from "./draftsCore";

const STORE = "hangar.drafts.v1";
let cache: Drafts | null = null;

function all(): Drafts {
  if (!cache) {
    let raw: string | null = null;
    try {
      raw = localStorage.getItem(STORE);
    } catch {
      /* storage unavailable: drafts live for this run only */
    }
    cache = parseDrafts(raw, Date.now());
  }
  return cache;
}

function save(next: Drafts) {
  if (next === cache) return;
  cache = next;
  try {
    localStorage.setItem(STORE, JSON.stringify(next));
  } catch {
    /* full or unavailable: the in-memory copy still holds it */
  }
}

export const draftOf = (key: string): Draft | undefined => all()[key];
export const putDraft = (key: string, patch: { text?: string; files?: string[] }) => save(withDraft(all(), key, patch, Date.now()));
export const clearDraft = (key: string) => save(withDraft(all(), key, { text: "", files: [] }, Date.now()));
/** A chat that continued under a new id keeps what was being typed in it. */
export const moveDraft = (from: string, to: string) => save(movedDraft(all(), from, to, Date.now()));

type Update = string | ((old: string) => string);

/** useState for a message box's text that is saved as you type, under `key`. */
export function useDraft(key: string): [string, (v: Update) => void] {
  const [state, setState] = useState(() => ({ key, text: draftOf(key)?.text ?? "" }));
  // The box moved to another key (another chat) without being rebuilt: show that key's draft.
  const text = state.key === key ? state.text : (draftOf(key)?.text ?? "");
  const set = useCallback(
    (v: Update) =>
      setState((s) => {
        const cur = s.key === key ? s.text : (draftOf(key)?.text ?? "");
        const next = typeof v === "function" ? v(cur) : v;
        putDraft(key, { text: next });
        return { key, text: next };
      }),
    [key],
  );
  return [text, set];
}

const handed = new Set<number>();
/** True the first time a hand-over (its `n` stamp) is seen: a box rebuilt with the same one must
 * not paste it into its saved draft again. */
export function firstHandover(n: number): boolean {
  if (handed.has(n)) return false;
  handed.add(n);
  return true;
}
