import { useEffect, useRef, useState, type ReactNode } from "react";
import { VoiceDevices } from "./VoiceDevicePicker.tsx";
import { conversation, openSkydive } from "./skydive";
import { AudioLines, Mic, MicOff, Orbit, PhoneOff, X } from "lucide-react";
import { createCall, type Host, type Mode } from "./voiceCall.ts";
import { newReplies, stamp, type Message } from "./voiceAudio.ts";

type Props = {
  id: string; session: string; codex: boolean; enabled: boolean; canTalk: boolean;
  messages: Message[] | null; host: Host;
  /** A chat with a local model: its name, where it runs, and the app's own choices. The app then passes
   *  no `messages` and reads the answers aloud itself, while they are being written. */
  model?: { name: string; where: string; setup?: ReactNode };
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

export function VoiceLink({ id, session, codex, enabled, canTalk, messages, host, model }: Props) {
  const [open, setOpen] = useState(false);
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const [input, setInput] = useState("");
  const [check, setCheck] = useState("");
  const [level, setLevel] = useState(0);
  const [muted, setMuted] = useState(false);
  const [unsent, setUnsent] = useState("");
  const active = useRef<ReturnType<typeof createCall> | null>(null);
  const tail = useRef("");
  // What is being said right now with local speech, in case the call ends before it is sent.
  const saying = useRef("");
  const waiting = useRef("");
  const available = useRef(enabled);
  available.current = enabled;
  const latest = useRef(host);
  latest.current = host;

  function end(reason = "") {
    if (active.current) {
      const left = [waiting.current, saying.current].map(t => t.trim()).filter(Boolean).join(" ");
      if (left) latest.current.unsent?.(left, "The voice call ended before it was sent");
      latest.current.live?.(false);
    }
    saying.current = waiting.current = "";
    active.current?.stop();
    active.current = null;
    if (conversation.current?.id === id && conversation.current.session === session) conversation.current = undefined;
    setStatus("");
    setMuted(false);
    setLevel(0);
    setInput("");
    latest.current.caption?.();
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
  function start(mode: Mode) {
    if (active.current || !enabled || (mode !== "test" && !canTalk)) return;
    conversation.current?.close();
    conversation.current = { id, session, close: end };
    setStatus("Starting");
    setCheck("");
    setError("");
    if (mode !== "test") {
      latest.current.beginCaptions?.();
      setUnsent("");
    }
    const call = createCall(id, session, mode, { ...host, send(text) {
      const taken = available.current && latest.current.send(text);
      if (taken) waiting.current = "";
      return taken;
    } }, {
      end, checked: detected => setCheck(detected
        ? "Mic check finished. Input detected. The mic is off."
        : "Mic check finished. Very little input. Check the mic selection and mute switch. The mic is off."),
      status: setStatus, input: setInput, level: setLevel,
      // Finished words wait here until the chat has taken them.
      heard(text) { waiting.current = text; },
      recover(text) {
        waiting.current = "";
        setUnsent(text);
        latest.current.unsent?.(text, "The chat couldn't take it");
      },
      caption(role, text, final) {
        if (role !== "user" && role !== "assistant") return;
        if (mode === "local" && role === "user") {
          // The next sentence began before this one was read for good.
          if (!final && !text && saying.current) waiting.current = saying.current;
          saying.current = final ? "" : text;
        }
        // Local final text goes through the existing typed outbox exactly once.
        latest.current.caption?.({ role, text: mode === "local" && final ? "" : text, final });
      },
    });
    active.current = call;
    latest.current.live?.(true);
    void call.start();
  }

  if (!codex && !enabled && !unsent) return null;
  const speaking = !!status;
  return <div className="mb-1 text-xs text-dim">
    <div className="flex items-center gap-1 flex-wrap">
      {enabled && !speaking && <button type="button" className={button} aria-expanded={open}
        title="Hands-free conversation in this chat" onClick={() => { setOpen(!open); setError(""); }}>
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
      {model ? <>
        <p>Use headphones. What you say goes to this chat when you pause. Talk over an answer to stop it.</p>
        <p>You talk with <b className="text-moon break-all">{model.name}</b>. Answers are short and read aloud while they are written. {model.where}</p>
        {model.setup}
      </> : <p>Use headphones. Speech sends automatically to this chat. Talk over a reply to interrupt the audio. Sent work can continue.</p>}
      {codex && <p>ChatGPT Live sends mic audio through this chat’s Codex account and uses its voice allowance. Availability varies.</p>}
      {!codex && !model && <p>In this Claude Code chat, local speech waits for a pause. Claude’s own voice opens in a separate conversation.</p>}
      {!model && <p>Local speech sends transcribed text to {codex ? "Codex" : "Claude"} after each pause and reads replies aloud.</p>}
      <div className="flex gap-1 flex-wrap mt-1">
        {codex && <button type="button" className={button + " bg-gold/10 text-gold"} disabled={!canTalk} onClick={() => start("native")}>Start ChatGPT Live</button>}
        <button type="button" className={button + " text-moon bg-raise"} disabled={!canTalk} onClick={() => start("local")}>{model ? "Start talking" : "Start local speech"}</button>
        {!codex && !model && <button type="button" className={button}
          title="Open a separate Claude conversation and select Talk to Claude. This chat stays here."
          onClick={() => void host.openClaude().catch(() => setError("Could not open Claude."))}>
          Open Claude separately ↗
        </button>}
        {!canTalk && <span>Finish pending messages and plans first.</span>}
      </div>
    </div>}
    {error && <p role="alert" className="text-warn px-2">{error}</p>}
    {unsent && <div className="flex gap-2 text-moon">Unsent · {unsent}<button aria-label="Dismiss unsent text" onClick={() => setUnsent("")}><X size={13}/></button></div>}
  </div>;
}
