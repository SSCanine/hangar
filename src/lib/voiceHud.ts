// What the voice HUD shows for each step voice.rs reports (`voice://hud` events).

export type HudPhase = "starting" | "listening" | "transcribing" | "countdown" | "sending" | "sent" | "cancelled" | "nothing" | "error";

export interface HudState {
  phase: HudPhase;
  gen?: number;
  text?: string;
  level?: number;
  seconds?: number;
  hands_free?: boolean;
  device?: string;
  /** Where it is going: "Reply -> shop: coupon flow". */
  label?: string;
  note?: string;
  ms?: number;
  error?: string;
  /** The key or button to name in "press ... to cancel". */
  hotkey?: string;
  /** The stop key, while Hangar holds it. */
  stop_key?: string;
  /** It wasn't sent, and it is kept. */
  kept?: boolean;
}

export type HudTone = "live" | "gold" | "dim" | "bad";

export function hudStatus(s: HudState): { label: string; tone: HudTone } {
  const KEY = s.hotkey || "the key";
  switch (s.phase) {
    case "starting":
      return { label: "Waking up speech...", tone: "dim" };
    case "listening":
      return { label: (s.hands_free ? `Listening: stop talking or press ${KEY} to send` : "Listening: let go to send") + (s.stop_key ? `, ${s.stop_key} to stop` : ""), tone: "live" };
    case "transcribing":
      return { label: "Getting every word...", tone: "gold" };
    case "countdown":
      return { label: `Sending: press ${s.stop_key || KEY} to stop it`, tone: "gold" };
    case "sending":
      return { label: "Sending...", tone: "gold" };
    case "sent":
      return { label: s.note && s.note !== "sent" ? `Sent (${s.note})` : "Sent", tone: "live" };
    case "cancelled":
      return { label: s.kept ? "Stopped, not sent. It's kept in Hangar" : "Cancelled, nothing sent", tone: "dim" };
    case "nothing":
      return { label: "Didn't hear anything", tone: "dim" };
    case "error":
      return { label: s.error || "Something went wrong", tone: "bad" };
  }
}

const AFTER_KEY_UP: HudPhase[] = ["transcribing", "countdown", "sending"];
const KEEP_TEXT: HudPhase[] = ["transcribing", "sending", "sent", "cancelled", "error"];

/** The next HUD state from an event, keeping the words on screen through the steps that
    don't resend them, and ignoring live text that arrives after the key came up. */
export function mergeHud(prev: HudState, payload: HudState): HudState {
  if (payload.phase === "listening" && payload.gen === prev.gen && AFTER_KEY_UP.includes(prev.phase)) return prev;
  const next = { ...payload };
  if (next.text === undefined && KEEP_TEXT.includes(next.phase)) next.text = prev.text;
  if (next.phase === "listening" && next.gen !== prev.gen) next.text = next.text ?? "";
  if (next.phase === "listening" && next.text === undefined) next.text = prev.text;
  return next;
}
