// Settings > Updates: check GitHub for a newer Hangar, install it (pull + build, in the
// background) and restart into it.

import clsx from "clsx";
import { CheckCircle2, Download, Loader2, RefreshCw, RotateCw, Sparkles, XCircle } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errText, type UpdateState } from "../lib/api";
import { useStore } from "../lib/store";
import { hasNews } from "../lib/whatsNew";
import { NewsDot } from "./WhatsNew";

const btn = "h-9 px-4 rounded-lg flex items-center gap-2 text-[13.5px] font-medium disabled:opacity-40";

export function UpdatesCard() {
  const toast = useStore((s) => s.toast);
  const news = useStore((s) => hasNews(s.newsSeen));
  const [st, setSt] = useState<UpdateState | null>(null);

  // Pick up an update already running (the card was closed and opened again), and follow it.
  useEffect(() => void api.updateStatus().then(setSt).catch(() => {}), []);
  const working = st?.stage === "checking" || st?.stage === "updating";
  useEffect(() => {
    if (st?.stage !== "updating") return;
    const t = setInterval(() => void api.updateStatus().then(setSt).catch(() => {}), 1500);
    return () => clearInterval(t);
  }, [st?.stage]);

  const check = () => {
    setSt((s) => ({ ...(s ?? { message: "", changes: [], log: [], step: "" }), stage: "checking" }));
    api.updateCheck().then(setSt, (e) => toast(errText(e), "bad"));
  };
  const install = () => api.updateInstall().then(setSt, (e) => toast(errText(e), "bad"));
  const restart = () => api.updateRestart().catch((e) => toast(errText(e), "bad"));

  return (
    <section className="rounded-2xl border border-line bg-panel/50 p-6 mb-5">
      <h2 className="flex items-center gap-2.5 text-[17px] font-semibold mb-3">
        <Download size={18} className="text-gold" /> Updates
      </h2>
      <p className="text-[13px] text-dim mb-3">Gets the newest Hangar from GitHub and builds it on this PC. Your tools, chats and settings stay as they are.</p>

      <div className="flex flex-wrap items-center gap-2">
        {st?.stage !== "built" && (
          <button className={clsx(btn, "bg-raise text-moon hover:text-gold")} disabled={working} onClick={check}>
            {st?.stage === "checking" ? <Loader2 size={14} className="animate-spin" /> : <RefreshCw size={14} />} Check for updates
          </button>
        )}
        {st?.stage === "ready" && (
          <button className={clsx(btn, "bg-gold text-night")} onClick={() => void install()}>
            <Download size={14} /> Install update
          </button>
        )}
        {st?.stage === "built" && (
          <button className={clsx(btn, "bg-gold text-night")} onClick={() => void restart()}>
            <RotateCw size={14} /> Restart Hangar
          </button>
        )}
        <button className={clsx(btn, "text-dim hover:text-moon hover:bg-raise")} onClick={() => useStore.getState().set({ newsOpen: true })}>
          <Sparkles size={14} /> What's new {news && <NewsDot />}
        </button>
      </div>

      {st?.message && (
        <p className={clsx("mt-3 text-[13px] flex items-start gap-1.5 whitespace-pre-wrap", st.stage === "failed" ? "text-bad" : "text-moon")}>
          {st.stage === "failed" ? <XCircle size={14} className="mt-0.5 shrink-0" /> : st.stage === "current" || st.stage === "built" ? <CheckCircle2 size={14} className="mt-0.5 shrink-0 text-gold" /> : null}
          {st.message}
        </p>
      )}

      {st?.stage === "ready" && st.changes.length > 0 && (
        <ul className="mt-2 max-h-40 overflow-y-auto rounded-lg border border-line bg-night px-3 py-2 text-[12.5px] text-dim space-y-0.5">
          {st.changes.map((c) => (
            <li key={c} className="truncate">
              <span className="font-mono text-faint">{c.slice(0, 7)}</span> {c.slice(8)}
            </li>
          ))}
        </ul>
      )}

      {st?.stage === "updating" && (
        <p className="mt-3 text-[13px] text-moon flex items-center gap-2">
          <Loader2 size={14} className="animate-spin text-gold" /> {st.step || "Starting"}… You can keep using Hangar meanwhile.
        </p>
      )}

      {(st?.stage === "updating" || st?.stage === "failed") && st.log.length > 0 && (
        <pre className="mt-2 max-h-48 overflow-auto rounded-lg border border-line bg-night p-3 text-[11.5px] text-dim whitespace-pre-wrap selectable">{st.log.join("\n")}</pre>
      )}
    </section>
  );
}
