import clsx from "clsx";
import { Globe, Smartphone, X } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errText } from "../lib/api";
import { useStore } from "../lib/store";
import type { RemoteStatus } from "../lib/types";

function ago(ms: number): string {
  if (!ms) return "never";
  const s = (Date.now() - ms) / 1000;
  if (s < 90) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return new Date(ms).toLocaleDateString();
}

/** Hangar Remote: the phone page (chats, tools, meters) on the home network. */
export function RemoteCard() {
  const { toast, set } = useStore();
  const [st, setSt] = useState<RemoteStatus | null>(null);
  const [busy, setBusy] = useState(false);

  async function look() {
    try {
      setSt(await api.remoteStatus());
    } catch {
      setSt(null);
    }
  }
  useEffect(() => {
    void look();
    // Faster while a pairing code is showing, so a new phone appears as soon as it pairs.
    const t = setInterval(() => void look(), st?.pairing ? 2000 : 10000);
    return () => clearInterval(t);
  }, [!!st?.pairing]);

  async function run(p: Promise<RemoteStatus>) {
    setBusy(true);
    try {
      setSt(await p);
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setBusy(false);
    }
  }

  function revoke(id: string, name: string) {
    set({
      confirm: {
        title: `Unpair ${name}?`,
        body: "It stops working right away. You can pair it again with a new code.",
        action: "Unpair",
        danger: true,
        onYes: () => void run(api.remoteRevoke(id)),
      },
    });
  }

  if (!st) return null;
  const on = st.enabled && st.running;
  const url = st.urls[0] ?? `http://<this PC>:${st.port}`;
  const left = st.pairing ? Math.max(0, Math.round((st.pairing.expires - Date.now()) / 60000)) : 0;

  return (
    <section className="rounded-2xl border border-line bg-panel/50 p-6 mb-5">
      <div className="flex items-start gap-3 mb-3">
        <h2 className="flex items-center gap-2.5 text-[17px] font-semibold flex-1">
          <Smartphone size={18} className={on ? "text-live" : "text-gold"} /> Phone remote
        </h2>
        <button
          role="switch"
          aria-checked={st.enabled}
          disabled={busy}
          onClick={() => void run(api.remoteSet(!st.enabled))}
          className={clsx("mt-0.5 w-9 h-5 rounded-full relative transition-colors shrink-0", st.enabled ? "bg-gold" : "bg-line")}
        >
          <span className={clsx("absolute top-0.5 w-4 h-4 rounded-full bg-night transition-all", st.enabled ? "left-[18px]" : "left-0.5")} />
        </button>
      </div>
      <p className="text-[13.5px] text-dim">
        Your chats, tools and meters on your phone: open and answer Claude sessions, start and stop tools. Works on your home Wi-Fi, and anywhere else with Away from home on. Each phone pairs once with a code and can be unpaired here. Windows may ask to allow Hangar through the firewall the first time.
      </p>
      {st.error && <p className="text-[13px] text-bad mt-2">{st.error}</p>}

      {on && (
        <div className="mt-4 space-y-4">
          <div className="text-[13.5px]">
            <span className="text-dim">At home, open </span>
            <span className="font-mono text-moon select-all">{url}</span>
          </div>

          <div className="rounded-xl border border-line bg-night p-4">
            <div className="flex items-start gap-3">
              <div className="flex-1">
                <div className="flex items-center gap-2 text-[14px] font-medium">
                  <Globe size={15} className={st.away_online ? "text-live" : "text-dim"} /> Away from home
                  {st.away_running && <span className={clsx("text-[12px] font-normal", st.away_online ? "text-live" : "text-warn")}>{st.away_online ? "ready" : "connecting…"}</span>}
                </div>
                <p className="text-[12.5px] text-dim mt-1">
                  Use the phone page anywhere: on mobile data or someone else's Wi-Fi. Works on Android and iPhone, with nothing to install or sign up for. The phone connects to this PC over an encrypted link
                  (directly when it can, otherwise through a public relay that only passes encrypted data along). Pair a phone with Away on and its QR code sets this up.
                </p>
              </div>
              <button
                role="switch"
                aria-checked={st.away}
                aria-label="Away from home"
                disabled={busy}
                onClick={() => void run(api.remoteAway(!st.away))}
                className={clsx("mt-0.5 w-9 h-5 rounded-full relative transition-colors shrink-0", st.away ? "bg-gold" : "bg-line")}
              >
                <span className={clsx("absolute top-0.5 w-4 h-4 rounded-full bg-night transition-all", st.away ? "left-[18px]" : "left-0.5")} />
              </button>
            </div>
            {st.away_running && (
              <button
                onClick={() =>
                  set({
                    confirm: {
                      title: "Reset the away link?",
                      body: "Phones using Hangar away from home stop connecting until you pair them again with a new QR code, and alerts stop on every phone. At home they keep working.",
                      action: "Reset",
                      danger: true,
                      onYes: () => void run(api.remoteAwayReset()),
                    },
                  })
                }
                className="mt-2 h-7 px-2.5 rounded-md text-dim hover:text-moon hover:bg-raise text-[12.5px]"
              >
                Reset the away link
              </button>
            )}
          </div>

          {st.pairing ? (
            <div className="flex gap-5 items-center rounded-xl bg-night border border-line p-4">
              <div className="w-[150px] h-[150px] rounded-lg overflow-hidden bg-white shrink-0 [&>svg]:w-full [&>svg]:h-full" dangerouslySetInnerHTML={{ __html: st.pairing.qr }} />
              <div className="flex-1 min-w-0">
                <div className="text-[13px] text-dim">
                  {st.pairing.away
                    ? "Scan with the phone's camera. It connects from anywhere and pairs in one go. Or, on the home Wi-Fi, type this code on the phone:"
                    : "Scan with the phone's camera, or type this code on the phone:"}
                </div>
                <div className="font-mono text-[34px] tracking-[0.25em] text-gold my-1">{st.pairing.code}</div>
                <div className="text-[12.5px] text-faint">
                  Works once, for {left} more min. Every phone needs its own code, and so does a Home Screen icon next to Safari.
                </div>
                <button onClick={() => void run(api.remotePairCancel())} className="mt-2 h-7 px-2.5 rounded-md text-dim hover:text-moon hover:bg-raise text-[13px]">
                  Done pairing
                </button>
              </div>
            </div>
          ) : (
            <button onClick={() => void run(api.remotePair())} disabled={busy} className="h-8 px-3 rounded-md bg-gold text-night font-medium text-[13.5px] disabled:opacity-40">
              Pair a phone
            </button>
          )}

          {st.devices.length > 0 && (
            <div>
              <div className="text-[12px] uppercase tracking-wider text-faint mb-1.5">Paired</div>
              <p className="text-[12.5px] text-dim mb-1.5">View only lets a phone read your chats, notes, tools and meters. It can't send, start, stop or close anything, change the sound or lock the PC.</p>
              {st.devices.map((d) => (
                <div key={d.id} className="flex items-center gap-2 min-h-9 px-2.5 rounded-lg border border-line bg-night mb-1.5 text-[13px]">
                  <Smartphone size={13} className="text-dim shrink-0" />
                  <span className="flex-1 min-w-0 truncate" title={d.name}>{d.name}</span>
                  <span className="text-faint">
                    {d.alerts && "alerts on, "}
                    seen {ago(d.last_seen)}
                    {d.last_ip ? ` from ${d.last_ip}` : ""}
                  </span>
                  <button
                    role="switch"
                    aria-checked={d.view_only}
                    aria-label={`View only for ${d.name}`}
                    disabled={busy}
                    onClick={() => void run(api.remoteViewOnly(d.id, !d.view_only))}
                    className={clsx("h-6 px-2 rounded-md flex items-center gap-1.5", d.view_only ? "text-gold" : "text-dim hover:text-moon")}
                  >
                    <span className={clsx("w-7 h-4 rounded-full relative shrink-0", d.view_only ? "bg-gold" : "bg-line")}>
                      <span className={clsx("absolute top-0.5 w-3 h-3 rounded-full bg-night", d.view_only ? "left-[14px]" : "left-0.5")} />
                    </span>
                    View only
                  </button>
                  <button title="Unpair" aria-label={`Unpair ${d.name}`} onClick={() => revoke(d.id, d.name)} className="w-6 h-6 grid place-items-center rounded text-dim hover:text-bad hover:bg-raise">
                    <X size={13} />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
