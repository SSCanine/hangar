import { useLayoutEffect, useMemo, useState } from "react";
import { beginPreview, captionUpdate, emptyPreview, reconcile, type Caption, type Message } from "./voiceAudio.ts";

// Render speech as plain text. Spoken words must not trigger attachments,
// agent controls or other markup from the typed-message renderer.
export function Spoken({ role, text }: Pick<Message, "role" | "text">) {
  return role === "user"
    ? <div data-you className="flex justify-end">
        <div className="selectable max-w-[85%] rounded-2xl rounded-br-md bg-raise px-3.5 py-2.5 whitespace-pre-wrap break-words">{text}</div>
      </div>
    : <div className="selectable text-[14px] leading-relaxed whitespace-pre-wrap break-words">{text}</div>;
}

export function useVoiceTimeline(chat: string, messages: Message[] | null) {
  const saved = useMemo(() => (messages ?? []).filter(m => m.origin === "voice"), [messages]);
  const [state, setState] = useState({ chat, preview: emptyPreview });
  const current = state.chat === chat ? state.preview : emptyPreview;
  const preview = useMemo(() => reconcile(current, saved), [current, saved]);
  useLayoutEffect(() => {
    if (state.chat !== chat || state.preview !== preview) setState({ chat, preview });
  }, [state, chat, preview]);
  function caption(next?: Caption) {
    setState(old => old.chat === chat ? { chat, preview: captionUpdate(old.preview, next) } : old);
  }
  function begin() {
    setState({ chat, preview: beginPreview(saved) });
  }
  const rows = useMemo(() => preview.rows.filter(row => !row.onDisk), [preview]);
  return { caption, begin, rows };
}
