// The storage behind Hangar's saved settings and assistant chats (zustand persist, in localStorage).
// zustand saves the whole saved part of the store on every change, polling included, and a save
// that throws (the storage is full, about 5 MB in WebView2) throws out of that change's `set`, so
// once the chats outgrew the storage every later change failed. Pure: the storage is passed in.

export interface KeyValue {
  getItem(name: string): string | null;
  setItem(name: string, value: string): void;
  removeItem(name: string): void;
}

/**
 * Wraps `backing` so a failed save never throws: the last good save stays in place and `onFail`
 * hears of it once, and again only after a save has worked in between. A save of exactly the text
 * last read or saved is skipped, so the many changes that leave the saved part as it was (status
 * polls, toasts) cost no storage write.
 */
export function safeStorage(backing: KeyValue, onFail: (e: unknown) => void = () => {}): KeyValue {
  const last = new Map<string, string>();
  let failing = false;
  return {
    getItem(name) {
      const value = backing.getItem(name);
      if (value === null) last.delete(name);
      else last.set(name, value);
      return value;
    },
    setItem(name, value) {
      if (last.get(name) === value) return;
      try {
        backing.setItem(name, value);
        last.set(name, value);
        failing = false;
      } catch (e) {
        if (failing) return;
        failing = true;
        try {
          onFail(e);
        } catch {
          // Telling the user must never break the change that was being saved.
        }
      }
    },
    removeItem(name) {
      last.delete(name);
      backing.removeItem(name);
    },
  };
}
