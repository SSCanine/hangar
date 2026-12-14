// The voice hotkey's settings (src-tauri/src/voice.rs, voice.json in the app data folder).

export interface VoiceSettings {
  enabled: boolean;
  /** Accelerator text, e.g. "Ctrl+Alt+Space". */
  hotkey: string;
  /** One key or mouse button that works like the hotkey ("Mouse4", "F13"); "" = none. */
  ptt_button: string;
  /** The speech server's address; Hangar starts its own at the default one. */
  server: string;
  /** Part of the mic's name; "" = the Windows default mic. */
  mic: string;
  send_delay_ms: number;
  auto_stop_ms: number;
  read_back: boolean;
  sounds: boolean;
  /** Names to spell right, or "heard => meant" fixes. */
  vocabulary: string[];
}

export interface VoiceStatus {
  settings: VoiceSettings;
  error: string | null;
}

export const VOICE_SERVER = "http://127.0.0.1:3621";

export const VOICE_DEFAULTS: VoiceSettings = {
  enabled: false,
  hotkey: "Ctrl+Alt+Space",
  ptt_button: "",
  server: VOICE_SERVER,
  mic: "",
  send_delay_ms: 2500,
  auto_stop_ms: 1600,
  read_back: true,
  sounds: true,
  vocabulary: [],
};

export const VOICE_KEYS = ["Ctrl+Alt+Space", "Ctrl+Shift+Space", "Alt+Backquote", "F13", "Ctrl+Alt+V"];

export const VOICE_DELAYS = [
  { ms: 0, name: "Right away" },
  { ms: 1500, name: "1.5 s" },
  { ms: 2500, name: "2.5 s" },
  { ms: 4000, name: "4 s" },
];

/** The cues the Rust side asks the main window to play (public/sounds/voice-<cue>.wav). */
export const VOICE_CUES = ["start", "stop", "sent", "cancel"] as const;

export function cueUrl(name: string): string | null {
  return (VOICE_CUES as readonly string[]).includes(name) ? `/sounds/voice-${name}.wav` : null;
}

/** Settings' vocabulary box: one entry per line, blanks dropped. */
export function vocabFromText(text: string): string[] {
  return text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);
}

/** Chats you just spoke to: their next reply is read aloud. Session id -> stop waiting at (ms). */
export const VOICE_WATCH_MS = 2 * 60 * 60 * 1000;

export function watchReply(watch: Map<string, number>, sessionId: string, now: number) {
  if (sessionId) watch.set(sessionId, now + VOICE_WATCH_MS);
}

/** True once for a new reply from a chat you spoke to, while it is still being waited for. */
export function takeReply(watch: Map<string, number>, sessionId: string | undefined, now: number): boolean {
  const until = watch.get(sessionId ?? "");
  if (until === undefined) return false;
  watch.delete(sessionId ?? "");
  return until > now;
}
