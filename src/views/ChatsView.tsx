import { Spoken, useVoiceTimeline } from "../../packages/core/VoiceTimeline";
import { VoiceLink } from "../../packages/core/VoiceLink";
import { STT_TOOL, STT_URL } from "../lib/voice";
import { visible as visiblePanes } from "../lib/chatSplit";
import { onVoiceDraft, withWords, wordsSince } from "../lib/voiceDraft";
import { listen } from "@tauri-apps/api/event";
import { KeptCard } from "../components/KeptMessages";
import { chatOnScreen, onScreen } from "../lib/voiceTarget";
import { ensureRunning as ensureSpeech } from "../lib/actions";
import { reading as voiceReading, speech as voicePlayback, speak as speakTurn } from "../lib/speech";
import { isPrivateChat, useTaskAttachment } from "../../packages/core/TaskPicker";
import { withTask, withoutTask } from "../../packages/core/taskContext";
import { LocalVoice } from "../components/LocalVoice";
import { LocalBadge, LocalButton, LocalHeader, LocalPane, NewLocal, changeLocal, isLocal, useLocalRows } from "../localChat/Local.tsx";
import { attachedTask, composer, editableMessage, recallMessage, usePlanner } from "../lib/composer";
import { DotMailDialog, DotInbox, DotOrigin, DotBriefs } from "../components/DotMail";
import { DotChoices, DotComposer } from "../components/DotControls";
import { requestDotCard, type DotSlot } from "../lib/dotCore";
import { CrewFile } from "../components/CrewFile";
import { AskChat, focusChat, LinkedCard, TargetPicker, usePlans } from "../components/ChatLinks";
import { accountName, currentTarget, levels, linkedMessage, type Target } from "../lib/linkedChat";
import { ProfilePicker } from "../components/AssistantAccounts";
import { profileForChat, useCodexProfile } from "../lib/codexProfile";
import { wheelTypesArrows } from "../lib/termWheel";
import clsx from "clsx";
import { Archive, ArrowDown, ArrowUp, Code2, Eraser, Columns2, Copy, ExternalLink, FileText, FolderKanban, FolderOpen, Image as ImageIcon, Sparkles, ImagePlus, LayoutGrid, MessageSquare, Palette, Paperclip, PencilLine, Plus, Power, RefreshCw, Search, Send, Smartphone, Square, SquareTerminal, Star, Trash2, Unplug, Users, Wrench, X } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import { md } from "../lib/markdown";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { api, errText, inTauri, type SentResult } from "../lib/api";
import { useStore } from "../lib/store";
import { useShallow } from "zustand/react/shallow";
import { copyText } from "../lib/clipboard";
import { openMenu, type MenuEntry } from "../components/ContextMenu";
import { ShareNew } from "../components/ShareNew";
import { whenReady, type NewShare } from "../lib/shareNew";
import { carryStar, isStarred, withStar } from "../lib/starred";
import { CodexClose } from "../components/CodexClose";
import type { ChatSession, ClaudeChatRef, ClaudeMessage, OutItem, PhoneStatus } from "../lib/types";
import { CODEX_BUSY, UNCONFIRMED_NOTE, isUnconfirmed, nextToSend, releases, resumes, retryOne, settleOutbox } from "../lib/outbox";
import { countSaid, stripPasted } from "../lib/pasted";
import { attachBlock, baseName, isImage, splitAttached, useAttachments } from "../lib/attach";
import { clearDraft, draftOf, firstHandover, moveDraft, putDraft, useDraft } from "../lib/drafts";
import { ChatAttachments } from "../components/ChatAttachments";
import { PastChats, gb } from "../components/PastChats";
import { SpeakButton } from "../components/InboxPanel";
import { ChatSpeaker } from "../components/Reading";
import { replyKey, type SpeechSource } from "../lib/speechCore";
import { CHAT_COLORS, colorOf, withColor, type ChatColor } from "../lib/chatColors";
import { ChatBoard, ChatThumb, ProjectChip, STAGES, StageHead, ago, folderName, needsYou, stageOf, type StageId } from "../components/ChatCards";
import { groupColor, menuSections, projectKeyOf, projectOf, type ChatProject, type ChatProjects, type ProjectRef } from "../lib/chatProjects";
import { PixelFlame } from "../components/PixelFlame";
import { DuetSendContext } from "../components/DuetCard";
import { CHAT_DRAG, LayoutButton, PaneGrip, SidePane, SplitGrid, sharedWithMe, useSplit, type Item, type Shared } from "../components/ChatSplit";
import { CrewChatBody, ShareChatDialog } from "./CrewView";
import { CrewRoom } from "../components/CrewRoom";
import { PartnerControls, PartnerJoinDialog, PartnerPanel, usePartner, type PartnerRoom } from "../components/CrewPartner";
import { crew, type CrewShare } from "../lib/crew";
import { NotesView } from "./NotesView";
import { startFolder, startIn, started } from "../lib/newChatStart";
import { MODELS, startsWith, takesOver, withFresh } from "../lib/gasSaving";
import { FreshStart, GasSwitch } from "../components/GasSaving";
import { NO_THUMBS, ownThumb, projectThumb, type ChatThumbs } from "../lib/chatThumbs";
import { ChatReader, ChatSearch, ChatSearchButton } from "../components/ChatSearch";
import { listedChat, type SearchChat, type SearchHit } from "../lib/chatSearchCore";
import { CodexAppChats } from "../components/CodexAppChats";
import { DuetBoard, DuetBoardButton } from "../components/DuetBoard";
import { GAP, atEnd, jumpIndex, mineAbove, reopened, topmost, type Jump } from "../lib/chatPlace";
import { calmMotion } from "../lib/appearance";
import { openPictures } from "../components/PictureLibrary";

/** Terminals kept alive while you switch; the oldest detaches past this. */
const MAX_LIVE = 6;

// One listener for all terminals: output is routed to whichever pane owns the key.
type Sink = { data: (b: Uint8Array) => void; replay: (b: Uint8Array) => void; phone: (on: boolean) => void; exit: () => void };
const sinks = new Map<string, Sink>();
let listening = false;
function ensureListener() {
  if (listening || !inTauri) return;
  listening = true;
  void api.onPty((e) => {
    const s = sinks.get(e.key);
    if (!s) return;
    const bytes = () => Uint8Array.from(atob(e.data), (c) => c.charCodeAt(0));
    if (e.kind === "exit") s.exit();
    else if (e.kind === "phone") s.phone(e.data === "on");
    else if (e.kind === "replay") s.replay(bytes());
    else s.data(bytes());
  });
}

/** A chat only Hangar remembers: Claude Code has dropped it from `claude agents`. */
const ARCHIVED = "archived";

function light(c: ChatSession): string {
  if (!c.running) return "bg-faint/40";
  if (needsYou(c)) return "bg-warn";
  if (c.status === "busy" || c.status === "shell") return "bg-live animate-pulse";
  return "bg-live";
}

/** How a session opens as a terminal inside Hangar. Background jobs Claude Code still
 * knows reopen with attach (same session); older ones resume as a copy. */
const isCodex = (c: ChatSession) => c.id.startsWith("codex:");
function launch(c: ChatSession): { args: string[]; note?: string } {
  if (isCodex(c)) return { args: [] };
  if (c.kind === "background" && c.state !== ARCHIVED) return { args: ["attach", c.id] };
  if (!c.running && c.session_id) return { args: ["--resume", c.session_id] };
  return { args: [], note: "This session runs in its own terminal or VS Code window, so Hangar can't attach to it. Switch to that window, or stop it there." };
}

const fromRef = (r: ClaudeChatRef): ChatSession => ({
  id: r.id, session_id: r.session_id, name: r.name, cwd: r.cwd, kind: "background",
  status: "", state: ARCHIVED, detail: "", updated: r.updated, running: false,
});

