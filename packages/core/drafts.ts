import { useCallback, useState } from "react";
import { type Draft, type Drafts, movedDraft, parseDrafts, withDraft } from "./draftsCore.ts";

interface DraftSettings {
  storageKey: string;
  /** Resolve lazily because even reading window.localStorage can throw. */
  storage?: () => Pick<Storage, "getItem" | "setItem">;
  now?: () => number;
}

type Update = string | ((old: string) => string);

/** Create once per app so all message boxes share a cache and handover history. */
export function createDrafts({ storageKey, storage = () => localStorage, now = Date.now }: DraftSettings) {
  let cache: Drafts | null = null;

  function all(): Drafts {
    if (!cache) {
      let raw: string | null = null;
      try {
        raw = storage().getItem(storageKey);
      } catch {
        /* storage unavailable: drafts live for this run only */
      }
      cache = parseDrafts(raw, now());
    }
    return cache;
  }

  function save(next: Drafts) {
    if (next === cache) return;
    cache = next;
    try {
      storage().setItem(storageKey, JSON.stringify(next));
    } catch {
      /* full or unavailable: the in-memory copy still holds it */
    }
  }

  const draftOf = (key: string): Draft | undefined => all()[key];
  const putDraft = (key: string, patch: { text?: string; files?: string[] }) => save(withDraft(all(), key, patch, now()));
  const clearDraft = (key: string) => save(withDraft(all(), key, { text: "", files: [] }, now()));
  /** A chat that continued under a new id keeps what was being typed in it. */
  const moveDraft = (from: string, to: string) => save(movedDraft(all(), from, to, now()));

  /** useState for a message box's text that is saved as you type, under `key`. */
  function useDraft(key: string): [string, (v: Update) => void] {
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
  function firstHandover(n: number): boolean {
    if (handed.has(n)) return false;
    handed.add(n);
    return true;
  }

  return { draftOf, putDraft, clearDraft, moveDraft, useDraft, firstHandover };
}
