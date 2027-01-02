// A chat asked Hangar for something (src-tauri/src/chat_requests.rs): the card to allow it, and the
// small bar that follows an update a chat asked for and restarts Hangar once nothing is working.
import clsx from "clsx";
import { Download, Eye, Loader2, MessageSquarePlus, RotateCw } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { api, errText, inTauri, type UpdateState } from "../lib/api";
import { askedBy, mayDo, RETURN_KEY, restartWaits, returnTo, type ChatRequest } from "../lib/chatRequests";
import { syncNotices } from "../lib/notices";
import { useReadAll } from "../lib/readAll";
import { useStore } from "../lib/store";
import { Destination, usePersonalChats } from "./ChatLinks";
import { useOtherCard } from "./CrewHeld";

const btn = "h-9 px-4 rounded-lg text-[13.5px] font-medium disabled:opacity-40";
const COUNTDOWN = 10;

const ASKS: Record<ChatRequest["kind"], string> = { new: "Start a new chat?", update: "Update and restart Hangar?", preview: "Take pictures of a page?", ask: "Ask another chat?", send: "Message another chat?" };
const list = (cards: ChatRequest[]) =>
  syncNotices("request:", cards.map((c) => ({ kind: "chat-request", key: `request:${c.id}`, title: ASKS[c.kind], text: `From ${askedBy(c)}`, open: { to: "chat", id: c.chat || undefined } })));

