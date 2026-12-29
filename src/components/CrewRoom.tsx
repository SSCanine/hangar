import { composer, recallMessage } from "../lib/composer";
import { CrewFile } from "./CrewFile";
// The room beside a shared chat: messages and pictures between the people in it. Claude never
// reads the room; "Give to chat" puts a room message in the chat's own message box, where you
// can still edit it before sending.

import clsx from "clsx";
import { Bot, ImagePlus, Send, Users, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { open as pickFile } from "@tauri-apps/plugin-dialog";
import { errText } from "../lib/api";
import { crew, type TalkLine } from "../lib/crew";
import { afterSend, useDraft } from "../lib/drafts";
import { useStore } from "../lib/store";
import { roomShown } from "../lib/roomWatch";
import { ChatAttachments } from "./ChatAttachments";
import { AskScreenButton, type AskPerson } from "./AssistRequest";

function RoomPicture({ share, peer, file }: { share: string; peer: string | null; file: string }) {
  const [path, setPath] = useState<string | null>(null);
  const [gone, setGone] = useState(false);
  useEffect(() => {
    let live = true;
    crew.talkPicture(share, peer, file).then((p) => live && setPath(p), () => live && setGone(true));
    return () => {
      live = false;
    };
  }, [share, peer, file]);
  if (gone) return <p className="text-[12px] text-faint">Picture unavailable</p>;
  if (!path) return <p className="text-[12px] text-faint">Loading picture…</p>;
  return <ChatAttachments files={[path]} />;
}

const time = (at: number) => new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });

