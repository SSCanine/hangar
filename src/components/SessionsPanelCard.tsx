// Settings > Sessions panel: pick the global key that opens the panel, or leave it off.
import clsx from "clsx";
import { PanelTop } from "lucide-react";
import { useEffect, useState } from "react";
import { api, errText } from "../lib/api";
import { PANEL_KEYS, type PanelStatus } from "../lib/sessionsPanel";

export function SessionsPanelCard() {
  const [st, setSt] = useState<PanelStatus | null>(null);
  const [err, setErr] = useState("");

  useEffect(() => {
    void api
      .panelGet()
      .then(setSt)
      .catch((e) => setErr(errText(e)));
  }, []);

  async function pick(hotkey: string) {
    setErr("");
    try {
      setSt(await api.panelSet({ hotkey }));
    } catch (e) {
      setErr(errText(e));
    }
  }

  const key = st?.settings.hotkey ?? "";
  // A key saved by hand that isn't one of the choices still shows as the picked one.
  const keys = PANEL_KEYS.includes(key) ? PANEL_KEYS : [...PANEL_KEYS, key];

  return (
    <section data-advanced className="rounded-2xl border border-line bg-panel/50 p-6 mb-5">
      <h2 className="flex items-center gap-2.5 text-[17px] font-semibold mb-3">
        <PanelTop size={18} className="text-gold" /> Sessions panel
      </h2>
      <p className="text-[13px] text-dim mb-3">
        A key that works anywhere in Windows, even over a full-screen app. It opens a small list of your recent Claude chats: press 1-9 to pick one, type a
        reply and press Enter, press R to hear its last answer, Esc to go back to what you were doing. Off until you pick a key.
      </p>
      <div className="flex flex-wrap gap-2 items-center">
        {keys.map((k) => (
          <button
            key={k || "off"}
            disabled={!st}
            aria-pressed={key === k}
            onClick={() => void pick(k)}
            className={clsx("rounded-lg border px-2.5 py-1.5 text-[13px]", key === k ? "border-gold bg-gold/10" : "border-line hover:border-faint")}
          >
            {k || "Off"}
          </button>
        ))}
      </div>
      {key && !st?.error && !err && <p className="text-[12px] text-faint mt-2">While Hangar is running, {key} belongs to it: other apps won't see that key.</p>}
      {(st?.error || err) && <p className="text-[12.5px] text-bad mt-2">{err || st?.error}</p>}
    </section>
  );
}