export function ChatRequests() {
  const toast = useStore((s) => s.toast);
  const set = useStore((s) => s.set);
  const [cards, setCards] = useState<ChatRequest[]>([]);
  const [busy, setBusy] = useState(false);
  // A card that slides in under the pointer must not take a click meant for something else.
  const [armed, setArmed] = useState(false);
  // Counts up when an update was allowed, so the bar starts following it.
  const [follow, setFollow] = useState(0);

  useEffect(() => {
    const look = () => void api.chatRequests().then((l) => (setCards(l), list(l))).catch(() => {});
    look();
    if (!inTauri) return;
    const un = listen("hangar://chat-requests", look);
    const reply = listen<string>("hangar://chat-reply", e=>toast(e.payload || "Reply delivered to the asking chat.", e.payload ? "bad" : "ok"));
    return () => { void un.then(f=>f()); void reply.then(f=>f()); };
  }, []);
  // Back in the chat that asked, after the restart.
  useEffect(() => {
    const id = returnTo(localStorage.getItem(RETURN_KEY), Date.now());
    localStorage.removeItem(RETURN_KEY);
    if (id) set({ view: { type: "chats" }, chatFocus: { id, session_id: id.startsWith("codex:") ? id : undefined } });
  }, [set]);

  const other = useOtherCard((s) => s.codex);
  const card = cards[0];
  const all = useReadAll(card?.id);
  const link = card?.kind === "ask" || card?.kind === "send";
  const {items, error} = usePersonalChats(link ? card.id : undefined);
  const [selected, pick] = useState("");
  useEffect(()=>pick(""),[card?.id]);
  const origin = items.find(c=>c.id === card?.chat);
  const recipient = items.find(c=>c.id === selected && c.id !== card?.chat);
  useEffect(() => useOtherCard.setState({ request: !!card }), [card]);
  useEffect(() => {
    setArmed(false);
    if (!card?.id || other) return;
    const t = setTimeout(() => setArmed(true), 1000);
    return () => clearTimeout(t);
  }, [card?.id, other]);

  async function answer(allow: boolean) {
    if (!card || busy) return;
    setBusy(true);
    try {
      const route = origin && recipient ? {session:origin.session_id,target:recipient.id,destination:recipient.session_id} : undefined;
      if (allow && link && !route) return;
      const id = await api.chatRequestAnswer(card.id, allow, route);
      if (allow && link) toast("Message delivered.", "ok");
      setCards((l) => l.filter((c) => c.id !== card.id));
      list(cards.filter((c) => c.id !== card.id));
      if (allow && card.kind === "update") setFollow((n) => n + 1);
      if (id) {
        toast(`Started: ${card.name || card.text.trim().split("\n")[0].slice(0, 48)}`, "ok");
        set({ view: { type: "chats" }, chatFocus: { id, session_id: id.startsWith("codex:") ? id : undefined, name: card.name, cwd: card.cwd } });
      }
    } catch (e) {
      toast(errText(e), "bad");
      void api.chatRequests().then(setCards).catch(() => {});
    } finally {
      setBusy(false);
    }
  }

  if (!card) return <UpdateBar key={follow} />;
  if (other) return null;
  const isNew = card.kind === "new";
  const isLook = card.kind === "preview";
  const title = link ? "Message another chat?" : isLook ? "Take pictures of this page?" : isNew ? `Start a new ${card.engine === "codex" ? "Codex" : "Claude"} chat?` : card.changes.length ? "Update and restart Hangar?" : "Restart Hangar into the update?";
  const Icon = isLook ? Eye : isNew ? MessageSquarePlus : Download;
  const engine = card.engine === "codex" ? `Codex ${card.account}` : "Claude";
  return (
    <div role="dialog" aria-label={title} className="room-dialog fixed z-[64] bottom-6 inset-x-0 mx-auto w-[min(560px,calc(100vw-32px))] rounded-2xl border border-gold/50 bg-panel shadow-2xl p-5 text-[13.5px]">
      <h2 className="text-[16px] font-semibold flex items-center gap-2">
        <Icon size={17} className="text-gold" /> {title}
      </h2>
      <p className="text-dim mt-1">The request says it comes from {askedBy(card)}.</p>
      {isLook ? (
        <>
          <ul className="mt-3 rounded-xl bg-night border border-line px-3 py-2 space-y-0.5 font-mono text-[12.5px] break-all">
            {card.urls.map((u, i) => (
              <li key={u}>{u}{i > 0 && <span className="font-sans text-faint"> (the page may use it)</span>}</li>
            ))}
          </ul>
          <p className="text-dim mt-3">Hangar opens it in a hidden browser without your sign-ins, takes pictures at phone, tablet and desktop size, and gives them to the assistant. Your yes counts for {card.urls.length > 1 ? "these addresses" : "this address"} until Hangar closes.</p>
        </>
      ) : link ? <>
          <p className="mt-2 text-xs text-dim break-words">Source · {origin ? (origin.name || origin.id) + " · " + origin.cwd : "No eligible source"}</p>
          <p className="my-2 break-words">Requested chat · <bdi>{card.name}</bdi></p>
          <Destination items={items} source={card.chat} value={selected} pick={pick}/>
          {error && <p role="alert" className="text-bad">{error}</p>}
          <div ref={all.box} onScroll={all.onScroll} className="mt-2 p-3 max-h-40 overflow-auto bg-night rounded-xl whitespace-pre-wrap break-words selectable">{card.text}</div>
          {all.long && !all.read && <p className="text-warn">Read the whole message to continue.</p>}
          <p className="text-dim mt-2">Each message includes the sending chat’s name, ID and folder and can start a turn.</p>
          <p className="text-dim mt-2">{card.kind==="ask" ? "The next confirmed answer goes back to the source chat and can start another turn. Keep Hangar open." : "This starts one turn in the selected chat."}</p>
        </> : isNew ? (
        <>
          <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-[13px]">
            <dt className="text-faint">Folder</dt>
            <dd className="font-mono text-[12.5px] break-all">{card.cwd}</dd>
            <dt className="text-faint">Runs as</dt>
            <dd>
              {engine}, {mayDo(card)}
            </dd>
            {card.name && <dt className="text-faint">Name</dt>}
            {card.name && <dd className="break-words">{card.name}</dd>}
          </dl>
          <div ref={all.box} onScroll={all.onScroll} className="mt-3 max-h-[min(12rem,35vh)] overflow-y-auto rounded-xl bg-night border border-line px-3 py-2 whitespace-pre-wrap break-words selectable">{card.text}</div>
          {all.long && !all.read && <p className="text-warn text-[12.5px] mt-1.5">There is more: scroll to the end before you can start it.</p>}
        </>
      ) : (
        <>
          {card.changes.length > 0 && (
            <ul className="mt-3 max-h-40 overflow-y-auto rounded-xl bg-night border border-line px-3 py-2 space-y-0.5 text-[12.5px]">
              {card.changes.map((c) => (
                <li key={c}>{c.replace(/^\S+ /, "")}</li>
              ))}
            </ul>
          )}
          <p className="text-dim mt-3">{card.changes.length > 0 && "It builds in the background for a few minutes. "}Hangar restarts when no Codex chat is working, and opens this chat again.</p>
        </>
      )}
      <div className="flex items-center justify-end gap-2 mt-4">
        {cards.length > 1 && <span className="mr-auto text-faint">{cards.length - 1} more waiting</span>}
        <button className={clsx(btn, "text-dim hover:text-moon hover:bg-raise")} disabled={busy} onClick={() => void answer(false)}>
          No
        </button>
        <button className={clsx(btn, "bg-gold text-night")} disabled={!armed || busy || ((isNew || link) && !all.read) || (link && (!origin || !recipient))} onClick={() => void answer(true)}>
          {busy ? "Starting…" : link ? (card.kind==="ask" ? "Send and return reply" : "Send") : isLook ? "Take pictures" : isNew ? "Start chat" : card.changes.length ? "Update and restart" : "Restart"}
        </button>
      </div>
    </div>
  );
}