function TermPane({ c, visible, onExit }: { c: ChatSession; visible: boolean; onExit: () => void }) {
  const host = useRef<HTMLDivElement>(null);
  const term = useRef<Terminal | null>(null);
  const fit = useRef<FitAddon | null>(null);
  const [ended, setEnded] = useState(false);
  const [phone, setPhone] = useState(false);
  const [gen, setGen] = useState(0);

  // Takes the size back from the phone (it sets it while it's watching).
  function fitHere() {
    if (!fit.current || !term.current) return;
    fit.current.fit();
    void api.ptyResize(c.id, term.current.cols, term.current.rows);
  }

  useEffect(() => {
    if (!host.current) return;
    ensureListener();
    setEnded(false);
    setPhone(false);
    const t = new Terminal({
      fontFamily: '"Cascadia Mono", Consolas, monospace',
      fontSize: 13,
      cursorBlink: true,
      allowProposedApi: true,
      theme: { background: "#161a2e", foreground: "#ede9f7", cursor: "#f2c66d", selectionBackground: "#3a4170" },
    });
    const f = new FitAddon();
    t.loadAddon(f);
    t.open(host.current);
    f.fit();
    term.current = t;
    fit.current = f;
    const key = c.id;
    // While a replay (the phone's console, joined late) is being drawn, xterm's answers to any
    // terminal questions in it are not typed into Claude.
    let replaying = 0;
    sinks.set(key, {
      data: (b) => t.write(b),
      replay: (b) => {
        replaying++;
        t.write(b, () => void replaying--);
      },
      phone: setPhone,
      exit: () => setEnded(true),
    });
    t.attachCustomWheelEventHandler(() => !wheelTypesArrows(t.buffer.active.type, t.modes.mouseTrackingMode));
    const sub = t.onData((d) => {
      if (replaying === 0) void api.ptyWrite(key, d).catch(() => {});
    });
    const { args } = launch(c);
    void api.ptyOpen(key, "claude", args, c.cwd, t.cols, t.rows).catch((e) => t.write(`\r\n${errText(e)}\r\n`));
    const ro = new ResizeObserver(() => {
      if (!host.current?.offsetParent) return;
      f.fit();
      void api.ptyResize(key, t.cols, t.rows);
    });
    ro.observe(host.current);
    return () => {
      ro.disconnect();
      sub.dispose();
      sinks.delete(key);
      void api.ptyClose(key);
      t.dispose();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [c.id, gen]);

  useEffect(() => {
    if (visible && fit.current && term.current) {
      fit.current.fit();
      void api.ptyResize(c.id, term.current.cols, term.current.rows);
      term.current.focus();
    }
  }, [visible, c.id]);

  return (
    <div className={clsx("absolute inset-0 flex flex-col", !visible && "invisible pointer-events-none")}>
      {phone && !ended && (
        <div className="flex items-center gap-2 px-4 py-1.5 border-b border-line text-[12.5px] text-dim">
          <Smartphone size={13} className="shrink-0 text-gold" />
          <span className="flex-1">Also open on your phone. The phone sets the size while it's open.</span>
          <button onClick={fitHere} className="h-6 px-2 rounded-md bg-raise text-moon hover:text-gold">Fit here</button>
        </div>
      )}
      <div ref={host} className="flex-1 min-h-0 px-3 py-2" />
      {ended && (
        <div className="flex items-center gap-2 px-4 py-2 border-t border-line text-[13px] text-dim">
          <span className="flex-1">Detached. The session keeps running on its own.</span>
          <button onClick={() => setGen((g) => g + 1)} className="h-7 px-2.5 rounded-md bg-raise text-moon hover:text-gold">
            Attach again
          </button>
          <button onClick={onExit} className="h-7 px-2.5 rounded-md text-dim hover:text-moon">
            Close
          </button>
        </div>
      )}
    </div>
  );
}

/** `n`: which message of the whole chat it is (of a run of steps, the first). */
type Block = { n: number } & ({ kind: "msg"; m: ClaudeMessage } | { kind: "tools"; lines: string[] });

/** Runs of tool calls fold into one "N steps" line so the replies stay readable. */
function blocks(msgs: ClaudeMessage[], base: number): Block[] {
  const out: Block[] = [];
  for (const [i, m] of msgs.entries()) {
    const last = out[out.length - 1];
    if (m.role === "tool") {
      if (last?.kind === "tools") last.lines.push(m.text);
      else out.push({ n: base + i, kind: "tools", lines: [m.text] });
    } else out.push({ n: base + i, kind: "msg", m });
  }
  return out;
}

function Steps({ lines }: { lines: string[] }) {
  return (
    <details className="group text-[12.5px] text-faint">
      <summary className="cursor-pointer list-none flex items-center gap-1.5 hover:text-dim">
        <Wrench size={12} className="shrink-0" />
        <span className="truncate font-mono">{lines.length === 1 ? lines[0] : `${lines.length} steps · ${lines[lines.length - 1]}`}</span>
      </summary>
      {lines.length > 1 && (
        <ul className="mt-1 ml-5 space-y-0.5 font-mono">
          {lines.map((l, i) => (
            <li key={i} className="truncate">{l}</li>
          ))}
        </ul>
      )}
    </details>
  );
}

function Bubble({ m, note, speakId, speakSource }: { m: ClaudeMessage; note?: string; speakId?: string; speakSource?: SpeechSource }) {
  if (m.role === "user") {
    // Files sent with the message show as pictures and chips, not as a list of paths.
    const linked = linkedMessage(stripPasted(m.text));
    if (linked) return <LinkedCard message={linked}/>;
    const said = splitAttached(stripPasted(m.text));
    return (
      <div className="flex flex-col items-end gap-1.5">
        {said.text && <div className="selectable max-w-[85%] rounded-2xl rounded-br-md bg-raise px-3.5 py-2.5 whitespace-pre-wrap">{said.text}</div>}
        <ChatAttachments files={said.files} />
        {note && <span className="-mt-0.5 text-[11.5px] text-faint">{note}</span>}
      </div>
    );
  }
  return (
    <div className="group/reply">
      <div className="selectable md text-[14px] leading-relaxed">
        <ReactMarkdown {...md}>{m.text}</ReactMarkdown>
      </div>
      {speakId && (
        // Read this one reply aloud in the voice picked in Settings; press again to stop.
        <div className="mt-1 -ml-1.5 flex items-center gap-1 text-[12px] text-faint">
          <SpeakButton id={speakId} text={m.text} size={13} source={speakSource} />
          <span className="opacity-0 group-hover/reply:opacity-100 transition-opacity">Read aloud</span>
        </div>
      )}
    </div>
  );
}


/** Files waiting to go with the next message, each removable. */
function AttachBar({ files, busy, onRemove }: { files: string[]; busy: boolean; onRemove: (p: string) => void }) {
  if (!files.length && !busy) return null;
  return (
    <div className="flex flex-wrap gap-1.5 mb-2">
      {files.map((p) => (
        <span key={p} title={p} className="flex items-center gap-1.5 h-7 pl-2 pr-1 rounded-lg bg-raise text-[12.5px] max-w-[260px]">
          {isImage(p) ? <ImageIcon size={13} className="shrink-0 text-gold" /> : <FileText size={13} className="shrink-0 text-dim" />}
          <span className="truncate">{baseName(p)}</span>
          <button title="Remove" onClick={() => onRemove(p)} className="w-5 h-5 grid place-items-center rounded text-faint hover:text-bad">
            <X size={12} />
          </button>
        </span>
      ))}
      {busy && <span className="h-7 px-2 flex items-center text-[12.5px] text-dim">Adding…</span>}
    </div>
  );
}

/** Shown over a chat while files are dragged onto it. */
function DropHint() {
  return (
    <div className="absolute inset-2 z-20 rounded-2xl border-2 border-dashed border-gold bg-night/80 grid place-items-center pointer-events-none">
      <div className="flex items-center gap-2 text-gold text-[15px] font-medium">
        <Paperclip size={18} /> Drop to attach to your message
      </div>
    </div>
  );
}

// ---- Outbox: messages typed into a chat go in one at a time, in order, like typing ahead in
// the terminal. Claude Code queues any that arrive while Claude is busy.

let outSeq = 0;
const draining = new Set<string>();
const retryIdle = new Map<string, number>();
const outOf = (id: string): OutItem[] => useStore.getState().outbox[id] ?? [];
function setOut(id: string, f: (items: OutItem[]) => OutItem[]) {
  useStore.setState((s) => {
    const next = f(s.outbox[id] ?? []);
    const outbox = { ...s.outbox };
    if (next.length) outbox[id] = next;
    else delete outbox[id];
    return { outbox };
  });
}
const patch = (id: string, key: number, p: Partial<OutItem>) => setOut(id, (xs) => xs.map((x) => (x.key === key ? { ...x, ...p } : x)));

/** Sends a chat's waiting messages in order. Stops at a failure so nothing jumps the line. */
async function drain(c: ChatSession, onMoved: (r: SentResult) => void) {
  if (draining.has(c.id)) return;
  draining.add(c.id);
  window.clearTimeout(retryIdle.get(c.id));
  retryIdle.delete(c.id);
  try {
    for (;;) {
      const next = nextToSend(outOf(c.id));
      if (!next) return;
      patch(c.id, next.key, { state: "sending", error: undefined });
      try {
        if (withoutTask(next.text) !== next.text && !await isPrivateChat(c)) {
          throw new Error("Tasks can only be sent to a private chat.");
        }
        // With the Terminal tab open this types into that terminal (send_through_terminal), once the
        // session is ready and no question is open, and checks that Claude took it.
        const r = await api.chatsSend(c.id, c.session_id, c.cwd, c.name, next.text, next.idleOnly);
        patch(c.id, next.key, { state: r.queued ? "queued" : "sent" });
        if (r.id !== c.id) {
          // The chat continued as a new session: carry the rest of its outbox over.
          const rest = outOf(c.id);
          setOut(c.id, () => []);
          moveDraft(c.id, r.id);
          composer.move(c.id, r.id);
          setOut(r.id, (xs) => [...xs, ...rest]);
          onMoved(r);
          draining.delete(c.id);
          return void drain({ ...c, id: r.id, session_id: r.session_id }, onMoved);
        }
      } catch (e) {
        const error = errText(e);
        if (next.idleOnly && error === CODEX_BUSY) {
          patch(c.id, next.key, { state: "waiting" });
          // Hangar may be displaying a different chat. Never convert Queue to Steer.
          if (nextToSend(outOf(c.id))?.idleOnly === false) continue;
          retryIdle.set(c.id, window.setTimeout(() => void drain(c, onMoved), 1200));
          return;
        }
        patch(c.id, next.key, { state: isUnconfirmed(error) ? "unconfirmed" : "failed", error });
        return;
      }
    }
  } finally {
    draining.delete(c.id);
  }
}

const OUT_NOTE: Record<OutItem["state"], string> = {
  waiting: "Waiting for the message before it",
  sending: "Sending…",
  queued: "Queued: Claude reads it after its current step",
  sent: "Sent",
  failed: "Not sent",
  unconfirmed: "",
};

/** The chat view of a session: its transcript as bubbles (live while it runs) and a box to reply. */
function Effort({ value, disabled, change, claude = false }: { value: string; disabled: boolean; change: (value: string) => void; claude?: boolean }) {
  return <label className="flex gap-2 items-center text-xs text-dim" title="Applies to the next turn. Supported levels depend on your model. Higher effort uses more of your limit.">
    Effort
    <select className="h-8 px-2 bg-night border border-line rounded-lg text-moon" disabled={disabled}
      value={value} onChange={e => change(e.target.value)}>
      <option value="">Default</option>
      {levels(claude).map(e => <option key={e}>{e}</option>)}
    </select>
  </label>;
}

function ChatEffort({ c }: { c: ChatSession }) {
  const [value, setValue] = useState(c.effort ?? "");
  const [saving, setSaving] = useState(false);
  useEffect(() => setValue(c.effort ?? ""), [c.effort]);
  async function save(next: string) {
    setSaving(true);
    try {
      await api.chatEffort(c.id, next);
      setValue(next);
      useStore.getState().toast("Effort saved for the next turn.", "ok");
    } catch (e) {
      useStore.getState().toast(String(e), "bad");
    } finally { setSaving(false); }
  }
  return <Effort value={value} disabled={saving} change={save} />;
}

/** How many of a chat's messages are read at first; a jump further back reads more. */
const PAGE = 400;
/** Where each chat was left, while Hangar runs: the message at the top of the view and how far into
 * it. A chat left at its end isn't in here: it opens at the end again. */
const places = new Map<string, { n: number; into: number; limit: number }>();

function ChatPane({ shared = true, c, voiceAllowed, onMoved, onTerminal, onFresh, inject, jump, onJumped }: { shared?: boolean; c: ChatSession; voiceAllowed?: boolean; onMoved: (r: SentResult) => void; onTerminal: () => void; onFresh?: (prompt: string) => void; inject?: { text: string; n: number }; jump?: Jump; onJumped?: () => void }) {
  const [msgs, setMsgs] = useState<ClaudeMessage[] | null>(null);
  // How many earlier messages were not read.
  const [base, setBase] = useState(0);
  const voice = useVoiceTimeline(c.id + "/" + c.session_id, msgs);
  const [err, setErr] = useState("");
  // What you had started to type stays with this chat when you switch chats or pages (lib/drafts.ts).
  const [draft, setDraft] = useDraft(c.id);
  // A message handed over from the Crew room ("Give to Claude") lands in the box, still editable.
  useEffect(() => {
    if (inject && firstHandover(inject.n)) setDraft((d) => (d.trim() ? `${d}\n\n${inject.text}` : inject.text));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [inject]);
  const att = useAttachments(c.id);
  const pending = useStore((s) => s.outbox[c.id]) ?? [];
  const stamp = useRef("");
  const limit = useRef(places.get(c.id)?.limit ?? PAGE);
  const readAgain = useRef(() => {});

  // Mirror: re-read the transcript whenever it changes on disk, wherever the message was typed.
  useEffect(() => {
    stamp.current = "";
    setMsgs(null);
    setErr("");
    if (!c.session_id) return;
    let alive = true;
    let turn = 0;
    async function tick() {
      try {
        const s = await api.sessionStamp(c.session_id, c.cwd);
        if (!alive) return; // a reader that was replaced must not mark the transcript as read
        const key = s ? `${s[0]}:${s[1]}` : "none";
        if (key === stamp.current) return;
        stamp.current = key;
        if (!s) return void (alive && setMsgs([]));
        const mine = ++turn;
        const conv = await api.sessionRead(c.session_id, c.cwd, !!voiceAllowed, limit.current);
        if (alive && mine === turn) (setMsgs(conv.messages), setBase(Math.max(0, conv.total - conv.messages.length)), setErr(""));
      } catch (e) {
        if (alive) setErr(errText(e));
      }
    }
    readAgain.current = () => {
      stamp.current = "";
      void tick();
    };
    void tick();
    const t = setInterval(() => void tick(), 1500);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, [c.session_id, c.cwd]);

  // A message leaves the outbox once the transcript has it (one more copy than when it was typed).
  // Pasted messages come back wrapped in <pasted_content> tags (lib/pasted.ts).
  const youSaid = (text: string) => countSaid((msgs ?? []).filter(m => m.origin !== "voice"), text);
  useEffect(() => {
    if (!msgs) return;
    const before = outOf(c.id);
    if (before.length) setOut(c.id, (xs) => settleOutbox(xs, youSaid));
    // One nobody had confirmed turned up: whatever waited for it can go now.
    if (releases(before, outOf(c.id))) void drain(c, onMoved);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [msgs, c.id]);

  // Scrolling. At the end, the chat follows what comes in. Scrolled up, it stays where you read and
  // the Latest button shows; where you were is kept for when you come back to this chat.
  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const follow = useRef(!places.has(c.id));
  const placed = useRef(false);
  // The sizes at the last scroll. One that comes with a new size was the page reflowing, not you.
  const size = useRef("");
  const [away, setAway] = useState(false);
  const [fresh, setFresh] = useState(false);
  const [mine, setMine] = useState(false);
  // The message a search opened, outlined for a moment.
  const [found, setFound] = useState<number | null>(null);
  const rows = (only = "[data-n]") => [...(content.current?.querySelectorAll<HTMLElement>(only) ?? [])];
  const sizeOf = (el: HTMLElement) => `${el.scrollHeight}/${el.clientHeight}`;
  function toEnd() {
    const el = scroller.current;
    if (!el) return;
    follow.current = true;
    el.scrollTop = el.scrollHeight;
    looked(el);
  }
  /** Takes note of what is in view now. */
  function looked(el: HTMLDivElement) {
    size.current = sizeOf(el);
    follow.current = atEnd(el);
    const all = rows();
    const top = all[topmost(all.map((r) => r.offsetTop), el.scrollTop)];
    if (follow.current || !top) places.delete(c.id);
    else places.set(c.id, { n: Number(top.dataset.n), into: el.scrollTop - top.offsetTop, limit: limit.current });
    setAway(!follow.current);
    if (follow.current) setFresh(false);
    setMine(mineAbove(rows("[data-you]").map((r) => r.offsetTop), el.scrollTop) !== null);
  }
  function onScroll() {
    const el = scroller.current;
    if (!el || !placed.current) return;
    if (follow.current && size.current !== sizeOf(el)) toEnd();
    else looked(el);
  }
  function toMine() {
    const el = scroller.current;
    const top = el && mineAbove(rows("[data-you]").map((r) => r.offsetTop), el.scrollTop);
    if (!el || top === null) return;
    follow.current = false;
    el.scrollTo({ top: Math.max(0, top - GAP), behavior: calmMotion() ? "auto" : "smooth" });
  }
  // The first time the chat is drawn: back to where it was left, or its end.
  const count = msgs ? base + msgs.length + pending.length + voice.rows.length : -1;
  const drawn = useRef(-1);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || count < 0) return;
    const more = count > drawn.current;
    drawn.current = count;
    if (!placed.current) {
      placed.current = true;
      const was = places.get(c.id);
      const row = was && rows().find((r) => Number(r.dataset.n) === was.n);
      if (!row) return toEnd();
      el.scrollTop = row.offsetTop + was.into;
      looked(el);
    } else if (more && follow.current) toEnd();
    else if (more) setFresh(true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [count, c.id]);
  // Pictures loading, a reply growing, the pane changing size: at the end, stay there.
  useEffect(() => {
    const el = scroller.current;
    if (!el || !content.current) return;
    const ro = new ResizeObserver(() => placed.current && follow.current && toEnd());
    ro.observe(el);
    ro.observe(content.current);
    return () => ro.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // A message picked in the search: go there, reading further back until it is loaded.
  useEffect(() => {
    const el = scroller.current;
    if (!jump || !msgs || !el) return;
    const i = jumpIndex(msgs, jump);
    if (i < 0 && base > 0) {
      limit.current *= 4;
      return readAgain.current();
    }
    onJumped?.();
    const row = rows().filter((r) => Number(r.dataset.n) <= base + i).pop();
    if (i < 0 || !row) return useStore.getState().toast("Couldn't find that message in the chat.", "bad");
    follow.current = false;
    el.scrollTop = Math.max(0, row.offsetTop - GAP * 2);
    looked(el);
    setFound(Number(row.dataset.n));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [jump, msgs]);
  useEffect(() => {
    if (found === null) return;
    const t = setTimeout(() => setFound(null), 4000);
    return () => clearTimeout(t);
  }, [found]);

  const readOnly = c.kind === "interactive";
  // Only an open dialog (status "waiting") needs the terminal. state "blocked" just means the
  // last reply asked you something, and the box below is how you answer it.
  const blocked = c.running && c.status === "waiting";
  const lastIsYou = pending.some((p) => p.state !== "failed" && p.state !== "unconfirmed") || msgs?.[msgs.length - 1]?.role === "user";
  const working = (c.running && c.status === "busy") || (lastIsYou && c.running && !isCodex(c));
  const codexBusy = isCodex(c) && working;
  const own = currentTarget(c.id);
  const [target, setTarget] = useState<Target>(own);
  const [level, setLevel] = useState(c.effort ?? "");
  const [asking, setAsking] = useState(false);
  const [moving, setMoving] = useState(false);
  const plans = usePlans(!!voiceAllowed);
  const personal = !!voiceAllowed && !readOnly;
  const changing = target !== own || (own === "claude" && level !== (c.effort ?? ""));
  const switching = useRef(false);
  const ordinary = useMemo(() => msgs?.filter(m=>m.role !== "user" || !linkedMessage(stripPasted(m.text))) ?? null, [msgs]);
  useEffect(() => {
    setTarget(own);
    setLevel(c.effort ?? "");
    setAsking(false);
  }, [own, c.id, c.session_id, c.effort]);
  async function continueWith(text: string) {
    if (switching.current || !personal || working || pending.length || blocked || planner.enabled) return;
    switching.current = true;
    setMoving(true);
    try {
      const id = await invoke<string>("continue_chat", {id:c.id, session:c.session_id, target, effort:level, text});
      setDraft(current => current === draft ? "" : current);
      att.clear();
      setTarget(own);
      setLevel(c.effort ?? "");
      focusChat(id);
    } catch (e) { useStore.getState().toast(errText(e), "bad"); }
    finally { switching.current = false; setMoving(false); }
  }

  const planner = usePlanner(c.id, {
    target: { cwd: c.cwd, engine: isCodex(c) ? "codex" : "claude", account: String(profileForChat(c.id) ?? "") },
    messages: ordinary,
    blocked: readOnly || blocked || working || !!pending.length,
    send: async text => queue(text),
    planned: text => {
      composer.remember(c.id, text);
      if (text === attachBlock(draft, att.files)) { setDraft(""); att.clear(); }
    },
  });

  const attachment = useTaskAttachment(c, api.tasksList, draft, att.files, planner.enabled || changing, shared);
  async function send(idleOnly = false) {
    if (readOnly || att.busy || blocked) return;
    if (attachment.task && !await attachment.confirmSend()) return;
    const text = attachBlock(withTask(draft.trim(), attachment.task), att.files);
    if (!text || readOnly || att.busy) return;
    if (changing) return void continueWith(text);
    if (!attachment.task && planner.intercept(text)) return;
    attachment.clear();
    composer.remember(c.id, draft);
    setDraft("");
    att.clear();
    queue(text, idleOnly);
  }

  function queue(text: string, idleOnly = false) {
    follow.current = true; // what you send is shown, also when you had scrolled up
    voicePlayback.movedOn(c.id, c.session_id);
    setOut(c.id, (xs) => [...xs, { key: ++outSeq, text, state: "waiting", seen: youSaid(text), idleOnly }]);
    void drain(c, onMoved);
  }
  // A Duet card's Pull result types into this chat (not in read-only terminals).
  const duetSend = readOnly ? null : queue;

  function retry(key: number) {
    // Whatever was held back behind it is still waiting, and follows in order.
    setOut(c.id, (xs) => retryOne(xs, key));
    void drain(c, onMoved);
  }

  /** Takes an unconfirmed message off the screen, and lets go of any that waited for it. */
  function dismiss(key: number) {
    const before = outOf(c.id);
    setOut(c.id, (xs) => xs.filter((x) => x.key !== key));
    if (releases(before, outOf(c.id))) void drain(c, onMoved);
  }

  function edit(key: number) {
    const item = pending.find((x) => x.key === key);
    if (!item) return;
    setOut(c.id, (xs) => xs.filter((x) => x.key !== key));
    const body = editableMessage(item.text);
    const card = attachedTask(item.text);
    if (card) attachment.attach(card);
    if (body) setDraft((d) => (d ? `${body}\n${d}` : body));
  }

  // Messages left waiting when Hangar or the view restarted pick up again here.
  useEffect(() => {
    if (resumes(outOf(c.id))) void drain(c, onMoved);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [c.id]);

  const canDrop = !readOnly && !blocked && !moving;
  return (
    <div className="absolute inset-0 flex flex-col" {...(canDrop ? att.dropProps : {})}>
      {canDrop && att.dragging && <DropHint />}
      {!readOnly && <div className="flex flex-wrap items-center gap-2 border-b border-line bg-panel px-4 py-2 text-xs">
        {personal && <TargetPicker target={target} plans={plans} disabled={moving || working || !!pending.length || planner.enabled || blocked}
          pick={next=>{setTarget(next);setLevel(next===own ? c.effort ?? "" : "");setAsking(false);}}/>}
        {own === "claude" && target === own && personal && <label className="flex items-center gap-1.5 text-dim">
          <input type="checkbox" checked={!!level} disabled={working || moving || !!pending.length || blocked || planner.enabled}
            onChange={e=>setLevel(e.target.checked ? "high" : "")}/>Custom effort
        </label>}
        {own === target && isCodex(c) ? <ChatEffort key={c.id} c={c}/> : personal &&
          <Effort claude={target==="claude"} value={level} change={setLevel} disabled={working || moving || !!pending.length || planner.enabled || blocked}/>}
        {personal && !changing && <button className="ml-auto text-gold hover:underline disabled:opacity-50"
          disabled={moving || blocked} onClick={()=>setAsking(!asking)}>Ask a chat</button>}
        {personal && asking && <AskChat chat={c} close={()=>setAsking(false)}/>}
        {changing && <div className="w-full flex gap-2 text-dim items-center">
          <span className="flex-1">{moving ? "Opening continuation…" : !personal ? "Select this personal chat to continue." :
            own===target ? "Your next message starts a Claude continuation at this effort. The original stays available." :
            "Your next message sends the saved conversation, chat name, ID and folder, excluding tool steps, to " + accountName(target,plans) + ". The original stays available."}</span>
          <button className="text-gold" disabled={moving} onClick={()=>{setTarget(own);setLevel(c.effort ?? "");}}>Cancel</button>
        </div>}
      </div>}
      {personal && onFresh && !blocked && <FreshStart key={c.id} c={c} msgs={msgs} working={working} free={!pending.length && !changing && !planner.enabled} ask={queue} go={onFresh} />}
      <div className="relative flex-1 min-h-0">
      <div ref={scroller} onScroll={onScroll} className="absolute inset-0 overflow-y-auto">
        <div ref={content} className="max-w-3xl mx-auto px-6 py-5 space-y-4">
          {msgs === null && !err && <p className="text-dim text-[13.5px]">Loading the conversation…</p>}
          {err && <p className="text-dim text-[13.5px]">{err}</p>}
          {msgs?.length === 0 && voice.rows.length === 0 && pending.length === 0 && <p className="text-dim text-[13.5px]">No messages yet.</p>}
          <DotOrigin.Provider value={readOnly ? undefined : c.id}>
          <DuetSendContext.Provider value={duetSend}>
            {blocks(msgs ?? [], base).map((b, i) =>
              <div key={b.n} data-n={b.n} data-you={(b.kind === "msg" && b.m.role === "user") || undefined} className={clsx(found === b.n && "rounded-xl outline outline-2 outline-offset-8 outline-gold/70")}>
              {b.kind === "tools" ? <Steps lines={b.lines} /> : b.m.origin === "voice"
                ? <Spoken role={b.m.role} text={b.m.text} />
                : b.m.origin === "work" ? <details>
                  <summary className="cursor-pointer text-xs text-dim">Codex work</summary>
                  <Bubble m={b.m} />
                </details> : <Bubble m={b.m} speakId={replyKey(c.id, b.m.at, i)} speakSource={{ label: c.name || c.id, chat: { id: c.id, session_id: c.session_id } }} />}
              </div>,
            )}
          </DuetSendContext.Provider>
          </DotOrigin.Provider>
          {voice.rows.map((row, i) => <Spoken key={i} role={row.role} text={row.text} />)}
          {pending.map((p) => (
            <div key={p.key} className={clsx(p.state === "failed" && "opacity-90")}>
              <Bubble m={{ role: "user", text: p.text, at: "" }} note={p.idleOnly && (p.state === "waiting" || p.state === "sending") ? "Queued for the next Codex turn" : OUT_NOTE[p.state]} />
              {p.idleOnly && p.state === "waiting" && (
                <div className="flex justify-end gap-2 text-xs">
                  <button onClick={() => edit(p.key)} className="p-1 text-dim hover:text-moon">Edit</button>
                  <button onClick={() => dismiss(p.key)} className="p-1 text-dim hover:text-bad">Cancel queue</button>
                </div>
              )}
              {p.state === "unconfirmed" && (
                <div className="flex flex-col items-end gap-1.5 mt-1">
                  <span className="text-[12px] text-gold font-medium max-w-[85%] text-right">{UNCONFIRMED_NOTE}</span>
                  <span className="text-[12px] text-dim max-w-[85%] text-right">
                    {p.error}
                    {resumes(pending) && " The messages below wait until this one shows up in the chat or you dismiss it."}
                  </span>
                  <div className="flex gap-1.5 text-[12px]">
                    <button onClick={() => copyText(p.text, "Message copied")} className="h-7 px-2.5 rounded-md bg-raise text-moon hover:text-gold">Copy text</button>
                    <button title="Take this note away. It doesn't unsend the message." onClick={() => dismiss(p.key)} className="h-7 px-2.5 rounded-md text-dim hover:text-moon">Dismiss</button>
                  </div>
                </div>
              )}
              {p.state === "failed" && (
                <div className="flex flex-col items-end gap-1.5 mt-1">
                  <span className="text-[12px] text-bad max-w-[85%] text-right">{p.error}</span>
                  <div className="flex gap-1.5 text-[12px]">
                    {!p.idleOnly && <button onClick={() => retry(p.key)} className="h-7 px-2.5 rounded-md bg-gold text-night font-medium">Retry</button>}
                    <button onClick={() => edit(p.key)} className="h-7 px-2.5 rounded-md bg-raise text-moon hover:text-gold">Edit</button>
                    <button onClick={() => setOut(c.id, (xs) => xs.filter((x) => x.key !== p.key))} className="h-7 px-2.5 rounded-md text-dim hover:text-bad">Discard</button>
                  </div>
                </div>
              )}
            </div>
          ))}
          {working && !blocked && (
            <p className="flex items-center gap-2 text-[13px] text-dim">
              <span className="w-2 h-2 rounded-full bg-live animate-pulse" /> {isCodex(c) ? "Codex" : "Claude"} is working…
            </p>
          )}
        </div>
      </div>
      {(away || mine) && (
        <div className="absolute right-5 bottom-3 z-10 flex gap-2 text-[12.5px] font-medium">
          {mine && (
            <button onClick={toMine} title="Go up to your previous message. Press again to go further back." className="h-8 pl-2.5 pr-3 rounded-full bg-raise border border-line text-moon hover:border-gold hover:text-gold flex items-center gap-1.5 shadow-lg shadow-black/30">
              <ArrowUp size={14} /> Your message
            </button>
          )}
          {away && (
            <button onClick={toEnd} title="Go to the newest message" className="h-8 pl-2.5 pr-3 rounded-full bg-gold text-night flex items-center gap-1.5 shadow-lg shadow-black/30">
              <ArrowDown size={14} /> {fresh ? "New message" : "Latest"}
            </button>
          )}
        </div>
      )}
      </div>
      <div className="border-t border-line px-6 py-3">
        <div className="max-w-3xl mx-auto">
          {!readOnly && <KeptCard view={chatOnScreen(c, false)} edit={(text) => setDraft((d) => (d ? d + "\n\n" + text : text))} />}
          <VoiceLink key={c.id} id={c.id} session={c.session_id} codex={isCodex(c)} messages={msgs}
            enabled={personal && !blocked && !planner.enabled && !changing}
            canTalk={!!msgs && !pending.length && !att.busy && !att.files.length}
            host={{
              live: (on) => void api.voiceCallOn(on).catch(() => {}),
              unsent: (text, reason) => void api.voiceKeepText(text, chatOnScreen(c, false), reason).catch(() => {}),
              beginCaptions: voice.begin,
              caption: voice.caption,
              openClaude: () => api.openUrl("https://claude.ai/new"),
              microphone: async () => (await api.voiceGet()).settings.mic,
              ready: () => ensureSpeech(STT_TOOL, 45000),
              transcribe: audio => api.stt(STT_URL, audio, "audio/wav"),
              send(text) {
                if (outOf(c.id).some(p => p.state === "failed" || p.state === "unconfirmed" || p.idleOnly)) return false;
                queue(text);
                return true;
              },
              playing: () => !!voiceReading().key,
              interrupt() {
                const prefix = "call/" + c.id + "/";
                for (const job of voiceReading().queue) if (job.key.startsWith(prefix)) voicePlayback.drop(job.key);
                if (voiceReading().key?.startsWith(prefix)) voicePlayback.skip();
              },
              say(text) {
                speakTurn("call/" + c.id + "/" + crypto.randomUUID(), text,
                  { label: c.name, chat: { id: c.id, session_id: c.session_id } }, "next");
              },
            }} />
          {readOnly ? (
            <p className="text-[13px] text-dim">This chat runs in VS Code or a terminal. Hangar shows it live; reply in that window.</p>
          ) : blocked ? (
            <div className="flex items-center gap-3 text-[13px]">
              <span className="flex-1 text-warn">Claude is asking you something. Answer it in the terminal.</span>
              <button onClick={onTerminal} className="h-8 px-3 rounded-lg bg-gold text-night font-medium">Open terminal</button>
            </div>
          ) : (
            <>
              <div className="flex flex-wrap items-center gap-1">
                {isCodex(c) && <CrewFile local onPick={(v) => setDraft(d => d ? d+"\n\n"+v : v)} />}
                <button type="button" className="rounded-md px-1.5 py-1 text-xs text-dim hover:text-gold hover:bg-raise disabled:opacity-50"
                  title="Ask this assistant to prepare a Dot review card from your draft or the current proposal. Nothing goes to Dots yet."
                  disabled={!!attachment.task || changing || planner.enabled || att.busy || !!att.files.length || working}
                  onClick={() => { queue(requestDotCard(draft)); setDraft(""); }}>
                  Make Dot card
                </button>
                {attachment.picker}
              </div>
              {!changing && planner.card}
              <DotBriefs origin={c.id} blocked={!!attachment.task || !!draft || !!att.files.length || att.busy}
                draft={(text) => setDraft((current) => current || text)} />
              <AttachBar files={att.files} busy={att.busy} onRemove={att.remove} />
              <div className="flex items-end gap-2">
                <textarea
                  value={draft}
                  disabled={moving}
                  onChange={(e) => { composer.edited(e.currentTarget); setDraft(e.target.value); }}
                  onPaste={att.onPaste}
                  onKeyDown={(e) => {
                    if (recallMessage(e, c.id, setDraft, !!attachment.task || att.busy || !!att.files.length, ordinary ?? []) || e.nativeEvent.isComposing) return;
                    if (att.onKey(e)) return;
                    if (e.key === "Enter" && !e.shiftKey) {
                      e.preventDefault();
                      void send();
                    }
                  }}
                  rows={Math.min(8, Math.max(1, draft.split("\n").length))}
                  placeholder={changing ? "Continue with " + accountName(target, plans) : codexBusy ? "Steer Codex now, or queue for the next turn" : isCodex(c) ? "Message Codex " + profileForChat(c.id) : c.running ? "Message Claude (drop or paste files to attach)" : "Message Claude to pick this chat back up"}
                  className="flex-1 min-w-0 px-3 py-2 rounded-xl bg-night border border-line focus:outline-none focus:border-gold resize-none text-[14px]"
                />
                {!changing && !planner.enabled && codexBusy && (
                  <button title="Send as a new turn after this one finishes. Keep Hangar open." onClick={() => send(true)}
                    disabled={(!!attachment.task && (planner.enabled || changing)) || (!attachment.task && !draft.trim() && !att.files.length) || att.busy}
                    className="h-10 px-3 rounded-xl text-sm text-moon bg-raise disabled:opacity-40">Queue</button>
                )}
                <button
                  title={planner.enabled ? "Make plan (Enter)" : codexBusy ? "Steer Codex now (Enter)" : "Send (Enter)"}
                  onClick={() => void send()}
                  disabled={moving || (!!attachment.task && (planner.enabled || changing)) || (changing && (!personal || working || !!pending.length || planner.enabled)) || (!attachment.task && !draft.trim() && !att.files.length) || att.busy}
                  className="min-w-10 px-3 h-10 grid place-items-center rounded-xl bg-gold text-night text-sm font-medium disabled:opacity-40"
                >
                  {changing ? "Continue" : planner.enabled ? "Plan" : codexBusy ? "Steer" : <Send size={16} />}
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

/** "fable" -> "Fable", "claude-opus-5-5" -> "Opus 5.5": the model as people say it. */
export function modelLabel(model: string): string {
  const m = model.trim().replace(/\[.*\]$/, "");
  if (!m) return "";
  const id = m.match(/^claude-([a-z]+)-(\d+)-(\d+)/i);
  if (id) return `${id[1][0].toUpperCase()}${id[1].slice(1)} ${id[2]}.${id[3]}`;
  return /^[a-z]+$/i.test(m) ? `${m[0].toUpperCase()}${m.slice(1)}` : m;
}

function NewChat({ review, onDone }: { review?: string; onDone: (id: string, share?: NewShare) => void }) {
  const [friends, setFriends] = useState<string[]>([]);
  const [local, setLocal] = useState(false);
  const [dotSlot, setDotSlot] = useState<DotSlot | null>(null);
  const toast = useStore((s) => s.toast);
  const [cwd, setCwd] = useState(() => (review ? "" : startFolder() ?? ""));
  useEffect(started, []);
  useEffect(() => void api.homeDir().then((h) => setCwd((c) => c || h)), []);
  const profile = useCodexProfile();
  const gas = useStore((s) => s.gasSaving);
  // null = not picked by hand, so gas saving may choose.
  const [pickedEffort, setEffort] = useState<string | null>(null);
  const [pickedModel, setPickedModel] = useState<string | null>(null);
  const [engine, setEngine] = useState(() => localStorage.getItem("chat.engine") === "codex" ? "codex" : "claude");
  const [keepName, saveName] = useDraft("new-chat:name");
  const [reviewName, editName] = useState("Dot review");
  const [name, setName] = review ? [reviewName, editName] as const : [keepName, saveName] as const;
  const [kept, editKept] = useDraft("new-chat");
  const [prepared, editPrepared] = useState(review ?? "");
  const [prompt, setPrompt] = review ? [prepared, editPrepared] as const : [kept, editKept] as const;
  const [busy, setBusy] = useState(false);
  // What you say with the voice hotkey while this page is open lands in the box, to check and send.
  const addWords = useRef(editKept);
  addWords.current = editKept;
  useEffect(() => {
    if (!review) return onVoiceDraft((words) => (addWords.current((d) => withWords(d, words)), !local));
  }, [review, local]);
  const att = useAttachments(review ? "dot-review" : "new-chat");
  // The model this chat will run on: Claude Code's setting for this folder (it can differ per folder).
  // undefined = being looked up, null = not known.
  const [model, setModel] = useState<{ model: string; source: string } | null | undefined>(undefined);
  useEffect(() => {
    let alive = true;
    if (engine !== "claude") return;
    setModel(undefined);
    const t = setTimeout(() => void api.chatsDefaultModel(cwd.trim()).then((m) => alive && setModel(m)).catch(() => alive && setModel(null)), 250);
    return () => {
      alive = false;
      clearTimeout(t);
    };
  }, [cwd, engine]);
  const { model: runs } = startsWith(gas && model !== undefined, engine, model?.model ?? "", pickedModel, null);
  const { effort } = startsWith(gas, engine, "", null, pickedEffort);
  const planner = usePlanner(review ? "review-plan" : "new-chat", {
    target: { cwd: cwd.trim(), engine, account: engine === "codex" ? String(profile) : "" },
    blocked: busy || att.busy,
    send: (message, original) => start(message, original),
    planned: () => {},
  });
  async function start(approved?: string, original?: string) {
    if (dotSlot) return;
    const text = approved ?? attachBlock(prompt, att.files);
    if (!text || busy || att.busy || !cwd.trim()) return;
    if (!approved && planner.intercept(text)) return;
    setBusy(true);
    try {
      // Started before the folder's own model was known: look first, so it runs on what the menu would show.
      const usual = model !== undefined || engine !== "claude" ? model : await api.chatsDefaultModel(cwd.trim()).catch(() => null);
      const { model: runs } = startsWith(gas, engine, usual?.model ?? "", pickedModel, pickedEffort);
      const auto = (original?.trim() || prompt.trim() || baseName(att.files[0] ?? "")).split("\n")[0].slice(0, 48).trim();
      const title = name.trim() || auto;
      const id = await api.chatsNew(cwd.trim(), title, text, engine, profile, effort, runs);
      // A chat that takes over a long one gets its star.
      const from = takesOver(original ?? prompt);
      if (from) useStore.getState().set({ starredChats: carryStar(useStore.getState().starredChats, from, { id, session_id: "" }) });
      if (approved) composer.move(review ? "review-plan" : "new-chat", id);
      composer.remember(id, original ?? prompt);
      if (!original || original === attachBlock(prompt, att.files)) {
        if (review) clearDraft("dot-review");
        else {
          const since = wordsSince(draftOf("new-chat")?.text ?? "", prompt);
          clearDraft("new-chat");
          clearDraft("new-chat:name");
          if (since) putDraft("new-chat", { text: since });
        }
      }
      localStorage.setItem("chat.engine", engine);
      onDone(id, friends.length ? { peers: friends, title } : undefined);
      setFriends([]); // the form can stay a moment longer: not for the next chat too
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setBusy(false);
    }
  }
  if (local) return <NewLocal close={() => setLocal(false)} onDone={onDone} />;
  return (
    <div className="absolute inset-0 overflow-y-auto" {...(dotSlot ? {} : att.dropProps)}>
      {att.dragging && <DropHint />}
      <div className="max-w-2xl mx-auto px-6 pt-14 pb-8 space-y-4 text-[13.5px]">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <h2 className="text-[22px] font-semibold">New chat</h2>
          {!review && !dotSlot && <LocalButton open={() => setLocal(true)} />}
        </div>
        {dotSlot ? (
          <DotComposer slot={dotSlot} select={setDotSlot} prompt={prompt} edit={setPrompt} blocked={att.busy || !!att.files.length} />
        ) : <>
        {review ? <p className="text-gold">Review this email and choose the local assistant. Starting the chat will share the text below with that assistant.</p> : <DotChoices select={setDotSlot} disabled={busy} />}
        <div className="grid grid-cols-2 gap-2" role="group" aria-label="Assistant">
          {["Claude", "Codex"].map(label => <button key={label} aria-pressed={engine === label.toLowerCase()}
            onClick={() => {setEngine(label.toLowerCase()); setEffort(null);}}
            className={clsx("rounded-xl py-3 font-medium border", engine === label.toLowerCase() ? "border-gold bg-gold/10 text-gold" : "border-line text-dim hover:text-moon")}>{label}</button>)}
        </div>
        <div className="flex flex-wrap gap-3">
          {engine === "codex" && <ProfilePicker disabled={busy} />}
          <Effort claude={engine==="claude"} value={effort} disabled={busy} change={setEffort} />
        </div>
        <p className="text-dim">{engine === "codex" ? "Codex uses your local CLI and the workspace below. Keep Hangar open during a turn." : "Claude Code runs in the background with your local tools."} Sign in under Settings / Assistant accounts.</p>
        {planner.card}
        <textarea
          autoFocus
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          onPaste={att.onPaste}
          onKeyDown={(e) => {
            if (att.onKey(e)) return;
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void start();
            }
          }}
          rows={5}
          placeholder="What should we work on? Drop or paste files to attach."
          className="w-full px-3.5 py-3 rounded-xl bg-night border border-line focus:outline-none focus:border-gold resize-none text-[14.5px]"
        />
        <AttachBar files={att.files} busy={att.busy} onRemove={att.remove} />
        {engine === "claude" && (
          <p className="flex items-center gap-2 text-[13px]" title={model?.source ? `Set by ${model.source}` : "No model is set in Claude Code's settings for this folder"}>
            <span className="text-faint">Model</span>
            <select aria-label="Model" disabled={busy} value={runs} onChange={(e) => setPickedModel(e.target.value)} className="h-8 px-2 bg-night border border-line rounded-lg text-moon">
              <option value="">{modelLabel(model?.model ?? "") || "Claude Code's default"}</option>
              {MODELS.map((m) => <option key={m} value={m}>{m[0].toUpperCase() + m.slice(1)}, newest</option>)}
            </select>
            <span className="text-faint">{runs ? (pickedModel === null ? "gas saving picked this" : "for this chat only") : model === undefined ? "looking…" : model?.model ? "from your Claude Code settings" : "nothing is set for this folder"}</span>
          </p>
        )}
        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center gap-1 h-9 pl-2.5 pr-1 rounded-lg bg-night border border-line min-w-0 flex-1">
            <span className="text-faint shrink-0">Folder</span>
            <input value={cwd} onChange={(e) => setCwd(e.target.value)} className="flex-1 min-w-0 bg-transparent font-mono text-[12.5px] focus:outline-none" />
            <button
              title="Pick a folder"
              onClick={() => void pickFolder({ directory: true, defaultPath: cwd }).then((d) => typeof d === "string" && setCwd(d))}
              className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise"
            >
              <FolderOpen size={14} />
            </button>
          </div>
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="Name (optional)" className="w-44 h-9 px-2.5 rounded-lg bg-night border border-line focus:outline-none focus:border-gold" />
          <button onClick={() => void start()} disabled={!cwd.trim() || busy || att.busy || (!prompt.trim() && !att.files.length)} className="h-9 px-4 rounded-lg bg-gold text-night font-medium disabled:opacity-40">
            {busy ? "Starting…" : planner.enabled ? "Make plan" : "Start chat"}
          </button>
        </div>
        {!review && <GasSwitch className="pt-1" />}
        {!review && gas && <p className="text-[12.5px] text-dim">A small job? <button className="text-gold hover:underline underline-offset-2" onClick={() => setLocal(true)}>Start it on a local model</button>: that uses none of your limits.</p>}
        {!review && <ShareNew chosen={friends} onChange={setFriends} busy={busy} />}
        </>}
      </div>
    </div>
  );
}

/** Phone access: one switch for a hidden `claude remote-control` server, so the Claude phone
 * app and claude.ai/code can start and drive sessions in one folder on this PC. */
function PhoneAccess() {
  const toast = useStore((s) => s.toast);
  const set = useStore((s) => s.set);
  const [st, setSt] = useState<PhoneStatus | null>(null);
  const [openBox, setOpenBox] = useState(false);
  const [cwd, setCwd] = useState("");
  useEffect(() => void api.homeDir().then((h) => setCwd((c) => c || h)), []);
  const [busy, setBusy] = useState(false);

  async function look() {
    try {
      setSt(await api.phoneStatus());
    } catch {
      setSt(null);
    }
  }
  useEffect(() => {
    void look();
    const t = setInterval(() => void look(), 10000);
    return () => clearInterval(t);
  }, []);

  async function turnOn() {
    setBusy(true);
    try {
      const s = await api.phoneStart(cwd.trim());
      setSt(s);
      toast(s.url ? "Phone access is on. In the Claude app, open Code and pick Hangar." : "Phone access is starting. The link shows up once it connects.", "ok");
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setBusy(false);
    }
  }

  function turnOff() {
    set({
      confirm: {
        title: "Turn phone access off?",
        body: "Sessions started from your phone or claude.ai stop with it. Their conversations are kept.",
        action: "Turn it off",
        danger: true,
        onYes: () =>
          void api
            .phoneStop()
            .then((s) => (setSt(s), toast("Phone access is off.", "ok")))
            .catch((e) => toast(errText(e), "bad")),
      },
    });
  }

  const on = !!st?.running;
  return (
    <div className="rounded-lg bg-night border border-line text-[13px]">
      <button onClick={() => setOpenBox((o) => !o)} className="w-full h-9 px-2.5 flex items-center gap-2 text-left">
        <Smartphone size={14} className={on ? "text-live" : "text-faint"} />
        <span className="flex-1">Phone access</span>
        <span className={clsx("flex items-center gap-1.5 text-[12px]", on ? "text-live" : "text-faint")}>
          <span className={clsx("w-1.5 h-1.5 rounded-full", on ? "bg-live" : "bg-faint/40")} />
          {busy ? "Starting…" : on ? "On" : "Off"}
        </span>
      </button>
      {openBox && (
        <div className="px-2.5 pb-2.5 space-y-2 text-dim">
          {on && st ? (
            <>
              <p>
                On in <span className="font-mono text-[12px] text-moon">{st.cwd}</span> since{" "}
                {new Date(st.started).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}. In the Claude app, open Code and pick{" "}
                <span className="text-moon">Hangar</span>.
              </p>
              <div className="flex gap-2">
                {st.url && (
                  <button onClick={() => void api.openUrl(st.url)} className="h-7 px-2.5 rounded-md bg-raise text-moon hover:text-gold flex items-center gap-1.5">
                    <ExternalLink size={12} /> Open on the web
                  </button>
                )}
                <button onClick={turnOff} className="h-7 px-2.5 rounded-md text-dim hover:text-bad hover:bg-raise">
                  Turn off
                </button>
              </div>
            </>
          ) : (
            <>
              <p>Lets the Claude phone app and claude.ai/code start and drive Claude in this folder, from your account. It goes off when Hangar closes.</p>
              <div className="flex items-center gap-1 h-8 pl-2 pr-1 rounded-md border border-line">
                <input value={cwd} onChange={(e) => setCwd(e.target.value)} className="flex-1 min-w-0 bg-transparent font-mono text-[12px] text-moon focus:outline-none" />
                <button
                  title="Pick a folder"
                  onClick={() => void pickFolder({ directory: true, defaultPath: cwd }).then((d) => typeof d === "string" && setCwd(d))}
                  className="w-6 h-6 grid place-items-center rounded text-dim hover:text-moon hover:bg-raise"
                >
                  <FolderOpen size={13} />
                </button>
              </div>
              <button onClick={() => void turnOn()} disabled={busy || !cwd.trim()} className="w-full h-8 rounded-md bg-gold text-night font-medium disabled:opacity-40">
                {busy ? "Connecting…" : "Turn on"}
              </button>
            </>
          )}
        </div>
      )}
    </div>
  );
}

/** One chat in the list: its picture, name and what it is doing. A chat Claude is working on has a small fire along its bottom edge. */
function Row({ c, stage, starred, thumb, project, active, open, color, onClick, menu }: { c: ChatSession; stage: StageId; starred: boolean; thumb?: string; project?: ChatProject; active: boolean; open: boolean; color?: ChatColor; onClick: () => void; menu: () => MenuEntry[] }) {
  const s = STAGES[stage];
  const hot = stage === "needs" || stage === "working";
  return (
    <button
      onClick={onClick}
      onContextMenu={(e) => openMenu(e, menu())}
      draggable
      onDragStart={(e) => {
        // Drop it on a pane of the split view to open it there.
        e.dataTransfer.setData(CHAT_DRAG, c.id);
        e.dataTransfer.setData("text/plain", c.name || c.id);
        e.dataTransfer.effectAllowed = "copy";
      }}
      title={color ? `${color.name} chat` : undefined}
      // The border says which stage it is in; a colored chat also gets a wash of its color and its name in it.
      style={{
        borderColor: active ? "var(--color-gold)" : hot ? `color-mix(in srgb, ${s.hex} 50%, var(--color-line))` : "var(--color-line)",
        background: color ? `color-mix(in srgb, ${color.hex} ${active ? 20 : 9}%, ${active ? "var(--color-raise)" : "var(--color-panel)"})` : undefined,
      }}
      className={clsx("relative block w-[calc(100%-24px)] mx-3 mb-1.5 text-left rounded-xl border overflow-hidden transition-colors", active ? "bg-raise" : "bg-panel hover:bg-raise/70")}
    >
      {stage === "working" && <PixelFlame height={14} className="opacity-70" />}
      {color && <span className="absolute left-0 top-0 bottom-0 w-[3px]" style={{ background: color.hex }} />}
      <span className={clsx("relative flex items-center gap-2.5 p-2", stage === "working" && "pb-[18px]")}>
        <ChatThumb path={thumb} stage={stage} size={40} className="rounded-lg" />
        <span className="flex-1 min-w-0">
          <span className="flex items-center gap-2">
            {starred && <Star size={12} className="-mr-0.5 shrink-0 text-gold" fill="currentColor" role="img" aria-label="Starred" />}
            <span className="truncate text-[13.5px] text-moon" style={color ? { color: color.hex } : undefined}>{c.name || c.id}</span>
            {isCodex(c) && <span className="text-[11px] text-gold">Codex {profileForChat(c.id)}</span>}
            {open && <span className="text-[10.5px] text-gold">open</span>}
            {isLocal(c) ? <LocalBadge id={c.id} /> : <ChatSpeaker c={c} />}
            <span className="ml-auto text-[11.5px] text-faint num shrink-0">{ago(c.updated)}</span>
          </span>
          <span className="flex items-center gap-1.5 min-w-0">
            <span className={clsx("w-1.5 h-1.5 rounded-full shrink-0", light(c))} />
            <span className="flex-1 min-w-0 truncate text-[12px] text-dim">{c.detail || (c.kind === "interactive" ? "Terminal / VS Code session" : c.cwd)}</span>
            {project && <ProjectChip project={project} />}
          </span>
        </span>
      </span>
    </button>
  );
}

/** A chat a Crew friend shares with you, listed with your own chats. The two-people mark says it is theirs. */
function SharedRow({ s, active, onClick }: { s: Shared; active: boolean; onClick: () => void }) {
  return (
    <button
      onClick={onClick}
      title={`${s.owner} shares this chat with you through Crew`}
      style={{ borderColor: active ? "var(--color-gold)" : "var(--color-line)" }}
      className={clsx("relative block w-[calc(100%-24px)] mx-3 mb-1.5 text-left rounded-xl border overflow-hidden transition-colors", active ? "bg-raise" : "bg-panel hover:bg-raise/70")}
    >
      <span className="relative flex items-center gap-2.5 p-2">
        <span className="w-10 h-10 rounded-lg grid place-items-center bg-gold/10 text-gold shrink-0">
          <Users size={18} />
        </span>
        <span className="flex-1 min-w-0">
          <span className="flex items-center gap-2">
            <span className="truncate text-[13.5px] text-moon">{s.title}</span>
            <Users size={12} className="ml-auto text-gold shrink-0" aria-label="Shared chat" />
          </span>
          <span className="block truncate text-[12px] text-dim">
            {s.owner}'s chat · {s.auto ? "your messages go straight in" : `${s.owner} approves your messages`}
          </span>
        </span>
      </span>
    </button>
  );
}

type Over = null | "search" | "duet" | { chat: SearchChat; n: number; back: "duet" | null };

export function ChatsView() {
  const [closingCodex, setClosingCodex] = useState<ChatSession | null>(null);
  // Only what this page shows: the whole store changes every few seconds (CPU, GPU, status polls).
  const { toast, set, conversations, claudeChats, chatColors, stars, chatNames, rememberChats, moveChat, forgetChat, deleteConv } = useStore(
    useShallow((s) => ({ toast: s.toast, set: s.set, conversations: s.conversations, claudeChats: s.claudeChats, chatColors: s.chatColors, stars: s.starredChats, chatNames: s.chatNames, rememberChats: s.rememberChats, moveChat: s.moveChat, forgetChat: s.forgetChat, deleteConv: s.deleteConv })),
  );
  const [list, setList] = useState<ChatSession[] | null>(null);
  // The chat that was open last time opens again.
  const [sel, setSel] = useState<string | null>(() => useStore.getState().openChat?.id ?? null);
  // Chats Crew friends share with you: listed above your own, looked up every 20 s while Crew is on.
  const [sharedChats, setSharedChats] = useState<Shared[]>([]);
  const [crewSel, setCrewSel] = useState<Shared | null>(null);
  // Chats I share: they get a room too.
  const [myShares, setMyShares] = useState<CrewShare[]>([]);
  // The chat being shared from its right-click menu (null = none).
  const [shareFor, setShareFor] = useState<ChatSession | null>(null);
  const shareOf = (c: ChatSession) => myShares.find((s) => s.chat && ((c.session_id && s.chat.session_id === c.session_id) || s.chat.id === c.id));
  const reloadShares = () =>
    crew
      .shares()
      .then((l) => setMyShares((l ?? []).filter((s) => s.kind === "chat" && s.chat)))
      .catch(() => {});
  // What New chat was filled in with last, to tell it from your own words.
  const filled = useRef({ prompt: "", name: "" });
  /** New chat, filled in to go on with a long chat's work. What was already typed there is kept below it. */
  function openFresh(c: ChatSession, prompt: string) {
    putDraft("new-chat", { text: withFresh(prompt, draftOf("new-chat")?.text ?? "", filled.current.prompt) });
    const name = draftOf("new-chat:name")?.text.trim() ?? "";
    if (!name || name === filled.current.name) putDraft("new-chat:name", { text: c.name });
    filled.current = { prompt, name: c.name };
    localStorage.setItem("chat.engine", isCodex(c) ? "codex" : "claude");
    startIn(c.cwd);
    setFinding(false);
    setSel(null);
    setPane(null);
    setCrewSel(null);
    setRenaming(null);
    setNewOpen(true);
  }

  /** Shares a chat just started from New chat with the friends picked there, from its first message on. */
  async function shareNew(id: string, { peers, title }: NewShare) {
    try {
      const chat = await whenReady(id, () => api.chatsList(true), (ms) => new Promise((r) => setTimeout(r, ms)));
      await crew.shareChat(chat, title, peers, true);
      toast("Shared with Crew.", "ok");
      await reloadShares();
    } catch (e) {
      toast(`The chat is started, but not shared: ${errText(e)} Right-click it and choose Share with Crew to try again.`, "bad");
    }
  }
  // The people-only room beside a shared chat (shown unless you hid it) and what it hands to Claude.
  const [roomOpen, setRoomOpen] = useState(() => localStorage.getItem("chats.roomHidden") !== "1");
  // `to` names the room it came from, so it never lands in a chat opened afterwards.
  const [inject, setInject] = useState<{ text: string; n: number; to: string } | undefined>(undefined);
  function showRoom(on: boolean) {
    setRoomOpen(on);
    try {
      localStorage.setItem("chats.roomHidden", on ? "0" : "1");
    } catch {
      // Not remembered this time.
    }
  }
  // The side panel shows the people's room or the linked Claudes' messages.
  const [sideTab, setSideTabRaw] = useState<"room" | "claudes">(() => (localStorage.getItem("chats.sideTab") === "claudes" ? "claudes" : "room"));
  function showSide(tab: "room" | "claudes", keepOpen = false) {
    if (!keepOpen && roomOpen && sideTab === tab) return showRoom(false);
    setSideTabRaw(tab);
    showRoom(true);
    try {
      localStorage.setItem("chats.sideTab", tab);
    } catch {
      // Not remembered this time.
    }
  }
  // Linked Claudes: my own chats that are linked to a friend's shared chat, and the Allow dialog.
  const [joinedLinks, setJoinedLinks] = useState<{ chat: string; session: string; share: string; peer: string; owner: string }[]>([]);
  const reloadLinks = () =>
    crew
      .partnerLinks()
      .then((l) => {
        const next = (l?.joined ?? []).filter((j) => j.chat).map((j) => ({ chat: j.chat!.id, session: j.chat!.session_id, share: j.share, peer: j.peer, owner: j.owner_name }));
        setJoinedLinks((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next));
      })
      .catch(() => {});
  // Which chats friends can read is known: until then none is taken for yours alone.
  const [sharesKnown, setSharesKnown] = useState(false);
  async function lookShares() {
    try {
      if ((await crew.status())?.enabled) {
        await crew.shares(); // fails while Crew is still starting
        await Promise.all([reloadShares(), reloadLinks()]);
      }
      setSharesKnown(true);
    } catch {
      // Looked at again in 20 seconds.
    }
  }
  const [joinFor, setJoinFor] = useState<{ room: PartnerRoom; title: string } | null>(null);
  useEffect(() => {
    let alive = true;
    const look = () =>
      void sharedWithMe().then((r) => {
        if (!alive) return;
        setSharedChats((old) => (JSON.stringify(old) === JSON.stringify(r.shared) ? old : r.shared));
        void crew
          .shares()
          .then((l) => alive && setMyShares((old) => {
            const next = (l ?? []).filter((s) => s.kind === "chat" && s.chat);
            return JSON.stringify(old) === JSON.stringify(next) ? old : next;
          }))
          .catch(() => alive && setMyShares([]));
      });
    look();
    void reloadLinks();
    void lookShares();
    const t = setInterval(() => (look(), void reloadLinks(), void lookShares()), 20000);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, []);
  const [newOpen, setNewOpen] = useState(() => startFolder() !== null);
  // The side pane you clicked last, when the view is split.
  const [pane, setPane] = useState<number | null>(null);
  const [q, setQ] = useState("");
  const [pastKey, setPastKey] = useState(0);
  // What covers the open chat: the search through every chat, the Duet cards, or a chat to read. Then
  // what was typed in the search, and the message a chat opens at.
  const [over, setOver] = useState<Over>(null);
  const finding = over !== null;
  const setFinding = (on: boolean) => setOver(on ? "search" : null);
  const [find, setFind] = useState("");
  const [jump, setJump] = useState<Jump | null>(null);
  const searchFor = useStore((s) => s.chatSearch);
  useEffect(() => {
    if (searchFor === null) return;
    set({ chatSearch: null });
    if (searchFor) setFind(searchFor);
    setFinding(true);
  }, [searchFor, set]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || !e.shiftKey || e.key.toLowerCase() !== "f") return;
      e.preventDefault();
      setFinding(true);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  // The new name being typed for the open chat (null = not renaming).
  const [renaming, setRenaming] = useState<string | null>(null);
  // Show only chats with this color (null = all).
  const [only, setOnly] = useState<string | null>(null);
  // Pictures on chats and on project folders (kept on the PC, see chat_thumbs.rs).
  const [thumbs, setThumbs] = useState<ChatThumbs>(NO_THUMBS);
  // Each chat's project (worked out on the PC from the folders it used, or picked by hand) and the projects to pick from.
  const [projects, setProjects] = useState<ChatProjects>({});
  const [projectList, setProjectList] = useState<ProjectRef[]>([]);
  const projectsBusy = useRef(false);
  // Stages folded shut in the list; remembered between visits.
  const [folded, setFolded] = useState<Partial<Record<StageId | "starred", boolean>>>(() => {
    try {
      return JSON.parse(localStorage.getItem("hangar.chatsFolded") || "{}");
    } catch {
      return {};
    }
  });
  function fold(stage: StageId | "starred") {
    setFolded((f) => {
      const next = { ...f, [stage]: !f[stage] };
      try {
        localStorage.setItem("hangar.chatsFolded", JSON.stringify(next));
      } catch {
        // Not remembered this time; folding still works.
      }
      return next;
    });
  }
  // Split view: the main pane plus up to three side panes (chats, notes, a friend's chat).
  const split = useSplit();
  // Chat or Terminal, per session (Chat unless you picked Terminal).
  const [mode, setMode] = useState<Record<string, "chat" | "term">>({});
  // Opened terminals, most recent last.
  const [live, setLive] = useState<string[]>([]);
  // The outbox sends after this view may have moved on, so it asks for the current list.

  // Opened from elsewhere (an embedded tool's "Open chat", a hangar://chat link): remember it, then show it.
  const chatFocus = useStore((s) => s.chatFocus);
  useEffect(() => {
    if (!chatFocus) return;
    const f = chatFocus;
    set({ chatFocus: null });
    if (f.session_id) rememberChats([{ id: f.id, session_id: f.session_id, name: f.name ?? "", cwd: f.cwd ?? "", updated: Date.now() }]);
    // One that is listed opens at once; the list may take a few seconds to read.
    if (byId.has(f.id)) return select(f.id);
    void refresh().then(() => select(f.id));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chatFocus]);

  // Colors live in a file on the PC so the phone page shares them: read it with every refresh
  // (a color set on the phone shows up here), and hand over colors saved before the file existed.
  async function syncColors() {
    void api.chatThumbsGet().then((t) => setThumbs((old) => (JSON.stringify(old) === JSON.stringify(t) ? old : t)), () => {});
    if (!inTauri) return;
    try {
      const mine = useStore.getState().chatColors;
      const saved = (await api.chatColorsGet()) ?? (await api.chatColorsImport(mine));
      if (JSON.stringify(saved) !== JSON.stringify(useStore.getState().chatColors)) set({ chatColors: saved });
      const names = await api.chatNamesGet();
      if (JSON.stringify(names) !== JSON.stringify(useStore.getState().chatNames)) set({ chatNames: names });
    } catch {
      // Keep showing the colors Hangar already has.
    }
  }

  async function refresh() {
    void syncColors();
    try {
      const l = await api.chatsList(true);
      setList(l);
      set({ chatsWaiting: l.filter(needsYou).length, chatList: l });
      rememberChats(l.filter((c) => c.kind === "background" && c.session_id).map((c) => ({ id: c.id, session_id: c.session_id, name: c.name, cwd: c.cwd, updated: c.updated })));
      // Chats archived from outside Hangar (a bulk tidy) leave Claude's list, but Hangar would keep
      // showing them from memory with nothing behind them. Drop those.
      const live = new Set(l.map((c) => c.id));
      const archived = new Set(await api.chatsArchived().catch(() => [] as string[]));
      for (const r of useStore.getState().claudeChats) if (archived.has(r.id) && !live.has(r.id)) (forgetChat(r.id), setStar(r, false));
    } catch (e) {
      toast(errText(e), "bad");
      setList([]);
    }
  }
  useEffect(() => {
    void refresh();
    const t = setInterval(() => void refresh(), 6000);
    return () => clearInterval(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Everything Claude Code lists, plus older chats only Hangar still remembers.
  const locals = useLocalRows();
  const all = useMemo<ChatSession[]>(() => {
    const l: ChatSession[] = [...locals, ...(list ?? [])];
    const known = new Set(l.map((c) => c.session_id).filter(Boolean));
    // A chat you renamed in Hangar goes by that name everywhere here, and is picked back up under it.
    return [...l, ...claudeChats.filter((r) => r.session_id && !known.has(r.session_id)).map(fromRef)].map((c) => {
      const mine = (c.session_id && chatNames[c.session_id]) || chatNames[c.id];
      return mine ? { ...c, name: mine, claude_name: c.name } : c;
    });
  }, [locals, list, claudeChats, chatNames]);
  const byId = useMemo(() => new Map(all.map((c) => [c.id, c])), [all]);
  // Keep which chat is open, and follow it when it goes on under a new id.
  useEffect(() => {
    const saved = useStore.getState().openChat;
    const c = sel ? byId.get(sel) : undefined;
    if (!sel) return void (saved && set({ openChat: null }));
    if (c && (saved?.id !== c.id || saved.session_id !== c.session_id)) set({ openChat: { id: c.id, session_id: c.session_id } });
    const now = !c && saved?.id === sel && reopened(saved, all);
    if (now) setSel(now);
  }, [sel, byId, all, set]);

  // Ask for the chats' projects with every refresh. The first answer can take a while (transcripts
  // are read once); later ones come from what was saved, so one request at a time is enough.
  function syncProjects() {
    if (projectsBusy.current || !all.length) return;
    projectsBusy.current = true;
    void api
      .chatProjectsGet(all.filter(c => !isLocal(c)).map((c) => ({ id: c.id, session_id: c.session_id, cwd: c.cwd })))
      .then((p) => setProjects((old) => (JSON.stringify(old) === JSON.stringify(p) ? old : p)), () => {})
      .finally(() => (projectsBusy.current = false));
  }
  useEffect(() => {
    syncProjects();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [all]);
  useEffect(() => {
    void api.chatProjectsList().then(setProjectList, () => {});
  }, []);

  /** What a chat shows: its own picture, else its project's, else its folder's. */
  const pictureOf = (c: ChatSession) => {
    const p = projectOf(projects, c);
    return ownThumb(thumbs, c) ?? (p && projectThumb(thumbs, { ...c, cwd: p.path })) ?? projectThumb(thumbs, c);
  };
  /** The folder a "project picture" is for: the chat's project, else the folder it runs in. */
  const pictureFolder = (c: { id: string; session_id: string; cwd: string }) => projectOf(projects, c)?.path ?? c.cwd;

  function setProject(c: ChatSession, name: string | null) {
    if (!inTauri) return toast("Projects are set in the Hangar app.", "bad");
    void api.chatProjectSet(projectKeyOf(c), name).then(syncProjects, (e) => toast(errText(e), "bad"));
  }

  /** Project choices for a chat: let Hangar work it out, none, or one from the Projects tab. */
  function projectItems(c: ChatSession): MenuEntry[] {
    const cur = projectOf(projects, c);
    const manual = !!cur?.manual;
    return [
      { label: "Work it out for me", icon: Sparkles, checked: !manual, hint: !manual ? cur?.name ?? "none found" : undefined, onClick: () => setProject(c, null) },
      { label: "No project", icon: X, onClick: () => setProject(c, "") },
      "-",
      ...menuSections(projectList).map((sec) => ({
        label: sec.title,
        swatch: groupColor(sec.items[0].group),
        items: sec.items.map((p) => ({ label: p.name, checked: cur?.name === p.name, onClick: () => setProject(c, p.name) })),
      })),
    ];
  }

  // How many chats carry each color, for the filter row.
  const colorCounts = useMemo(() => {
    const n: Record<string, number> = {};
    for (const c of all) {
      const col = colorOf(chatColors, c);
      if (col) n[col.id] = (n[col.id] ?? 0) + 1;
    }
    return n;
  }, [all, chatColors]);
  const anyColored = Object.keys(colorCounts).length > 0;
  // The filter never outlives its last chat: no color left to show means show everything again.
  useEffect(() => {
    if (only && !colorCounts[only]) setOnly(null);
  }, [only, colorCounts]);

  const groups = useMemo(() => {
    const colored = only ? all.filter((c) => colorOf(chatColors, c)?.id === only) : all;
    const needle = q.trim().toLowerCase();
    // A starred chat is listed once, on top, whatever it is doing: what needs you first, finished ones
    // last. Looking for a finished chat finds the starred ones under Done too.
    const rank: Record<StageId, number> = { needs: 0, working: 1, idle: 2, done: 3 };
    const starred = colored
      .filter((c) => isStarred(stars, c) && !(needle && !c.running) && (c.running || c.kind === "background" || isLocal(c)))
      .sort((a, b) => rank[stageOf(a)] - rank[stageOf(b)] || b.updated - a.updated);
    const shown = colored.filter((c) => !starred.includes(c));
    const running = shown.filter((c) => c.running);
    const past = shown
      .filter((c) => !c.running && (c.kind === "background" || isLocal(c)))
      .filter((c) => !needle || `${c.name} ${c.cwd} ${c.detail}`.toLowerCase().includes(needle))
      .sort((a, b) => b.updated - a.updated);
    const at = (id: StageId) => running.filter((c) => stageOf(c) === id);
    // Every assistant's chats together, the one that finished last on top.
    const latest = (id: StageId) => at(id).sort((x, y) => y.updated - x.updated);
    return [
      { stage: "starred" as const, items: starred, search: false },
      { stage: "needs" as StageId, items: latest("needs"), search: false },
      { stage: "working" as StageId, items: at("working"), search: false },
      { stage: "idle" as StageId, items: latest("idle"), search: false },
      { stage: "done" as StageId, items: past, search: true },
    ];
  }, [all, q, only, chatColors, stars]);

  /** Lets you pick a picture for this chat, or for every chat in its project folder. */
  function pickPicture(scope: "chat" | "project", c: ChatSession) {
    const folder = pictureFolder(c);
    openPictures({
      scope,
      key: scope === "chat" ? c.session_id || c.id : folder,
      name: scope === "chat" ? c.name || c.id : (projectOf(projects, c)?.name ?? folderName(folder)),
      onDone: () => void api.chatThumbsGet().then(setThumbs, (e) => toast(errText(e), "bad")),
    });
  }

  function clearPicture(scope: "chat" | "project", c: { id: string; session_id: string; cwd: string }) {
    if (!inTauri) return;
    const keys = scope === "chat" ? [c.session_id, c.id].filter((k) => k && thumbs.chats[k]) : [pictureFolder(c)];
    for (const k of keys) void api.chatThumbSet(scope, k, null).then(setThumbs, (e) => toast(errText(e), "bad"));
  }

  /** The picture choices for a chat: its own, and one shared by its whole project folder. */
  function pictureItems(c: ChatSession): MenuEntry[] {
    const own = ownThumb(thumbs, c);
    const folder = pictureFolder(c);
    const proj = projectThumb(thumbs, { ...c, cwd: folder });
    return [
      { label: own ? "Change this chat's picture…" : "Picture for this chat…", icon: ImagePlus, onClick: () => pickPicture("chat", c) },
      !!folder && { label: proj ? "Change the project's picture…" : "Picture for the whole project…", icon: FolderOpen, hint: projectOf(projects, c)?.name ?? folderName(folder), onClick: () => pickPicture("project", c) },
      "-",
      { label: "Take off this chat's picture", icon: X, disabled: !own, onClick: () => clearPicture("chat", c) },
      !!folder && { label: "Take off the project's picture", icon: X, disabled: !proj, onClick: () => clearPicture("project", c) },
    ];
  }

  function setColor(c: { id: string; session_id: string }, color: string | null) {
    // Shown at once, then saved on the PC (where the phone page reads it).
    set({ chatColors: withColor(useStore.getState().chatColors, c, color) });
    if (!inTauri) return Promise.resolve();
    return api
      .chatColorSet(c.id, c.session_id, color)
      .then((saved) => set({ chatColors: saved }))
      .catch((e) => (toast(errText(e), "bad"), void syncColors()));
  }

  function setStar(c: { id: string; session_id: string }, on: boolean) {
    set({ starredChats: withStar(useStore.getState().starredChats, c, on) });
  }

  function setName(c: { id: string; session_id: string }, name: string) {
    const clean = name.replace(/\s+/g, " ").trim().slice(0, 80);
    // Shown at once, then saved on the PC (where the phone page reads it).
    const next = { ...useStore.getState().chatNames };
    delete next[c.id];
    if (c.session_id) delete next[c.session_id];
    if (clean) next[c.session_id || c.id] = clean;
    set({ chatNames: next });
    if (!inTauri) return Promise.resolve();
    return api
      .chatNameSet(c.id, c.session_id, clean)
      .then((saved) => set({ chatNames: saved }))
      .catch((e) => (toast(errText(e), "bad"), void syncColors()));
  }

  /** Opens the chat with its title turned into a box to type the new name in. */
  function startRename(c: ChatSession) {
    setPane(null);
    setNewOpen(false);
    setSel(c.id);
    setRenaming(c.name || "");
  }

  function finishRename(save: boolean) {
    const c = sel ? byId.get(sel) : undefined;
    const typed = renaming;
    setRenaming(null);
    if (!save || !c || typed === null) return;
    const clean = typed.replace(/\s+/g, " ").trim();
    // Unchanged = nothing to do; emptied (or typed back to Claude's own name) = the rename comes off.
    if (clean === c.name) return;
    if (isLocal(c)) {
      if (clean) void changeLocal(c.id, { name: clean }).catch(e => toast(errText(e), "bad"));
      return;
    }
    void setName(c, clean === (c.claude_name ?? "") ? "" : clean);
  }

  /** The color choices for a chat: the seven colors (the current one ticked) and a way back to none. */
  function colorItems(c: ChatSession): MenuEntry[] {
    const mine = colorOf(chatColors, c);
    return [
      ...CHAT_COLORS.map((col) => ({ label: col.name, swatch: col.hex, checked: mine?.id === col.id, onClick: () => setColor(c, col.id) })),
      "-",
      { label: "No color", icon: X, disabled: !mine, onClick: () => setColor(c, null) },
    ];
  }

  /** A chat dragged out of the list onto a pane (or beside the only one). */
  function dropChat(id: string, into: Item | "beside") {
    if (into === "beside") return split.openBeside({ kind: "chat", id });
    if (into === -1) return (select(id), showMode(id, "chat"));
    split.setPane(into, { kind: "chat", id });
  }

  function openTerm(id: string) {
    setLive((prev) => [...prev.filter((x) => x !== id), id].slice(-MAX_LIVE));
  }

  function select(id: string) {
    // Clicking away from the name box already saved it (like Explorer); the box never follows you to another chat.
    if (id !== sel) setRenaming(null);
    setPane(null);
    setNewOpen(false);
    setCrewSel(null);
    setFinding(false);
    setSel(id);
    if (mode[id] === "term") openTerm(id);
  }

  function showMode(id: string, m: "chat" | "term") {
    setMode((prev) => ({ ...prev, [id]: m }));
    const c = byId.get(id);
    if (m === "term" && c && launch(c).args.length) openTerm(id);
  }

  /** Opens a chat at one of its messages. */
  function openAt(c: ChatSession, hit: SearchHit) {
    select(c.id);
    showMode(c.id, "chat");
    setJump({ id: c.id, role: hit.role, at: hit.at });
  }

  function detach(id: string) {
    setLive((prev) => prev.filter((x) => x !== id));
  }

  function moved(oldId: string, r: SentResult) {
    const old = byId.get(oldId);
    moveChat(oldId, { id: r.id, session_id: r.session_id, name: old?.name ?? "", cwd: old?.cwd ?? "", updated: Date.now() });
    const from = { id: oldId, session_id: old?.session_id ?? "" };
    const kept = colorOf(useStore.getState().chatColors, from);
    if (kept) void setColor(from, null).then(() => setColor(r, kept.id));
    set({ starredChats: carryStar(useStore.getState().starredChats, from, r) });
    if (old?.claude_name !== undefined) void setName(from, "").then(() => setName(r, old.name));
    const pic = old && ownThumb(thumbs, old);
    if (pic && inTauri) void api.chatThumbMove([old.session_id, old.id], r.session_id || r.id).then(setThumbs, () => {});
    detach(oldId);
    split.renameChat(oldId, r.id);
    setSel((s) => (s === oldId ? r.id : s));
    void refresh();
  }

  const cur = sel ? byId.get(sel) : undefined;

  // The voice hotkey sends to the chat on screen: the pane you clicked last, else the open one.
  const clicked = pane !== null && visiblePanes(split).some((x) => x === pane) ? split.panes[pane] : undefined;
  const view = onScreen({
    newChat: newOpen && !clicked && !finding,
    open: clicked ? (clicked.kind === "chat" ? byId.get(clicked.id) : undefined) : finding ? undefined : cur,
    friend: clicked ? clicked.kind === "crew" : !!crewSel && !finding,
    isLocal: (c) => isLocal(c as ChatSession),
  });
  const viewKey = JSON.stringify(view);
  useEffect(() => {
    void api.voiceOnScreen(JSON.parse(viewKey)).catch(() => {});
  }, [viewKey]);
  useEffect(() => () => void api.voiceOnScreen({ kind: "elsewhere" }).catch(() => {}), []);
  useEffect(() => setPane(null), [newOpen, crewSel]);
  // A spoken message can carry a chat on as a new session too: follow it, as for a typed one.
  const follow = useRef(moved);
  follow.current = moved;
  useEffect(() => {
    if (!inTauri) return;
    const un = listen<{ from: string; id: string; session_id: string }>("hangar://voice-moved", (e) =>
      follow.current(e.payload.from, { id: e.payload.id, session_id: e.payload.session_id, queued: false }));
    return () => void un.then((f) => f());
  }, []);
  const curMode = cur && !isCodex(cur) ? (mode[cur.id] ?? "chat") : "chat";
  // The room beside the open chat: mine when I share it, or the friend's chat that is open.
  const curShare = cur ? shareOf(cur) : undefined;
  // My own chat linked to a friend's shared chat shows that chat's room and Claudes beside it.
  const curJoined = cur ? joinedLinks.find((j) => j.chat === cur.id || (!!cur.session_id && j.session === cur.session_id)) : undefined;
  const room: PartnerRoom | null = newOpen
    ? null
    : curShare
      ? { share: curShare.id, peer: null, owner: "You" }
      : curJoined
        ? { share: curJoined.share, peer: curJoined.peer, owner: curJoined.owner }
        : !cur && crewSel
          ? { share: crewSel.share, peer: crewSel.peer, owner: crewSel.owner }
          : null;
  const partner = usePartner(room);
  const roomTab = roomOpen && sideTab === "room";
  const claudesTab = roomOpen && sideTab === "claudes" && !!partner.page?.link;
  const roomKey = room ? `${room.peer ?? "me"}/${room.share}` : "";
  const injectHere = inject && inject.to === roomKey ? inject : undefined;
  // Leaving the room drops anything handed over and not used, so coming back doesn't paste it twice.
  useEffect(() => {
    setInject((i) => (i && i.to !== roomKey ? undefined : i));
  }, [roomKey]);
  const sideOpen = roomTab || claudesTab;
  const partnerControls = room && (
    <PartnerControls
      room={room}
      page={partner.page}
      partnerOn={curJoined ? true : crewSel?.partner}
      panelOpen={claudesTab}
      // A chat's own header is full of buttons: there the Claudes control is an icon and its count.
      compact={split.layout !== 1 || !!cur}
      onPanel={() => showSide("claudes")}
      onJoin={() => crewSel && setJoinFor({ room, title: crewSel.title })}
    />
  );
  const roomButton = room && (
    <button
      title={roomTab ? "Hide the room (people only)" : "Show the room: talk with the people in this chat without Claude reading it"}
      aria-pressed={roomTab}
      onClick={() => showSide("room")}
      className={clsx("h-7 px-2 rounded-md flex items-center gap-1.5 text-[12.5px] hover:bg-raise", roomTab ? "text-gold" : "text-dim hover:text-moon")}
    >
      <Users size={13} /> <span className={clsx(split.layout !== 1 && "hidden")}>Room</span>
    </button>
  );
  const curNote = cur && curMode === "term" ? launch(cur).note : undefined;

  function stop(c: ChatSession) {
    set({
      confirm: {
        title: `Stop "${c.name || c.id}"?`,
        body: "The session ends, but its conversation is kept. It stays under Done, and messaging it starts it again.",
        action: "Stop it",
        danger: true,
        onYes: () =>
          void api
            .chatsStop(c.id)
            .then(() => (detach(c.id), toast("Stopped. The conversation is kept.", "ok"), refresh()))
            .catch((e) => toast(errText(e), "bad")),
      },
    });
  }

  function done(c: ChatSession) {
    set({
      confirm: {
        title: `Done with "${c.name || c.id}"?`,
        body: isCodex(c) ? "Hide this Codex conversation from the chat list. Its local history is kept. Stop any active turn first." : `${c.running ? "Hangar stops it, then moves" : "Hangar moves"} its conversation into the chat archive (.claude\\chat-archive in your user folder) and takes it off this list. Nothing is deleted.`,
        action: "Archive it",
        onYes: () =>
          void api
            .chatsDone(c.id, c.session_id, c.cwd, c.name)
            .then((dest) => {
              detach(c.id);
              (forgetChat(c.id), void api.voiceForgetChat(c.id).catch(() => {}));
              setColor(c, null);
              setStar(c, false);
              clearPicture("chat", c);
              if (c.claude_name !== undefined) void setName(c, "");
              setSel(null);
              toast(dest ? "Archived. Nothing was deleted." : "Taken off the list (its files were already gone).", "ok");
              return refresh();
            })
            .catch((e) => toast(errText(e), "bad")),
      },
    });
  }

  /** Done, then keeps only a short note and the usage numbers; every other file goes to the Recycle Bin. */
  function doneWipe(c: ChatSession) {
    set({
      confirm: {
        title: `Done & wipe "${c.name || c.id}"?`,
        body:
          `${c.running ? "Hangar stops it, then Haiku" : "Haiku"} writes a short note of what you asked, what got done, where the results live and what is still open. ` +
          "The note stays under Past chats (and as a file in Hangar's data folder), and the usage panel keeps counting this chat. " +
          "Its conversation and working files go to the Recycle Bin.",
        action: "Done & wipe",
        danger: true,
        onYes: () => {
          toast("Wiping: Haiku is writing the note…", "info");
          void api
            .chatsDoneWipe(c.id, c.session_id, c.cwd, c.name)
            .then((w) => {
              detach(c.id);
              (forgetChat(c.id), void api.voiceForgetChat(c.id).catch(() => {}));
              setColor(c, null);
              setStar(c, false);
              clearPicture("chat", c);
              if (c.claude_name !== undefined) void setName(c, "");
              setSel(null);
              setPastKey((k) => k + 1);
              if (!w.folder) toast("Taken off the list (its files were already gone).", "ok");
              else if (w.left.length) toast(`Note kept, ${gb(w.freed)} to the Recycle Bin, but ${w.left.length} item(s) wouldn't go. They are still in ${w.folder}.`, "bad");
              else toast(`Done. Note kept under Past chats; ${gb(w.freed)} went to the Recycle Bin.`, "ok");
              return refresh();
            })
            .catch((e) => toast(`${errText(e)} The chat is archived; nothing was recycled.`, "bad"));
        },
      },
    });
  }

  /** Ends the session, the programs only it used and its claude.ai link, then wipes it (note kept). */
  function closeFully(c: ChatSession) {
    set({
      closing: {
        id: c.id,
        session_id: c.session_id,
        name: c.name,
        cwd: c.cwd,
        onDone: () => {
          detach(c.id);
          setColor(c, null);
          setStar(c, false);
          if (sel === c.id) setSel(null);
          void refresh();
        },
      },
    });
  }

  const canClose = (c: ChatSession) => !!c.session_id && (c.kind === "background" || c.running);

  function blockCodexClose(c: ChatSession) {
    if (c.status === "busy") return "Wait for the reply to finish or stop it first.";
    if (shareOf(c)) return "End the Crew share before closing this chat.";
    if (outOf(c.id).some(item => item.state !== "sent")) return "Resolve queued or unsent messages first.";
    return "";
  }

  function reviewCodex(c: ChatSession) {
    const problem = blockCodexClose(c);
    if (problem) toast(problem, "bad");
    else setClosingCodex(c);
  }

  const starItem = (c: ChatSession): MenuEntry => {
    const on = isStarred(stars, c);
    return { label: on ? "Take the star off" : "Star (keep on top)", icon: Star, onClick: () => setStar(c, !on) };
  };

  function chatMenu(c: ChatSession): MenuEntry[] {
    if (isLocal(c)) return [
      { label: "Open local chat", icon: MessageSquare, onClick: () => select(c.id) },
      { label: "Open beside (split view)", icon: Columns2, onClick: () => split.openBeside({ kind: "chat", id: c.id }) },
      { label: "Rename…", icon: PencilLine, disabled: c.status === "busy", onClick: () => startRename(c) },
      starItem(c),
      { label: "Color", icon: Palette, items: colorItems(c) },
      c.running && c.status !== "busy" && {label: "Done", icon: Archive, onClick: () => void changeLocal(c.id, {done: true}).then(() => setStar(c, false)).catch(e => toast(errText(e), "bad"))},
    ];
    const bg = c.kind === "background";
    const fail = (e: unknown) => toast(errText(e), "bad");
    return [
      { label: "Open as chat", icon: MessageSquare, onClick: () => (select(c.id), showMode(c.id, "chat")) },
      { label: "Open beside (split view)", icon: Columns2, onClick: () => split.openBeside({ kind: "chat", id: c.id }) },
      launch(c).args.length > 0 && { label: "Open terminal", icon: SquareTerminal, onClick: () => (select(c.id), showMode(c.id, "term")) },
      !isCodex(c) && bg && c.running && { label: "Open in Windows Terminal", icon: ExternalLink, onClick: () => void api.chatsOpenExternal(c.id, c.name).catch(fail) },
      live.includes(c.id) && { label: "Detach terminal", icon: Unplug, onClick: () => detach(c.id) },
      "-",
      { label: "Rename…", icon: PencilLine, onClick: () => startRename(c) },
      c.claude_name !== undefined && { label: "Use original name", hint: c.claude_name || c.id, onClick: () => void setName(c, "") },
      starItem(c),
      { label: "Color", icon: Palette, hint: colorOf(chatColors, c)?.name, items: colorItems(c) },
      shareOf(c)
        ? { label: "Shared with Crew…", icon: Users, hint: shareOf(c)!.members.map((m) => m.name).join(", "), onClick: () => setShareFor(c) }
        : { label: "Share with Crew…", icon: Users, onClick: () => setShareFor(c) },
      { label: "Project", icon: FolderKanban, hint: projectOf(projects, c)?.name, items: projectItems(c) },
      { label: "Picture", icon: ImageIcon, hint: ownThumb(thumbs, c) ? "this chat" : pictureOf(c) ? "project" : undefined, items: pictureItems(c) },
      {
        label: "Copy",
        icon: Copy,
        items: [
          { label: "Name", onClick: () => copyText(c.name || c.id, "Name copied") },
          c.session_id && { label: "Session id", hint: c.session_id.slice(0, 8), onClick: () => copyText(c.session_id, "Session id copied") },
          !isCodex(c) && c.session_id && { label: "Resume command", onClick: () => copyText(`claude --resume ${c.session_id}`, "Resume command copied") },
          c.cwd && { label: "Folder path", onClick: () => copyText(c.cwd, "Folder copied") },
        ],
      },
      c.cwd && { label: "Show folder", icon: FolderOpen, onClick: () => void api.openFolder(c.cwd).catch(fail) },
      !isCodex(c) && c.session_id && {
        label: "Show conversation file",
        icon: FileText,
        onClick: () =>
          void api
            .sessionPath(c.session_id, c.cwd)
            .then((p) => (p ? api.revealPath(p) : toast("Couldn't find this conversation's file.", "bad")))
            .catch(fail),
      },
      c.cwd && inTauri && { label: "Open folder in VS Code", icon: Code2, onClick: () => void invoke("vscode_open", { cwd: c.cwd }).catch(fail) },
      "-",
      bg && c.running && { label: "Stop (keep the conversation)", icon: Square, onClick: () => stop(c) },
      bg && { label: "Done: archive it", icon: Archive, onClick: () => done(c) },
      isCodex(c) && { label: "Close & wipe…", hint: "review note and builds", icon: Power, onClick: () => reviewCodex(c) },
      !isCodex(c) && bg && { label: "Done & wipe…", icon: Eraser, onClick: () => doneWipe(c) },
      !isCodex(c) && canClose(c) && { label: "Close & wipe…", hint: "ends everything it started", icon: Power, danger: true, onClick: () => closeFully(c) },
    ];
  }

  return (
    <div className="h-full flex min-h-0">
      <div className="w-[340px] shrink-0 border-r border-line flex flex-col min-h-0">
        <header className="px-5 pt-8 pb-3 space-y-3">
          <div className="flex items-end gap-2">
            <h1 className="flex-1 text-[30px] leading-none font-semibold tracking-[-0.02em]" style={{ fontVariationSettings: '"wdth" 90' }}>
              Chats
            </h1>
            <LayoutButton layout={split.layout} onPick={split.setLayout} />
            <button
              title="Board: every chat as a picture card"
              aria-pressed={!sel && !newOpen && !crewSel}
              onClick={() => (setFinding(false), setSel(null), setPane(null), setCrewSel(null), setNewOpen(false), setRenaming(null))}
              className={clsx("w-8 h-8 grid place-items-center rounded-lg hover:bg-raise", !sel && !newOpen && !crewSel ? "text-gold bg-raise" : "text-dim hover:text-moon")}
            >
              <LayoutGrid size={15} />
            </button>
            <button title="Look again" onClick={() => void refresh()} className="w-8 h-8 grid place-items-center rounded-lg text-dim hover:text-moon hover:bg-raise">
              <RefreshCw size={15} />
            </button>
          </div>
          <button
            onClick={() => (setFinding(false), setNewOpen(true), setSel(null), setCrewSel(null), setRenaming(null))}
            className={clsx("w-full h-9 rounded-lg flex items-center justify-center gap-2 font-medium text-[13.5px]", newOpen ? "bg-gold text-night" : "bg-raise text-moon hover:text-gold")}
          >
            <Plus size={15} /> New chat
          </button>
          <ChatSearchButton query={find} active={over === "search"} onOpen={() => setFinding(true)} />
          <DuetBoardButton active={over === "duet"} onOpen={() => setOver("duet")} />
          <DotInbox />
          <PhoneAccess />
          <p className="text-dim text-[13px] num">{list ? `${all.filter((c) => c.running).length} running · ${all.filter((c) => !c.running && (c.kind === "background" || isLocal(c))).length} done` : "Looking for chats…"}</p>
          {anyColored && (
            // One click shows only that color's chats, running and past; click it again for all.
            <div className="flex items-center gap-1 -mx-1">
              {CHAT_COLORS.map((col) => {
                const n = colorCounts[col.id] ?? 0;
                return (
                  <button
                    key={col.id}
                    disabled={!n}
                    aria-pressed={only === col.id}
                    title={n ? (only === col.id ? "Show all chats" : `Show only ${col.name.toLowerCase()} chats (${n})`) : `No ${col.name.toLowerCase()} chats`}
                    onClick={() => setOnly(only === col.id ? null : col.id)}
                    className={clsx("h-6 px-1.5 rounded-md flex items-center gap-1 text-[11.5px] num", only === col.id ? "bg-raise text-moon" : "text-dim hover:bg-raise/60", !n && "opacity-30")}
                  >
                    <span className="w-2.5 h-2.5 rounded-full" style={{ background: col.hex, boxShadow: only === col.id ? `0 0 0 2px var(--color-raise), 0 0 0 3.5px ${col.hex}` : undefined }} />
                    {n > 0 && n}
                  </button>
                );
              })}
              {only && (
                <button onClick={() => setOnly(null)} className="ml-auto h-6 px-1.5 rounded-md text-[11.5px] text-dim hover:text-moon hover:bg-raise">
                  Show all
                </button>
              )}
            </div>
          )}
        </header>
        <div className="flex-1 overflow-y-auto pb-3">
          {sharedChats.length > 0 && (
            <section className="mb-1.5">
              <div className="px-5 py-1.5 text-[12px] text-faint flex items-center gap-1.5">
                <Users size={12} /> Shared with you
              </div>
              {sharedChats.map((s) => (
                <SharedRow
                  key={`${s.peer}/${s.share}`}
                  s={s}
                  active={crewSel?.peer === s.peer && crewSel.share === s.share}
                  onClick={() => (setFinding(false), setSel(null), setNewOpen(false), setRenaming(null), setCrewSel(s))}
                />
              ))}
            </section>
          )}
          {groups.map((g) =>
            g.items.length || g.search ? (
              <section key={g.stage} className="mb-1.5">
                <StageHead stage={g.stage} count={g.items.length} open={!folded[g.stage]} onToggle={() => fold(g.stage)} sticky />
                {!folded[g.stage] && (
                  <>
                    {g.search && (
                      <label className="mx-3 mb-1.5 flex items-center gap-2 h-8 px-2.5 rounded-lg bg-night border border-line text-[13px]">
                        <Search size={13} className="text-faint shrink-0" />
                        <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a finished chat" className="flex-1 min-w-0 bg-transparent focus:outline-none" />
                      </label>
                    )}
                    {g.items.map((c) => (
                      <Row key={c.id} c={c} stage={stageOf(c)} starred={g.stage === "starred"} thumb={pictureOf(c)} project={projectOf(projects, c)} active={sel === c.id} open={live.includes(c.id)} color={colorOf(chatColors, c)} onClick={() => select(c.id)} menu={() => chatMenu(c)} />
                    ))}
                    {g.search && !g.items.length && <p className="px-4 py-1 text-[12.5px] text-faint">{q ? "No match." : "Finished chats show up here."}</p>}
                  </>
                )}
              </section>
            ) : null,
          )}
          <PastChats q={q} reloadKey={pastKey} />
          <CodexAppChats reading={over && typeof over === "object" ? over.chat.key : undefined} onRead={(chat) => setOver({ chat, n: chat.total - 1, back: null })} />
          {conversations.length > 0 && (
            <section className="mt-3">
              <div className="px-5 py-1.5 text-[12px] text-faint">Assistant chats</div>
              {conversations.slice(0, 8).map((cv) => (
                <button
                  key={cv.id}
                  onClick={() => set({ dockOpen: true, activeConv: cv.id, endpoint: cv.endpoint })}
                  onContextMenu={(e) =>
                    openMenu(e, [
                      { label: "Open in the assistant", icon: MessageSquare, onClick: () => set({ dockOpen: true, activeConv: cv.id, endpoint: cv.endpoint }) },
                      { label: "Copy title", icon: Copy, onClick: () => copyText(cv.title, "Title copied") },
                      "-",
                      {
                        label: "Delete chat",
                        icon: Trash2,
                        danger: true,
                        onClick: () =>
                          set({ confirm: { title: `Delete "${cv.title}"?`, body: "Takes this assistant chat out of Hangar. It only lived inside Hangar, so it can't be brought back.", action: "Delete it", danger: true, onYes: () => deleteConv(cv.id) } }),
                      },
                    ])
                  }
                  className="w-full text-left px-5 py-1.5 hover:bg-raise/50"
                >
                  <span className="block truncate text-[13px]">{cv.title}</span>
                  <span className="block truncate text-[11.5px] text-faint">{cv.model}</span>
                </button>
              ))}
            </section>
          )}
        </div>
      </div>

      <SplitGrid
        split={split}
        onDropChat={dropChat}
        side={(i) => (
          <div className="contents" onPointerDownCapture={() => setPane(i)} onFocusCapture={() => setPane(i)}>
          <SidePane
            item={i}
            spec={split.panes[i]}
            chats={all}
            onPick={(s) => split.setPane(i, s)}
            onFocus={(c) => (select(c.id), showMode(c.id, "chat"))}
            renderChat={(c) => isLocal(c) ? <LocalPane key={c.id} id={c.id} voice={sel === c.id ? LocalVoice : undefined}/> : (
              <ChatPane shared={!!shareOf(c) || joinedLinks.some(j => j.chat === c.id || (!!c.session_id && j.session === c.session_id))} key={c.id} c={c} voiceAllowed={sel === c.id && !shareOf(c) && !joinedLinks.some(j => j.chat === c.id || (!!j.session && j.session === c.session_id))} onMoved={(r) => moved(c.id, r)} onTerminal={() => (select(c.id), showMode(c.id, "term"))} onFresh={sharesKnown ? (prompt) => openFresh(c, prompt) : undefined} />
            )}
            renderNotes={() => <NotesView embedded />}
            className="flex-1"
          />
          </div>
        )}
        main={
      <>
        {cur && !newOpen && !finding && (
          <div className="flex items-center gap-2 px-4 h-11 border-b border-line shrink-0">
            <PaneGrip item={-1} label={cur.name || cur.id} />
            <span className={clsx("w-2 h-2 rounded-full", light(cur))} />
            {renaming !== null ? (
              <input
                autoFocus
                value={renaming}
                maxLength={80}
                onFocus={(e) => e.target.select()}
                onChange={(e) => setRenaming(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") finishRename(true);
                  else if (e.key === "Escape") finishRename(false);
                }}
                onBlur={() => finishRename(true)}
                placeholder={cur.claude_name || "Chat name"}
                aria-label="Chat name"
                className="w-72 max-w-full h-7 px-2 rounded-md bg-night border border-gold focus:outline-none font-medium"
              />
            ) : (
              <span
                title="Double-click to rename"
                onDoubleClick={() => (!isLocal(cur) || cur.status !== "busy") && startRename(cur)}
                className="font-medium truncate"
                style={{ color: colorOf(chatColors, cur)?.hex }}
              >
                {cur.name || cur.id}
              </span>
            )}
            {isCodex(cur) && <span className="text-xs text-gold shrink-0">Codex {profileForChat(cur.id)}</span>}
            <span className={clsx("text-[12px] text-faint font-mono truncate", split.layout !== 1 && "hidden")}>{cur.cwd}</span>
            <span className="flex-1" />
            <button
              title={isStarred(stars, cur) ? "Starred: kept on top. Click to take the star off." : "Star this chat: keep it on top"}
              aria-label="Star"
              aria-pressed={isStarred(stars, cur)}
              onClick={() => setStar(cur, !isStarred(stars, cur))}
              className={clsx("w-7 h-7 shrink-0 grid place-items-center rounded-md hover:bg-raise", isStarred(stars, cur) ? "text-gold" : "text-dim hover:text-moon")}
            >
              <Star size={14} fill={isStarred(stars, cur) ? "currentColor" : "none"} />
            </button>
            {isLocal(cur) ? <LocalHeader id={cur.id}/> : <>
            {partnerControls}
            {roomButton}
            <button
              title={colorOf(chatColors, cur) ? `Color: ${colorOf(chatColors, cur)!.name}. Click to change it.` : "Give this chat a color"}
              onClick={(e) => openMenu(e, colorItems(cur))}
              className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise"
            >
              <Palette size={14} style={{ color: colorOf(chatColors, cur)?.hex }} />
            </button>
            <div className="flex rounded-lg bg-night border border-line p-0.5 text-[12.5px]">
              {(["chat", "term"] as const).filter(m => m === "chat" || !isCodex(cur)).map((m) => (
                <button
                  key={m}
                  title={m === "chat" ? "Chat" : "Terminal"}
                  onClick={() => showMode(cur.id, m)}
                  className={clsx("h-6 px-2 rounded-md flex items-center gap-1.5", curMode === m ? "bg-raise text-moon" : "text-dim hover:text-moon")}
                >
                  {m === "chat" ? <MessageSquare size={12} /> : <SquareTerminal size={12} />}
                  <span className={clsx(split.layout !== 1 && "hidden")}>{m === "chat" ? "Chat" : "Terminal"}</span>
                </button>
              ))}
            </div>
            {live.includes(cur.id) && (
              <button title="Detach the terminal (the session keeps running)" onClick={() => detach(cur.id)} className="h-7 px-2 rounded-md text-dim hover:text-moon hover:bg-raise flex items-center gap-1.5 text-[12.5px]">
                <Unplug size={13} /> <span className={clsx(split.layout !== 1 && "hidden")}>Detach</span>
              </button>
            )}
            {!isCodex(cur) && cur.kind === "background" && cur.running && (
              <button title="Open in Windows Terminal" onClick={() => void api.chatsOpenExternal(cur.id, cur.name).catch((e) => toast(errText(e), "bad"))} className="h-7 px-2 rounded-md text-dim hover:text-moon hover:bg-raise flex items-center gap-1.5 text-[12.5px]">
                <ExternalLink size={13} /> <span className={clsx(split.layout !== 1 && "hidden")}>Window</span>
              </button>
            )}
            {cur.kind === "background" && cur.running && (
              <button title="Stop the session (conversation kept)" onClick={() => stop(cur)} className="h-7 px-2 rounded-md text-dim hover:text-bad hover:bg-raise flex items-center gap-1.5 text-[12.5px]">
                <Square size={12} /> <span className={clsx(split.layout !== 1 && "hidden")}>Stop</span>
              </button>
            )}
            {cur.kind === "background" && (
              <button
                title="Finished with it: archive the conversation and take it off the list (nothing is deleted)"
                onClick={() => done(cur)}
                className="h-7 px-2 rounded-md text-dim hover:text-moon hover:bg-raise flex items-center gap-1.5 text-[12.5px]"
              >
                <Archive size={13} /> <span className={clsx(split.layout !== 1 && "hidden")}>Done</span>
              </button>
            )}
            {!isCodex(cur) && cur.kind === "background" && (
              <button
                title="Done & wipe: keep a short note and the usage numbers, send the chat's files to the Recycle Bin"
                onClick={() => doneWipe(cur)}
                className="h-7 px-2 rounded-md text-dim hover:text-moon hover:bg-raise flex items-center gap-1.5 text-[12.5px]"
              >
                <Eraser size={13} /> <span className={clsx(split.layout !== 1 && "hidden")}>Wipe</span>
              </button>
            )}
            {isCodex(cur) && (
              <button title="Close & wipe: review note and disposable builds" onClick={() => reviewCodex(cur)}
                className="h-7 px-2 rounded-md text-dim hover:text-moon hover:bg-raise flex items-center gap-1.5">
                <Power size={14} />
              </button>
            )}
            {!isCodex(cur) && canClose(cur) && (
              <button
                title="Close & wipe: end the chat and the programs only it was using, keep a short note, send its files to the Recycle Bin"
                onClick={() => closeFully(cur)}
                className="h-7 px-2 rounded-md text-dim hover:text-bad hover:bg-raise flex items-center gap-1.5 text-[12.5px]"
              >
                <Power size={13} /> <span className={clsx(split.layout !== 1 && "hidden")}>Close</span>
              </button>
            )}
            </>}
          </div>
        )}
        <div className="flex-1 min-h-0 flex">
        <div className="relative flex-1 min-h-0 min-w-0" onPointerDownCapture={() => setPane(null)} onFocusCapture={() => setPane(null)}>
          <DotMailDialog
            openLocal={(id) => void refresh().then(() => select(id))}
            local={(text, done) => <NewChat review={text} onDone={done} />}
          />
          {live.map((id) => {
            const c = byId.get(id);
            return c && !isCodex(c) ? <TermPane key={id} c={c} visible={!newOpen && sel === id && (mode[id] ?? "chat") === "term"} onExit={() => detach(id)} /> : null;
          })}
          {newOpen && <NewChat onDone={(id, share) => (void refresh().then(() => select(id)), share && void shareNew(id, share))} />}
          {!newOpen && cur && curMode === "chat" && (isLocal(cur) ? <LocalPane key={cur.id} id={cur.id} voice={LocalVoice}/> :
            <ChatPane shared={!!curShare || !!curJoined} key={cur.id} c={cur} voiceAllowed={sel === cur.id && !shareOf(cur) && !joinedLinks.some(j => j.chat === cur.id || (!!j.session && j.session === cur.session_id))} onMoved={(r) => moved(cur.id, r)} onTerminal={() => showMode(cur.id, "term")} onFresh={sharesKnown ? (prompt) => openFresh(cur, prompt) : undefined} inject={injectHere} jump={jump?.id === cur.id ? jump : undefined} onJumped={() => setJump(null)} />
          )}
          {!newOpen && cur && curNote && <p className="p-6 text-dim text-[13.5px] max-w-lg">{curNote}</p>}
          {!newOpen && !cur && crewSel && (
            <div className="absolute inset-0 flex flex-col min-h-0">
              <div className="flex items-center gap-2 px-4 h-11 border-b border-line shrink-0">
                <Users size={15} className="text-gold" />
                <span className="font-medium truncate">{crewSel.title}</span>
                <span className="text-[12px] text-faint truncate">{crewSel.owner}'s chat, shared through Crew</span>
                <span className="flex-1" />
                {partnerControls}
                {roomButton}
              </div>
              <CrewChatBody key={`${crewSel.peer}/${crewSel.share}`} peer={crewSel.peer} share={{ id: crewSel.share }} owner={crewSel.owner} inject={injectHere} />
            </div>
          )}
          {!newOpen && !cur && !crewSel && (
            <ChatBoard
              groups={groups.map((g) => ({ stage: g.stage, items: g.items }))}
              projects={projects}
              thumbOf={pictureOf}
              colorOf={(c) => colorOf(chatColors, c)}
              onOpen={(c) => select(c.id)}
              onMenu={(e, c) => openMenu(e, chatMenu(c))}
              onPicture={(c) => pickPicture("chat", c)}
            />
          )}
          {over === "search" && <ChatSearch query={find} onQuery={setFind} chats={all} onClose={() => setFinding(false)} onOpen={openAt} />}
          {over === "duet" && (
            <DuetBoard
              onClose={() => setFinding(false)}
              onOpen={(chat, hit) => {
                const here = listedChat(chat, all);
                if (here) openAt(here, hit);
                else setOver({ chat, n: hit.n, back: "duet" });
              }}
            />
          )}
          {over && typeof over === "object" && <ChatReader chat={over.chat} n={over.n} back={over.back ? "Duet cards" : "Close"} onClose={() => setOver(over.back)} />}
        </div>
        {room && sideOpen && (
          <div className="w-[340px] shrink-0 border-l border-line min-h-0">
            {claudesTab ? (
              <PartnerPanel
                key={roomKey}
                room={room}
                page={partner.page}
                err={partner.err}
                onToClaude={curShare ? (text) => setInject({ text, n: Date.now(), to: roomKey }) : undefined}
                onClose={() => showRoom(false)}
              />
            ) : (
              <CrewRoom
                key={roomKey}
                share={room.share}
                peer={room.peer}
                owner={room.owner}
                onToClaude={(text) => setInject({ text, n: Date.now(), to: roomKey })}
                onClose={() => showRoom(false)}
              />
            )}
          </div>
        )}
        </div>
      </>
        }
      />
      {joinFor && (
        <PartnerJoinDialog
          room={joinFor.room}
          title={joinFor.title}
          onClose={() => setJoinFor(null)}
          onJoined={(chat) => {
            setJoinFor(null);
            void reloadLinks()
              .then(() => refresh())
              .then(() => (select(chat), showSide("claudes", true)));
          }}
        />
      )}
      {closingCodex && <CodexClose key={closingCodex.id} chat={closingCodex}
        lastReply={async () => {
          const conversation = await api.sessionRead(closingCodex.session_id, closingCodex.cwd);
          return [...conversation.messages].reverse().find(m => !m.origin && m.role === "assistant")?.text ?? "";
        }}
        check={() => blockCodexClose(closingCodex)}
       cancel={() => setClosingCodex(null)}
       finished={(message) => {
         const c = closingCodex;
         setClosingCodex(null);
         setColor(c, null);
         setStar(c, false);
         detach(c.id);
         (forgetChat(c.id), void api.voiceForgetChat(c.id).catch(() => {}));
         if (sel === c.id) setSel(null);
         setPastKey(k => k + 1);
         toast(message, "ok");
         void refresh();
       }} />}
      {shareFor && <ShareChatDialog chat={shareFor} existing={shareOf(shareFor)} onClose={(changed) => (changed ? void reloadShares().then(() => setShareFor(null)) : setShareFor(null))} />}
    </div>
  );
}
