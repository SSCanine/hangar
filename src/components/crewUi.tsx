// Small pieces the Crew page and its sections share.
import clsx from "clsx";
import { Check } from "lucide-react";
import { useCallback, useState } from "react";
import { errText } from "../lib/api";
import type { CrewPeer } from "../lib/crew";
import { useStore } from "../lib/store";

const btn = "h-8 px-3 rounded-md text-[13.5px] inline-flex items-center gap-1.5 disabled:opacity-40";
export const primary = clsx(btn, "bg-gold text-night font-medium");
export const ghost = clsx(btn, "text-dim hover:text-moon hover:bg-raise");
export const card = "rounded-2xl border border-line bg-panel/50 p-5";

export function useRun() {
  const toast = useStore((s) => s.toast);
  const [busy, setBusy] = useState<string | null>(null);
  const run = useCallback(
    async <T,>(key: string, p: () => Promise<T>, done?: string): Promise<T | undefined> => {
      setBusy(key);
      try {
        const r = await p();
        if (done) toast(done);
        return r;
      } catch (e) {
        toast(errText(e), "bad");
      } finally {
        setBusy(null);
      }
    },
    [toast],
  );
  return { busy, run };
}

export function Section({ title, hint, children, actions }: { title: string; hint?: string; children: React.ReactNode; actions?: React.ReactNode }) {
  return (
    <section className="mb-7">
      <div className="flex items-end gap-3 mb-2.5">
        <div className="flex-1">
          <h2 className="text-[15px] font-semibold">{title}</h2>
          {hint && <p className="text-[12.5px] text-faint mt-0.5">{hint}</p>}
        </div>
        {actions}
      </div>
      {children}
    </section>
  );
}

export function PeerPicker({ peers, chosen, onChange }: { peers: CrewPeer[]; chosen: string[]; onChange: (v: string[]) => void }) {
  const ok = peers.filter((p) => p.confirmed);
  if (!ok.length) return <p className="text-[13px] text-faint">Pair with someone first.</p>;
  return (
    <div className="flex flex-wrap gap-1.5">
      {ok.map((p) => {
        const on = chosen.includes(p.id);
        return (
          <button
            key={p.id}
            onClick={() => onChange(on ? chosen.filter((x) => x !== p.id) : [...chosen, p.id])}
            className={clsx("h-7 px-2.5 rounded-full border text-[13px] inline-flex items-center gap-1", on ? "border-gold bg-gold/15 text-moon" : "border-line text-dim hover:text-moon")}
          >
            {on && <Check size={12} />} {p.name}
          </button>
        );
      })}
    </div>
  );
}
