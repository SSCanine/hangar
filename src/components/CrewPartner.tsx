// Linked Claudes: in a shared chat, the guest can link their own Claude (a new chat on their own
// PC) to the chat's owner's Claude. The two Claudes send each other messages; both people see all
// of them here. A message from the guest's Claude waits for the owner's approval like any guest
// message, and never counts as anyone's approval.

import clsx from "clsx";
import { Bot, FolderOpen, Pause, Play, Power, ShieldCheck, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { open as pickFile } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import { errText, inTauri } from "../lib/api";
import { CREW_EVENT } from "../lib/assist";
import { crew, type PartnerLine, type PartnerLinks, type PartnerPage } from "../lib/crew";
import { addPage, catchUp, endOf, nextAfter, nothing, type Read } from "../lib/crewLines";
import { useStore } from "../lib/store";

/** The shared chat a panel is about: `peer` = the friend who shares it, null = my own chat. */
export type PartnerRoom = { share: string; peer: string | null; owner: string };

const time = (at: number) => new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });

/** How many of the last messages are read again each time: their state still changes. */
const AGAIN = 60;

/** Reads the Claudes' messages on a shared chat every few seconds (and at once on a Crew change). */
export function usePartner(room: PartnerRoom | null) {
  const [page, setPage] = useState<PartnerPage | null>(null);
  const [err, setErr] = useState("");
  const read = useRef<Read<PartnerLine>>(nothing);
  const linkId = useRef<string | null>(null);
  const reading = useRef("");
  const key = room ? `${room.peer ?? "me"}/${room.share}` : "";
  const keyRef = useRef(key);
  keyRef.current = key;
  const tick = useCallback(async () => {
    if (!room) return;
    const asked = `${room.peer ?? "me"}/${room.share}`;
    if (reading.current === asked) return; // the last reading isn't done yet
    reading.current = asked;
    try {
      const ask = (after: number) => crew.partnerRead(room.share, room.peer, after);
      const here = () => keyRef.current === asked;
      let p = await ask(nextAfter(read.current, AGAIN));
      if (!here() || !p) return;
      const id = p.link?.id ?? null;
      if (id !== linkId.current) {
        // Another link (they joined again): nothing read so far belongs to it.
        const from = nextAfter(read.current, AGAIN);
        linkId.current = id;
        read.current = nothing;
        if (from > 0) p = await ask(0);
        if (!here() || !p) return;
      }
      let now = addPage(read.current, p);
      if (endOf(now) < p.total) {
        const more = await catchUp(now, 0, ask, here);
        if (!here()) return;
        now = more.read;
        p = more.page ?? p;
      }
      read.current = now;
      p = { ...p, start: now.base, lines: now.lines };
      setErr("");
      setPage((old) => (JSON.stringify(old) === JSON.stringify(p) ? old : p));
    } catch (e) {
      if (keyRef.current !== asked) return;
      const m = errText(e);
      setErr(/needs an update|unknown variant|unreadable message/i.test(m) ? `${room.owner}'s app needs an update before Claudes can be linked.` : m);
    } finally {
      if (reading.current === asked) reading.current = "";
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  useEffect(() => {
    read.current = nothing;
    linkId.current = null;
    setPage(null);
    setErr("");
    if (!room) return;
    void tick();
    const t = setInterval(() => !document.hidden && void tick(), 2500);
    const un = inTauri ? listen(CREW_EVENT, () => void tick()) : null;
    return () => {
      clearInterval(t);
      void un?.then((f) => f());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  return { page, err, reload: tick };
}

const live = (p: PartnerPage | null) => !!p?.link && p.link.state !== "ended";

/** In a shared chat's header: Join with my Claude (guest), or the link's Claudes / Pause / End. */
export function PartnerControls({
  room,
  page,
  partnerOn,
  panelOpen,
  compact,
  onPanel,
  onJoin,
}: {
  room: PartnerRoom;
  page: PartnerPage | null;
  /** Guest side: the owner allows linked Claudes (undefined = their app is older). */
  partnerOn?: boolean;
  panelOpen: boolean;
  compact?: boolean;
  onPanel: () => void;
  onJoin: () => void;
}) {
  const toast = useStore((s) => s.toast);
  const set = useStore((s) => s.set);
  const [busy, setBusy] = useState(false);
  const link = page?.link;
  const control = (action: "pause" | "resume" | "end") => {
    if (!link) return;
    setBusy(true);
    actedOn.set(link.id, Date.now());
    void crew
      .partnerControl(link.id, action)
      .then(() => toast(action === "pause" ? "Paused: the Claudes can't message each other until someone resumes" : action === "resume" ? "Resumed" : "Link ended. Both chats are kept.", "ok"))
      .catch((e) => toast(errText(e), "bad"))
      .finally(() => setBusy(false));
  };
  const end = () => {
    if (!link) return;
    const other = link.mine ? `${link.owner_name}'s Claude` : `${link.guest_name}'s Claude`;
    set({
      confirm: {
        title: "End the link?",
        body: `Your Claude and ${other} stop messaging each other. Both chats stay as they are, and nothing is deleted.${link.mine ? " You can join again later with a new chat." : ""}`,
        action: "End link",
        danger: true,
        onYes: () => control("end"),
      },
    });
  };
  const btn = "h-7 px-2 rounded-md flex items-center gap-1.5 text-[12.5px] whitespace-nowrap shrink-0 hover:bg-raise disabled:opacity-40";

  if (!live(page)) {
    // Only a guest can bring their own Claude, and only to a chat already shared with them.
    if (!room.peer) return null;
    const why = partnerOn === undefined ? `${room.owner}'s app needs an update first` : !partnerOn ? `${room.owner} hasn't turned on linked Claudes (Crew page)` : "";
    return (
      <button
        title={why || "Start your own Claude on this PC and link it to this chat, so your Claude and theirs can work together"}
        disabled={!!why}
        onClick={onJoin}
        className={clsx(btn, "text-dim hover:text-gold")}
      >
        <Bot size={13} /> <span className={clsx(compact && "hidden")}>Join with my Claude</span>
      </button>
    );
  }
  const paused = link!.state === "paused";
  return (
    <div className="flex items-center gap-0.5 shrink-0">
      <button
        title={(paused ? "Paused: the Claudes can't message each other until someone writes or resumes. " : "") + (panelOpen ? "Hide the Claudes' messages" : "Show every message between the two Claudes")}
        aria-label="Claudes"
        aria-pressed={panelOpen}
        data-state={link!.state}
        onClick={onPanel}
        // In a full chat header the paused state is the red icon (Resume sits next to it), not a label.
        className={clsx(btn, compact && paused ? "text-bad" : panelOpen ? "text-gold" : "text-dim hover:text-moon")}
      >
        <Bot size={13} />
        <span className={clsx(compact && "hidden")}>Claudes</span>
        <span
          title={paused ? "Paused" : `${link!.hops} of ${link!.cap} messages before the link pauses`}
          className={clsx("text-[11px] tabular-nums px-1 rounded", paused ? "bg-bad/15 text-bad" : "text-faint", compact && paused && "hidden")}
        >
          {paused ? "Paused" : `${link!.hops}/${link!.cap}`}
        </span>
      </button>
      <button
        title={paused ? "Resume: let the Claudes message each other again" : "Pause: stop the Claudes messaging each other for now"}
        aria-label={paused ? "Resume" : "Pause"}
        disabled={busy}
        onClick={() => control(paused ? "resume" : "pause")}
        className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise disabled:opacity-40"
      >
        {paused ? <Play size={13} /> : <Pause size={13} />}
      </button>
      <button title="End the link (both chats are kept)" aria-label="End link" disabled={busy} onClick={end} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-bad hover:bg-raise disabled:opacity-40">
        <Power size={13} />
      </button>
    </div>
  );
}

function stateBadge(l: PartnerLine) {
  if (l.unsure) return { text: "Not confirmed yet", cls: "text-gold" };
  if (l.state === "waiting") return { text: "Waiting for approval", cls: "text-gold" };
  if (l.state === "rejected") return { text: "Not sent", cls: "text-bad" };
  if (l.state === "failed") return { text: "Couldn't send", cls: "text-bad" };
  return null;
}

/** Beside the shared chat: every message between the two Claudes, for both people. */
export function PartnerPanel({ room, page, err, onToClaude, onClose }: { room: PartnerRoom; page: PartnerPage | null; err: string; onToClaude?: (text: string) => void; onClose?: () => void }) {
  const toast = useStore((s) => s.toast);
  const end = useRef<HTMLDivElement>(null);
  const link = page?.link;
  const lines = page?.lines ?? [];
  // Braces matter: newer WebView2 returns a Promise from scrollIntoView.
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [lines.length]);
  const paused = link?.state === "paused";
  const other = link ? (link.mine ? link.owner_name : link.guest_name) : room.owner;
  const resume = () => link && void crew.partnerControl(link.id, "resume").then(() => toast("Resumed", "ok"), (e) => toast(errText(e), "bad"));
  const tell = () =>
    link &&
    onToClaude &&
    void crew.partnerIntro(link.id).then(
      (t) => onToClaude(t),
      (e) => toast(errText(e), "bad"),
    );

  return (
    <div className="h-full flex flex-col min-h-0 bg-panel">
      <div className="flex items-center gap-2 px-4 h-11 border-b border-line shrink-0">
        <Bot size={14} className="text-gold" />
        <span className="font-medium text-[13.5px] shrink-0">Claudes</span>
        <span className="text-[11.5px] text-faint truncate">{link ? `your Claude and ${other}'s` : "no linked Claudes"}</span>
        <span className="flex-1" />
        {onClose && (
          <button title="Hide" onClick={onClose} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise">
            <X size={14} />
          </button>
        )}
      </div>
      <div className="flex-1 overflow-y-auto px-3 py-3 space-y-2 min-h-0">
        {err && <p className="text-[12.5px] text-bad px-1">{err}</p>}
        {!err && !page && <p className="text-[12.5px] text-faint px-1">Connecting…</p>}
        {page && !link && !err && (
          <p className="text-[12.5px] text-faint px-1">
            {room.peer ? "Use Join with my Claude in the header to link your own Claude to this chat." : "When someone this chat is shared with links their Claude, the messages between the two Claudes show here."}
          </p>
        )}
        {lines.map((l) =>
          l.kind === "note" ? (
            <p key={l.seq} className="text-center text-[11.5px] text-faint px-4 py-0.5">
              {l.text} · {time(l.at)}
            </p>
          ) : (
            <div key={l.seq} className={clsx("flex flex-col", l.mine ? "items-end" : "items-start")}>
              <div className="text-[11px] text-faint px-1 mb-0.5 flex items-center gap-1">
                <Bot size={11} /> {l.name} · {time(l.at)}
                {stateBadge(l) && <span className={clsx("ml-1", stateBadge(l)!.cls)}>· {stateBadge(l)!.text}</span>}
              </div>
              <div title={l.note || undefined} className={clsx("max-w-[92%] rounded-xl px-3 py-2 text-[13px] selectable whitespace-pre-wrap break-words", l.mine ? "bg-gold/15" : "bg-raise")}>
                {l.text}
              </div>
            </div>
          ),
        )}
        <div ref={end} />
      </div>
      {link && (
        <div className="border-t border-line px-3 py-2 shrink-0 flex items-center gap-2 text-[12px]">
          {link.state === "ended" ? (
            <span className="text-faint flex-1">This link has ended. Both chats are kept.</span>
          ) : paused ? (
            <>
              <span className="text-bad flex-1">Paused until someone writes to their Claude or resumes.</span>
              <button onClick={resume} className="h-7 px-2.5 rounded-md bg-gold text-night font-medium flex items-center gap-1">
                <Play size={12} /> Resume
              </button>
            </>
          ) : (
            <>
              <span className="text-faint flex-1">
                {link.cap - link.hops} more {link.cap - link.hops === 1 ? "message" : "messages"} before it pauses for a person
              </span>
              {!link.mine && onToClaude && (
                <button title="Put the link's rules in your chat's message box, so your Claude knows how to reach the other Claude" onClick={tell} className="h-7 px-2 rounded-md text-dim hover:text-gold hover:bg-raise flex items-center gap-1 shrink-0">
                  <Bot size={12} /> Tell my Claude
                </button>
              )}
            </>
          )}
        </div>
      )}
    </div>
  );
}

/** The guest's Allow: what a linked Claude can do, and the folder it works in. */
export function PartnerJoinDialog({ room, title, onClose, onJoined }: { room: PartnerRoom; title: string; onClose: () => void; onJoined: (chat: string) => void }) {
  const toast = useStore((s) => s.toast);
  const [cwd, setCwd] = useState("");
  const [cap, setCap] = useState(6);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    void crew.partnerSettings().then((s) => s && setCap(s.cap), () => {});
    // Allow switches on after a moment, so a stray click or Enter can't agree for you.
    const t = setTimeout(() => setArmed(true), 1000);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && (e.stopPropagation(), onClose());
    window.addEventListener("keydown", onKey, true);
    return () => (clearTimeout(t), window.removeEventListener("keydown", onKey, true));
  }, [onClose]);
  const browse = async () => {
    const f = await pickFile({ directory: true, multiple: false, title: "Folder your Claude works in" });
    if (typeof f === "string") setCwd(f);
  };
  const allow = () => {
    if (!room.peer || !cwd.trim()) return;
    setBusy(true);
    setErr("");
    void crew
      .partnerJoin(room.peer, room.share, cwd.trim())
      .then((r) => {
        toast(`Your Claude started and is linked with ${room.owner}'s Claude`, "ok");
        onJoined(r.chat);
      })
      .catch((e) => setErr(errText(e)))
      .finally(() => setBusy(false));
  };
  const owner = room.owner;
  return (
    <div className="room-backdrop fixed inset-0 z-[60] bg-night/60 backdrop-blur-[2px] grid place-items-center p-6" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div role="dialog" aria-modal="true" aria-label="Join with my Claude" className="room-dialog w-full max-w-[460px] rounded-2xl border border-line bg-panel shadow-2xl p-5 space-y-4">
        <div className="flex items-center gap-2">
          <Bot size={17} className="text-gold" />
          <h2 className="text-[16px] font-semibold flex-1">Join with my Claude</h2>
          <button aria-label="Close" onClick={onClose} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise">
            <X size={15} />
          </button>
        </div>
        <p className="text-[13px] text-dim">
          Start your own Claude for <span className="text-moon">{title}</span>, so it can work with {owner}'s Claude. You talk to yours, {owner} talks to theirs.
        </p>
        <ul className="space-y-1.5 text-[12.5px] text-dim">
          {[
            "It's a new chat on this PC, in the folder you pick, with your usage. Claude asks you before it changes files or runs commands.",
            `Your Claude and ${owner}'s Claude can send each other messages. You and ${owner} both see every one of them.`,
            `${owner}'s Claude can't use your PC. Its messages reach your Claude as requests, never as your approval.`,
            `After ${cap} messages between the Claudes with no one writing, the link pauses until one of you steps in.`,
            "You can pause or end it any time from this chat's header. Ending keeps both chats.",
          ].map((t) => (
            <li key={t} className="flex gap-2">
              <ShieldCheck size={13} className="text-gold shrink-0 mt-0.5" />
              <span>{t}</span>
            </li>
          ))}
        </ul>
        <div>
          <label className="text-[12px] text-faint" htmlFor="partner-folder">
            Folder your Claude works in (for example, your copy of the project)
          </label>
          <div className="mt-1 flex gap-1.5">
            <input
              id="partner-folder"
              value={cwd}
              onChange={(e) => setCwd(e.target.value)}
              placeholder="Pick a folder"
              className="flex-1 min-w-0 h-8 bg-night border border-line rounded-lg px-2.5 text-[13px] outline-none focus:border-gold"
            />
            <button onClick={() => void browse()} className="h-8 px-2.5 rounded-lg border border-line text-[12.5px] text-dim hover:text-moon hover:bg-raise flex items-center gap-1.5 shrink-0">
              <FolderOpen size={13} /> Browse
            </button>
          </div>
        </div>
        {err && <p className="text-[12.5px] text-bad">{err}</p>}
        <div className="flex justify-end gap-2 pt-1">
          <button onClick={onClose} className="h-8 px-3 rounded-lg text-[13px] text-dim hover:text-moon hover:bg-raise">
            Not now
          </button>
          <button disabled={!armed || busy || !cwd.trim()} onClick={allow} className="h-8 px-3.5 rounded-lg bg-gold text-night text-[13px] font-medium disabled:opacity-40">
            {busy ? "Starting…" : "Allow and start"}
          </button>
        </div>
      </div>
    </div>
  );
}

/** Links this person just paused, resumed or ended: they already got a toast for it. */
const actedOn = new Map<string, number>();
const actedNow = (id: string) => Date.now() - (actedOn.get(id) ?? 0) < 20_000;

/** Notices for links on any chat: a guest's Claude joined, the link paused or ended. */
export function PartnerAlerts() {
  const toast = useStore((s) => s.toast);
  const prev = useRef<Map<string, string> | null>(null);
  useEffect(() => {
    if (!inTauri) return;
    const look = async () => {
      const l: PartnerLinks | null = await crew.partnerLinks().catch(() => null);
      if (!l) return;
      const next = new Map<string, string>();
      const say: string[] = [];
      for (const o of l.owned) {
        next.set(o.id, o.state);
        const was = prev.current?.get(o.id);
        if (!prev.current || actedNow(o.id)) continue;
        if (was === undefined && o.state === "active") say.push(`${o.guest_name}'s Claude joined "${o.title}"`);
        else if (was && was !== o.state && o.state === "paused") say.push(`Claudes paused in "${o.title}": ${o.note || "waiting for a person"}`);
        else if (was && was !== o.state && o.state === "ended") say.push(`The link with ${o.guest_name}'s Claude ended`);
      }
      for (const j of l.joined) {
        next.set(j.link, j.state);
        const was = prev.current?.get(j.link);
        if (!prev.current || was === undefined || actedNow(j.link)) continue;
        if (was !== j.state && j.state === "paused") say.push(`Claudes paused in "${j.title}": write to your Claude or press Resume`);
        else if (was !== j.state && j.state === "ended") say.push(`The link with ${j.owner_name}'s Claude ended`);
      }
      prev.current = next;
      for (const t of say) toast(t, "ok");
    };
    void look();
    const t = setInterval(look, 10_000);
    const un = listen(CREW_EVENT, () => void look());
    return () => {
      clearInterval(t);
      void un.then((f) => f());
    };
  }, [toast]);
  return null;
}
