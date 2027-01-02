// Google Calendar: the Rust commands, what they last said, and the pull every few minutes. In a
// plain browser a made-up account answers.
import { invoke } from "@tauri-apps/api/core";
import { useMemo, useSyncExternalStore } from "react";
import { inTauri } from "./api";
import { localDay } from "./calendar";
import { googleEvents, loadMarks, withMark, type GcalStatus, type GoogleEvent, type Mark, type Marks } from "./gcal";

const EVERY = 5 * 60_000;
const MARKS = "hangar.calendar.google.v1";

let status: GcalStatus | null = null;
let marks: Marks = {};
try {
  marks = loadMarks(localStorage.getItem(MARKS));
} catch {
  // Reminders still work; what you dismiss is remembered until Hangar closes.
}
const listeners = new Set<() => void>();
const subscribe = (f: () => void) => (listeners.add(f), () => void listeners.delete(f));
const tell = () => listeners.forEach((f) => f());
function keep(s: GcalStatus) {
  status = s;
  tell();
}

export const useGcal = () => useSyncExternalStore(subscribe, () => status);
export const useGoogleMarks = () => useSyncExternalStore(subscribe, () => marks);
export function useGoogleEvents(): GoogleEvent[] {
  const s = useGcal();
  return useMemo(() => googleEvents(s), [s]);
}

export function markGoogle(e: GoogleEvent, change: Omit<Mark, "start">) {
  marks = withMark(marks, e, change, Date.now());
  try {
    localStorage.setItem(MARKS, JSON.stringify(marks));
  } catch {
    // Remembered until Hangar closes.
  }
  tell();
}

export const gcal = {
  load: async () => keep(inTauri ? await invoke("gcal_status") : mock),
  client: async (text: string) => keep(inTauri ? await invoke("gcal_client", { text }) : (mock = { ...mock, ready: true, project: "my-calendar" })),
  connect: async () => keep(inTauri ? await invoke("gcal_connect") : (mock = mockConnected())),
  cancel: async () => void (inTauri && (await invoke("gcal_cancel"))),
  sync: async () => keep(inTauri ? await invoke("gcal_sync") : mock),
  set: async (on: string[], alerts: boolean) =>
    keep(inTauri ? await invoke("gcal_set", { on, alerts }) : (mock = { ...mock, alerts, calendars: mock.calendars.map((c) => ({ ...c, on: on.includes(c.id) })) })),
  /** Returns what to tell you when Google couldn't be reached to end the access. */
  disconnect: async (all: boolean): Promise<string> => {
    const note: string = inTauri ? await invoke("gcal_disconnect", { all }) : ((mock = { ...EMPTY, ready: !all }), "");
    await gcal.load();
    return note;
  },
};

/** Pulls every few minutes while Hangar is open. Returns the way to stop. */
export function watchGoogle(): () => void {
  let last = 0;
  let busy = false;
  const tick = async () => {
    if (busy || Date.now() - last < EVERY || !status?.connected || status.again) return;
    busy = true;
    last = Date.now();
    // What went wrong comes back in the status; a failed call is tried again next time.
    await gcal.sync().catch(() => {});
    busy = false;
  };
  const go = () => void tick();
  void gcal.load().then(go, () => {});
  const timer = setInterval(go, 30_000);
  window.addEventListener("focus", go);
  return () => {
    clearInterval(timer);
    window.removeEventListener("focus", go);
  };
}

const EMPTY: GcalStatus = { ready: false, project: "", connected: false, connecting: false, account: "", ends: null, calendars: [], alerts: true, synced: 0, error: "", again: false, broken: false, events: [] };
let mock: GcalStatus = EMPTY;

function mockConnected(): GcalStatus {
  const now = new Date();
  const at = (days: number, hour: number) => new Date(now.getFullYear(), now.getMonth(), now.getDate() + days, hour).toISOString();
  const day = (days: number) => localDay(new Date(now.getFullYear(), now.getMonth(), now.getDate() + days, 12));
  const row = { notes: "", place: "", link: "https://calendar.google.com/calendar/", all_day: false, remind: null, calendar: "sam@example.com" };
  return {
    ...EMPTY, ready: true, connected: true, project: "my-calendar", account: "sam@example.com", synced: Date.now(), ends: null,
    calendars: [{ id: "sam@example.com", name: "Sam", on: true, primary: true, since: 0 }, { id: "club@example.com", name: "Book club", on: true, primary: false, since: 0 }, { id: "holidays", name: "Holidays", on: false, primary: false, since: 0 }],
    events: [
      { ...row, id: "a", title: "Dentist", place: "12 Example Street", notes: "Bring the form.", start: at(0, 15), end: at(0, 16), remind: 30 },
      { ...row, id: "b", title: "Weekend trip", start: day(0), end: day(3), all_day: true },
      ...[1, 8, 15].map((d) => ({ ...row, id: `c${d}`, calendar: "club@example.com", title: "Book club", start: at(d, 19), end: at(d, 21) })),
      { ...row, id: "h", calendar: "holidays", title: "Holiday", start: day(4), end: day(5), all_day: true },
    ],
  };
}
