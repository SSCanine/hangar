export type Appointment = {
  id: string;
  title: string;
  start: number;
  minutes: number;
  notes: string;
  remind: number | null;
  snooze?: number;
  dismissed?: boolean;
};

export function localDay(date: Date) {
  return [String(date.getFullYear()).padStart(4,"0"), String(date.getMonth()+1).padStart(2,"0"), String(date.getDate()).padStart(2,"0")].join("-");
}

export function monthGrid(month: Date) {
  const year = month.getFullYear(), m = month.getMonth();
  const offset = new Date(year, m, 1).getDay();
  return Array.from({length:42}, (_,i)=>new Date(year, m, i+1-offset, 12));
}

export function parseLocal(day: string, time: string) {
  const date = new Date(day+"T"+time);
  if (!Number.isFinite(date.getTime()) || localDay(date)!==day || date.getHours()!==Number(time.slice(0,2)) ||
    date.getMinutes()!==Number(time.slice(3,5))) return null;
  return date.getTime();
}

export function due(events: Appointment[], now: number) {
  return events.filter(e=>!e.dismissed && e.remind !== null &&
    (e.snooze ?? e.start-e.remind*60000) <= now)
    .sort((a,b)=>a.start-b.start);
}

export function loadCalendar(raw: string|null): Appointment[] {
  const items = JSON.parse(raw ?? "[]");
  if (!Array.isArray(items) || !items.every(e=>e && typeof e.id==="string" && typeof e.title==="string"
    && typeof e.notes==="string" && Number.isFinite(e.start) && Number.isFinite(e.minutes)
    && (e.remind===null || Number.isFinite(e.remind)))) throw Error("Could not open saved events.");
  return items;
}