function UpdateBar() {
  const toast = useStore((s) => s.toast);
  const [st, setSt] = useState<UpdateState | null>(null);
  const [waits, setWaits] = useState<string | null>("");
  const [left, setLeft] = useState(COUNTDOWN);
  const on = !!st?.restart && (st.stage === "updating" || st.stage === "built");
  const built = on && st?.stage === "built";
  const wasOn = useRef(false);

  useEffect(() => {
    let alive = true;
    const look = () => void api.updateStatus().then((s) => alive && setSt(s)).catch(() => {});
    look();
    if (!on) return () => void (alive = false);
    const t = setInterval(look, 2000);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, [on]);
  useEffect(() => {
    if (wasOn.current && st?.stage === "failed") toast(`The update didn't install. ${st.message}`, "bad");
    wasOn.current = on;
  }, [on, st, toast]);

  // Every second once it is built: anything working or unsent starts the countdown over.
  useEffect(() => {
    if (!built) return;
    let alive = true;
    let n = COUNTDOWN;
    const tick = async () => {
      const working = await api.codexWorking().catch(() => 1);
      if (!alive) return;
      const why = restartWaits(working, useStore.getState().outbox);
      setWaits(why);
      n = why ? COUNTDOWN : n - 1;
      setLeft(n);
      if (n === COUNTDOWN - 1 && st?.return_to) localStorage.setItem(RETURN_KEY, JSON.stringify({ id: st.return_to, at: Date.now() }));
      if (n <= 0) {
        n = COUNTDOWN;
        await api.updateRestart(true).catch(() => {});
      }
    };
    const t = setInterval(() => void tick(), 1000);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, [built, st?.return_to]);

  if (!on || !st) return null;
  const cancel = () => {
    localStorage.removeItem(RETURN_KEY);
    void api.updateRestartCancel().then(() => setSt({ ...st, restart: false }));
  };
  return (
    <div role="status" className="fixed z-[63] bottom-6 inset-x-0 mx-auto w-fit max-w-[calc(100vw-32px)] rounded-full border border-line bg-panel shadow-xl pl-4 pr-2 h-11 flex items-center gap-3 text-[13px]">
      {built ? <RotateCw size={15} className="text-gold shrink-0" /> : <Loader2 size={15} className="text-gold animate-spin shrink-0" />}
      <span className="truncate">{!built ? st.step || "Updating Hangar" : waits === null ? `Hangar restarts in ${left} s` : `The update is ready. Restarts when it can${waits ? `: ${waits}` : ""}`}</span>
      <button className="h-8 px-3 rounded-full text-dim hover:text-moon hover:bg-raise shrink-0" onClick={cancel}>
        {built ? "Not now" : "Don't restart"}
      </button>
    </div>
  );
}
