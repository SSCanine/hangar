import { useEffect, useState, useSyncExternalStore } from "react";
import { Bell, CalendarDays, ChevronLeft, ChevronRight, Clock, Plus, X } from "lucide-react";
import { due, loadCalendar, localDay, monthGrid, parseLocal, type Appointment } from "../lib/calendar";
import { useStore } from "../lib/store";
import { syncNotices } from "../lib/notices";

const storageKey = "hangar.calendar.v1";
let events: Appointment[] = [];
let failed = false;
try { events = loadCalendar(localStorage.getItem(storageKey)); } catch { failed = true; }
const listeners = new Set<()=>void>();
function subscribe(fn:()=>void) { listeners.add(fn); return ()=>{listeners.delete(fn);}; }
const useEvents = () => useSyncExternalStore(subscribe,()=>events);
function save(event: Appointment, remove = false) {
  if (failed) return false;
  const next = events.filter(e=>e.id!==event.id);
  if (!remove) next.push(event);
  next.sort((a,b)=>a.start-b.start);
  try { localStorage.setItem(storageKey,JSON.stringify(next)); }
  catch { useStore.getState().toast("Calendar could not save this change. Check local storage.","bad"); return false; }
  events = next;
  listeners.forEach(fn=>fn());
  return true;
}

const time = (at:number) => new Date(at).toLocaleTimeString([], {hour:"numeric",minute:"2-digit"});
const clock = (date: Date) => [date.getHours(),date.getMinutes()].map(n=>String(n).padStart(2,"0")).join(":");
const btn = "px-3 h-8 rounded-lg text-[13px] hover:bg-raise border border-line inline-flex gap-1.5 items-center justify-center";
const primary = "inline-flex items-center justify-center gap-1.5 rounded-lg bg-gold text-night px-3 h-9 text-[13px] font-semibold";
const field = "mt-1 block w-full bg-night rounded-lg h-9 px-2 border border-line text-moon";
let selectedDay = "";

/** Opens the calendar on a day ("YYYY-MM-DD"). */
export function showCalendarDay(day: string) {
  if (day) selectedDay = day;
  useStore.getState().go({type:"calendar"});
  window.dispatchEvent(new Event("hangar-calendar-day"));
}

export function CalendarAlerts() {
  const [now, setNow] = useState(Date.now);
  useEffect(()=>{
    const tick = ()=>setNow(Date.now());
    const timer = setInterval(tick, 10000);
    window.addEventListener("focus",tick);
    return ()=>{clearInterval(timer);window.removeEventListener("focus",tick);};
  },[]);
  const pending = due(useEvents(),now);
  // Snoozed = a new moment, so it is announced again.
  const waiting = pending.map(e=>({kind:"calendar" as const, key:`calendar:${e.id}:${e.snooze ?? e.start-(e.remind ?? 0)*60000}`,
    title:e.title, text:new Date(e.start).toLocaleString(), open:{to:"calendar" as const, id:localDay(new Date(e.start))}}));
  const keys = waiting.map(w=>w.key).join();
  useEffect(()=>syncNotices("calendar:",waiting),[keys]); // eslint-disable-line react-hooks/exhaustive-deps
  const first = pending[0];
  if (!first) return null;
  return <aside role="status" className="fixed bottom-5 right-5 z-50 w-80 max-w-[90vw] p-4 rounded-2xl border border-gold/50 shadow-xl bg-panel">
    <div className="flex items-center text-xs text-gold gap-2"><Bell size={14}/>Calendar · {first.start<now ? "Started" : "Coming up"}
      {pending.length>1 && <span className="ml-auto">{pending.length-1} more</span>}</div>
    <p className="mt-2 text-moon font-semibold break-words">{first.title}</p>
    <p className="text-dim text-xs">{new Date(first.start).toLocaleString()}</p>
    <div className="flex gap-2 mt-3">
      <button className={btn} onClick={()=>{
        showCalendarDay(localDay(new Date(first.start)));
        save({...first,dismissed:true});
      }}>Open</button>
      <button className={btn} onClick={()=>save({...first,snooze:Date.now()+600000})}>In 10 min</button>
      <button className={btn} onClick={()=>save({...first,dismissed:true})}>Dismiss</button>
    </div>
  </aside>;
}

