// Notifications: everything that wants your attention, newest first, and per kind its sound, volume,
// mute and Windows notification, with quiet hours. The rules are in lib/noticesCore.ts.
import clsx from "clsx";
import { Bell, CalendarDays, Check, CheckCheck, Moon, Play, SlidersHorizontal, Users, Volume2, VolumeX, Wrench, MessagesSquare, type LucideIcon } from "lucide-react";
import { useEffect, useReducer, useState } from "react";
import { openMenu } from "../components/ContextMenu";
import { SOUNDS } from "../lib/chatSounds";
import { openNotice } from "../lib/noticeOpen";
import { markAllRead, markRead, playNotice, quietForAnHour, useNotices, useNoticeSettings } from "../lib/notices";
import { GROUPS, isQuiet, kindInfo, KINDS, PHONE_KINDS, resting, type Group, type KindInfo, type Notice } from "../lib/noticesCore";
import { useStore } from "../lib/store";

const ICONS: Record<Group, LucideIcon> = { chats: MessagesSquare, calendar: CalendarDays, crew: Users, tools: Wrench };
const btn = "h-8 px-3 rounded-lg border border-line text-[13px] text-dim hover:text-moon hover:bg-raise flex items-center gap-1.5 disabled:opacity-40 disabled:pointer-events-none";
/** Enough to scroll through; older ones stay in their own pages. */
const SHOW = 150;

const clock = (at: number) => new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
function when(at: number, now: number): string {
  const s = (now - at) / 1000;
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (new Date(at).toDateString() === new Date(now).toDateString()) return clock(at);
  return new Date(at).toLocaleDateString([], { month: "short", day: "numeric" }) + ", " + clock(at);
}

export function NotificationsView() {
  const view = useStore((s) => s.view);
  const go = useStore((s) => s.go);
  const settings = view.type === "notifications" && view.tab === "settings";
  const quiet = useNoticeSettings((s) => s.quiet);
  const setQuiet = useNoticeSettings((s) => s.setQuiet);
  const all = useNotices();
  const unread = all.filter((n) => !n.read).length;
  // Keeps the ages and the quiet line current.
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    const t = setInterval(redraw, 15_000);
    return () => clearInterval(t);
  }, []);
  const now = Date.now();
  const rest = resting(quiet, now);
  const silent = isQuiet(quiet, now);

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[860px] mx-auto px-10 pt-10 pb-16">
        <div className="flex items-center gap-3">
          <h1 className="text-[34px] leading-none font-semibold tracking-[-0.02em]" style={{ fontVariationSettings: '"wdth" 90' }}>
            Notifications
          </h1>
          {unread > 0 && <span className="h-6 min-w-6 px-2 rounded-full grid place-items-center bg-gold/20 text-gold text-[13px] font-semibold num">{unread} unread</span>}
        </div>
        <p className="text-dim mt-2 mb-5">Chats, reminders, friends, tools and updates that want your attention. Click one to open where it came from.</p>

        <div className="flex flex-wrap items-center gap-2 mb-5">
          <button className={clsx(btn, !settings && "bg-raise text-moon")} aria-pressed={!settings} onClick={() => go({ type: "notifications" })}>
            <Bell size={14} /> List
          </button>
          <button className={clsx(btn, settings && "bg-raise text-moon")} aria-pressed={settings} onClick={() => go({ type: "notifications", tab: "settings" })}>
            <SlidersHorizontal size={14} /> Sounds and quiet hours
          </button>
          <span className="flex-1" />
          {rest ? (
            <button className={clsx(btn, "border-gold/60 text-gold")} onClick={() => setQuiet({ until: 0 })} title="Click to end it now">
              <Moon size={14} /> Quiet until {clock(quiet.until)}. End now
            </button>
          ) : (
            <button className={btn} onClick={quietForAnHour} title="No sounds, no Windows notifications and no alerts on phones for an hour. Everything is still listed here.">
              <Moon size={14} /> Quiet for 1 hour
            </button>
          )}
          <button className={btn} disabled={!unread} onClick={markAllRead}>
            <CheckCheck size={14} /> Mark all read
          </button>
        </div>
        {silent && !rest && (
          <p role="status" className="mb-4 text-[13px] text-gold flex items-center gap-1.5">
            <Moon size={13} /> Quiet hours until {quiet.to}: no sounds and no Windows notifications.
          </p>
        )}
        {settings ? <NoticeSettingsPanel /> : <NoticeList all={all} now={now} />}
      </div>
    </div>
  );
}