/** `peer` = the friend who shares the chat (null when it is your own chat). `owner` names whose chat it is. */
export function CrewRoom({ share, peer, owner, title, autoFocus, onToClaude, onClose }: { share: string; peer: string | null; owner: string; title?: string; autoFocus?: boolean; onToClaude?: (text: string) => void; onClose?: () => void }) {
  const key = `${peer ?? "me"}/${share}`;
  const toast = useStore((s) => s.toast);
  const [lines, setLines] = useState<TalkLine[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [err, setErr] = useState("");
  // Unsent text per room (lib/drafts.ts), so closing the room window, switching chats or
  // restarting doesn't lose it.
  const historyKey = `crew-room:${key}`;
  const [text, setText] = useDraft(historyKey);
  // While this room is on screen its messages count as seen: no toast or badge for them.
  useEffect(() => roomShown(key), [key]);
  const [picture, setPicture] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const count = useRef(0);
  const end = useRef<HTMLDivElement>(null);
  // Remote help from the room: ask the chat's owner, or (in my own chat) one of its guests.
  const [people, setPeople] = useState<AskPerson[]>([]);
  useEffect(() => {
    let live = true;
    if (peer) setPeople([{ id: peer, name: owner }]);
    else
      void crew
        .shares()
        .then((all) => live && setPeople((all ?? []).find((s) => s.id === share)?.members.map((m) => ({ id: m.peer, name: m.name })) ?? []))
        .catch(() => {});
    return () => {
      live = false;
    };
  }, [peer, owner, share]);

  const tick = useCallback(async () => {
    try {
      const p = await crew.talkRead(share, peer, count.current);
      setErr("");
      setLoaded(true);
      if (!p) return;
      if (p.total < count.current) {
        count.current = 0;
        setLines([]);
        return;
      }
      if (p.lines.length) {
        count.current = p.start + p.lines.length;
        setLines((old) => [...old.slice(0, p.start), ...p.lines]);
      }
    } catch (e) {
      const m = errText(e);
      // An app from before rooms existed can't read the request.
      setErr(/unknown variant|unreadable message/i.test(m) ? `${owner}'s app needs an update before the room works.` : m);
    }
  }, [share, peer, owner]);

  useEffect(() => {
    count.current = 0;
    setLines([]);
    setLoaded(false);
    void tick();
    const t = setInterval(() => void tick(), 2500);
    return () => clearInterval(t);
  }, [tick]);
  // Braces matter: newer WebView2 returns a Promise from scrollIntoView, and React would call it as the cleanup.
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [lines.length]);

  async function send() {
    if ((!text.trim() && !picture) || sending) return;
    setSending(true);
    try {
      await crew.talkPost(share, peer, text, picture ?? undefined);
      composer.remember(historyKey, text);
      setText((current) => afterSend(current, text));
      setPicture((current) => current === picture ? null : current);
      void tick();
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setSending(false);
    }
  }

  async function choosePicture() {
    const f = await pickFile({ multiple: false, filters: [{ name: "Pictures", extensions: ["png", "jpg", "jpeg", "gif", "webp"] }] });
    if (typeof f === "string") setPicture(f);
  }

  return (
    <div className="h-full flex flex-col min-h-0 bg-panel">
      <div className="flex items-center gap-2 px-4 h-11 border-b border-line shrink-0">
        <Users size={14} className="text-gold" />
        <span className="font-medium text-[13.5px] shrink-0">Room</span>
        {title && <span className="text-[12.5px] text-moon truncate">{title}</span>}
        <span className="text-[11.5px] text-faint truncate">people only, assistants cannot read it</span>
        <span className="flex-1" />
        <AskScreenButton people={people} compact />
        {onClose && (
          <button title="Hide the room" onClick={onClose} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise">
            <X size={14} />
          </button>
        )}
      </div>
      <div className="flex-1 overflow-y-auto px-3 py-3 space-y-2 min-h-0">
        {err && <p className="text-[12.5px] text-bad px-1">{err}</p>}
        {!err && !loaded && <p className="text-[12.5px] text-faint px-1">Connecting…</p>}
        {loaded && !lines.length && !err && <p className="text-[12.5px] text-faint px-1">Talk here without spending tokens. Only messages you choose go into the chat.</p>}
        {lines.map((l) => (
          <div key={l.id} className={clsx("group flex flex-col", l.mine ? "items-end" : "items-start")}>
            <div className="text-[11px] text-faint px-1 mb-0.5">
              {l.mine ? "You" : l.name} · {time(l.at)}
            </div>
            <div className={clsx("max-w-[92%] rounded-xl px-3 py-2 text-[13px] selectable", l.mine ? "bg-gold/15" : "bg-raise")}>
              {l.text && <div className="whitespace-pre-wrap break-words">{l.text}</div>}
              {l.picture && (
                <div className={clsx(l.text && "mt-1.5")}>
                  <RoomPicture share={share} peer={peer} file={l.picture.file} />
                </div>
              )}
            </div>
            {onToClaude && l.text && (
              <button
                title="Put this message in the chat's message box (you can edit it before sending)"
                onClick={() => onToClaude(l.text)}
                className="opacity-0 group-hover:opacity-100 focus:opacity-100 mt-0.5 h-6 px-1.5 rounded-md text-[11.5px] text-dim hover:text-gold hover:bg-raise flex items-center gap-1"
              >
                <Bot size={12} /> Give to chat
              </button>
            )}
          </div>
        ))}
        <div ref={end} />
      </div>
      <div className="border-t border-line p-2.5 shrink-0">
        {picture && (
          <div className="mb-1.5 flex items-center gap-1.5 text-[12px] text-dim">
            <ImagePlus size={12} />
            <span className="truncate flex-1">{picture.split(/[\\/]/).pop()}</span>
            <button title="Remove the picture" onClick={() => setPicture(null)} className="w-5 h-5 grid place-items-center rounded hover:bg-raise">
              <X size={12} />
            </button>
          </div>
        )}
        <div className="flex gap-1.5 items-end">
          <CrewFile onPick={(v)=>setText(t=>t?t+"\n"+v:v)} />
          <button title="Add a picture" onClick={() => void choosePicture()} className="w-8 h-8 shrink-0 grid place-items-center rounded-lg text-dim hover:text-moon hover:bg-raise">
            <ImagePlus size={15} />
          </button>
          <textarea
            autoFocus={autoFocus}
            value={text}
            onChange={(e) => { composer.edited(e.currentTarget); setText(e.target.value); }}
            onKeyDown={(e) => {
              if (recallMessage(e, historyKey, setText, !!picture) || e.nativeEvent.isComposing) return;
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                void send();
              }
            }}
            rows={Math.min(5, Math.max(1, text.split("\n").length))}
            placeholder={peer ? `Message ${owner}` : "Message the people in this chat"}
            className="flex-1 min-w-0 resize-none bg-night border border-line rounded-lg px-2.5 py-1.5 text-[13px] outline-none focus:border-gold"
          />
          <button title="Send to the room" disabled={(!text.trim() && !picture) || sending} onClick={() => void send()} className="w-8 h-8 shrink-0 grid place-items-center rounded-lg bg-gold text-night disabled:opacity-40">
            <Send size={14} />
          </button>
        </div>
      </div>
    </div>
  );
}
