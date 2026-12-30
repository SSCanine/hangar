import { useEffect, useRef, useState } from "react";
import { VoiceDevices } from "./VoiceDevicePicker.tsx";
import { conversation, openSkydive } from "./skydive";
import { AudioLines, Mic, MicOff, Orbit, PhoneOff, X } from "lucide-react";
import { createCall, type Host, type Mode } from "./voiceCall.ts";
import { newReplies, stamp, type Message } from "./voiceAudio.ts";

type Props = {
  id: string; session: string; codex: boolean; enabled: boolean; canTalk: boolean;
  messages: Message[] | null; host: Host;
};
const button = "inline-flex h-7 items-center gap-1.5 rounded-md px-2 text-xs text-dim hover:bg-raise hover:text-gold focus-visible:text-gold disabled:opacity-50";

function InputMeter({ name, level, muted, testing }: {
  name: string; level: number; muted: boolean; testing: boolean;
}) {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    const start = Date.now();
    const timer = window.setInterval(() => setSeconds(Math.floor((Date.now() - start) / 1000)), 500);
    return () => window.clearInterval(timer);
  }, []);
  const time = testing ? Math.max(0, 15 - seconds) + "s left"
    : Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
  const value = muted ? 0 : level;
  return <div className="min-w-0 w-full rounded-xl border border-line bg-raise/50 px-3 py-2">
    <div className="flex items-center gap-2">
      {muted ? <MicOff size={14}/> : <Mic size={14} className="text-live"/>}
      <span className={muted ? "text-dim" : "text-live"}>{muted ? "Mic muted" : "Mic on"}</span>
      <span className="min-w-0 truncate text-moon" title={name}>{name}</span>
      <span className="ml-auto whitespace-nowrap tabular-nums text-moon">{time}</span>
    </div>
    <div role="meter" aria-label="Microphone level" aria-valuenow={value} aria-valuemin={0} aria-valuemax={100}
      className="mt-2 h-2 rounded-full bg-line overflow-hidden">
      <div className="h-full bg-live transition-[width] duration-150 motion-reduce:transition-none" style={{ width: value + "%" }} />
    </div>
  </div>;
}

