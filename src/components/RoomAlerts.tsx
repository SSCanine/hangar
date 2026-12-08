// New messages in Crew rooms, wherever you are in the app: a toast slides in for 5 seconds
// (paused while the pointer is on it), then folds into a pulsing badge in the title bar. The
// badge or Reply opens the room in a window over everything, so split view stays as it is.

import clsx from "clsx";
import { MessageCircle, Users, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { dismiss, hideToast, openRoom, startRoomWatch, useRoomAlerts, type RoomAlert } from "../lib/roomWatch";
import { CrewRoom } from "./CrewRoom";

const SHOW_MS = 5000;
const LEAVE_MS = 320;

function initial(name: string) {
  return (name.trim()[0] ?? "?").toUpperCase();
}

function Toast({ alert }: { alert: RoomAlert }) {
  const [leaving, setLeaving] = useState(false);
  const left = useRef(SHOW_MS);
  const since = useRef(0);
  const timer = useRef<number | undefined>(undefined);

  const leave = () => {
    setLeaving(true);
    window.setTimeout(hideToast, LEAVE_MS);
  };
  const run = () => {
    since.current = Date.now();
    timer.current = window.setTimeout(leave, left.current);
  };
  useEffect(() => {
    run();
    return () => window.clearTimeout(timer.current);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // Hovering holds it (the countdown bar pauses with it).
  const pause = () => {
    window.clearTimeout(timer.current);
    left.current = Math.max(800, left.current - (Date.now() - since.current));
  };

  const where = alert.room.owner === "You" ? `your chat “${alert.room.title}”` : `${alert.room.owner}'s “${alert.room.title}”`;
  return (
    <div
      role="status"
      aria-live="polite"
      onMouseEnter={pause}
      onMouseLeave={run}
      className={clsx("room-toast fixed right-4 top-[52px] z-[70] w-[340px] rounded-2xl border border-line bg-panel/95 backdrop-blur shadow-2xl overflow-hidden", leaving && "leaving")}
    >
      <button className="w-full text-left flex gap-3 p-3.5 pr-9" onClick={() => openRoom(alert.room.key)} title="Open the room">
        <span className="w-9 h-9 shrink-0 rounded-full grid place-items-center bg-gold text-night font-semibold text-[15px]">{initial(alert.name)}</span>
        <span className="min-w-0 flex-1">
          <span className="flex items-baseline gap-1.5">
            <span className="font-semibold text-[13.5px] truncate">{alert.name}</span>
            {alert.count > 1 && <span className="text-[11px] text-gold shrink-0 num">{alert.count} new</span>}
          </span>
          <span className="block text-[11.5px] text-faint truncate">in {where}</span>
          <span className="block mt-1 text-[13px] text-moon line-clamp-2 break-words">{alert.text}</span>
        </span>
      </button>
      <button aria-label="Hide" title="Hide (it stays in the title bar)" onClick={leave} className="absolute top-2 right-2 w-6 h-6 grid place-items-center rounded-md text-faint hover:text-moon hover:bg-raise">
        <X size={13} />
      </button>
      <div className="flex items-center gap-2 px-3.5 pb-3 -mt-1">
        <button onClick={() => openRoom(alert.room.key)} className="h-7 px-3 rounded-lg bg-gold text-night text-[12.5px] font-medium flex items-center gap-1.5">
          <MessageCircle size={13} /> Reply
        </button>
        <button onClick={() => dismiss(alert.room.key)} className="h-7 px-2.5 rounded-lg text-[12.5px] text-dim hover:text-moon hover:bg-raise">
          Mark read
        </button>
      </div>
      <div className="h-[3px] bg-raise">
        <div className="room-timer h-full bg-gold" style={{ animationDuration: `${SHOW_MS}ms` }} />
      </div>
    </div>
  );
}

/** The title-bar badge: people waiting for you in a room. Shows once a toast has folded away. */
export function RoomBell() {
  const { alerts, toast } = useRoomAlerts();
  if (!alerts.length || (toast && alerts.length === 1)) return null;
  const total = alerts.reduce((n, a) => n + a.count, 0);
  const first = alerts[0];
  const names = [...new Set(alerts.map((a) => a.name))].join(", ");
  return (
    <button
      onClick={() => openRoom(first.room.key)}
      title={`${total} new room message${total === 1 ? "" : "s"} from ${names}. Click to reply.`}
      className="room-bell flex items-center gap-1.5 h-7 pl-1 pr-2.5 rounded-full bg-gold/15 border border-gold/60 text-gold text-[12.5px] font-medium max-w-[180px]"
    >
      <span className="w-5 h-5 rounded-full grid place-items-center bg-gold text-night text-[11px] font-semibold shrink-0">{initial(first.name)}</span>
      <span className="truncate">{first.name}</span>
      <span className="num shrink-0">{total > 99 ? "99+" : total}</span>
    </button>
  );
}

function RoomWindow() {
  const { open, rooms, alerts } = useRoomAlerts();
  const room = rooms.find((r) => r.key === open) ?? alerts.find((a) => a.room.key === open)?.room;
  // Other rooms waiting for you, as tabs.
  const others = alerts.filter((a) => a.room.key !== open);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        openRoom(null);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open]);

  if (!open || !room) return null;
  return (
    <div
      className="room-backdrop fixed inset-0 z-[60] bg-night/60 backdrop-blur-[2px] grid place-items-center p-6"
      onMouseDown={(e) => e.target === e.currentTarget && openRoom(null)}
    >
      <div role="dialog" aria-modal="true" aria-label={`Room: ${room.title}`} className="room-dialog w-full max-w-[520px] h-[min(640px,82vh)] rounded-2xl border border-line bg-panel shadow-2xl overflow-hidden flex flex-col">
        {others.length > 0 && (
          <div className="flex gap-1.5 px-3 pt-2.5 pb-1 overflow-x-auto shrink-0">
            {others.map((a) => (
              <button key={a.room.key} onClick={() => openRoom(a.room.key)} className="h-7 px-2.5 rounded-full border border-gold/60 bg-gold/10 text-gold text-[12px] flex items-center gap-1.5 shrink-0">
                <Users size={12} /> {a.room.title} <span className="num">{a.count}</span>
              </button>
            ))}
          </div>
        )}
        <div className="flex-1 min-h-0">
          <CrewRoom
            key={room.key}
            share={room.share}
            peer={room.peer}
            owner={room.owner}
            title={room.owner === "You" ? room.title : `${room.title} · ${room.owner}'s chat`}
            autoFocus
            onClose={() => openRoom(null)}
          />
        </div>
      </div>
    </div>
  );
}

/** Mount once: starts the watcher and shows the toast and the room window. */
export function RoomAlerts() {
  const { toast } = useRoomAlerts();
  useEffect(() => startRoomWatch(), []);
  return (
    <>
      {toast && <Toast key={`${toast.room.key}:${toast.at}`} alert={toast} />}
      <RoomWindow />
    </>
  );
}
