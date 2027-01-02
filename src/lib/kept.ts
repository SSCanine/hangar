// Spoken messages Hangar kept (src-tauri/src/voice_keep.rs).

export interface Kept {
  /** When it started (epoch ms). */
  id: string;
  state: "recording" | "sending" | "sent" | "unsent";
  reason: string;
  text: string;
  rough: boolean;
  seconds: number;
  to: { id: string; title: string; project: string } | null;
  /** You said that chat's name: it isn't offered to another one. */
  named?: boolean;
  seen: boolean;
  sound: boolean;
}

/** The card above the message box shows one this long. After that it is only in Settings. */
export const OFFER_MS = 12 * 60 * 60 * 1000;

/** The newest message that reached no chat and wasn't put away. */
export function offered(list: Kept[], now: number): Kept | undefined {
  return list.find((k) => k.state === "unsent" && !k.seen && !!k.text && now - Number(k.id) < OFFER_MS);
}

export const KEEP_CHOICES = [
  { days: 1, name: "1 day" },
  { days: 3, name: "3 days" },
  { days: 7, name: "7 days" },
  { days: 30, name: "30 days" },
  { days: -1, name: "Until I delete them" },
  { days: 0, name: "Don't keep them" },
];

export function length(seconds: number): string {
  const s = Math.round(seconds);
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, "0")}s`;
}

export function fate(k: Kept): string {
  const to = k.to?.title || k.to?.project;
  switch (k.state) {
    case "recording":
      return "Recording";
    case "sending":
      return "Sending";
    case "sent":
      return to ? `Sent to ${to}` : "Sent";
    case "unsent":
      return k.reason || "Not sent";
  }
}

/** "285 MB". */
export function size(bytes: number): string {
  const mb = bytes / 2 ** 20;
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : mb >= 10 ? `${Math.round(mb)} MB` : mb >= 0.1 ? `${mb.toFixed(1)} MB` : `${Math.ceil(bytes / 1024)} KB`;
}
