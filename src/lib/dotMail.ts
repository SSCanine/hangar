import { create } from "zustand";
import { invoke } from "@tauri-apps/api/core";
import { errText, inTauri } from "./api";
import { useStore } from "./store";
import type { DotSlot } from "./dotCore";
import { waitingForDot, type Mailbox } from "./dotMailCore";

type BoxState = { syncedAt?: number; box?: Mailbox; busy?: string; error?: string };
type State = {
  slots: Record<DotSlot, BoxState>;
  panel: { slot: DotSlot; id: string; setup: boolean } | null;
  drafts: Record<string, string>;
  sources: Record<string, string | undefined>;
};
export const useMail = create<State>(() => ({ slots: { 1: {}, 2: {} }, panel: null, drafts: {}, sources: {} }));
const set = useMail.setState;
const get = useMail.getState;
export const draftKey = (slot: DotSlot, id: string) => slot + ":" + (id || "new");
export function writeMailDraft(key: string, text: string, origin = get().sources[key]) {
  set((s) => ({
    drafts: { ...s.drafts, [key]: text },
    sources: { ...s.sources, [key]: text.trim() ? origin : undefined },
  }));
}
export function showMail(slot: DotSlot, id = "", seed?: string, setup = false, origin?: string) {
  const key = draftKey(slot, id);
  if (seed?.trim()) {
    if (get().drafts[key]?.trim() && (get().drafts[key] !== seed || get().sources[key] !== origin)) {
      useStore
        .getState()
        .toast("An unsent Dot draft is open. Finish it before importing a different prompt.", "bad");
    } else writeMailDraft(key, seed, origin);
  }
  set({ panel: { slot, id, setup } });
}
export function closeMail() {
  set({ panel: null });
}
function update(slot: DotSlot, patch: BoxState) {
  set((s) => ({ slots: { ...s.slots, [slot]: { ...s.slots[slot], ...patch } } }));
}
export async function mailAction(
  slot: DotSlot,
  action: string,
  args: Record<string, string | boolean> = {},
): Promise<Mailbox | undefined> {
  const previous = get().slots[slot];
  if (previous.busy) return;
  if (!inTauri) {
    update(slot, { error: "Use the Windows desktop app for Dot mail." });
    return;
  }
  update(slot, { busy: action, error: action === "seen" ? previous.error : undefined });
  try {
    const box = await invoke<Mailbox>("dot_mail", { slot, op: { action, ...args } });
    if (
      action === "sync" &&
      box.threads.some((t) => t.unread && !previous.box?.threads.find((old) => t.id === old.id)?.unread)
    )
      useStore.getState().toast("New reply in Dot " + slot, "ok");
    const { choices: _choices, next_page: _page, ...saved } = box;
    update(slot, { box: saved, ...(action === "sync" && previous.box?.threads.length ? { syncedAt: Date.now() } : {}) });
    return box;
  } catch (e) {
    if (action === "send") {
      try {
        update(slot, { box: await invoke<Mailbox>("dot_mail", { slot, op: { action: "read" } }) });
      } catch {
        /* show submission error below */
      }
    }
    update(slot, { error: errText(e) });
  } finally {
    update(slot, { busy: undefined });
  }
}
export function startMailSync() {
  let stopped = false;
  const checked = { 1: 0, 2: 0 };
  const sync = async (slot: DotSlot) => {
    if (!inTauri || stopped || get().slots[slot].busy) return;
    if (!get().slots[slot].box) await mailAction(slot, "read");
    const b = get().slots[slot].box;
    if (stopped || !b?.enabled || !b.threads.length) return;
    const now = Date.now();
    const fast = !get().slots[slot].error && waitingForDot(b.threads, now);
    if (!fast && checked[slot] && now - checked[slot] < 89000) return;
    checked[slot] = now;
    await mailAction(slot, "sync");
  };
  function tick() {
    void sync(1);
    void sync(2);
  }
  tick();
  const interval = window.setInterval(tick, 10000);
  return () => {
    stopped = true;
    window.clearInterval(interval);
  };
}
