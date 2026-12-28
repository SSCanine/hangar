import { useContext, useState } from "react";
import { CircleDot, Copy, CornerDownLeft } from "lucide-react";
import { cleanAnswer, dotAnswer, dotRequest, readDotCard } from "../lib/dotCore";
import { duetId } from "../lib/duetCore";
import { errText } from "../lib/api";
import { useStore } from "../lib/store";
import { DuetSendContext } from "./DuetCard";
import { copyDot, DotLaunch } from "./DotControls";

export function DotCard({ body }: { body: string }) {
  const send = useContext(DuetSendContext);
  const toast = useStore(s => s.toast);
  const task = readDotCard(body);
  const [paste, setPaste] = useState(false);
  const [text, setText] = useState("");
  const [returned, setReturned] = useState(false);
  if (!task) return <pre>{body}</pre>;
  const tag = "[Dot " + duetId("dot:" + task.prompt) + "]";
  const message = dotRequest(task.prompt, tag);
  const cleaned = cleanAnswer(text);
  const foreign = /^\[Dot [a-z0-9]{6}\]/i.test(cleaned) && !cleaned.startsWith(tag);
  const valid = !!dotAnswer(text, "preview") && !foreign;
  const button = "inline-flex gap-1.5 items-center text-[13px] px-2 py-1.5 rounded-lg bg-raise text-moon hover:text-gold disabled:opacity-40";
  return <section className="my-3 rounded-2xl border border-line bg-raise/60 p-3.5 space-y-2 select-text" aria-label="Dot handoff">
    <div className="flex gap-2 items-center"><CircleDot size={17} className="text-gold" />
      <strong className="text-moon break-words">{task.title}</strong><span className="text-xs text-dim">{tag}</span></div>
    {task.why && <p className="text-dim text-[13px]">{task.why}</p>}
    <details className="text-[13px] text-dim"><summary className="cursor-pointer">Show the prompt</summary>
      <div className="mt-1.5 max-h-72 overflow-y-auto rounded-lg bg-night p-2.5 whitespace-pre-wrap font-mono">{message}</div>
    </details>
    <DotLaunch message={message} />
    <div className="flex flex-wrap gap-2">
      <button className={button} onClick={() => void copyDot(message).then(() => toast("Prompt copied", "ok"), e => toast(errText(e), "bad"))}><Copy size={13}/> Copy only</button>
      {send && <button className={button} onClick={() => setPaste(!paste)}><CornerDownLeft size={13}/>{paste ? "Cancel" : returned ? "Return another answer" : "Paste Dot result"}</button>}
    </div>
    {paste && send && <div className="space-y-2">
      <textarea rows={5} aria-label="Dot answer" className="block w-full rounded-lg p-2 bg-night border border-line"
        placeholder="Paste and review the answer before sending it to this chat." value={text} onChange={e => setText(e.target.value)} />
      {cleaned && !valid && <p role="alert" className="text-warn">{foreign ? "This answer belongs to another card." : cleaned.length > 12000 ? "Shorten the answer to 12,000 characters." : "Paste the answer, not the original prompt."}</p>}
      <button className={button} disabled={!valid} onClick={() => {
        if (!valid) return;
        send(dotAnswer(text, crypto.randomUUID()));
        setText(""); setPaste(false); setReturned(true);
      }}>Send to this chat</button>
    </div>}
  </section>;
}
