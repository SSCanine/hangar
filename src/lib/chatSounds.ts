// Chat sounds: a sound for each chat color, for chats without one, and for each Crew friend. The Claude
// Code hook plays a chat's sound (also while Hangar is closed): it reads the choices from notify.json
// and the files from public/sounds/catalog.json, which lists the same sounds as this file.

export interface ChatSound {
  id: string;
  label: string;
  /** In public/sounds. */
  file: string;
}

const made = (id: string, label: string): ChatSound => ({ id, label, file: `chat-${id}.wav` });

export const SOUNDS: ChatSound[] = [
  { id: "bell", label: "Bell", file: "bell-done.wav" },
  { id: "marimba", label: "Marimba", file: "marimba-done.wav" },
  { id: "glass", label: "Glass", file: "glass-done.wav" },
  made("music-box", "Music box"),
  made("kalimba", "Kalimba"),
  made("harp", "Harp"),
  made("vibraphone", "Vibraphone"),
  made("celesta", "Celesta"),
  made("steel-drum", "Steel drum"),
  made("singing-bowl", "Singing bowl"),
  made("crystal", "Crystal"),
  made("wind-chimes", "Wind chimes"),
  made("temple-gong", "Temple gong"),
  made("wood-blocks", "Wood blocks"),
  made("raindrops", "Raindrops"),
  made("bubbles", "Bubbles"),
  made("songbird", "Songbird"),
  made("owl", "Owl"),
  made("flute", "Flute"),
  made("soft-keys", "Soft keys"),
  made("sunrise", "Sunrise"),
  made("pizzicato", "Pizzicato"),
  made("guitar", "Guitar"),
  made("pixel", "Pixel"),
  made("coin", "Coin"),
  made("twinkle", "Twinkle"),
  made("heartbeat", "Heartbeat"),
];

/** The key for chats without a color. */
export const PLAIN = "plain";

/** Out of the box every color is a different instrument; chats without one keep the chime style. */
export const DEFAULT_COLOR_SOUNDS: Record<string, string> = {
  red: "steel-drum",
  orange: "kalimba",
  yellow: "music-box",
  green: "raindrops",
  blue: "vibraphone",
  purple: "singing-bowl",
  pink: "harp",
};

/** `sounds` with one choice changed; null takes it off (the usual chime plays). */
export function withSound(sounds: Record<string, string>, key: string, sound: string | null): Record<string, string> {
  const next = { ...sounds };
  if (sound === null) delete next[key];
  else next[key] = sound;
  return next;
}

/** What the hook reads from notify.json. */
export function hookSettings(s: { chime: boolean; chimeWaiting: boolean; chimeStyle: string; popups: boolean; colorSounds: Record<string, string> }) {
  return { chime: s.chime, chime_waiting: s.chimeWaiting, style: s.chimeStyle, toast: s.popups, colors: s.colorSounds };
}
