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
  /** "Tell garden planner to ..." goes to the chat with that name. */
  by_name: boolean;
  auto_stop_ms: number;
  read_back: boolean;
  sounds: boolean;
  /** Names to spell right, or "heard => meant" fixes. */
  vocabulary: string[];
  /** Ends a recording or a voice call without sending; "" = none. */
  stop_hotkey: string;
  /** Days spoken messages are kept: 0 = not at all, -1 = until deleted. */
  keep_days: number;
  /** Where they are kept; "" = Hangar's own data folder. */
  keep_dir: string;
  /** Old messages are deleted for good instead of going to the Recycle Bin. */
  keep_skip_bin: boolean;
  /** voice.rs keeps this one: the folder before, while messages still come over from it. */
  keep_from: string;
}

export interface VoiceStatus {
  settings: VoiceSettings;
  error: string | null;
  /** The folder spoken messages are in right now. */
  folder: string;
}

/** What Learn came to (voice.rs). */
export interface HotkeyCheck {
  combo: string | null;
  cancelled: boolean;
  error: string | null;
  warning: string | null;
}

export const VOICE_SERVER = "http://127.0.0.1:3621";

export const VOICE_DEFAULTS: VoiceSettings = {
  enabled: false,
  hotkey: "Ctrl+Alt+Space",
  ptt_button: "",
  server: VOICE_SERVER,
  mic: "",
  send_delay_ms: 2500,
  by_name: true,
  auto_stop_ms: 1600,
  read_back: true,
  sounds: true,
  vocabulary: [],
  stop_hotkey: "F9",
  keep_days: 3,
  keep_dir: "",
  keep_skip_bin: false,
  keep_from: "",
};

export const VOICE_KEYS = ["Ctrl+Alt+Space", "Ctrl+Shift+Space", "MediaPlayPause", "F13"];
export const STOP_KEYS = ["F9", "F10", "Pause", ""];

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