export function VoiceLink({ id, session, codex, enabled, canTalk, messages, host }: Props) {
  const [open, setOpen] = useState(false);
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const [input, setInput] = useState("");
  const [check, setCheck] = useState("");
  const [level, setLevel] = useState(0);
  const [muted, setMuted] = useState(false);
  const [history, setHistory] = useState<string[]>([]);
  const [lines, setLines] = useState<string[]>([]);
  const [partial, setPartial] = useState<Record<string, string>>({});
  const [unsent, setUnsent] = useState("");
  const active = useRef<ReturnType<typeof createCall> | null>(null);
  const tail = useRef("");
  const captions = useRef<HTMLDivElement>(null);
  const available = useRef(enabled);
  available.current = enabled;
  const latest = useRef(host);
  latest.current = host;

  function end(reason = "") {
    active.current?.stop();
    active.current = null;
    if (conversation.current?.id === id && conversation.current.session === session) conversation.current = undefined;
    setStatus("");
    setMuted(false);
    setLevel(0);
    setInput("");
    setPartial({});
    setError(reason);
  }

  useEffect(() => {
    const hide = () => { if (document.hidden) end(); };
    const escape = (e: KeyboardEvent) => { if (e.key === "Escape" && active.current) end(); };
    document.addEventListener("visibilitychange", hide);
    window.addEventListener("pagehide", endCall);
    window.addEventListener("keydown", escape);
    function endCall() { end(); }
    return () => {
      end();
      document.removeEventListener("visibilitychange", hide);
      window.removeEventListener("pagehide", endCall);
      window.removeEventListener("keydown", escape);
    };
  }, [id, session]);
  useEffect(() => {
    if (!enabled) { end(); setOpen(false); }
  }, [enabled]);

  useEffect(() => {
    if (!messages?.length) return;
    if (active.current?.mode === "local" && tail.current) {
      for (const m of newReplies(messages, tail.current)) latest.current.say(m.text);
    }
    tail.current = stamp(messages[messages.length - 1]);
  }, [messages]);
  useEffect(() => {
    if (captions.current) captions.current.scrollTop = captions.current.scrollHeight;
  }, [partial, lines]);

  function start(mode: Mode) {
    if (active.current || !enabled || (mode !== "test" && !canTalk)) return;
    conversation.current?.close();
    conversation.current = { id, session, close: end };
    setStatus("Starting");
    setCheck("");
    setError("");
    if (mode !== "test") {
      setLines([]);
      setHistory([]);
      setUnsent("");
    }
    const call = createCall(id, session, mode, { ...host, send: text => available.current && latest.current.send(text) }, {
      end, checked: detected => setCheck(detected
        ? "Mic check finished. Input detected. The mic is off."
        : "Mic check finished. Very little input. Check the mic selection and mute switch. The mic is off."),
      status: setStatus, input: setInput, level: setLevel, recover: setUnsent,
      caption(role, text, final) {
        setPartial(old => ({ ...old, [role]: final ? "" : text }));
        if (final && text && mode === "native") {
          setLines(old => [...old, (role === "user" ? "You · " : "ChatGPT · ") + text]);
        }
      },
    });
    active.current = call;
    void call.start();
  }

  if (!codex && !enabled && !unsent) return null;
  const speaking = !!status;
  return <div className="mb-1 text-xs text-dim">
    <div className="flex items-center gap-1 flex-wrap">
      {enabled && !speaking && <button type="button" className={button} aria-expanded={open}
        title="Hands-free conversation in this chat" onClick={() => { setOpen(!open); setError(""); if (open) setLines([]); }}>
        <AudioLines size={15} /> Voice
      </button>}
      {speaking && <>
        {input && <InputMeter name={input} level={level} muted={muted} testing={active.current?.mode === "test"}/>}
        <span role="status" className="inline-flex items-center gap-2 text-moon px-2">
          <span className={muted || !input ? "rounded-full size-2 bg-dim" : "rounded-full size-2 bg-live animate-pulse"} />
          {active.current?.mode === "native" ? "ChatGPT" : active.current?.mode === "test" ? "Mic check" : "Local mic"} · {status}
        </span>
        <button type="button" className={button} onClick={() => { active.current?.mute(!muted); setMuted(!muted); }}>
          {muted ? <MicOff size={14}/> : <Mic size={14}/>} {muted ? "Unmute" : "Mute"}
        </button>
        <button type="button" className={button + " text-bad"} title="Hang up (Esc). Work already sent continues."
          onClick={() => end()}><PhoneOff size={14}/> End</button>
      </>}
      {codex && !speaking && <button type="button" className={button + " ml-auto"}
        title="Open Skydive in ChatGPT for Windows. Starts separately without this chat."
        aria-label="Open Skydive" onClick={() => {
          setError("");
          void openSkydive().catch(e => setError(String(e)));
        }}><Orbit size={14}/> Skydive</button>}
    </div>
    {open && enabled && !speaking && <div className="max-h-[36vh] overflow-y-auto rounded-lg border border-line bg-raise/50 p-2 mb-2 leading-5">
      {check && <p role="status" className="text-moon mb-1">{check}</p>}
      <VoiceDevices preferred={host.microphone} />
      <button type="button" className={button + " bg-raise text-moon mb-1"} onClick={() => start("test")}>
        <Mic size={14}/> Test mic
      </button> <span>15 seconds, level only. Nothing is sent.</span>
      <p>Use headphones. Speech sends automatically to this chat. Talk over a reply to interrupt the audio. Sent work can continue.</p>
      {codex && <p>ChatGPT Live sends mic audio through this chat’s Codex account and uses its voice allowance. Availability varies.</p>}
      {!codex && <p>In this Claude Code chat, local speech waits for a pause. Claude’s own voice opens in a separate conversation.</p>}
      <p>Local speech sends transcribed text to {codex ? "Codex" : "Claude"} after each pause and reads replies aloud.</p>
      <div className="flex gap-1 flex-wrap mt-1">
        {codex && <button type="button" className={button + " bg-gold/10 text-gold"} disabled={!canTalk} onClick={() => start("native")}>Start ChatGPT Live</button>}
        <button type="button" className={button + " text-moon bg-raise"} disabled={!canTalk} onClick={() => start("local")}>Start local speech</button>
        {!codex && <button type="button" className={button}
          title="Open a separate Claude conversation and select Talk to Claude. This chat stays here."
          onClick={() => void host.openClaude().catch(() => setError("Could not open Claude."))}>
          Open Claude separately ↗
        </button>}
        {codex && host.history && <button type="button" className={button} onClick={() => {
          if (history.length) return setHistory([]);
          void host.history?.().then(rows => {
            setHistory(rows);
            setError(rows.length ? "" : "No saved voice turns available yet.");
          }).catch(() => setError("Saved voice turns are unavailable for this chat."));
        }}>{history.length ? "Hide" : "Show"} saved voice turns</button>}
        {!canTalk && <span>Finish pending messages and plans first.</span>}
      </div>
    </div>}
    {open && !speaking && history.length > 0 && <div className="max-h-36 overflow-auto px-2 text-moon">
      {history.map((line, i) => <p key={i}>{line}</p>)}
    </div>}
    {(lines.length > 0 || partial.user || partial.assistant) && <div ref={captions} className="max-h-28 overflow-auto text-sm text-moon py-1 px-2 bg-raise/50 rounded-lg">
      {lines.map((line, i) => <p key={i}>{line}</p>)}
      {partial.user && <p className="text-gold">You · {partial.user}</p>}
      {partial.assistant && <p>ChatGPT · {partial.assistant}</p>}
    </div>}
    {error && <p role="alert" className="text-warn px-2">{error}</p>}
    {unsent && <div className="flex gap-2 text-moon">Unsent · {unsent}<button aria-label="Dismiss unsent text" onClick={() => setUnsent("")}><X size={13}/></button></div>}
  </div>;
}
