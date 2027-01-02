// Spoken messages Hangar kept. KeptCard sits above a chat's message box when the last one reached no
// chat; KeptList is all of them, in Settings > Voice hotkey.
import { Mic, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errText } from "../lib/api";
import { fate, length, offered, size, type Kept } from "../lib/kept";
import { useStore } from "../lib/store";
import type { OnScreen } from "../lib/voiceTarget";

function useKept(): [Kept[], () => void] {
  const [list, setList] = useState<Kept[]>([]);
  const load = useCallback(() => void api.voiceKept().then(setList).catch(() => undefined), []);
  useEffect(() => {
    load();
    return api.onVoiceKept(load);
  }, [load]);
  return [list, load];
}

const BTN = "h-8 px-3 rounded-lg border border-line text-[13px] hover:border-faint disabled:opacity-40";

function Actions({ k, view, edit, reload }: { k: Kept; view?: OnScreen; edit?: (text: string) => void; reload: () => void }) {
  const { toast, set } = useStore.getState();
  const [busy, setBusy] = useState(false);
  const [sound, setSound] = useState("");
  const url = useRef("");
  useEffect(() => () => URL.revokeObjectURL(url.current), []);

  async function run(work: () => Promise<string | void>) {
    setBusy(true);
    try {
      const said = await work();
      if (said) toast(said, "ok");
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setBusy(false);
      reload();
    }
  }
  const send = () => void run(async () => (await api.voiceKeptSend(k.id, view ?? null), "Your voice message is sent"));
  const inUse = busy || k.state === "recording" || k.state === "sending";
  return (
    <>
      <div className="flex flex-wrap gap-2 mt-2">
        {(view || k.to) && (
          <button
            className={BTN + " text-gold border-gold/50"}
            disabled={inUse || !k.text}
            onClick={() =>
              k.state === "sent"
                ? set({ confirm: { title: "Send it once more?", body: "This message was sent before, so the chat would get it twice.", action: "Send again", onYes: send } })
                : send()
            }
          >
            {view ? "Send to this chat" : `Send to ${k.to?.title || k.to?.project || "its chat"}`}
          </button>
        )}
        {edit && (
          <button className={BTN} disabled={inUse || !k.text} onClick={() => void run(async () => (edit(k.text), await api.voiceKeptSeen(k.id, true)))}>
            Edit first
          </button>
        )}
        {!edit && (
          <button className={BTN} disabled={!k.text} onClick={() => void run(async () => (await navigator.clipboard.writeText(k.text), "Copied"))}>
            Copy
          </button>
        )}
        {k.sound && (
          <button
            className={BTN}
            disabled={busy}
            onClick={() =>
              void run(async () => {
                URL.revokeObjectURL(url.current);
                url.current = URL.createObjectURL(await api.voiceKeptSound(k.id));
                setSound(url.current);
              })
            }
          >
            Listen
          </button>
        )}
        <button className={BTN} disabled={inUse} onClick={() => void run(async () => (await api.voiceKeptDelete(k.id), "Moved to the Recycle Bin"))}>
          Delete
        </button>
      </div>
      {sound && <audio controls autoPlay src={sound} className="mt-2 w-full h-9" />}
    </>
  );
}

/** Above the message box: the last spoken message, when it reached no chat. */
export function KeptCard({ view, edit }: { view: OnScreen; edit: (text: string) => void }) {
  const [list, reload] = useKept();
  const k = offered(list, Date.now());
  if (!k) return null;
  return (
    <section aria-label="Your last voice message" className="mb-3 rounded-xl border border-gold/50 bg-gold/5 px-3.5 py-3">
      <div className="flex items-center gap-2 text-[13.5px]">
        <Mic size={15} className="text-gold shrink-0" />
        <b className="shrink-0">Your last voice message</b>
        <span className="text-dim truncate" title={fate(k)}>
          {new Date(Number(k.id)).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })} · {fate(k)}
        </span>
        <button
          aria-label="Close this card"
          title="Close. It stays in Settings > Voice hotkey"
          className="ml-auto text-faint hover:text-moon"
          onClick={() => void api.voiceKeptSeen(k.id, false).then(reload).catch(() => undefined)}
        >
          <X size={15} />
        </button>
      </div>
      <p className="mt-1.5 text-[13.5px] whitespace-pre-wrap max-h-32 overflow-y-auto selectable">
        {k.rough && <span className="text-dim">Quick version: </span>}
        {k.text}
      </p>
      <Actions key={k.id} k={k} view={k.named ? undefined : view} edit={edit} reload={reload} />
    </section>
  );
}

/** Settings: everything that is kept. */
export function KeptList() {
  const [list, reload] = useKept();
  const [open, setOpen] = useState("");
  const [all, setAll] = useState(false);
  const [room, setRoom] = useState(0);
  useEffect(() => void api.voiceKeptBytes().then(setRoom).catch(() => undefined), [list]);
  if (!list.length) return <p className="text-[12.5px] text-faint mt-2">Nothing kept yet.</p>;
  return (
    <div className="mt-3 max-w-xl">
      <p className="text-[12.5px] text-dim mb-1.5">{list.length === 1 ? "1 message" : `${list.length} messages`}, {size(room)}</p>
      <ul className="space-y-1.5" aria-label="Kept voice messages">
        {(all ? list : list.slice(0, 5)).map((k) => (
          <li key={k.id} className="text-[13px]">
            <button className="w-full text-left flex gap-2 hover:text-gold" aria-expanded={open === k.id} onClick={() => setOpen(open === k.id ? "" : k.id)}>
              <span className="text-dim shrink-0 tabular-nums">
                {new Date(Number(k.id)).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" })}
              </span>
              {k.seconds > 0 && <span className="shrink-0">{length(k.seconds)}</span>}
              <span className="text-dim truncate">{fate(k)}</span>
            </button>
            {open === k.id && (
              <div className="mt-1.5 mb-3 pl-3 border-l border-line">
                <p className="whitespace-pre-wrap max-h-40 overflow-y-auto selectable">{k.text || "No words were found. You can still listen to it."}</p>
                <Actions k={k} reload={reload} />
              </div>
            )}
          </li>
        ))}
      </ul>
      {list.length > 5 && (
        <button className="mt-2 text-[12.5px] text-gold" onClick={() => setAll(!all)}>
          {all ? "Show fewer" : `Show all ${list.length}`}
        </button>
      )}
    </div>
  );
}
