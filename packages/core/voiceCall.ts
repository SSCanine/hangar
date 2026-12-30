import { Channel, invoke } from "@tauri-apps/api/core";
import { detector, wav } from "./voiceAudio.ts";
import processorUrl from "./voiceInput.js?url";

export type Mode = "local" | "native";
export type Host = {
  transcribe(audio: string): Promise<string>;
  ready(): Promise<boolean>;
  playing(): boolean;
  interrupt(): void;
  send(text: string): boolean;
  say(text: string): void;
  openClaude(): Promise<void>;
  history?(): Promise<string[]>;
};
type Event = { kind: string; role?: string; text?: string; sdp?: string };
type Hooks = {
  status(s: string): void;
  caption(who: string, text: string, final: boolean): void;
  end(reason?: string): void;
  recover(text: string): void;
};

export function createCall(id: string, session: string, mode: Mode, host: Host, hooks: Hooks) {
  const key = crypto.randomUUID();
  let mic: MediaStream | undefined, peer: RTCPeerConnection | undefined;
  let audio: HTMLAudioElement | undefined, context: AudioContext | undefined;
  let privacy = 0, timer = 0, heartbeat = 0, generation = 0, segment = 0;
  let active = true, muted = false, gate = detector();
  const fail = (reason: string) => { if (active) hooks.end(reason); };
  function stop() {
    if (!active) return;
    active = false;
    window.clearTimeout(timer);
    window.clearInterval(heartbeat);
    window.clearInterval(privacy);
    mic?.getTracks().forEach(t => t.stop());
    if (audio) { audio.pause(); audio.srcObject = null; }
    peer?.close();
    void context?.close();
    host.interrupt();
    if (heartbeat) void invoke("voice_presence", { key, end: true }).catch(() => {});
  }

  function mute(value: boolean) {
    muted = value;
    generation++;
    gate = detector();
    mic?.getTracks().forEach(t => t.enabled = !value);
    hooks.caption("user", "", false);
    hooks.status(value ? "Muted" : "Listening");
  }

  async function native(stream: MediaStream) {
    const pc = peer = new RTCPeerConnection();
    pc.addTrack(stream.getAudioTracks()[0], stream);
    pc.createDataChannel("oai-events");
    const speaker = audio = new Audio();
    pc.ontrack = e => {
      if (!active) return;
      speaker.srcObject = e.streams[0] ?? new MediaStream([e.track]);
      void speaker.play().catch(() => fail("Could not play voice audio."));
    };
    pc.onconnectionstatechange = () => {
      if (!active) return;
      if (pc.connectionState === "connected") {
        window.clearTimeout(timer);
        hooks.status(muted ? "Muted" : "Listening");
      } else if (["failed", "disconnected", "closed"].includes(pc.connectionState)) {
        fail("Voice disconnected.");
      }
    };
    timer = window.setTimeout(() => fail("Could not connect. Check voice access or use local speech."), 30000);
    await pc.setLocalDescription(await pc.createOffer());
    if (!active) return;
    const events = new Channel<Event>();
    const partial = new Map<string, string>();
    events.onmessage = e => {
      if (!active) return;
      if (e.kind === "sdp" && e.sdp) {
        void pc.setRemoteDescription({ type: "answer", sdp: e.sdp })
          .catch(() => fail("The voice connection could not be negotiated."));
      } else if (e.kind === "closed") hooks.end();
      else if (e.kind === "error") fail("Codex voice unavailable. Check sign-in and voice access.");
      else if (e.role && e.text !== undefined) {
        const done = e.kind === "transcript/done";
        const text = done ? e.text : (partial.get(e.role) ?? "") + e.text;
        partial.set(e.role, done ? "" : text);
        hooks.caption(e.role, text, done);
      }
    };
    heartbeat = window.setInterval(() => {
      void invoke("voice_presence", { key, end: false }).catch(() => fail("Voice disconnected."));
    }, 4000);
    await invoke("voice_connect", { id, key, sdp: pc.localDescription?.sdp, events });
    if (active) hooks.end();
  }

  async function local(stream: MediaStream) {
    const ctx = context = new AudioContext({ sampleRate: 16000 });
    await ctx.audioWorklet.addModule(processorUrl);
    if (!active) return;
    await ctx.resume();
    if (!active) return;
    const node = new AudioWorkletNode(ctx, "voice-input");
    let jobs = Promise.resolve(), backlog = 0;
    node.port.onmessage = ({ data }: MessageEvent<Float32Array>) => {
      if (!active || muted) return;
      const { start, final, audio: blocks, overflow } = gate(data, host.playing());
      if (start) {
        segment++;
        host.interrupt();
        hooks.caption("user", "", false);
        hooks.status("Hearing you");
      }
      if (overflow) return fail("Long speech paused. Please break it into shorter turns.");
      if (final) hooks.status(blocks ? "Transcribing" : "Listening");
      if (!blocks || (!final && backlog)) return;
      if (backlog >= 4) return fail("Transcription fell behind. Please try again.");
      const token = generation, part = segment;
      backlog++;
      jobs = jobs.then(async () => {
        if (!active || token !== generation || (!final && part !== segment)) return;
        const text = (await host.transcribe(wav(blocks, ctx.sampleRate))).trim();
        if (!active || token !== generation) return;
        if (part === segment) {
          hooks.caption("user", text, !!final);
          if (final) hooks.status("Listening");
        }
        if (final && text) {
          try { await personal(); } catch { return fail("Voice stopped. Check whether the chat is shared."); }
          if (!active || token !== generation || host.send(text)) return;
          hooks.recover(text);
          fail("Voice paused. Review the unsent text before continuing.");
        }
      }).catch(() => fail("Local transcription failed. Check the speech server."))
        .finally(() => { backlog--; });
    };
    node.onprocessorerror = () => fail("The microphone stopped working.");
    ctx.createMediaStreamSource(stream).connect(node).connect(ctx.destination);
    hooks.status(muted ? "Muted" : "Listening");
  }

  async function personal() {
    await invoke("voice_private", { id, session });
  }

  async function start() {
    try {
      await personal();
      if (!active) return;
      privacy = window.setInterval(() => {
        void personal().catch(() => fail("Voice stopped. Check whether the chat is shared."));
      }, 4000);
      if (mode === "local" && !(await host.ready())) return fail("Start the local speech server first.");
      if (!active) return;
      hooks.status("Opening mic");
      mic = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true, channelCount: 1 },
      });
      if (!active) { mic.getTracks().forEach(t => t.stop()); return; }
      mic.getTracks().forEach(t => {
        t.enabled = !muted;
        t.onended = () => fail("Microphone disconnected.");
      });
      hooks.status("Connecting");
      if (mode === "native") await native(mic);
      else await local(mic);
    } catch (e) {
      fail(typeof e === "string" ? e : "Voice could not start. Check the microphone and desktop permissions.");
    }
  }
  return { start, mute, stop, mode };
}
