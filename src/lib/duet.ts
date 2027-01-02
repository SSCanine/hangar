// Settings > Claude Duet, loaded once and shared by the Settings card and every Duet card, and the log
// of where each card stands, shared by the cards and their board.
import { create } from "zustand";
import { api, inTauri } from "./api";
import { NO_DUET, changed, cleanSettings, parseLog, type DuetChange, type DuetLog, type DuetSettings } from "./duetCore";

interface DuetStore {
  settings: DuetSettings;
  loaded: boolean;
  load: () => Promise<void>;
  save: (next: DuetSettings) => Promise<DuetSettings>;
}

export const useDuet = create<DuetStore>((set, get) => ({
  settings: NO_DUET,
  loaded: false,
  load: async () => {
    if (get().loaded) return;
    const settings = cleanSettings(await api.chatDuetGet().catch(() => ({})));
    set({ settings, loaded: true });
  },
  save: async (next) => {
    const settings = cleanSettings(next);
    await api.chatDuetSet(settings);
    set({ settings, loaded: true });
    return settings;
  },
}));

/** Where the log was before it had a file (duet_log.rs). In a plain browser it still is. */
const OLD_LOG = "hangar.duetLog";

interface LogStore {
  log: DuetLog;
  load: () => Promise<void>;
  put: (changes: Record<string, DuetChange>, keep?: boolean) => Promise<void>;
}

let opened: Promise<void> | null = null;

export const useDuetLog = create<LogStore>((set, get) => ({
  log: {},
  /** The first time, what this window kept moves into the file. */
  load: () =>
    (opened ??= (async () => {
      const old = parseLog(localStorage.getItem(OLD_LOG));
      if (!inTauri) return set({ log: old });
      if (Object.keys(old).length) {
        set({ log: await api.duetLogPut(old, true) });
        localStorage.removeItem(OLD_LOG);
      } else set({ log: await api.duetLogGet() });
    })().catch((e) => {
      opened = null; // looked at again with the next card
      throw e;
    })),
  put: async (changes, keep = false) => {
    await get().load();
    if (inTauri) return set({ log: await api.duetLogPut(changes, keep) });
    const log = changed(get().log, changes, keep);
    localStorage.setItem(OLD_LOG, JSON.stringify(log));
    set({ log });
  },
}));
