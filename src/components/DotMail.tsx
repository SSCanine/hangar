import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { Check, CircleDot, ChevronLeft, Mail, Plus, RefreshCw, Send, Settings2, X } from "lucide-react";
import { closeMail, draftKey, mailAction, showMail, startMailSync, useMail, writeMailDraft } from "../lib/dotMail";
import { inboxSummary, type HistoryChoice, reviewing, sourceBriefs, mailState, mailText, reviewMail, threadOrder, type Mailbox } from "../lib/dotMailCore";
import { dotSlots, type DotSlot } from "../lib/dotCore";

const chip =
  "inline-flex items-center justify-center gap-1.5 rounded-lg px-3 py-2 text-[13px] font-medium disabled:opacity-40 ";
const plain = chip + "bg-raise text-moon hover:text-gold";
const primary = chip + "bg-gold text-night hover:brightness-110";
const field =
  "block w-full rounded-xl border border-line bg-night px-3 py-2.5 text-sm text-moon outline-none focus:border-gold";
export function DotMailSync() {
  useEffect(startMailSync, []);
  return null;
}
function stamp(at?: number) {
  if (!at) return "";
  const d = new Date(at);
  return d.toLocaleString(undefined, {
    ...(d.toDateString() !== new Date().toDateString() ? { month: "short", day: "numeric" } : {}),
    hour: "numeric", minute: "2-digit",
  });
}

export function DotInbox() {
  const slots = useMail((s) => s.slots);
  return (
    <section aria-label="Dot chats" className="min-w-0 divide-y divide-line border-y border-line">
      {dotSlots.map(n => {
        const { box, error, busy, syncedAt } = slots[n];
        const summary = inboxSummary(box, error, busy);
        const sync = syncedAt ? "Last sync " + stamp(syncedAt) : "No sync yet";
        return (
          <button key={n} type="button" title={error || sync}
            className="flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-raise focus-visible:outline-gold"
            onClick={() => showMail(n, summary.focus?.id ?? "")}>
            <CircleDot size={15} aria-hidden className={summary.unread ? "text-gold" : "text-dim"} />
            <span className="min-w-0 flex-1">
              <span className="flex items-center gap-2 text-[13px] font-medium text-moon">
                Dot {n}
                {summary.unread > 0 && <span aria-label={summary.unread + " unread"} className="rounded-md bg-gold px-1.5 text-xs text-night">{summary.unread}</span>}
                <span className="ml-auto truncate text-xs font-normal tabular-nums text-dim">{stamp(summary.at)}</span>
              </span>
              <span className={"block truncate text-xs " + (error ? "text-warn" : "text-dim")}>
                {summary.state}{syncedAt && !error ? " · " + sync : ""}
              </span>
            </span>
          </button>
        );
      })}
    </section>
  );
}

function History({slot, close}: {slot: DotSlot; close: () => void}) {
  const {busy, box} = useMail(s => s.slots[slot]);
  const [choices, setChoices] = useState<HistoryChoice[]>();
  const [next, setNext] = useState("");
  const [selected, select] = useState<HistoryChoice>();
  const [imported, setImported] = useState("");
  async function search(page = "") {
    select(undefined);
    const result = await mailAction(slot, "discover", {page});
    if (!result) return;
    setNext(result.next_page ?? "");
    setChoices(old => [...(page ? old ?? [] : []), ...(result.choices ?? [])]);
  }
  async function add(row: HistoryChoice) {
    const result = await mailAction(slot, "import", {remote: row.remote, revision: row.revision});
    const thread = result?.threads.find(t => t.remote === row.remote);
    if (!thread) return;
    setChoices(rows => rows?.filter(r => r.remote !== row.remote));
    setImported(thread.id);
    select(undefined);
  }
  return (
    <div className="flex-1 overflow-auto px-5 py-4">
      <button className={plain} onClick={close}><ChevronLeft size={15}/> Conversations</button>
      <h2 className="mt-5 text-lg font-semibold">Import Dot {slot} conversations</h2>
      <p className="mt-1 max-w-xl text-sm text-dim">
        Search Gmail for conversations you started with this Dot. Only verified, one-to-one threads appear.
        Choose a thread to save its plain text on this PC. Attachments stay in Gmail. Unread counts are local. No email is sent.
      </p>
      <button className={plain + " mt-4"} disabled={!!busy || !box?.enabled} onClick={() => void search()}>
        {busy === "discover" ? "Checking Gmail…" : choices ? "Refresh results" : "Search Gmail"}
      </button>
      {imported && <button className={plain + " ml-2"} onClick={() => { close(); showMail(slot, imported); }}>Open imported chat</button>}
      <div className="mt-4 divide-y divide-line" aria-live="polite">
        {choices?.length === 0 && !next && <p className="text-sm text-dim">No more eligible conversations found.</p>}
        {choices?.map(row => (
          <div key={row.remote} className="flex flex-wrap items-center gap-2 py-3">
            <button disabled={!!busy} className="min-w-0 flex-1 text-left hover:text-gold"
              onClick={() => select(row)} aria-pressed={selected === row}>
              <span className="block break-words text-sm font-medium">{row.title}</span>
              <span className="text-xs text-dim">{row.count} {row.count === 1 ? "message" : "messages"} · {stamp(row.at)}</span>
            </button>
            {selected === row
              ? <button className={primary} disabled={!!busy} onClick={() => void add(row)}>
                  {busy === "import" ? "Importing…" : "Import this chat"}
                </button>
              : <button className={plain} disabled={!!busy} onClick={() => select(row)}>Select</button>}
          </div>
        ))}
      </div>
      {next && <button className={plain + " mt-2"} disabled={!!busy} onClick={() => void search(next)}>Find older threads</button>}
    </div>
  );
}

