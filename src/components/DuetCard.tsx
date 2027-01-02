// A ```duet block in a Claude reply, shown as a hand-off card. Send copies the prompt (with a note
// telling Duet which account to work in and where to leave the result) and opens Duet; you paste
// it there yourself. Pull result types a message into the chat the card is in, asking it to fetch
// the result. With more than one account set up in Settings > Claude Duet, the card shows which
// one the task goes to and lets you switch before sending.
import { Check, ChevronDown, Copy, Download, ExternalLink, Send, UserRound } from "lucide-react";
import { createContext, useContext, useEffect, useState } from "react";
import { api, errText } from "../lib/api";
import { useDuet, useDuetLog } from "../lib/duet";
import { DUET_URL, INBOX_FOLDER, accountFor, duetMessage, findAccount, parseDuet, pullMessage, tag, type DuetState } from "../lib/duetCore";
import { useStore } from "../lib/store";

/** Set by a chat pane: types a message into that chat. Absent elsewhere (the assistant), so no Pull button there. */
export const DuetSendContext = createContext<((text: string) => void) | null>(null);

const NOTHING: DuetState = {};

const when = (ms?: number) => (ms ? new Date(ms).toLocaleString([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }) : "");

export function DuetCard({ body }: { body: string }) {
  const send = useContext(DuetSendContext);
  const toast = useStore((s) => s.toast);
  const { settings, load } = useDuet();
  useEffect(() => void load(), [load]);
  const task = parseDuet(body);
  const state = useDuetLog((s) => s.log[task?.id ?? ""]) ?? NOTHING;
  const { load: loadLog, put } = useDuetLog.getState();
  useEffect(() => void loadLog().catch((e) => toast(errText(e), "bad")), [loadLog, toast]);
  const [open, setOpen] = useState(false);
  if (!task) return <pre>{body}</pre>;

  // The account this card goes to: the one picked on the card, else the one it names, else the default.
  const account = findAccount(settings.accounts, state.account ?? "") ?? accountFor(task, settings);
  const save = (change: DuetState) => void put({ [task.id]: { title: task.title, ...change } }).catch((e) => toast(errText(e), "bad"));
  const several = settings.accounts.length > 1;
  const message = duetMessage(task, account);

  async function sendToDuet() {
    if (several && !account) return toast("Pick which account Duet should use for this task first", "bad");
    try {
      await api.clipboardSet(message);
      await api.openUrl(DUET_URL);
      save({ sent: Date.now() });
      toast("Prompt copied. In Duet: Ctrl+V, then Enter", "ok");
    } catch (e) {
      toast(errText(e), "bad");
    }
  }

  function pull() {
    if (!send) return;
    send(pullMessage(task!, account));
    save({ pulled: Date.now() });
  }

  const btn = "h-8 px-3 rounded-lg flex items-center gap-1.5 text-[13px] font-medium";
  return (
    <div className="my-3 rounded-2xl border border-line bg-raise/60 p-3.5 select-text">
      <div className="flex items-start gap-2.5">
        <div className="mt-0.5 w-7 h-7 shrink-0 rounded-lg bg-gold/15 text-gold grid place-items-center">
          <Send size={14} />
        </div>
        <div className="min-w-0 flex-1">
          <div className="text-[11.5px] text-faint">
            <span className="uppercase tracking-wide">For Claude Duet</span> · <span className="font-mono">{tag(task)}</span>
          </div>
          <div className="text-[14.5px] font-medium text-moon leading-snug">{task.title}</div>
          {task.why && <div className="text-[12.5px] text-dim mt-0.5">{task.why}</div>}
        </div>
      </div>

      {several ? (
        <label className="mt-2.5 flex items-center gap-2 text-[12.5px] text-dim">
          <UserRound size={13} className="shrink-0" />
          <span className="shrink-0">Account</span>
          <select
            value={account?.email ?? ""}
            onChange={(e) => save({ account: e.target.value })}
            className="min-w-0 flex-1 h-7 rounded-md bg-night border border-line px-1.5 text-moon focus:outline-none focus:border-gold"
          >
            {!account && <option value="">Pick which account Duet uses…</option>}
            {settings.accounts.map((a) => (
              <option key={a.email} value={a.email}>
                {a.label === a.email ? a.email : `${a.label} · ${a.email}`}
              </option>
            ))}
          </select>
        </label>
      ) : account ? (
        <div className="mt-2 flex items-center gap-1.5 text-[12px] text-faint">
          <UserRound size={12} /> {account.email}
        </div>
      ) : null}

      <button onClick={() => setOpen((o) => !o)} className="mt-2 flex items-center gap-1 text-[12.5px] text-dim hover:text-moon">
        <ChevronDown size={13} className={open ? "" : "-rotate-90"} /> {open ? "Hide the prompt" : "Show the prompt"}
      </button>
      {open && <div className="mt-1.5 max-h-72 overflow-y-auto rounded-lg bg-night/60 p-2.5 text-[12.5px] whitespace-pre-wrap font-mono text-dim">{message}</div>}

      <div className="mt-3 flex flex-wrap items-center gap-1.5">
        <button
          onClick={() => void sendToDuet()}
          title="Copies the prompt and opens Duet. Paste it there with Ctrl+V. Duet is told never to send email or messages for you: it writes them out for you to send."
          className={`${btn} bg-gold text-night`}
        >
          <Send size={13} /> {state.sent ? "Send again" : "Send to Duet"}
        </button>
        {send && (
          <button onClick={pull} title={`Asks this chat to fetch Duet's result from Google Drive ("${INBOX_FOLDER}") or your Gmail drafts and carry on`} className={`${btn} bg-raise text-moon hover:text-gold`}>
            <Download size={13} /> Pull result
          </button>
        )}
        <button onClick={() => void api.clipboardSet(message).then(() => toast("Prompt copied", "ok"), (e) => toast(errText(e), "bad"))} title="Copy only" className={`${btn} text-dim hover:text-moon`}>
          <Copy size={13} />
        </button>
        <button onClick={() => void api.openUrl(DUET_URL)} title="Open Duet" className={`${btn} text-dim hover:text-moon`}>
          <ExternalLink size={13} />
        </button>
        <span className="ml-auto text-[12px] text-faint flex items-center gap-1">
          {state.done ? (
            <>
              <Check size={12} className="text-live" /> Done {when(state.done)}
            </>
          ) : state.pulled ? (
            <>
              <Check size={12} className="text-live" /> Pulled {when(state.pulled)}
            </>
          ) : state.sent ? (
            <>Sent {when(state.sent)} · Pull when Duet says it's ready</>
          ) : null}
        </span>
      </div>
    </div>
  );
}