function Editor({event, day, close, select}: {event?:Appointment; day:string; close:()=>void; select:(day:string)=>void}) {
  const [error, setError] = useState("");
  const [chosenDay, chooseDay] = useState(day);
  const [confirm, setConfirm] = useState(false);
  const next = new Date(Date.now()+3600000);
  next.setMinutes(0,0,0);
  return <form className="space-y-3 text-[13px] text-dim" onSubmit={e=>{
    e.preventDefault();
    const form = new FormData(e.currentTarget);
    const value = (name:string)=>String(form.get(name)??"").trim();
    const start = parseLocal(chosenDay,value("time"));
    if (start===null || !value("title")) return setError("Enter a title and a valid local date and time.");
    const remind = value("remind")==="" ? null : Number(value("remind"));
    const same = event && start===event.start && remind===event.remind;
    if (save({id:event?.id ?? crypto.randomUUID(),title:value("title"),notes:value("notes"),start,
      minutes:Number(value("minutes")),remind,dismissed:same ? event.dismissed : start<Date.now(),snooze:same ? event.snooze : undefined})) {
      select(value("day"));close();
    }
  }}>
    <div className="flex items-center"><h3 className="flex-1 font-semibold text-base text-moon">{event ? "Edit event" : "New event"}</h3>
      <button type="button" aria-label="Close editor" onClick={close}><X size={17}/></button></div>
    <label className="block">Title<input className={field} name="title" required maxLength={120} autoFocus defaultValue={event?.title}/></label>
    <div className="grid grid-cols-[1.25fr_1fr] gap-2">
      <label className="min-w-0">Date<input type="date" className={field} name="day" required min="1900-01-01" max="9999-12-31" value={chosenDay} onChange={e=>chooseDay(e.target.value)}/></label>
      <label className="min-w-0">Starts<input type="time" className={field} name="time" required defaultValue={event ? clock(new Date(event.start)) : day===localDay(next) ? clock(next) : "09:00"}/></label>
      <label>Duration<select name="minutes" className={field} defaultValue={event?.minutes ?? 60}>
        {[0,15,30,45,60,90,120,180,240].map(m=><option value={m} key={m}>{m ? m+" min" : "Reminder"}</option>)}
      </select></label>
      <label>Notify<select name="remind" className={field} defaultValue={event ? event.remind ?? "" : 15}>
        <option value="">Off</option><option value="0">At start</option>
        {[5,15,30,60,1440].map(m=><option value={m} key={m}>{m===1440 ? "1 day early" : m+" min early"}</option>)}
      </select></label>
    </div>
    <label className="block">Notes<textarea className={field+" min-h-20 py-2"} name="notes" maxLength={5000} defaultValue={event?.notes}/></label>
    {error && <p role="alert" className="text-bad">{error}</p>}
    <div className="flex flex-wrap gap-2">
      <button className={primary}>Save event</button>
      <button className={btn} type="button" onClick={close}>Cancel</button>
      {event && <button type="button" className="text-bad ml-auto" onClick={()=>{if(!confirm) setConfirm(true);else if(save(event,true)) close();}}>
        {confirm ? "Confirm removal" : "Remove"}
      </button>}
    </div>
  </form>;
}