export const DotOrigin = createContext<string | undefined>(undefined);

export function MailLaunch({ slot, body, blocked }: { slot?: DotSlot; body: string; blocked?: boolean }) {
  const slots = useMail((s) => s.slots);
  const origin = useContext(DotOrigin);
  return (
    <>
      {(slot ? [slot] : dotSlots).map((n) => (
        <button key={n} type="button" disabled={blocked} className={plain} onClick={() => showMail(n, "", body, false, origin)}>
          <Mail size={14} />
          {slots[n].box?.owner ? "Chat by email" : "Set up email"} · Dot {n}
        </button>
      ))}
    </>
  );
}
function Account({ slot, box, busy }: { slot: DotSlot; box?: Mailbox; busy?: string }) {
  const [owner, setOwner] = useState(box?.owner ?? "");
  const [dot, setDot] = useState(box?.dot ?? "");
  const connected = !!box?.owner;
  const [chooseFile, setChooseFile] = useState(false);
  const configured = !!box?.client_available && !chooseFile;
  const paired = !!box?.threads.length;
  return (
    <div className="mx-auto max-w-lg space-y-4 px-5 py-6 text-sm text-dim">
      <div>
        <h3 className="text-xl font-semibold text-moon">Connect Dot {slot}</h3>
        <p className="mt-1 leading-relaxed">
          Use the Gmail account that owns this Dot. Browser profiles and mail sign-ins are separate. Each slot
          stays paired with one address.
        </p>
      </div>
      <label className="block space-y-1.5">
        <span>ChatGPT account email</span>
        <input
          type="email"
          className={field}
          value={owner}
          placeholder="Your Gmail address"
          disabled={paired || !!busy}
          onChange={(e) => setOwner(e.target.value)}
        />
      </label>
      <label className="block space-y-1.5">
        <span>Dot email</span>
        <input
          type="email"
          className={field}
          value={dot}
          placeholder="Your address ending in @dotmail.com"
          disabled={paired || !!busy}
          onChange={(e) => setDot(e.target.value)}
        />
      </label>
      <p>
        Copy the permanent address from your Dot’s Customize → Contact info. Verify the spelling before connecting.
      </p>
      <div className="rounded-xl border border-line p-4 space-y-2 text-[13px] leading-relaxed">
        {!connected && box?.client_available && (
          <label className="flex items-center gap-2">
            <input
              type="checkbox"
              checked={configured}
              disabled={!!busy}
              onChange={(e) => setChooseFile(!e.target.checked)}
            />
            Use the Google desktop client already configured on this PC. Gmail requires a separate grant.
          </label>
        )}
        {!connected && !configured && (
          <p>
            Choose a Google Cloud <strong className="text-moon">Desktop app</strong> client JSON with Gmail API
            enabled. Sign in with the address above in your browser.
          </p>
        )}
        <p>
          Google grants mailbox-wide read and send permission. This feature checks for replies in your Dot threads
          and sends only when you press Send. Mail stays out of Crew. Windows protects your connection and saved
          chats on this PC.
        </p>
        <p>
          Pause stops new syncs and sends. To revoke access, use your Google Account’s third-party connections.
        </p>
      </div>
      <div className="flex flex-wrap gap-2">
        <button
          className={primary}
          disabled={!!busy || !dot.trim() || !owner.trim()}
          onClick={async () => {
            const result = await mailAction(slot, "connect", { owner, dot, configured });
            if (result && useMail.getState().panel?.slot === slot) showMail(slot, useMail.getState().panel?.id);
          }}
        >
          {busy === "connect"
            ? "Waiting for Google…"
            : connected
              ? "Reconnect Gmail"
              : configured
                ? "Sign in with Google"
                : "Choose client and sign in"}
        </button>
        {connected && (
          <button
            className={plain}
            disabled={!!busy}
            onClick={() => void mailAction(slot, box.enabled ? "pause" : "resume")}
          >
            {box.enabled ? "Pause mail" : "Resume mail"}
          </button>
        )}
      </div>
    </div>
  );
}
type Props = { local: (body: string, done: (id: string) => void) => ReactNode; openLocal: (id: string) => void };
export function DotMailDialog(props: Props) {
  const panel = useMail((s) => s.panel);
  if (!panel) return null;
  return <Inbox key={panel.slot} {...props} {...panel} />;
}
function Inbox({ slot, id, setup, local, openLocal }: Props & { slot: DotSlot; id: string; setup: boolean }) {
  const { box, busy, error, syncedAt } = useMail((s) => s.slots[slot]);
  const [history, setHistory] = useState(false);
  const key = draftKey(slot, id);
  const draft = useMail((s) => s.drafts[key] ?? "");
  const origin = useMail((s) => s.sources[key]);
  const [review, setReview] = useState("");
  const dialog = useRef<HTMLDialogElement>(null);
  const bottom = useRef<HTMLDivElement>(null);
  const chat = box?.threads.find((t) => t.id === id);
  const last = chat?.messages.at(-1);
  const settings = setup || !box?.owner;
  const blocked =
    !!busy || !box?.enabled || !mailText(draft) || !!(id && !chat) || !!chat?.messages.some((m) => m.uncertain);
  useEffect(() => {
    const el = dialog.current!;
    el.showModal();
    return () => el.close();
  }, []);
  useEffect(() => {
    bottom.current?.scrollIntoView({ block: "nearest" });
  }, [key, last?.id, settings, review]);
  useEffect(() => {
    if (!history && !settings && !review && chat?.unread && !busy && !error) void mailAction(slot, "seen", { id });
  }, [slot, id, chat?.unread, busy, settings, review, error, history]);
  async function send() {
    if (blocked) return;
    const body = mailText(draft);
    const request = crypto.randomUUID();
    const result = await mailAction(slot, "send", { id, body, request, expected: last?.id ?? "", ...(!id && origin ? { origin } : {}) });
    const current = useMail.getState();
    const record = (result ?? current.slots[slot].box)?.threads.find((t) => t.id === (id || request));
    if (!result && !record?.messages.some((m) => m.id === request && m.uncertain)) return;
    if (current.drafts[key] === draft) writeMailDraft(key, "");
    if (current.panel?.slot === slot && current.panel.id === id && !current.panel.setup)
      showMail(slot, id || request);
  }
  return (
    <dialog
      ref={dialog}
      aria-label="Dot chats"
      onCancel={(e) => {
        e.preventDefault();
        if (review) setReview("");
        else closeMail();
      }}
      className="m-auto h-[min(840px,92vh)] w-[min(940px,96vw)] max-w-none max-h-none rounded-2xl border border-line bg-night text-moon shadow-2xl backdrop:bg-black/60 overflow-hidden"
    >
      <div className="flex h-full min-h-0 flex-col">
        <header className="flex flex-wrap items-center gap-2 border-b border-line px-4 py-3">
          {review ? (
            <button className={plain} onClick={() => setReview("")}>
              <ChevronLeft size={16} /> Back to Dot
            </button>
          ) : (
            <>
              <strong className="mr-2 flex items-center gap-2">
                <CircleDot size={18} className="text-gold" />
                Dot chats
              </strong>
              {dotSlots.map((n) => (
                <button
                  key={n}
                  aria-pressed={slot === n}
                  className={n === slot ? primary : plain}
                  onClick={() => { setHistory(false); showMail(n); }}
                >
                  Dot {n}
                </button>
              ))}
              <span className="min-w-0 flex-1 truncate text-xs text-dim">{box?.dot}</span>
              <button
                className={plain}
                title="Check for replies"
                aria-label="Check for replies"
                disabled={!!busy || !box?.enabled}
                onClick={() => void mailAction(slot, "sync")}
              >
                <RefreshCw size={15} className={busy === "sync" ? "animate-spin" : ""} />
              </button>
              <button
                className={plain}
                disabled={!!busy}
                aria-pressed={settings}
                aria-label="Mailbox settings"
                onClick={() => showMail(slot, id, undefined, !settings)}
              >
                <Settings2 size={16} />
              </button>
            </>
          )}
          <button aria-label="Close Dot chats" className={plain + " ml-auto"} onClick={closeMail}>
            <X size={16} />
          </button>
        </header>
        {error && (
          <div role="alert" className="bg-gold/10 text-gold text-sm py-2 px-5">
            {error}
          </div>
        )}
        {review ? (
          <div className="relative min-h-0 flex-1">
            {local(review, (localId) => {
              setReview("");
              closeMail();
              openLocal(localId);
              if (id) void mailAction(slot, "link", { id, local: localId });
            })}
          </div>
        ) : history && !settings ? (
          <History slot={slot} close={() => setHistory(false)} />
        ) : settings ? (
          !box && busy ? (
            <p className="p-6 text-dim">Opening mailbox…</p>
          ) : (
            <div className="flex-1 overflow-auto">
              <Account key={slot + (box?.owner ?? "")} slot={slot} box={box} busy={busy} />
            </div>
          )
        ) : (
          <>
            <nav
              aria-label="Dot conversations"
              className="flex shrink-0 items-center gap-2 overflow-x-auto border-b border-line px-4 py-2"
            >
              <button className={(id ? plain : primary) + " shrink-0"} onClick={() => showMail(slot)}>
                <Plus size={14} /> New
              </button>
              <button className={plain + " shrink-0"} disabled={!!busy || !box.enabled} onClick={() => setHistory(true)}>
                <Mail size={14} /> Import history
              </button>
              {threadOrder(box.threads).map((t) => (
                <button
                  key={t.id}
                  className={(id === t.id ? primary : plain) + " shrink-0 max-w-52"}
                  aria-pressed={id === t.id}
                  title={t.title}
                  onClick={() => showMail(slot, t.id)}
                >
                  {t.unread && (
                    <span aria-label="Unread" className="inline-block size-2 rounded-full bg-current" />
                  )}
                  <span className="truncate">{t.title}</span>
                </button>
              ))}
            </nav>
            <div className="flex items-center gap-2 px-5 py-2 text-xs text-dim">
              <span className="min-w-0 flex-1 truncate">
                {box.enabled ? mailState(chat) : "Paused"}{chat?.original_subject ? " · Imported" : ""}
                {syncedAt && " · Last sync " + stamp(syncedAt)} · {box.owner}
              </span>
              {chat?.local && (
                <button
                  className={plain}
                  onClick={() => {
                    closeMail();
                    openLocal(chat.local!);
                  }}
                >
                  Open local chat
                </button>
              )}
            </div>
            <div className="flex-1 min-h-0 overflow-auto space-y-4 px-5 py-3 select-text">
              {!chat && (
                <div className="mx-auto max-w-sm py-6 text-center">
                  <Mail className="mx-auto text-gold" size={28} />
                  <h3 className="mt-3 text-lg font-medium">Write to Dot {slot}</h3>
                  <p className="mt-2 text-sm leading-relaxed text-dim">
                    Each tab keeps its own email thread. Your Dot can use memory across threads. Ask for a plain
                    text reply in this thread.
                  </p>
                </div>
              )}
              {chat?.messages.map((m) => (
                <article
                  key={m.id}
                  className={"max-w-[88%] rounded-2xl p-4 " + (m.mine ? "ml-auto bg-gold/10" : "bg-raise")}
                >
                  <div className="mb-2 flex flex-wrap items-center gap-2 text-xs text-dim">
                    <strong className="text-moon">{m.mine ? "You" : "Dot " + slot}</strong>
                    {new Date(m.at).toLocaleString()}
                    {m.mine && !m.uncertain && <Check size={12} />}
                  </div>
                  <div dir="auto" className="whitespace-pre-wrap break-words text-sm leading-relaxed">
                    {m.body}
                  </div>
                  {m.uncertain && (
                    <p className="mt-3 text-sm text-gold">
                      Delivery uncertain. Check Sent in Gmail before starting another thread. Automatic retry is
                      off.
                    </p>
                  )}
                  {!m.mine && (
                    <button
                      className={plain + " mt-3 border border-line"}
                      disabled={!!busy}
                      onClick={() => setReview(reviewMail(m.body, crypto.randomUUID()))}
                    >
                      Review with Codex or Claude
                    </button>
                  )}
                </article>
              ))}
              <div ref={bottom} />
            </div>
            <footer className="border-t border-line px-4 py-3 space-y-2">
              <textarea
                className={field}
                rows={3}
                aria-label="Message Dot"
                placeholder="Write an email to your Dot…"
                value={draft}
                disabled={busy === "send"}
                onChange={(e) => writeMailDraft(key, e.target.value)}
              />
              <div className="flex items-center gap-3">
                <p className="flex-1 text-xs leading-relaxed text-dim">
                  {draft.length > 11000 ? [...draft].length + " / 12000 characters. " : ""}Only the text above goes
                  to {box.dot}. {origin && "A reply will be available to review in the requesting chat. "}
                  Email updates every 90 seconds, faster just after sending. Scheduled work and live Dot activity are separate.
                </p>
                <button className={primary + " shrink-0"} disabled={blocked} onClick={() => void send()}>
                  <Send size={14} />
                  {busy === "send" ? "Sending…" : "Send to Dot " + slot}
                </button>
              </div>
            </footer>
          </>
        )}
      </div>
    </dialog>
  );
}

