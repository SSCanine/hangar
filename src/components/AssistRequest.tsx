// Remote help: "Ask to see their screen", on a paired person in Crew and in a Room's header.
// Asks with an optional short reason. The answer, and their screen, show in the viewer.

import clsx from "clsx";
import { Monitor } from "lucide-react";
import { useState } from "react";
import { errText } from "../lib/api";
import { assist } from "../lib/assist";
import { useStore } from "../lib/store";

export interface AskPerson {
  id: string;
  name: string;
}

function AskDialog({ people, onClose }: { people: AskPerson[]; onClose: () => void }) {
  const toast = useStore((s) => s.toast);
  const [who, setWho] = useState(people[0]?.id ?? "");
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const name = people.find((p) => p.id === who)?.name ?? "them";

  async function ask() {
    if (!who || busy) return;
    setBusy(true);
    try {
      await assist.request(who, reason.trim());
      onClose();
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="fixed inset-0 z-[66] bg-night/60 backdrop-blur-[2px] grid place-items-center p-6" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Ask to see their screen"
        className="room-dialog w-full max-w-[460px] rounded-2xl border border-line bg-panel shadow-2xl p-6"
        onKeyDown={(e) => e.key === "Escape" && onClose()}
      >
        <h2 className="text-[17px] font-semibold flex items-center gap-2">
          <Monitor size={17} className="text-gold" /> Ask to see {people.length > 1 ? "a screen" : `${name}'s screen`}
        </h2>
        {people.length > 1 && (
          <div className="flex flex-wrap gap-1.5 mt-3">
            {people.map((p) => (
              <button
                key={p.id}
                onClick={() => setWho(p.id)}
                className={clsx("h-7 px-2.5 rounded-full border text-[13px]", p.id === who ? "border-gold bg-gold/15 text-moon" : "border-line text-dim hover:text-moon")}
              >
                {p.name}
              </button>
            ))}
          </div>
        )}
        <p className="text-[13px] text-dim mt-3">
          {name} gets a prompt and must click Allow. Then you see their screen here. To click or type for them, you ask again and they allow that too. Nothing is recorded.
        </p>
        <label className="block text-[12.5px] text-faint mt-4 mb-1" htmlFor="assist-reason">
          What do you need to help with? (optional, shown in the prompt)
        </label>
        <input
          id="assist-reason"
          autoFocus
          value={reason}
          maxLength={200}
          onChange={(e) => setReason(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && void ask()}
          placeholder="For example: signing in to the bank site"
          className="w-full h-9 bg-night border border-line rounded-lg px-3 text-[13.5px] outline-none focus:border-gold"
        />
        <div className="flex justify-end gap-2 mt-5">
          <button className="h-9 px-4 rounded-lg text-dim hover:text-moon hover:bg-raise" onClick={onClose}>
            Cancel
          </button>
          <button className="h-9 px-4 rounded-lg bg-gold text-night font-medium disabled:opacity-50" disabled={!who || busy} onClick={() => void ask()}>
            {busy ? "Asking…" : "Ask"}
          </button>
        </div>
      </div>
    </div>
  );
}

/** The button that opens the request. `people`: who can be asked (paired and confirmed). */
export function AskScreenButton({ people, compact, className }: { people: AskPerson[]; compact?: boolean; className?: string }) {
  const [open, setOpen] = useState(false);
  if (!people.length) return null;
  const one = people.length === 1 ? people[0].name : null;
  const label = one ? `Ask to see ${one}'s screen` : "Ask to see someone's screen";
  return (
    <>
      <button
        title={`${label}, to help them with something. They must allow it.`}
        onClick={() => setOpen(true)}
        className={clsx(
          compact ? "w-7 h-7 grid place-items-center rounded-md text-dim hover:text-gold hover:bg-raise" : "flex items-center gap-1.5 h-7 px-2 rounded-md text-[12px] border border-line text-dim hover:text-moon transition-colors",
          className,
        )}
      >
        <Monitor size={compact ? 14 : 13} />
        {!compact && "Ask to see screen"}
      </button>
      {open && <AskDialog people={people} onClose={() => setOpen(false)} />}
    </>
  );
}
