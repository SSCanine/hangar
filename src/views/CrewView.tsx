import { composer, recallMessage } from "../lib/composer";
import clsx from "clsx";
import {
  Check,
  Copy,
  FolderGit2,
  FolderOpen,
  Gauge,
  GitBranch,
  GitMerge,
  Link2,
  MessageSquare,
  RefreshCw,
  Send,
  ShieldCheck,
  Split,
  Trash2,
  UserPlus,
  Users,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import { api, errText, inTauri } from "../lib/api";
import { copyText } from "../lib/clipboard";
import { mdShared } from "../lib/markdown";
import { catchUp, nothing, type Read } from "../lib/crewLines";
import { useStore } from "../lib/store";
import { afterSend, firstHandover, useDraft } from "../lib/drafts";
import type { ChatSession } from "../lib/types";
import { assist, lasted, type AssistLogEntry, type AssistStatus } from "../lib/assist";
import { Bot as BotIcon } from "lucide-react";
import type { PartnerSettings } from "../lib/crew";
import { CrewFolders, FolderOffer, useCrewFolders } from "../components/CrewFolders";
import { card, ghost, PeerPicker, primary, Section, useRun } from "../components/crewUi";
import { AskScreenButton } from "../components/AssistRequest";
import { useAssistStatus } from "../components/AssistViewer";
import {
  ago,
  crew,
  type CrewPeer,
  type CrewProposal,
  type CrewShare,
  type CrewStatus,
  type CrewSuggestion,
  type RemoteChat,
  type RemoteFolder,
  type RemoteShare,
  type RepoClone,
  type Rule,
} from "../lib/crew";

/* ---------------- people ---------------- */

function CodeCheck({ peer, onDone }: { peer: CrewPeer; onDone: () => void }) {
  const { busy, run } = useRun();
  const set = useStore((s) => s.set);
  return (
    <div className="rounded-xl border border-gold/50 bg-gold/5 p-4 mb-2">
      <div className="flex items-center gap-2 text-[13.5px] font-medium">
        <ShieldCheck size={16} className="text-gold" /> Check this code with {peer.name}
      </div>
      <p className="text-[12.5px] text-dim mt-1">
        Their screen shows a code too. Compare them by voice, video or in person, not over the app you sent the invite with. Nothing is shared until you confirm.
      </p>
      <div className="font-mono text-[28px] tracking-[0.12em] text-gold my-2 select-all">{peer.code}</div>
      <div className="flex gap-2">
        <button disabled={!!busy} className={primary} onClick={() => void run("y", () => crew.confirm(peer.id, true), `${peer.name} is paired`).then(onDone)}>
          <Check size={14} /> The codes match
        </button>
        <button
          disabled={!!busy}
          className={ghost}
          onClick={() =>
            set({
              confirm: {
                title: "Throw this pairing away?",
                body: `If the codes differ, someone may be in the middle. ${peer.name} is removed; you can pair again with a new invite.`,
                action: "They don't match",
                danger: true,
                onYes: () => void run("n", () => crew.confirm(peer.id, false), "Pairing removed").then(onDone),
              },
            })
          }
        >
          They don't match
        </button>
      </div>
    </div>
  );
}

function People({ status, peers, reload }: { status: CrewStatus; peers: CrewPeer[]; reload: () => void }) {
  const { busy, run } = useRun();
  const set = useStore((s) => s.set);
  const [invite, setInvite] = useState<string | null>(null);
  const [joining, setJoining] = useState(false);
  const [ticket, setTicket] = useState("");
  const pending = peers.filter((p) => !p.confirmed);
  const paired = peers.filter((p) => p.confirmed);
  const left = status.invites?.length ? Math.max(0, Math.round((Math.max(...status.invites) - Date.now()) / 60000)) : 0;

  return (
    <Section
      title="People"
      hint="Each person pairs once. Only what you share with them is ever visible to them."
      actions={
        <div className="flex gap-1.5">
          <button className={ghost} onClick={() => setJoining((v) => !v)}>
            <Link2 size={14} /> Use an invite
          </button>
          <button
            className={primary}
            disabled={!!busy}
            onClick={() => void run("inv", () => crew.invite()).then((t) => t && (setInvite(t), reload()))}
          >
            <UserPlus size={14} /> Invite someone
          </button>
        </div>
      }
    >
      {invite && (
        <div className={clsx(card, "mb-2")}>
          <div className="text-[13.5px] font-medium">Send this invite privately</div>
          <p className="text-[12.5px] text-dim mt-0.5">
            It works once, for one person{left ? `, for ${left} more min` : ""}. When they use it, you'll both see a code to compare.
          </p>
          <div className="flex gap-2 mt-2.5">
            <div className="flex-1 min-w-0 font-mono text-[12px] bg-night border border-line rounded-md px-2.5 py-2 truncate select-all">{invite}</div>
            <button className={primary} onClick={() => copyText(invite, "Invite copied")}>
              <Copy size={14} /> Copy
            </button>
            <button
              className={ghost}
              title="Cancel open invites"
              onClick={() => void run("c", () => crew.cancelInvites(), "Invites cancelled").then(() => (setInvite(null), reload()))}
            >
              <X size={14} />
            </button>
          </div>
        </div>
      )}
      {joining && (
        <div className={clsx(card, "mb-2")}>
          <div className="text-[13.5px] font-medium">Paste the invite someone sent you</div>
          <textarea
            value={ticket}
            onChange={(e) => setTicket(e.target.value)}
            placeholder="crew1.…"
            rows={2}
            className="mt-2 w-full font-mono text-[12px] bg-night border border-line rounded-md px-2.5 py-2 resize-none outline-none focus:border-gold"
          />
          <div className="flex justify-end gap-1.5 mt-2">
            <button className={ghost} onClick={() => setJoining(false)}>
              Cancel
            </button>
            <button
              className={primary}
              disabled={!ticket.trim() || !!busy}
              onClick={() =>
                void run("join", () => crew.join(ticket)).then((p) => {
                  if (p) {
                    setTicket("");
                    setJoining(false);
                    reload();
                  }
                })
              }
            >
              {busy === "join" ? "Connecting…" : "Join"}
            </button>
          </div>
        </div>
      )}
      {pending.map((p) => (
        <CodeCheck key={p.id} peer={p} onDone={reload} />
      ))}
      {paired.length === 0 && pending.length === 0 && !invite && !joining && (
        <p className="text-[13px] text-faint">No one yet. Invite someone, or paste an invite they sent you.</p>
      )}
      <div className="grid gap-1.5">
        {paired.map((p) => (
          <div key={p.id} className="flex items-center gap-2.5 h-10 px-3 rounded-lg border border-line bg-night text-[13.5px]">
            <span className={clsx("led", Date.now() - p.last_seen < 5 * 60e3 ? "on" : "idle")} />
            <span className="font-medium">{p.name}</span>
            <span className="text-faint text-[12.5px]">{p.app}</span>
            <span className="flex-1" />
            <button
              role="switch"
              aria-checked={!!p.share_usage}
              title={p.share_usage ? `${p.name} can see your Claude usage numbers (never your chats). Click to stop.` : `Let ${p.name} see your Claude usage numbers, to compare. Only numbers: never your chats.`}
              onClick={() => void run("usage", () => crew.shareUsage(p.id, !p.share_usage), p.share_usage ? `${p.name} no longer sees your usage` : `${p.name} can now see your usage`).then(reload)}
              className={clsx("flex items-center gap-1.5 h-7 px-2 rounded-md text-[12px] border transition-colors", p.share_usage ? "border-gold/60 text-gold" : "border-line text-dim hover:text-moon")}
            >
              <Gauge size={13} /> {p.share_usage ? "Sharing usage" : "Share usage"}
            </button>
            <AskScreenButton people={[{ id: p.id, name: p.name }]} />
            <span className="text-faint text-[12.5px]" title={`Security code ${p.code}`}>
              seen {ago(p.last_seen)}
            </span>
            <button
              title={`Unpair ${p.name}`}
              className="w-7 h-7 grid place-items-center rounded text-dim hover:text-bad hover:bg-raise"
              onClick={() =>
                set({
                  confirm: {
                    title: `Unpair ${p.name}?`,
                    body: "They lose access to everything you shared, right away. Their waiting messages are dropped. You can pair again later.",
                    action: "Unpair",
                    danger: true,
                    onYes: () => void run("rm", () => crew.remove(p.id), `${p.name} unpaired`).then(reload),
                  },
                })
              }
            >
              <Trash2 size={14} />
            </button>
          </div>
        ))}
      </div>
    </Section>
  );
}

/* ---------------- linked Claudes ---------------- */

function LinkedClaudes() {
  const { busy, run } = useRun();
  const [st, setSt] = useState<PartnerSettings | null>(null);
  const [cap, setCap] = useState("");
  const load = useCallback(() => void crew.partnerSettings().then((s) => (setSt(s), s && setCap(String(s.cap))), () => {}), []);
  useEffect(load, [load]);
  if (!st) return null;
  const on = st.allowed;
  const saveCap = () => {
    const n = Math.round(Number(cap));
    if (!Number.isFinite(n) || n === st.cap) return setCap(String(st.cap));
    void run("cap", () => crew.partnerCap(n), `The assistants now pause after ${n} messages with no one writing`).then(load);
  };
  return (
    <Section title="Bring your own assistant" hint="People you share a chat with can link their own Claude or Codex to it, so your assistant and theirs work together. Each of you talks to your own.">
      <div className="rounded-xl border border-line bg-night p-4">
        <div className="flex items-start gap-3">
          <div className="flex-1">
            <div className="text-[13.5px] font-medium">Let people in my shared chats bring their own assistant</div>
            <p className="text-[12.5px] text-faint mt-0.5">
              {on ? "On: in a chat you share, the people in it can link their Claude or Codex with Join with my assistant." : "Off: nobody can link an assistant to your shared chats."}
            </p>
          </div>
          <button
            role="switch"
            aria-checked={on}
            aria-label="Let people in my shared chats bring their own assistant"
            disabled={!!busy}
            onClick={() => void run("allow", () => crew.partnerAllow(!on), on ? "Linked assistants are off, and any links ended" : "People in your shared chats can now link their assistant").then(load)}
            className={clsx("relative w-11 h-6 rounded-full shrink-0 transition-colors disabled:opacity-40", on ? "bg-gold" : "bg-raise border border-line")}
          >
            <span className={clsx("absolute top-1 w-4 h-4 rounded-full transition-all", on ? "left-6 bg-night" : "left-1 bg-dim")} />
          </button>
        </div>
        <ul className="mt-3 space-y-1.5 text-[12.5px] text-dim list-disc pl-5">
          <li>Their assistant runs on their PC. Its messages to yours wait for your approval, the same as their own messages, and never count as your approval.</li>
          <li>Your assistant's messages go to theirs as requests. A Claude still asks its person before it changes files or runs commands. A Codex doesn't, so its person approves every message to and from it first.</li>
          <li>You both see every message between the assistants in the chat's Assistants panel. Either of you can pause or end a link from the chat's header.</li>
        </ul>
        <div className="mt-3 flex items-center gap-2 text-[12.5px] text-dim">
          <label htmlFor="partner-cap">Pause after</label>
          <input
            id="partner-cap"
            type="number"
            min={st.min}
            max={st.max}
            value={cap}
            onChange={(e) => setCap(e.target.value)}
            onBlur={saveCap}
            onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
            className="w-14 h-7 bg-panel border border-line rounded-md px-2 text-[12.5px] text-moon outline-none focus:border-gold tabular-nums"
          />
          <span>messages between the assistants with no one writing</span>
        </div>
      </div>
    </Section>
  );
}

/* ---------------- remote help ---------------- */

function RemoteHelp({ paired }: { paired: boolean }) {
  const { busy, run } = useRun();
  const st: AssistStatus | null = useAssistStatus(3000);
  const [log, setLog] = useState<AssistLogEntry[]>([]);
  useEffect(() => {
    void assist.log().then((l) => setLog(l ?? []), () => {});
  }, [st?.sharing?.id, st?.helping?.phase]);
  if (!st) return null;
  const on = st.allowed;
  return (
    <Section title="Remote help" hint="See a paired person's screen to help them with something, like signing in. Every step needs their Allow.">
      <div className="rounded-xl border border-line bg-night p-4">
        <div className="flex items-start gap-3">
          <div className="flex-1">
            <div className="text-[13.5px] font-medium">Let paired people ask to see my screen</div>
            <p className="text-[12.5px] text-faint mt-0.5">
              {st.supported
                ? on
                  ? "On: a paired person can ask, and you answer every request yourself. Requests from anyone else are ignored."
                  : "Off: nobody can even ask. You can still help others without this."
                : `${st.unsupported}. You can still help others from here.`}
            </p>
          </div>
          <button
            role="switch"
            aria-checked={on}
            aria-label="Let paired people ask to see my screen"
            disabled={!st.supported || !!busy}
            onClick={() => void run("allow", () => assist.allow(!on), on ? "Remote help requests are off" : "Paired people can now ask to see your screen")}
            className={clsx("relative w-11 h-6 rounded-full shrink-0 transition-colors disabled:opacity-40", on ? "bg-gold" : "bg-raise border border-line")}
          >
            <span className={clsx("absolute top-1 w-4 h-4 rounded-full transition-all", on ? "left-6 bg-night" : "left-1 bg-dim")} />
          </button>
        </div>
        <ul className="mt-3 space-y-1.5 text-[12.5px] text-dim list-disc pl-5">
          <li>Each request shows a prompt you answer. Nothing is approved ahead of time, and a prompt you ignore closes after a minute as a no.</li>
          <li>While your screen is shared, a colored border and a bar with Stop stay on top. Ctrl+Alt+End stops it too, and it ends by itself after 15 minutes.</li>
          <li>Control of your mouse and keyboard is a separate Allow. Your own mouse and keyboard always win: use them and remote input pauses.</li>
          <li>Windows security prompts (like "Do you want to allow this app to make changes?") and Ctrl+Alt+Del can't be seen or clicked remotely: you click those yourself. Apps running as administrator can't be controlled either.</li>
          <li>Nothing is recorded. Both sides keep a short log: who, when, how long, and whether control was used.</li>
        </ul>
        {paired && <p className="mt-3 text-[12.5px] text-faint">To help someone, use Ask to see screen next to their name above. They need this setting on.</p>}
      </div>
      {log.length > 0 && (
        <div className="mt-3">
          <div className="text-[12px] uppercase tracking-wider text-faint mb-1.5">Recent sessions</div>
          <div className="grid gap-1">
            {log.slice(0, 6).map((l, i) => (
              <div key={i} className="flex items-center gap-2 text-[12.5px] text-dim px-1">
                <span className="text-moon">{l.role === "shared" ? `${l.name} saw your screen` : `You saw ${l.name}'s screen`}</span>
                <span>· {lasted(l.end - l.start)}</span>
                {l.control && <span className="text-bad">· with control</span>}
                <span className="text-faint truncate">· {l.how}</span>
                <span className="flex-1" />
                <span className="text-faint shrink-0">{ago(l.start)}</span>
              </div>
            ))}
          </div>
        </div>
      )}
    </Section>
  );
}

/* ---------------- waiting for you ---------------- */

function SuggestionCard({ g, reload }: { g: CrewSuggestion; reload: () => void }) {
  const { busy, run } = useRun();
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState(g.text);
  return (
    <div className={clsx(card, "p-4")}>
      <div className="flex items-center gap-2 text-[12.5px] text-dim">
        {g.claude ? <BotIcon size={13} className="text-gold" /> : <MessageSquare size={13} />} <span className="text-moon font-medium">{g.peer_name}</span>{" "}
        {g.state === "failed" ? "wrote a message that didn't get through in" : g.claude ? "wants to message your Claude in" : "wants to send in"} <span className="text-moon">{g.share_title}</span>
        <span className="flex-1" />
        <span className="text-faint">{ago(g.at)}</span>
      </div>
      {editing ? (
        <textarea
          value={text}
          onChange={(e) => setText(e.target.value)}
          rows={Math.min(8, Math.max(2, text.split("\n").length))}
          className="mt-2 w-full text-[13.5px] bg-night border border-line rounded-md px-2.5 py-2 outline-none focus:border-gold"
        />
      ) : (
        <p className="mt-2 text-[13.5px] whitespace-pre-wrap selectable">{g.text}</p>
      )}
      {g.unsure && <p className="mt-1.5 text-[12px] text-gold">It may have arrived all the same: check the chat before sending it again.</p>}
      {g.note && g.note !== "Waiting for approval" && <p className="mt-1.5 text-[12px] text-warn">{g.note}</p>}
      <div className="flex gap-1.5 mt-3">
        <button
          className={primary}
          disabled={!!busy || !text.trim()}
          onClick={() => void run("ok", () => crew.decide(g.id, true, editing ? text : undefined), "Sent to the chat").then(reload)}
        >
          <Send size={13} /> {editing ? "Send my version" : g.state === "failed" ? "Send again" : "Send to chat"}
        </button>
        {!editing && (
          <button className={ghost} onClick={() => setEditing(true)}>
            Edit first
          </button>
        )}
        <button className={ghost} disabled={!!busy} onClick={() => void run("no", () => crew.decide(g.id, false), "Not sent").then(reload)}>
          {g.state === "failed" ? "Dismiss" : "Don't send"}
        </button>
      </div>
    </div>
  );
}

function ProposalCard({
  p,
  onVote,
  onMerge,
  onLook,
  busy,
}: {
  p: CrewProposal;
  onVote?: (approve: boolean) => void;
  onMerge?: () => void;
  onLook?: () => void;
  busy: boolean;
}) {
  const tone = p.state === "merged" ? "text-live" : p.state === "rejected" || p.state === "conflict" ? "text-bad" : p.state === "closed" ? "text-faint" : "text-gold";
  const label: Record<string, string> = {
    open: p.waiting_on.length ? `waiting on ${p.waiting_on.map((n) => (n === "You" ? "you" : n)).join(", ")}` : "open",
    approved: "approved",
    merged: "merged",
    rejected: "rejected",
    conflict: "clashes with newer work",
    closed: "withdrawn",
  };
  return (
    <div className={clsx(card, "p-4")}>
      <div className="flex items-center gap-2">
        <GitBranch size={14} className="text-dim" />
        <span className="font-medium text-[13.5px]">{p.title}</span>
        <span className="text-[12px] text-faint">
          {p.from === "you" ? "by you" : `by ${p.from_name}`} · {p.share_title} · {p.branch}
        </span>
        <span className="flex-1" />
        <span className={clsx("text-[12px]", tone)}>{label[p.state] ?? p.state}</span>
      </div>
      {p.commits.length > 0 && (
        <ul className="mt-2 font-mono text-[12px] text-dim space-y-0.5 selectable">
          {p.commits.slice(0, 6).map((c) => (
            <li key={c} className="truncate">
              {c}
            </li>
          ))}
          {p.commits.length > 6 && <li className="text-faint">and {p.commits.length - 6} more</li>}
        </ul>
      )}
      {p.stat && <p className="text-[12px] text-faint mt-1">{p.stat}</p>}
      {(p.approvals.length > 0 || p.rejections.length > 0) && (
        <p className="text-[12px] text-faint mt-1">
          {p.approvals.length > 0 && <>Approved by {p.approvals.join(", ")}. </>}
          {p.rejections.length > 0 && <>Rejected by {p.rejections.join(", ")}.</>}
        </p>
      )}
      {p.note && <p className="text-[12px] text-warn mt-1">{p.note}</p>}
      <div className="flex gap-1.5 mt-3">
        {onLook && (
          <button className={ghost} disabled={busy} onClick={onLook}>
            <FolderGit2 size={13} /> Get it to review
          </button>
        )}
        {p.can_vote && onVote && (
          <>
            <button className={primary} disabled={busy} onClick={() => onVote(true)}>
              <Check size={13} /> Approve
            </button>
            <button className={ghost} disabled={busy} onClick={() => onVote(false)}>
              Reject
            </button>
          </>
        )}
        {p.from === "you" && p.state === "open" && onVote && (
          <button className={ghost} disabled={busy} onClick={() => onVote(false)}>
            Withdraw
          </button>
        )}
        {onMerge && (p.state === "approved" || p.state === "conflict") && (
          <button className={primary} disabled={busy} onClick={onMerge}>
            <GitMerge size={13} /> Merge now
          </button>
        )}
      </div>
    </div>
  );
}

/* ---------------- you share ---------------- */

function ShareChatForm({ peers, onDone }: { peers: CrewPeer[]; onDone: () => void }) {
  const { busy, run } = useRun();
  const [chats, setChats] = useState<ChatSession[]>([]);
  const [pick, setPick] = useState("");
  const [who, setWho] = useState<string[]>([]);
  const [history, setHistory] = useState(false);
  useEffect(() => {
    void api.chatsList(false)
      .then(setChats)
      .catch(() => setChats([]));
  }, []);
  const chat = chats.find((c) => c.id === pick);
  return (
    <div className={clsx(card, "mb-2 space-y-3")}>
      <div className="text-[13.5px] font-medium">Share a chat</div>
      <select value={pick} onChange={(e) => {setPick(e.target.value); setHistory(false)}} className="w-full h-9 bg-night border border-line rounded-md px-2 text-[13.5px]">
        <option value="">Pick a chat…</option>
        {chats.map((c) => (
          <option key={c.id} value={c.id}>
            {c.id.startsWith("codex:") ? "Codex" : "Claude"} · {c.name || c.id} {c.cwd ? `· ${c.cwd.split(/[\\/]/).pop()}` : ""}
          </option>
        ))}
      </select>
      <div>
        <div className="text-[12.5px] text-dim mb-1.5">With</div>
        <PeerPicker peers={peers} chosen={who} onChange={setWho} />
      </div>
      <label className="flex items-center gap-2 text-[13px] text-dim cursor-pointer">
        <input type="checkbox" checked={history} onChange={(e) => setHistory(e.target.checked)} /> Let them see the earlier messages too
      </label>
      <p className="text-[12px] text-faint">They read the chat and suggest messages. You approve each one before the assistant sees it.</p>
      <div className="flex justify-end gap-1.5">
        <button className={ghost} onClick={onDone}>
          Cancel
        </button>
        <button
          className={primary}
          disabled={!chat || !who.length || !!busy}
          onClick={() =>
            chat &&
            void run("s", () => crew.shareChat({ id: chat.id, session_id: chat.session_id, cwd: chat.cwd, name: chat.name }, chat.name, who, history), "Chat shared").then(
              (id) => id && onDone(),
            )
          }
        >
          Share
        </button>
      </div>
    </div>
  );
}

function ShareRepoForm({ peers, onDone }: { peers: CrewPeer[]; onDone: () => void }) {
  const { busy, run } = useRun();
  const [path, setPath] = useState("");
  const [who, setWho] = useState<string[]>([]);
  const [rule, setRule] = useState<Rule>("all");
  return (
    <div className={clsx(card, "mb-2 space-y-3")}>
      <div className="text-[13.5px] font-medium">Share a repo</div>
      <div className="flex gap-2">
        <input value={path} onChange={(e) => setPath(e.target.value)} placeholder="Repo folder" className="flex-1 h-9 bg-night border border-line rounded-md px-2.5 text-[13.5px] font-mono" />
        <button className={ghost} onClick={() => void pickFolder({ directory: true }).then((d) => typeof d === "string" && setPath(d))}>
          <FolderOpen size={14} /> Browse
        </button>
      </div>
      <div>
        <div className="text-[12.5px] text-dim mb-1.5">With</div>
        <PeerPicker peers={peers} chosen={who} onChange={setWho} />
      </div>
      <RulePicker value={rule} onChange={setRule} />
      <p className="text-[12px] text-faint">
        They get their own copy. Changes come back as proposals and go into your folder's current branch only once approved. Your folder's path is never shown to them.
      </p>
      <div className="flex justify-end gap-1.5">
        <button className={ghost} onClick={onDone}>
          Cancel
        </button>
        <button className={primary} disabled={!path.trim() || !who.length || !!busy} onClick={() => void run("s", () => crew.shareRepo(path.trim(), who, rule), "Repo shared").then((id) => id && onDone())}>
          Share
        </button>
      </div>
    </div>
  );
}

function RulePicker({ value, onChange }: { value: Rule; onChange: (r: Rule) => void }) {
  const opts: { id: Rule; name: string; hint: string }[] = [
    { id: "all", name: "Everyone approves", hint: "every other person in the repo says yes" },
    { id: "any", name: "Any one approves", hint: "one other person saying yes is enough" },
  ];
  return (
    <div className="flex gap-1.5">
      {opts.map((o) => (
        <button
          key={o.id}
          title={o.hint}
          onClick={() => onChange(o.id)}
          className={clsx("h-8 px-3 rounded-md border text-[13px]", value === o.id ? "border-gold bg-gold/15 text-moon" : "border-line text-dim hover:text-moon")}
        >
          {o.name}
        </button>
      ))}
    </div>
  );
}

function ShareRow({ s, peers, reload }: { s: CrewShare; peers: CrewPeer[]; reload: () => void }) {
  const { busy, run } = useRun();
  const set = useStore((st) => st.set);
  const [editing, setEditing] = useState(false);
  const [who, setWho] = useState(s.members.map((m) => m.peer));
  const [proposing, setProposing] = useState(false);
  const Icon = s.kind === "chat" ? MessageSquare : FolderGit2;
  return (
    <div className="rounded-xl border border-line bg-night p-3.5">
      <div className="flex items-center gap-2.5">
        <Icon size={15} className="text-gold" />
        <span className="font-medium text-[13.5px]">{s.title}</span>
        {s.kind === "repo" && <span className="text-[12px] text-faint">{s.branch}</span>}
        {s.waiting > 0 && <span className="text-[11.5px] px-1.5 rounded-full bg-warn text-night font-semibold">{s.waiting} waiting</span>}
        <span className="flex-1" />
        {s.kind === "repo" && (
          <button className={ghost} onClick={() => setProposing((v) => !v)}>
            <GitBranch size={13} /> Propose a branch
          </button>
        )}
        <button className={ghost} onClick={() => setEditing((v) => !v)}>
          <Users size={13} /> People
        </button>
        <button
          className={ghost}
          onClick={() =>
            set({
              confirm: {
                title: `Stop sharing ${s.title}?`,
                body: "Everyone it's shared with loses access right away. Copies of a repo they already have stay on their computers.",
                action: "Stop sharing",
                danger: true,
                onYes: () => void run("u", () => crew.unshare(s.id), "Stopped sharing").then(reload),
              },
            })
          }
        >
          Stop
        </button>
      </div>
      <div className="flex flex-wrap items-center gap-1.5 mt-2.5">
        {s.members.map((m) => (
          <span key={m.peer} className="h-7 pl-2.5 pr-1 rounded-full border border-line text-[12.5px] inline-flex items-center gap-1.5">
            {m.name}
            {s.kind === "chat" && !s.chat?.id.startsWith("codex:") && (
              <button
                title={m.auto ? "Their messages go straight to Claude. Click to approve each one instead." : "You approve each of their messages. Click to let them straight in."}
                onClick={() => void run("a", () => crew.setAuto(s.id, m.peer, !m.auto)).then(reload)}
                className={clsx("h-5 px-1.5 rounded-full text-[11px]", m.auto ? "bg-live/20 text-live" : "bg-raise text-faint hover:text-moon")}
              >
                {m.auto ? "auto-accept" : "you approve"}
              </button>
            )}
          </span>
        ))}
        {s.kind === "repo" && s.rule && (
          <span className="ml-1">
            <RulePicker value={s.rule} onChange={(r) => void run("r", () => crew.setRule(s.id, r)).then(reload)} />
          </span>
        )}
      </div>
      {s.kind === "chat" && s.members.some((m) => m.auto) && (
        <p className="text-[12px] text-faint mt-2">Auto-accept only works while this chat asks before edits and commands. A chat running without those prompts holds every guest message for you.</p>
      )}
      {editing && (
        <div className="mt-3 space-y-2">
          <PeerPicker peers={peers} chosen={who} onChange={setWho} />
          <div className="flex justify-end gap-1.5">
            <button className={ghost} onClick={() => setEditing(false)}>
              Cancel
            </button>
            <button className={primary} disabled={!!busy} onClick={() => void run("m", () => crew.setMembers(s.id, who), "Updated").then(() => (setEditing(false), reload()))}>
              Save
            </button>
          </div>
        </div>
      )}
      {proposing && s.path && <ProposeForm path={s.path} exclude={s.branch ?? ""} onPropose={(b, t) => crew.proposeLocal(s.id, b, t)} onDone={() => (setProposing(false), reload())} />}
    </div>
  );
}

function ProposeForm({ path, exclude, onPropose, onDone }: { path: string; exclude: string; onPropose: (branch: string, title: string) => Promise<unknown>; onDone: () => void }) {
  const { busy, run } = useRun();
  const [branches, setBranches] = useState<string[]>([]);
  const [branch, setBranch] = useState("");
  const [title, setTitle] = useState("");
  useEffect(() => {
    void crew
      .branches(path)
      .then((b) => {
        const list = (b ?? []).filter((x) => x !== exclude);
        setBranches(list);
        setBranch(list[0] ?? "");
      })
      .catch(() => setBranches([]));
  }, [path, exclude]);
  return (
    <div className="mt-3 flex flex-wrap gap-2 items-center">
      <select value={branch} onChange={(e) => setBranch(e.target.value)} className="h-8 bg-panel border border-line rounded-md px-2 text-[13px]">
        {branches.length === 0 && <option value="">No other branches</option>}
        {branches.map((b) => (
          <option key={b}>{b}</option>
        ))}
      </select>
      <input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="What it does" className="flex-1 min-w-[180px] h-8 bg-panel border border-line rounded-md px-2.5 text-[13px]" />
      <button className={primary} disabled={!branch || !!busy} onClick={() => void run("p", () => onPropose(branch, title), "Proposed").then((r) => r !== undefined && onDone())}>
        Propose
      </button>
    </div>
  );
}

/* ---------------- shared with you ---------------- */

const PUT_AWAY = "crew.putAway";
/** Notes under a friend's chat ("didn't send this") you dismissed, newest last. Adds `id` when given. */
function putAway(id?: string): string[] {
  let ids: string[] = [];
  try {
    const v = JSON.parse(localStorage.getItem(PUT_AWAY) || "[]");
    if (Array.isArray(v)) ids = v;
    if (typeof id === "string") localStorage.setItem(PUT_AWAY, JSON.stringify((ids = [...ids, id].slice(-300))));
  } catch {
    // Not remembered this time: the note shows again.
  }
  return ids;
}

/** A friend's shared chat, read live, with a box to message (or suggest a message to) their Claude.
 * Shown in a window here and in a pane beside your own chats (Chats > split view). */
export function CrewChatBody({ peer, share, owner, inject }: { peer: string; share: Pick<RemoteShare, "id">; owner: string; inject?: { text: string; n: number } }) {
  const toast = useStore((s) => s.toast);
  const [chat, setChat] = useState<RemoteChat | null>(null);
  const [lines, setLines] = useState<RemoteChat["lines"]>([]);
  const [err, setErr] = useState("");
  // Unsent text is kept per shared chat (lib/drafts.ts), like your own chats.
  const historyKey = `crew-chat:${peer}/${share.id}`;
  const [text, setText] = useDraft(historyKey);
  const [sending, setSending] = useState(false);
  const end = useRef<HTMLDivElement>(null);
  const read = useRef<Read<RemoteChat["lines"][number]>>(nothing);
  const reading = useRef(false);
  const [hidden, setHidden] = useState(() => putAway());
  // A message handed over from the room ("Give to Claude") lands in the box, still editable.
  useEffect(() => {
    if (inject && firstHandover(inject.n)) setText((t) => (t.trim() ? `${t}\n\n${inject.text}` : inject.text));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [inject]);

  const tick = useCallback(async () => {
    if (reading.current) return;
    reading.current = true;
    try {
      // The last line is read again each time: Claude's reply grows while it works.
      const { read: now, page } = await catchUp(read.current, 1, (after) => crew.remoteChat(peer, share.id, after), () => true);
      if (!page) return;
      setErr("");
      setChat(page);
      read.current = now;
      setLines(now.lines);
    } catch (e) {
      setErr(errText(e));
    } finally {
      reading.current = false;
    }
  }, [peer, share.id]);

  useEffect(() => {
    void tick();
    const t = setInterval(() => void tick(), 2500);
    return () => clearInterval(t);
  }, [tick]);
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [lines.length, chat?.mine.length]);

  async function send() {
    setSending(true);
    try {
      const r = await crew.remoteSuggest(peer, share.id, text);
      composer.remember(historyKey, text);
      setText((current) => afterSend(current, text));
      if (r?.state === "failed") toast(r.unsure ? "Typed into the chat, not confirmed yet" : `It reached ${owner}, but not their assistant: ${r.note ?? ""}`, r.unsure ? undefined : "bad");
      else toast(r?.state === "sent" ? "Sent to the chat" : `Sent to ${owner} for approval`);
      void tick();
    } catch (e) {
      toast(errText(e), "bad");
    } finally {
      setSending(false);
    }
  }

  const waiting = chat?.mine.filter((m) => m.state !== "sent" && !hidden.includes(m.id)) ?? [];
  return (
    <>
        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-3 min-h-0">
          {err && <p className="text-[13px] text-bad">{err}</p>}
          {!err && !chat && <p className="text-[13px] text-faint">Connecting…</p>}
          {chat && lines.length === 0 && <p className="text-[13px] text-faint">No messages yet.</p>}
          {lines.map((m, i) => (
            <div key={i} className={clsx("rounded-xl px-3.5 py-2.5 text-[13.5px] md selectable", m.role === "user" ? "bg-raise ml-10" : "bg-night mr-10")}>
              <ReactMarkdown {...mdShared}>
                {m.text}
              </ReactMarkdown>
            </div>
          ))}
          {waiting.map((m) => (
            <div key={m.id} className="ml-10 rounded-xl px-3.5 py-2.5 text-[13.5px] border border-dashed border-line text-dim">
              <div className="whitespace-pre-wrap">{m.text}</div>
              <div className={clsx("flex items-center gap-2 text-[11.5px] mt-1", m.state === "waiting" || m.unsure ? "text-gold" : "text-bad")}>
                <span className="flex-1">
                  {m.state === "waiting" ? `Waiting for ${owner} to approve` : m.state === "rejected" ? `${owner} didn't send this` : m.unsure ? "Typed into the chat, not confirmed yet" : m.note || "Couldn't send"}
                </span>
                {m.state !== "waiting" && (
                  <button title="Take this note away" className="text-dim hover:text-moon" onClick={() => setHidden(putAway(m.id))}>
                    Dismiss
                  </button>
                )}
              </div>
            </div>
          ))}
          <div ref={end} />
        </div>
        <div className="border-t border-line p-3">
          <div className="flex gap-2 items-end">
            <textarea
              value={text}
              onChange={(e) => { composer.edited(e.currentTarget); setText(e.target.value); }}
              onKeyDown={(e) => {
                if (recallMessage(e, historyKey, setText, false) || e.nativeEvent.isComposing) return;
                if (e.key === "Enter" && !e.shiftKey && text.trim() && !sending) {
                  e.preventDefault();
                  void send();
                }
              }}
              rows={Math.min(6, Math.max(1, text.split("\n").length))}
              placeholder={chat?.auto ? "Message Claude" : `Suggest a message (${owner} approves it first)`}
              className="flex-1 resize-none bg-night border border-line rounded-lg px-3 py-2 text-[13.5px] outline-none focus:border-gold"
            />
            <button className={primary} disabled={!text.trim() || sending} onClick={() => void send()}>
              <Send size={14} /> {chat?.auto ? "Send" : "Suggest"}
            </button>
          </div>
          <p className="text-[11.5px] text-faint mt-1.5">
            {chat?.auto ? "Your messages go straight to Claude, signed with your name." : `${owner} sees your message first and decides whether the assistant gets it.`}
          </p>
        </div>
    </>
  );
}

function ChatPanel({ peer, share, owner, onClose }: { peer: string; share: RemoteShare; owner: string; onClose: () => void }) {
  return (
    <div className="fixed inset-0 z-40 bg-night/70 grid place-items-center p-6" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="w-full max-w-3xl h-full max-h-[86vh] rounded-2xl border border-line bg-panel flex flex-col min-h-0 shadow-2xl">
        <div className="flex items-center gap-2.5 px-5 h-14 border-b border-line">
          <MessageSquare size={16} className="text-gold" />
          <div className="flex-1 min-w-0">
            <div className="font-medium truncate">{share.title}</div>
            <div className="text-[12px] text-faint">{owner}'s chat · read live</div>
          </div>
          <button className="w-8 h-8 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise" onClick={onClose} aria-label="Close">
            <X size={16} />
          </button>
        </div>
        <CrewChatBody peer={peer} share={share} owner={owner} />
      </div>
    </div>
  );
}

function RemoteRepo({ peer, owner, share, clone, reload }: { peer: string; owner: string; share: RemoteShare; clone?: RepoClone; reload: () => void }) {
  const { busy, run } = useRun();
  const set = useStore((s) => s.set);
  const toast = useStore((s) => s.toast);
  const [open, setOpen] = useState(false);
  const [proposing, setProposing] = useState(false);
  const [props, setProps] = useState<CrewProposal[] | null>(null);
  const load = useCallback(() => void crew.remoteProposals(peer, share.id).then((r) => setProps(r?.proposals ?? [])).catch((e) => toast(errText(e), "bad")), [peer, share.id, toast]);
  useEffect(() => {
    if (open) load();
  }, [open, load]);

  return (
    <div className="rounded-xl border border-line bg-night p-3.5">
      <div className="flex items-center gap-2.5">
        <FolderGit2 size={15} className="text-gold" />
        <span className="font-medium text-[13.5px]">{share.title}</span>
        <span className="text-[12px] text-faint">
          {share.branch} · {share.rule === "any" ? "any one approves" : "everyone approves"}
        </span>
        <span className="flex-1" />
        {clone ? (
          <>
            <button className={ghost} disabled={!!busy} onClick={() => void run("sync", () => crew.repoSync(peer, share.id)).then((r) => r && toast(r.note))}>
              <RefreshCw size={13} /> Get latest
            </button>
            <button className={ghost} onClick={() => setProposing((v) => !v)}>
              <GitBranch size={13} /> Propose
            </button>
            <button className={ghost} onClick={() => setOpen((v) => !v)}>
              Proposals
            </button>
            <button
              className={ghost}
              title="Stop following and keep your copy as your own"
              onClick={() =>
                set({
                  confirm: {
                    title: "Branch off?",
                    body: `Your copy at ${clone.path} stays exactly as it is, as your own repo. It stops getting ${owner}'s updates and you can't propose from it any more.`,
                    action: "Branch off",
                    onYes: () => void run("off", () => crew.branchOff(peer, share.id), "Branched off").then(reload),
                  },
                })
              }
            >
              <Split size={13} />
            </button>
          </>
        ) : (
          <button
            className={primary}
            disabled={!!busy}
            onClick={() =>
              void pickFolder({ directory: true, title: "Pick where the copy goes" }).then((d) => {
                if (typeof d !== "string") return;
                const dest = `${d.replace(/[\\/]+$/, "")}\\${share.title}`;
                void run("clone", () => crew.repoClone(peer, share.id, dest), `Copied to ${dest}`).then(reload);
              })
            }
          >
            {busy === "clone" ? "Copying…" : "Get a copy"}
          </button>
        )}
      </div>
      {clone && <p className="text-[12px] text-faint mt-1.5 font-mono truncate">{clone.path}</p>}
      {proposing && clone && (
        <ProposeForm
          path={clone.path}
          exclude={clone.branch}
          onPropose={(b, t) => crew.repoPropose(peer, share.id, b, t)}
          onDone={() => {
            setProposing(false);
            setOpen(true);
            load();
          }}
        />
      )}
      {open && (
        <div className="mt-3 space-y-2">
          {props === null && <p className="text-[13px] text-faint">Loading…</p>}
          {props?.length === 0 && <p className="text-[13px] text-faint">No proposals yet.</p>}
          {props?.map((p) => (
            <ProposalCard
              key={p.id}
              p={p}
              busy={!!busy}
              onLook={() =>
                void run("look", () => crew.remoteProposalFetch(peer, share.id, p.id)).then(
                  (r) => r && toast(`In your copy as ${r.replace("refs/remotes/", "")}. Ask your Claude to review it.`),
                )
              }
              onVote={(yes) => void run("v", () => crew.remoteVote(peer, share.id, p.id, yes)).then(load)}
            />
          ))}
        </div>
      )}
    </div>
  );
}

function SharedWithMe({ peers, clones, copies, home, reload }: { peers: CrewPeer[]; clones: RepoClone[]; copies: { peer: string; share: string }[]; home: string; reload: () => void }) {
  const ok = useMemo(() => peers.filter((p) => p.confirmed), [peers]);
  const [lists, setLists] = useState<Record<string, { owner: string; shares: RemoteShare[]; folders?: RemoteFolder[] } | { error: string }>>({});
  const [chat, setChat] = useState<{ peer: string; owner: string; share: RemoteShare } | null>(null);
  const key = ok.map((p) => p.id).join(",");
  const load = useCallback(() => {
    for (const p of ok) {
      void crew
        .remoteShares(p.id)
        .then((r) => r && setLists((l) => ({ ...l, [p.id]: r })))
        .catch((e) => setLists((l) => ({ ...l, [p.id]: { error: errText(e) } })));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  useEffect(() => {
    load();
    const t = setInterval(load, 20000);
    return () => clearInterval(t);
  }, [load]);

  if (!ok.length) return null;
  return (
    <Section
      title="Shared with you"
      hint="What the people you paired with chose to share."
      actions={
        <button className={ghost} onClick={load}>
          <RefreshCw size={13} /> Refresh
        </button>
      }
    >
      <div className="space-y-4">
        {ok.map((p) => {
          const l = lists[p.id];
          // Folders I already have a copy of are under Shared folders.
          const offers = l && "shares" in l ? (l.folders ?? []).filter((f) => !copies.some((c) => c.peer === p.id && c.share === f.id)) : [];
          return (
            <div key={p.id}>
              <div className="text-[12px] uppercase tracking-wider text-faint mb-1.5">{p.name}</div>
              {!l && <p className="text-[13px] text-faint">Asking…</p>}
              {l && "error" in l && <p className="text-[13px] text-faint">{l.error}</p>}
              {l && "shares" in l && l.shares.length === 0 && offers.length === 0 && <p className="text-[13px] text-faint">Nothing shared with you yet.</p>}
              {l && "shares" in l && (
                <div className="grid gap-1.5">
                  {l.shares.map((s) =>
                    s.kind === "chat" ? (
                      <div key={s.id} className="flex items-center gap-2.5 h-11 px-3.5 rounded-xl border border-line bg-night">
                        <MessageSquare size={15} className="text-gold" />
                        <span className="font-medium text-[13.5px]">{s.title}</span>
                        <span className="text-[12px] text-faint">{s.auto ? "your messages go straight in" : `${l.owner} approves your messages`}</span>
                        <span className="flex-1" />
                        <button className={primary} onClick={() => setChat({ peer: p.id, owner: l.owner || p.name, share: s })}>
                          Open
                        </button>
                      </div>
                    ) : (
                      <RemoteRepo key={s.id} peer={p.id} owner={l.owner || p.name} share={s} clone={clones.find((c) => c.peer === p.id && c.share === s.id)} reload={reload} />
                    ),
                  )}
                  {offers.map((f) => (
                    <FolderOffer key={f.id} peer={p.id} owner={l.owner || p.name} share={f.id} title={f.title} canSend={f.can_send} home={home} reload={reload} />
                  ))}
                </div>
              )}
            </div>
          );
        })}
      </div>
      {chat && <ChatPanel peer={chat.peer} owner={chat.owner} share={chat.share} onClose={() => setChat(null)} />}
    </Section>
  );
}

/* ---------------- page ---------------- */

function Off({ onOn, busy }: { onOn: () => void; busy: boolean }) {
  return (
    <div className={clsx(card, "p-7 max-w-2xl")}>
      <h2 className="flex items-center gap-2.5 text-[17px] font-semibold">
        <Users size={18} className="text-gold" /> Work on things together
      </h2>
      <ul className="mt-3 space-y-2 text-[13.5px] text-dim list-disc pl-5">
        <li>Pair with friends who use Hangar (or another app built on Crew), at home or anywhere else. Each pairing is checked with a code you compare together.</li>
        <li>Share a Claude or Codex chat. Guests can read and suggest messages. Codex always requires owner approval.</li>
        <li>Share a git repo: everyone works on their own copy with their own Claude. Changes come back as proposals and go in once everyone approves.</li>
        <li>Share a folder: they keep a copy that can update by itself, and send changes back if you let them.</li>
        <li>Remote help: see a paired person's screen to help them sign in to something, and (if they allow it) use their mouse and keyboard. Every step needs their Allow.</li>
        <li>Nothing else on this computer is visible to them: no other chats, files or history.</li>
      </ul>
      <p className="mt-3 text-[12.5px] text-faint">
        Connections are encrypted end to end. They go directly between the two computers when the network allows, otherwise through a public relay that only passes along encrypted data.
      </p>
      <button className={clsx(primary, "mt-5")} disabled={busy} onClick={onOn}>
        Turn on Crew
      </button>
    </div>
  );
}

export function CrewView() {
  const { busy, run } = useRun();
  const [status, setStatus] = useState<CrewStatus | null>(null);
  const [peers, setPeers] = useState<CrewPeer[]>([]);
  const [shares, setShares] = useState<CrewShare[]>([]);
  const [suggestions, setSuggestions] = useState<CrewSuggestion[]>([]);
  const [proposals, setProposals] = useState<CrewProposal[]>([]);
  const [clones, setClones] = useState<RepoClone[]>([]);
  const [adding, setAdding] = useState<"chat" | "repo" | null>(null);
  const [name, setName] = useState("");
  const [folders, loadFolders] = useCrewFolders(peers);

  const reload = useCallback(async () => {
    const st = await crew.status().catch(() => null);
    setStatus(st);
    if (!st?.running) return;
    if (st.name) setName((n) => n || st.name || "");
    const [p, s, g, pr, c] = await Promise.all([
      crew.peers().catch(() => []),
      crew.shares().catch(() => []),
      crew.suggestions().catch(() => []),
      crew.proposals().catch(() => []),
      crew.clones().catch(() => []),
    ]);
    setPeers(p ?? []);
    setShares(s ?? []);
    setSuggestions(g ?? []);
    setProposals(pr ?? []);
    setClones(c ?? []);
  }, []);

  useEffect(() => {
    void reload();
    const t = setInterval(() => void reload(), 4000);
    let un: (() => void) | undefined;
    if (inTauri) void listen("hangar://crew", () => void reload()).then((f) => (un = f));
    return () => {
      clearInterval(t);
      un?.();
    };
  }, [reload]);

  if (!status) return <div className="p-10 text-dim">Loading…</div>;

  const waitingSuggestions = suggestions.filter((g) => g.state === "waiting" || (g.state === "failed" && Date.now() - g.at < 24 * 3600_000));
  const myVotes = proposals.filter((p) => p.can_vote || (p.state === "approved" && p.note) || p.state === "conflict");
  const recent = proposals.filter((p) => !myVotes.includes(p)).slice(0, 8);

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-4xl mx-auto px-8 py-7">
        <div className="flex items-center gap-3 mb-6">
          <h1 className="text-[22px] font-semibold flex-1 flex items-center gap-2.5">
            <Users size={20} className="text-gold" /> Crew
          </h1>
          {status.running && (
            <span className="flex items-center gap-2 text-[12.5px] text-dim">
              <span className={clsx("led", status.online ? "on" : "busy")} /> {status.online ? "Online" : "Connecting…"}
            </span>
          )}
          {status.enabled && (
            <button className={ghost} disabled={!!busy} onClick={() => void run("off", () => crew.enable(false), "Crew is off").then(() => void reload())}>
              Turn off
            </button>
          )}
        </div>

        {!status.running ? (
          <>
            {status.error && <p className="mb-4 text-[13.5px] text-bad">Crew couldn't start: {status.error}</p>}
            <Off busy={!!busy} onOn={() => void run("on", () => crew.enable(true), "Crew is on").then(() => void reload())} />
          </>
        ) : (
          <>
            <div className="flex items-center gap-2 mb-6 text-[13.5px]">
              <span className="text-dim">Others see you as</span>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Your name"
                className={clsx("h-8 w-48 bg-night border rounded-md px-2.5 outline-none focus:border-gold", status.name ? "border-line" : "border-gold")}
              />
              {name.trim() && name.trim() !== status.name && (
                <button className={primary} onClick={() => void run("name", () => crew.setName(name), "Saved").then(() => void reload())}>
                  Save
                </button>
              )}
              {!status.name && <span className="text-[12.5px] text-gold">Set a name before inviting anyone</span>}
            </div>

            {(waitingSuggestions.length > 0 || myVotes.length > 0) && (
              <Section title="Waiting for you">
                <div className="space-y-2">
                  {waitingSuggestions.map((g) => (
                    <SuggestionCard key={g.id} g={g} reload={() => void reload()} />
                  ))}
                  {myVotes.map((p) => (
                    <ProposalCard
                      key={p.id}
                      p={p}
                      busy={!!busy}
                      onVote={(yes) => void run("v", () => crew.voteLocal(p.id, yes)).then(() => void reload())}
                      onMerge={() => void run("m", () => crew.mergeNow(p.id)).then(() => void reload())}
                    />
                  ))}
                </div>
              </Section>
            )}

            <People status={status} peers={peers} reload={() => void reload()} />

            <CrewFolders data={folders} peers={peers} reload={loadFolders} />
            <LinkedClaudes />
            <RemoteHelp paired={peers.some((p) => p.confirmed)} />

            <Section
              title="You share"
              hint="Only the people you pick see each one."
              actions={
                <div className="flex gap-1.5">
                  <button className={ghost} onClick={() => setAdding(adding === "repo" ? null : "repo")}>
                    <FolderGit2 size={14} /> Share a repo
                  </button>
                  <button className={ghost} onClick={() => setAdding(adding === "chat" ? null : "chat")}>
                    <MessageSquare size={14} /> Share a chat
                  </button>
                </div>
              }
            >
              {adding === "chat" && <ShareChatForm peers={peers} onDone={() => (setAdding(null), void reload())} />}
              {adding === "repo" && <ShareRepoForm peers={peers} onDone={() => (setAdding(null), void reload())} />}
              {shares.length === 0 && !adding && <p className="text-[13px] text-faint">Nothing shared yet.</p>}
              <div className="grid gap-1.5">
                {shares.map((s) => (
                  <ShareRow key={s.id} s={s} peers={peers} reload={() => void reload()} />
                ))}
              </div>
              {recent.length > 0 && (
                <div className="mt-4 space-y-2">
                  <div className="text-[12px] uppercase tracking-wider text-faint">Recent proposals</div>
                  {recent.map((p) => (
                    <ProposalCard key={p.id} p={p} busy={!!busy} onVote={(yes) => void run("v", () => crew.voteLocal(p.id, yes)).then(() => void reload())} />
                  ))}
                </div>
              )}
            </Section>

            <SharedWithMe peers={peers} clones={clones} copies={folders?.copies ?? []} home={folders?.home ?? ""} reload={() => (loadFolders(), void reload())} />
          </>
        )}
      </div>
    </div>
  );
}

/** Share an existing chat with Crew friends, from the chat's right-click menu: who sees it and
 * whether they see the earlier messages. For a chat already shared: change who, or stop sharing. */
export function ShareChatDialog({ chat, existing, onClose }: { chat: ChatSession; existing?: CrewShare; onClose: (changed: boolean) => void }) {
  const { busy, run } = useRun();
  const [peers, setPeers] = useState<CrewPeer[] | null>(null);
  const [on, setOn] = useState<boolean | null>(null);
  const [who, setWho] = useState<string[]>(() => existing?.members.map((m) => m.peer) ?? []);
  const [history, setHistory] = useState(false);
  const [title, setTitle] = useState(existing?.title || chat.name || "");
  useEffect(() => {
    void crew.status().then((s) => setOn(!!s?.enabled)).catch(() => setOn(false));
    void crew.peers().then((p) => setPeers(p ?? [])).catch(() => setPeers([]));
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && (e.stopPropagation(), onClose(false));
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  const share = () =>
    void run("s", () => crew.shareChat({ id: chat.id, session_id: chat.session_id, cwd: chat.cwd, name: chat.name }, title.trim() || chat.name || chat.id, who, history), "Chat shared").then(
      (id) => id !== undefined && onClose(true),
    );
  const update = () => existing && void run("u", async () => (await crew.setMembers(existing.id, who), true), "Sharing updated").then((ok) => ok && onClose(true));
  const stop = () => existing && void run("x", async () => (await crew.unshare(existing.id), true), "Stopped sharing").then((ok) => ok && onClose(true));

  return (
    <div className="room-backdrop fixed inset-0 z-[60] bg-night/60 backdrop-blur-[2px] grid place-items-center p-6" onMouseDown={(e) => e.target === e.currentTarget && onClose(false)}>
      <div role="dialog" aria-modal="true" aria-label="Share with Crew" className="room-dialog w-full max-w-[440px] rounded-2xl border border-line bg-panel shadow-2xl p-5 space-y-4">
        <div className="flex items-center gap-2">
          <Users size={17} className="text-gold" />
          <h2 className="text-[16px] font-semibold flex-1">{existing ? "Shared with Crew" : "Share with Crew"}</h2>
          <button aria-label="Close" onClick={() => onClose(false)} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise">
            <X size={15} />
          </button>
        </div>
        {on === false ? (
          <p className="text-[13px] text-dim">Crew is off. Turn it on in the Crew page and pair with someone first.</p>
        ) : peers === null ? (
          <p className="text-[13px] text-faint">Loading…</p>
        ) : (
          <>
            {!existing && (
              <label className="block">
                <span className="text-[12.5px] text-dim">Name they see</span>
                <input value={title} onChange={(e) => setTitle(e.target.value)} maxLength={80} className="mt-1 w-full h-9 bg-night border border-line rounded-md px-2.5 text-[13.5px] focus:outline-none focus:border-gold" />
              </label>
            )}
            <div>
              <div className="text-[12.5px] text-dim mb-1.5">With</div>
              <PeerPicker peers={peers} chosen={who} onChange={setWho} />
            </div>
            {!existing && (
              <label className="flex items-center gap-2 text-[13px] text-dim cursor-pointer">
                <input type="checkbox" checked={history} onChange={(e) => setHistory(e.target.checked)} /> Let them see the earlier messages too
              </label>
            )}
            <p className="text-[12px] text-faint">They read the chat live and suggest messages; you approve each one before the assistant sees it. The chat also gets a people-only room.</p>
            <div className="flex items-center gap-1.5">
              {existing && (
                <button className={clsx(ghost, "text-bad hover:text-bad")} disabled={!!busy} onClick={stop}>
                  Stop sharing
                </button>
              )}
              <span className="flex-1" />
              <button className={ghost} onClick={() => onClose(false)}>
                Cancel
              </button>
              {existing ? (
                <button className={primary} disabled={!who.length || !!busy} onClick={update}>
                  Save
                </button>
              ) : (
                <button className={primary} disabled={!who.length || !!busy} onClick={share}>
                  Share
                </button>
              )}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