/** Keep verified replies in the source conversation, outside the transcript
 * and the model context until the user asks for a second pass. */
export function DotBriefs({ origin, blocked, draft }: {
  origin: string;
  blocked: boolean;
  draft: (text: string) => void;
}) {
  const slots = useMail(s => s.slots);
  const [open, setOpen] = useState(false);
  const briefs = dotSlots.flatMap(slot =>
    sourceBriefs(slots[slot].box?.threads ?? [], origin).map(thread => ({ slot, thread }))
  ).sort((a, b) => b.thread.messages.at(-1)!.at - a.thread.messages.at(-1)!.at);
  if (!briefs.length) return null;
  const unread = briefs.filter(b => b.thread.unread).length;
  const latest = briefs[0];
  const status = unread ? unread + " new" : mailState(latest.thread);
  return <div className="mb-2 rounded-xl border border-line bg-raise/60 text-xs">
    <button type="button" onClick={() => setOpen(!open)} aria-expanded={open}
      className="flex w-full items-center gap-2 px-3 py-2 text-left text-dim hover:text-moon">
      <Mail size={14} className="shrink-0 text-gold" />
      <strong className="text-moon">Dot research</strong>
      <span className="flex-1 truncate">{latest.thread.title}</span>
      <span className="shrink-0 text-gold">{status}</span>
      <span aria-hidden>{open ? "−" : "+"}</span>
    </button>
    {open && <div className="max-h-48 space-y-2 overflow-auto border-t border-line p-2">
      {briefs.map(({ slot, thread }) => {
        const last = thread.messages.at(-1)!;
        const ready = !last.mine && !thread.messages.some(m => m.uncertain);
        return <div key={slot + ":" + thread.id} className="flex flex-wrap items-center gap-2">
          <button type="button" onClick={() => showMail(slot, thread.id)}
            className="min-w-0 flex-1 truncate text-left text-moon hover:text-gold" title={thread.title}>
            Dot {slot} · {thread.title}
          </button>
          {slots[slot].error && <span className="text-warn">Check connection</span>}
          {ready ? <button type="button" className={plain} disabled={blocked}
            title="Prepare a verification request in this chat. You can edit it before sending."
            onClick={() => {
              const text = reviewing(thread, crypto.randomUUID());
              if (!text) { showMail(slot, thread.id); return; }
              draft(text);
              setOpen(false);
            }}>Draft review here</button> : <span className="text-dim">{mailState(thread)}</span>}
        </div>;
      })}
      <p className="text-dim">{blocked ? "Finish your current draft or attachments first." :
        "Open a title to read the thread. Review drafts stay unsent until you send them."}</p>
    </div>}
  </div>;
}