function NoticeList({ all, now }: { all: Notice[]; now: number }) {
  const [group, setGroup] = useState<Group | "unread" | null>(null);
  const shown = all.filter((n) => !group || (group === "unread" ? !n.read : kindInfo(n.kind).group === group)).slice(0, SHOW);
  const chips = [{ id: null, name: "All" }, { id: "unread" as const, name: "Unread" }, ...GROUPS];
  return (
    <>
      <div className="flex flex-wrap gap-1.5 mb-3" role="group" aria-label="Show">
        {chips.map((g) => (
          <button
            key={g.name}
            aria-pressed={group === g.id}
            onClick={() => setGroup(g.id)}
            className={clsx("h-7 px-3 rounded-full border text-[12.5px]", group === g.id ? "border-gold bg-gold/10 text-moon" : "border-line text-dim hover:text-moon")}
          >
            {g.name}
          </button>
        ))}
      </div>
      {shown.length === 0 && (
        <p className="rounded-2xl border border-line bg-panel/50 px-5 py-10 text-center text-dim text-[13.5px]">
          {group ? "Nothing here." : "Nothing yet. When a chat finishes, a reminder is due or a friend writes, it shows up here."}
        </p>
      )}
      {shown.length > 0 && (
        <ul className="rounded-2xl border border-line bg-panel/50 overflow-hidden divide-y divide-line/60">
          {shown.map((n) => (
            <Row key={n.key} n={n} now={now} />
          ))}
        </ul>
      )}
    </>
  );
}

function Row({ n, now }: { n: Notice; now: number }) {
  const kind = kindInfo(n.kind);
  const Icon = ICONS[kind.group];
  return (
    <li
      className={clsx("flex items-start hover:bg-raise/40", !n.read && "bg-gold/[0.05]")}
      onContextMenu={(e) => openMenu(e, [{ label: "Open", onClick: () => openNotice(n.id) }, !n.read && { label: "Mark read", icon: Check, onClick: () => markRead(n.id) }])}
    >
      <button onClick={() => openNotice(n.id)} className="flex-1 min-w-0 flex items-start gap-3 pl-4 pr-2 py-3 text-left">
        <span className={clsx("mt-0.5 shrink-0", n.read ? "text-faint" : "text-gold")}>
          <Icon size={16} />
        </span>
        <span className="flex-1 min-w-0">
          <span className="flex items-baseline gap-2">
            <span className={clsx("truncate text-[14px]", n.read ? "text-dim" : "text-moon font-medium")}>{n.title}</span>
            <span className={clsx("shrink-0 text-[12px]", kind.usual === "waiting" && !n.read ? "text-warn" : "text-faint")}>{kind.name}</span>
            <span className="ml-auto shrink-0 text-[12px] text-faint">{when(n.at, now)}</span>
          </span>
          <span className="mt-0.5 text-[13px] text-dim line-clamp-2 break-words">{n.text}</span>
          {!n.read && <span className="sr-only">Unread</span>}
        </span>
      </button>
      <span className="w-11 shrink-0 pt-2.5">
        {!n.read && (
          <button onClick={() => markRead(n.id)} title="Mark read" aria-label={`Mark "${n.title}" read`} className="w-7 h-7 grid place-items-center rounded-md text-faint hover:text-moon hover:bg-line">
            <Check size={14} />
          </button>
        )}
      </span>
    </li>
  );
}

function NoticeSettingsPanel() {
  const quiet = useNoticeSettings((s) => s.quiet);
  const setQuiet = useNoticeSettings((s) => s.setQuiet);
  const go = useStore((s) => s.go);
  return (
    <>
      <p className="text-[13px] text-dim mb-3">For each kind: mute, volume, sound, a test, and whether Windows shows a notification when you aren't looking at Hangar. Muted ones are still listed. Phone is for paired phones that turned alerts on (on the phone page, PC tab).</p>
      {GROUPS.map((g) => (
        <section key={g.id} className="rounded-2xl border border-line bg-panel/50 px-5 py-4 mb-4">
          <h2 className="font-semibold text-[15.5px] mb-1">{g.name}</h2>
          {KINDS.filter((k) => k.group === g.id).map((k) => (
            <KindRow key={k.id} kind={k} />
          ))}
        </section>
      ))}

      <section className="rounded-2xl border border-line bg-panel/50 px-5 py-4 mb-4">
        <h2 className="font-semibold text-[15.5px]">Quiet hours</h2>
        <p className="text-[13px] text-dim mt-1">Every day between these times: no sounds, no Windows notifications, no alerts on phones, and new replies aren't read aloud by themselves. Everything is still listed here.</p>
        <div className="flex flex-wrap items-center gap-3 mt-3 text-[13.5px]">
          <Switch on={quiet.on} onChange={(on) => setQuiet({ on })} label="Quiet hours" />
          <label className="flex items-center gap-2 text-dim">
            From
            <input type="time" value={quiet.from} onChange={(e) => e.target.value && setQuiet({ from: e.target.value.slice(0, 5) })} className="h-8 px-2 rounded-lg bg-night border border-line text-moon" />
          </label>
          <label className="flex items-center gap-2 text-dim">
            to
            <input type="time" value={quiet.to} onChange={(e) => e.target.value && setQuiet({ to: e.target.value.slice(0, 5) })} className="h-8 px-2 rounded-lg bg-night border border-line text-moon" />
          </label>
          {quiet.from === quiet.to ? <span className="text-warn text-[12.5px]">Pick two different times.</span> : quiet.from > quiet.to && <span className="text-faint text-[12.5px]">until the next morning</span>}
        </div>
      </section>

      <p className="text-[13px] text-dim">
        A chat color's or a friend's own sound goes before the one picked here, and a mute here silences it too.{" "}
        <button onClick={() => go({ type: "settings" })} className="text-gold underline underline-offset-2">
          Chat sounds, friends' sounds and the usual chime are in Settings
        </button>
      </p>
    </>
  );
}

