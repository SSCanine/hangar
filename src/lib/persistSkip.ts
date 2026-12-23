// The store's saved settings are written to localStorage after every change to the store, and most
// changes (the CPU, GPU and tool-status polls every few seconds) don't touch anything saved. This
// wraps the storage so a write only happens when a saved field really changed: the fields are
// compared by reference, which is cheap because unchanged fields keep the same object. Pure: the
// inner storage is passed in.
import type { PersistStorage, StorageValue } from "zustand/middleware";

/** Same keys, and each value the same object (or the same plain value). */
export function sameFields(a: object, b: object): boolean {
  const ka = Object.keys(a);
  if (ka.length !== Object.keys(b).length) return false;
  for (const k of ka) {
    if (!Object.prototype.hasOwnProperty.call(b, k) || !Object.is((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k])) return false;
  }
  return true;
}

/** `inner`, except that a write equal to the last one read or written is skipped. What was read
 *  counts too: right after loading, the store holds the very objects that were read, so nothing is
 *  written until something saved changes. */
export function skipUnchanged<S extends object>(inner: PersistStorage<S> | undefined): PersistStorage<S> | undefined {
  if (!inner) return inner;
  let last: StorageValue<S> | null = null;
  const remember = (v: StorageValue<S> | null) => {
    last = v;
    return v;
  };
  return {
    getItem: (name) => {
      const v = inner.getItem(name);
      return v instanceof Promise ? v.then(remember) : remember(v);
    },
    setItem: (name, value) => {
      if (last && last.version === value.version && sameFields(last.state, value.state)) return;
      last = value;
      return inner.setItem(name, value);
    },
    removeItem: (name) => {
      last = null;
      return inner.removeItem(name);
    },
  };
}
