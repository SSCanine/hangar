// The "What's new" window (Settings > Updates, or Ctrl K). The list is in lib/whatsNew.ts.

import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { useStore } from "../lib/store";
import { NEWS, unread } from "../lib/whatsNew";

/** Shown until the newest change has been looked at. */
export function NewsDot() {
  return <span role="img" aria-label="New since you last looked" title="New since you last looked" className="w-2 h-2 shrink-0 rounded-full bg-gold" />;
}

const day = (date: string) => new Date(`${date}T12:00:00`).toLocaleDateString("en-US", { day: "numeric", month: "long", year: "numeric" });

export function WhatsNew() {
  const open = useStore((s) => s.newsOpen);
  return open ? <Window /> : null;
}

function Window() {
  const set = useStore((s) => s.set);
  // Opening it counts as seen; the marks stay until it closes.
  const [fresh] = useState(() => unread(useStore.getState().newsSeen));
  useEffect(() => {
    set({ newsSeen: NEWS[0]?.id ?? "" });
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && set({ newsOpen: false });
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [set]);
  const close = () => set({ newsOpen: false });
  return (
    <div className="fixed inset-0 z-[60] bg-night/70 grid place-items-center" onMouseDown={close}>
      <div
        role="dialog"
        aria-modal
        aria-labelledby="whats-new-title"
        className="w-[620px] max-w-[94vw] max-h-[80vh] flex flex-col rounded-2xl bg-panel border border-line"
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="flex items-start gap-3 px-6 pt-6 pb-4 border-b border-line">
          <div className="flex-1">
            <h2 id="whats-new-title" className="text-[18px] font-semibold">
              What's new in Hangar
            </h2>
            <p className="text-dim text-[13px] mt-1">What changed in the latest updates, newest first.</p>
          </div>
          <button autoFocus aria-label="Close" onClick={close} className="w-8 h-8 grid place-items-center rounded-lg text-dim hover:text-moon hover:bg-raise">
            <X size={16} />
          </button>
        </div>
        <ul tabIndex={0} aria-label="Changes" className="overflow-y-auto px-6 py-5 space-y-5 selectable">
          {NEWS.map((n) => (
            <li key={n.id}>
              <h3 className="flex items-center gap-2 font-medium">
                {n.title}
                {fresh.has(n.id) && <span className="px-1.5 rounded-full bg-gold text-night text-[11px] font-semibold">New</span>}
              </h3>
              <p className="text-dim text-[13.5px] mt-1">{n.text}</p>
              <time dateTime={n.date} className="block text-faint text-[12px] mt-1">
                {day(n.date)}
              </time>
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
