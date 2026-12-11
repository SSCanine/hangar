// Settings > Claude Duet, loaded once and shared by the Settings card and every Duet card.
import { create } from "zustand";
import { api } from "./api";
import { NO_DUET, cleanSettings, type DuetSettings } from "./duetCore";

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
