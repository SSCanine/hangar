import { useEffect, useState } from "react";
import { api, errText, type SessionProc, type SessionProcs } from "../lib/api";
import { useStore } from "../lib/store";

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
const mb = (b: number) => (b >= 1e9 ? `${(b / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(b / 1e6))} MB`);

/** "Close": ends a Claude session, closes the programs only it was using, drops its link to
 * claude.ai, then keeps a short note and sends its files to the Recycle Bin (Done & wipe).
 * Hangar decides what to close: anything another chat, app or Hangar tool still uses stays open. */
export function CloseSession() {
  const target = useStore((s) => s.closing);
  const { set, toast, forgetChat } = useStore.getState();
  const [info, setInfo] = useState<SessionProcs | null>(null);
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setInfo(null);
    setErr("");
    setBusy(false);
    if (!target) return;
    let alive = true;
    api
      .chatsProcs(target.session_id)
      .then((i) => alive && setInfo(i))
      .catch((e) => alive && setErr(errText(e)));
    return () => {
      alive = false;
    };
  }, [target]);

  useEffect(() => {
    if (!target) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !busy && set({ closing: null });
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [target, busy, set]);

  if (!target) return null;
  const close = () => !busy && set({ closing: null });
  const closing = info?.procs.filter((p) => p.close) ?? [];
  const staying = info?.procs.filter((p) => !p.close) ?? [];

  async function go() {
    if (!target || !info) return;
    setBusy(true);
    try {
      const r = await api.chatsClose(target.id, target.session_id, target.cwd, target.name);
      forgetChat(target.id);
      void api.voiceForgetChat(target.id).catch(() => {});
      const said = [
        r.ended ? "Session ended" : "Session was already stopped",
        r.killed.length ? `${plural(r.killed.length, "program")} closed` : "",
        r.kept.length ? `${plural(r.kept.length, "program")} left open for others` : "",
        r.wiped ? `note kept, ${mb(r.wiped.freed)} to the Recycle Bin` : "",
      ].filter(Boolean);
      toast(`${said.join(", ")}.`, "ok");
      if (r.wipe_error) toast(`${r.wipe_error}. The chat is archived; nothing was recycled.`, "bad");
      if (r.wiped?.left.length) toast(`${plural(r.wiped.left.length, "file")} wouldn't go to the Recycle Bin; they are still in ${r.wiped.folder}.`, "bad");
      if (r.left.length) toast(`Still running: ${r.left.join(", ")}. Close it from the CPU panel.`, "bad");
      set({ closing: null });
      target.onDone?.();
    } catch (e) {
      setErr(errText(e));
      setBusy(false);
    }
  }

  const interactive = info?.kind === "interactive";
  return (
    <div className="fixed inset-0 z-[60] bg-night/70 grid place-items-center" onMouseDown={close}>
      <div role="dialog" aria-modal className="w-[620px] max-w-[94vw] rounded-2xl bg-panel border border-line p-6" onMouseDown={(e) => e.stopPropagation()}>
        <h2 className="text-[18px] font-semibold">Close "{target.name || target.id}"?</h2>
        {!info && !err && <p className="text-dim mt-3 text-[13.5px]">Looking for everything this chat started…</p>}
        {info && (
          <div className="mt-3 space-y-3 text-[13.5px] text-dim">
            <ul className="space-y-1.5 list-disc pl-5">
              <li>
                {info.running
                  ? interactive
                    ? "Ends the chat. It runs in VS Code or a terminal, so that window's chat ends too."
                    : "Ends the chat."
                  : "The chat itself is already stopped."}{" "}
                It also leaves claude.ai and the Claude phone app.
              </li>
              <li>
                {closing.length ? `Closes ${plural(closing.length, "program")} only this chat was using.` : "It left nothing running that only it uses."}
                {staying.length > 0 && ` Leaves ${plural(staying.length, "program")} open because something else still needs ${staying.length === 1 ? "it" : "them"}.`}
              </li>
              <li>Keeps a short note of what was done (under Past chats) and sends the chat's files to the Recycle Bin.</li>
            </ul>
            {info.procs.length > 0 && (
              <div className="max-h-[34vh] overflow-y-auto rounded-lg border border-line divide-y divide-line/60">
                {closing.map((p) => (
                  <Row key={p.pid} p={p} />
                ))}
                {staying.map((p) => (
                  <Row key={p.pid} p={p} />
                ))}
              </div>
            )}
          </div>
        )}
        {err && <p className="mt-3 text-bad text-[13px] selectable">{err}</p>}
        <div className="flex justify-end gap-2 mt-6">
          <button autoFocus onClick={close} disabled={busy} className="h-9 px-4 rounded-lg text-dim hover:text-moon hover:bg-raise disabled:opacity-40">
            Not now
          </button>
          <button onClick={() => void go()} disabled={!info || busy} className="h-9 px-4 rounded-lg bg-bad text-night font-medium disabled:opacity-40">
            {busy ? "Closing, then writing the note…" : "Close & wipe"}
          </button>
        </div>
      </div>
    </div>
  );
}

function Row({ p }: { p: SessionProc }) {
  return (
    <div className={p.close ? "px-3 py-2" : "px-3 py-2 opacity-70"}>
      <span className="flex items-baseline gap-2">
        <span className={p.close ? "text-bad text-[11.5px] w-[52px] shrink-0" : "text-live text-[11.5px] w-[52px] shrink-0"}>{p.close ? "closes" : "stays"}</span>
        <span className="text-moon">{p.name}</span>
        {p.ports.length > 0 && <span className="text-[11.5px] text-gold num">:{p.ports.join(", :")}</span>}
        <span className="ml-auto text-[11.5px] text-faint num">{p.mem} MB</span>
      </span>
      <span className="block truncate text-[11.5px] text-faint pl-[60px]" title={p.cmd}>
        {p.why}
      </span>
    </div>
  );
}