function KindRow({ kind }: { kind: KindInfo }) {
  const k = useNoticeSettings((s) => s.kinds[kind.id]);
  const setKind = useNoticeSettings((s) => s.setKind);
  const silent = k.muted || k.sound === "none";
  const test = (sound = k.sound, volume = k.volume) => sound !== "none" && playNotice(sound ?? "usual", kind.usual, volume);
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5 border-t border-line/60 first-of-type:border-t-0">
      <div className="flex-1 min-w-[200px]">
        <div className="text-[14px]">{kind.name}</div>
        <div className="text-[12px] text-dim">{kind.hint}</div>
      </div>
      <button
        onClick={() => setKind(kind.id, { muted: !k.muted })}
        aria-pressed={k.muted}
        aria-label={`Mute ${kind.name}`}
        title={k.muted ? "Muted. Click to hear it again" : "Mute"}
        className={clsx("w-8 h-8 grid place-items-center rounded-lg", k.muted ? "bg-bad/15 text-bad" : "text-dim hover:text-moon hover:bg-raise")}
      >
        {k.muted ? <VolumeX size={15} /> : <Volume2 size={15} />}
      </button>
      <input
        type="range"
        min={0}
        max={100}
        step={5}
        value={k.volume}
        disabled={silent}
        onChange={(e) => setKind(kind.id, { volume: Number(e.target.value) })}
        onPointerUp={(e) => test(k.sound, Number(e.currentTarget.value))}
        aria-label={`Volume of ${kind.name}`}
        title={`Volume ${k.volume}%`}
        className="w-20 accent-gold disabled:opacity-40"
      />
      <select
        aria-label={`Sound for ${kind.name}`}
        value={k.sound ?? ""}
        disabled={k.muted}
        onChange={(e) => {
          const sound = e.target.value || null;
          setKind(kind.id, { sound });
          test(sound);
        }}
        className="h-8 w-[140px] px-2 rounded-lg bg-night border border-line text-[13px] focus:outline-none focus:border-gold disabled:opacity-40"
      >
        <option value="">Usual chime</option>
        {SOUNDS.map((s) => (
          <option key={s.id} value={s.id}>
            {s.label}
          </option>
        ))}
        <option value="none">No sound</option>
      </select>
      <button onClick={() => test()} disabled={silent} title="Play" aria-label={`Play the sound for ${kind.name}`} className="w-8 h-8 grid place-items-center rounded-full bg-gold/20 text-gold hover:bg-gold/30 disabled:opacity-40">
        <Play size={13} fill="currentColor" />
      </button>
      <div className="w-[100px] space-y-1.5">
        <Switch on={k.popup} onChange={(popup) => setKind(kind.id, { popup })} label="Windows" says={`Windows notification for ${kind.name}`} />
        {PHONE_KINDS.includes(kind.id) && <Switch on={k.phone} onChange={(phone) => setKind(kind.id, { phone })} label="Phone" says={`Alert on paired phones for ${kind.name}`} />}
      </div>
    </div>
  );
}

function Switch({ on, onChange, label, says }: { on: boolean; onChange: (on: boolean) => void; label: string; says?: string }) {
  return (
    <button role="switch" aria-checked={on} aria-label={says ?? label} title={says} onClick={() => onChange(!on)} className="flex items-center gap-2 text-[13px] text-dim hover:text-moon">
      <span className={clsx("w-9 h-5 rounded-full relative transition-colors shrink-0", on ? "bg-gold" : "bg-line")}>
        <span className={clsx("absolute top-0.5 w-4 h-4 rounded-full bg-night transition-all", on ? "left-[18px]" : "left-0.5")} />
      </span>
      {label}
    </button>
  );
}
