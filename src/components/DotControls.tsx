import { MailLaunch } from "./DotMail";
import { useState } from "react";
import { CircleDot, Copy, ExternalLink, ArrowLeft } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { errText, inTauri } from "../lib/api";
import { dotRequest, dotSlots, type DotSlot } from "../lib/dotCore";
import { useStore } from "../lib/store";

const soft = "inline-flex items-center justify-center gap-1.5 rounded-lg border border-line bg-raise px-3 py-2 text-[13px] text-moon hover:text-gold disabled:opacity-50";
const solid = "inline-flex items-center justify-center gap-1.5 rounded-lg bg-gold text-night font-medium px-3 py-2 text-[13px] hover:brightness-110 disabled:opacity-50";
export const copyDot = (text: string) => inTauri ? invoke<void>("clipboard_set", { text }) : navigator.clipboard.writeText(text);

export async function openDot(slot: DotSlot) {
  if (!inTauri) throw new Error("Use the desktop app for separate Dot sign-ins. You can copy the prompt here.");
  await invoke("dot_open", { slot });
}

export function DotChoices({ select, disabled }: { select: (n: DotSlot) => void; disabled?: boolean }) {
  return <div className="flex flex-wrap items-center gap-2" role="group" aria-label="Start with a Dot">
    {dotSlots.map(n => <button key={n} type="button" disabled={disabled} className={soft} onClick={() => select(n)}>
      <CircleDot size={15} className="text-gold" /> Dot {n}
    </button>)}
    <span className="text-xs text-dim">Open a ChatGPT task in a separate browser profile</span>
  </div>;
}

/** Nothing is copied or opened until a person explicitly chooses the destination. */
export function DotLaunch({ message, slot, onOpened, disabled }: {
  message: string; slot?: DotSlot; onOpened?: (n: DotSlot) => void; disabled?: boolean;
}) {
  const toast = useStore(s => s.toast);
  const [busy, setBusy] = useState(false);
  const [opened, setOpened] = useState<{ n: DotSlot; message: string } | null>(null);
  async function launch(n: DotSlot) {
    if (busy || !message || disabled) return;
    setBusy(true);
    let copied = false;
    try {
      await copyDot(message);
      copied = true;
      await openDot(n);
      setOpened({ n, message });
      onOpened?.(n);
      toast("Dot " + n + " opened. Check the account, paste the prompt and send.", "ok");
    } catch (e) {
      toast((copied ? "Prompt copied. " : "") + errText(e), "bad");
    } finally { setBusy(false); }
  }
  return <div className="flex flex-wrap items-center gap-2">
    {(slot ? [slot] : dotSlots).map(n => <button type="button" key={n} disabled={disabled || busy || !message}
      className={solid} title="Copy the prompt, then open this profile. Check the signed-in account before pasting."
      onClick={() => void launch(n)}><ExternalLink size={14} /> Copy &amp; open Dot {n}</button>)}
    <MailLaunch slot={slot} body={message} blocked={disabled || busy} />
    {opened && opened.message === message && (!slot || slot === opened.n) &&
      <span role="status" className="text-xs text-dim">Copied for Dot {opened.n}. Paste and send in ChatGPT.</span>}
  </div>;
}

export function DotComposer({ slot, select, prompt, edit, blocked }: {
  slot: DotSlot; select: (n: DotSlot | null) => void; prompt: string; edit: (v: string) => void; blocked: boolean;
}) {
  const toast = useStore(s => s.toast);
  const message = dotRequest(prompt);
  return <section className="space-y-3" aria-label="New Dot task">
    <div className="flex flex-wrap items-center gap-2">
      <button type="button" className={soft} onClick={() => select(null)}><ArrowLeft size={14} /> Local chat</button>
      {dotSlots.map(n => <button key={n} type="button" className={n === slot ? solid : soft}
        aria-pressed={n === slot} onClick={() => select(n)}>Dot {n}</button>)}
    </div>
    <p className="text-dim">Sign in once per profile with the corresponding ChatGPT account. Research stays with Dot unless you request another agent. Extra tasks can use your plan limits.</p>
    <button type="button" className={soft} onClick={() => void openDot(slot).catch(e => toast(errText(e), "bad"))}>
      <ExternalLink size={14} /> Open Dot {slot} without copying</button>
    <textarea autoFocus rows={6} value={prompt} aria-label="Dot task" onChange={e => edit(e.target.value)}
      placeholder="What should your Dot research, review or coordinate?"
      className="w-full px-3.5 py-3 rounded-xl bg-night border border-line focus:outline-none focus:border-gold text-[14.5px]" />
    {blocked && <p role="alert" className="text-warn">Return to Local chat and remove attachments before handing off. Only text can be copied.</p>}
    <details className="text-[13px] text-dim"><summary className="cursor-pointer hover:text-moon">Preview the exact prompt</summary>
      <div className="mt-2 whitespace-pre-wrap break-words max-h-52 overflow-auto bg-night p-3 rounded-lg select-text">{message || "Enter a task first."}</div>
    </details>
    <div className="flex flex-wrap items-center gap-2">
      <DotLaunch slot={slot} message={message} disabled={blocked} />
      <button type="button" className={soft} disabled={blocked || !message}
        onClick={() => void copyDot(message).then(() => toast("Prompt copied", "ok"), e => toast(errText(e), "bad"))}><Copy size={14} /> Copy only</button>
    </div>
    <p className="text-xs text-dim">Choose email to work here. For browser handoffs, check the account in ChatGPT, paste and send. Your local draft is kept.</p>
  </section>;
}
