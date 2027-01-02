// Google Calendar's read-only copies on the Calendar page: when they show, and when they remind.
// Pure; gcalSync.ts talks to the Rust side (src-tauri/src/gcal.rs).
import { localDay, type Appointment } from "./calendar.ts";

export interface GcalCalendar {
  id: string;
  name: string;
  on: boolean;
  primary: boolean;
  /** When it was turned on (ms). */
  since: number;
}

export interface GcalRow {
  id: string;
  calendar: string;
  title: string;
  notes: string;
  place: string;
  link: string;
  /** A time with its offset, or YYYY-MM-DD for an all-day event. `end` is exclusive. */
  start: string;
  end: string;
  all_day: boolean;
  remind: number | null;
}

export interface GcalStatus {
  ready: boolean;
  project: string;
  connected: boolean;
  connecting: boolean;
  account: string;
  ends: number | null;
  calendars: GcalCalendar[];
  alerts: boolean;
  synced: number;
  error: string;
  again: boolean;
  broken: boolean;
  events: GcalRow[];
}

export interface GoogleEvent {
  /** This event at this time: moved to another time, it may remind again. */
  key: string;
  title: string;
  notes: string;
  place: string;
  link: string;
  calendar: string;
  allDay: boolean;
  start: number;
  end: number;
  /** Every local day it is on. */
  days: string[];
  remind: number | null;
  since: number;
}

const DAY = 86_400_000;
const MOST_DAYS = 500;

/** Local midnight of YYYY-MM-DD. An all-day event is on that date in every time zone. */
function midnight(day: string): number {
  const m = /^(\d{4})-(\d\d)-(\d\d)$/.exec(day);
  return m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime() : NaN;
}

function daysBetween(start: number, end: number): string[] {
  const d = new Date(start);
  const last = localDay(new Date(Math.max(start, end - 1)));
  const out: string[] = [];
  for (let i = 0; i < MOST_DAYS; i++) {
    const day = localDay(new Date(d.getFullYear(), d.getMonth(), d.getDate() + i, 12));
    out.push(day);
    if (day >= last) break;
  }
  return out;
}

export function googleEvents(s: Pick<GcalStatus, "calendars" | "events"> | null): GoogleEvent[] {
  const cals = new Map((s?.calendars ?? []).map((c) => [c.id, c]));
  const out: GoogleEvent[] = [];
  for (const r of s?.events ?? []) {
    const cal = cals.get(r.calendar);
    const start = r.all_day ? midnight(r.start) : Date.parse(r.start);
    const end = r.all_day ? midnight(r.end) : Date.parse(r.end);
    if (!cal?.on || !Number.isFinite(start)) continue;
    const to = Number.isFinite(end) && end >= start ? end : start;
    out.push({
      key: `${r.calendar}|${r.id}|${r.start}`, title: r.title, notes: r.notes, place: r.place, link: r.link, calendar: cal.name,
      allDay: r.all_day, start, end: to, days: daysBetween(start, to), remind: r.remind, since: cal.since,
    });
  }
  return out.sort((a, b) => Number(b.allDay) - Number(a.allDay) || a.start - b.start);
}

/** What you did with a Google reminder here. Nothing of it goes to Google. */
export interface Mark {
  start: number;
  dismissed?: boolean;
  snooze?: number;
}
export type Marks = Record<string, Mark>;

const same = (title: string, start: number) => `${title.trim().replace(/\s+/g, " ").toLowerCase()}|${start}`;

/**
 * Google reminders to show now. Never two for one thing: an event you also added here with a
 * reminder, or one that is on two of your calendars, reminds once. Events that began more than a
 * day ago, or before the calendar was turned on, stay quiet.
 */
export function dueGoogle(events: GoogleEvent[], own: Appointment[], marks: Marks, now: number): GoogleEvent[] {
  const mine = new Set(own.filter((e) => e.remind !== null).map((e) => same(e.title, e.start)));
  const groups = new Map<string, GoogleEvent[]>();
  for (const e of events) {
    if (e.remind === null || e.start < e.since || e.start <= now - DAY) continue;
    const k = same(e.title, e.start);
    if (!mine.has(k)) groups.set(k, [...(groups.get(k) ?? []), e]);
  }
  const out: GoogleEvent[] = [];
  for (const group of groups.values()) {
    const seen = group.map((e) => marks[e.key]).filter(Boolean);
    if (seen.some((m) => m.dismissed)) continue;
    const snooze = Math.max(0, ...seen.map((m) => m.snooze ?? 0));
    const first = group.reduce((a, b) => (b.remind! > a.remind! ? b : a));
    if ((snooze || first.start - first.remind! * 60_000) <= now) out.push(first);
  }
  return out.sort((a, b) => a.start - b.start);
}

export function loadMarks(raw: string | null): Marks {
  try {
    const all = JSON.parse(raw ?? "{}") as Marks;
    if (!all || typeof all !== "object" || Array.isArray(all)) return {};
    return Object.fromEntries(Object.entries(all).filter(([, m]) => Number.isFinite(m?.start)));
  } catch {
    return {};
  }
}

/** One change, with the marks of events that can't remind any more dropped. */
export function withMark(all: Marks, e: GoogleEvent, change: Omit<Mark, "start">, now: number): Marks {
  const kept = Object.entries(all).filter(([, m]) => m.start > now - 2 * DAY);
  return { ...Object.fromEntries(kept), [e.key]: { start: e.start, ...change } };
}

/** Only Google's own pages open from an event. */
export function googleLink(link: string): string | null {
  try {
    const u = new URL(link);
    return u.protocol === "https:" && (u.hostname === "www.google.com" || u.hostname === "calendar.google.com") ? u.href : null;
  } catch {
    return null;
  }
}