export function CalendarView() {
  const rows = useEvents();
  const [day, setDay] = useState(()=>selectedDay || localDay(new Date()));
  const [edit, setEdit] = useState<Appointment | "new" | null>(null);
  const date = new Date(day+"T12:00");
  const today = localDay(new Date());
  const month = date.getMonth();
  const select = (key:string)=>{selectedDay=key;setDay(key);};
  useEffect(()=>{
    const jump = ()=>{if(selectedDay) setDay(selectedDay);};
    window.addEventListener("hangar-calendar-day",jump);
    return ()=>window.removeEventListener("hangar-calendar-day",jump);
  },[]);
  function changeMonth(n:number) {select(localDay(new Date(date.getFullYear(),month+n,1,12)));}
  const byDay = new Map<string,Appointment[]>();
  for (const item of rows) {
    const key = localDay(new Date(item.start));
    if (!byDay.has(key)) byDay.set(key,[]);
    byDay.get(key)!.push(item);
  }
  const agenda = byDay.get(day) ?? [];
  return <div className="absolute inset-0 overflow-auto px-5 py-6 lg:px-8">
    <div className="max-w-6xl mx-auto">
      <header className="flex items-center gap-3 flex-wrap mb-5">
        <CalendarDays size={22} className="text-gold"/>
        <h1 className="text-2xl font-semibold flex-1">Calendar</h1>
        <button className={btn} onClick={()=>select(today)}>Today</button>
        <button disabled={failed || !!edit} className={primary} onClick={()=>setEdit("new")}><Plus size={16}/>Add event</button>
      </header>
      {failed && <p role="alert" className="text-bad">Saved events could not be read. Editing is disabled to keep them intact.</p>}
      <div className="grid gap-5 xl:grid-cols-[minmax(0,1fr)_320px]">
        <section className="min-w-0">
          <div className="flex mb-3 items-center gap-2">
            <h2 className="flex-1 text-xl font-semibold">{date.toLocaleDateString([], {month:"long",year:"numeric"})}</h2>
            <button aria-label="Previous month" className={btn} onClick={()=>changeMonth(-1)}><ChevronLeft size={16}/></button>
            <button aria-label="Next month" className={btn} onClick={()=>changeMonth(1)}><ChevronRight size={16}/></button>
          </div>
          <div className="grid grid-cols-7 text-center text-xs text-dim">
            {["Sun","Mon","Tue","Wed","Thu","Fri","Sat"].map(d=><div key={d} className="py-2">{d}</div>)}
          </div>
          <div className="grid grid-cols-7 gap-px bg-line rounded-xl overflow-hidden border border-line">
            {monthGrid(date).map(d=>{
              const key=localDay(d), items=byDay.get(key)??[];
              return <button key={key} aria-label={key} aria-pressed={day===key} onClick={()=>select(key)}
                className={"flex flex-col text-left min-w-0 h-20 p-1.5 hover:bg-raise "+(day===key ? "bg-raise ring-inset ring-1 ring-gold" : "bg-panel")}>
                <span className={"text-xs rounded-full grid place-items-center size-5 "+(key===today ? "bg-gold text-night font-bold" : d.getMonth()===month ? "text-moon" : "text-faint")}>{d.getDate()}</span>
                {items.slice(0,2).map(e=><span key={e.id} title={e.title} className="w-full text-[11px] truncate text-gold">{e.title}</span>)}
                {items.length>2 && <span className="text-[10px] text-dim">+{items.length-2} more</span>}
              </button>;
            })}
          </div>
        </section>
        <aside className={"self-start p-4 rounded-2xl border border-line bg-panel min-w-0 " + (edit ? "max-xl:order-first" : "")}>
          {edit ? <Editor event={edit==="new" ? undefined : edit} day={day} close={()=>setEdit(null)} select={select}/> : <>
            <h2 className="font-semibold">{date.toLocaleDateString([], {weekday:"long",day:"numeric",month:"short"})}</h2>
            {!agenda.length && <p className="text-dim text-sm my-4">No events on this day.</p>}
            {agenda.map(e=><button key={e.id} onClick={()=>setEdit(e)} className="w-full mt-3 text-left p-3 bg-raise rounded-xl hover:ring-1 ring-gold">
              <div className="flex items-center gap-1.5 text-xs text-gold"><Clock size={13}/>{time(e.start)}{e.minutes ? " – "+time(e.start+e.minutes*60000) : ""}{e.remind!==null && <Bell size={12} className="ml-auto"/>}</div>
              <p className="mt-2 font-medium text-sm break-words">{e.title}</p>
              {e.notes && <p className="mt-1 text-dim whitespace-pre-wrap text-xs break-words">{e.notes}</p>}
            </button>)}
            {!failed && <button className="mt-3 text-gold text-[13px] hover:underline" onClick={()=>setEdit("new")}>+ Add to this day</button>}
          </>}
          <p className="mt-5 border-t border-line pt-3 text-faint text-xs">Saved on this device in local time. Reminders appear in Hangar, including any you missed while it was closed.</p>
        </aside>
      </div>
    </div>
  </div>;
}
