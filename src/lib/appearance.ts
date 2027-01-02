// Appearance: color palette, font, text size, a simpler layout and calmer motion.
// Kept per computer in localStorage and applied to <html> before the first paint, so the app
// never flashes the default look. Colors are the Tailwind theme variables (--color-night, ...),
// so every utility class follows the palette without touching components.
//   html[data-simple]      hides anything marked data-advanced (see styles.css)
//   html[data-motion=calm] stops animations and transitions
import { useSyncExternalStore } from "react";

const TOKENS = ["night", "panel", "raise", "line", "moon", "dim", "faint", "gold", "live", "warn", "bad"] as const;
type Token = (typeof TOKENS)[number];

export interface Palette {
  id: string;
  name: string;
  hint: string;
  light?: boolean;
  /** Empty for the built-in look (the values in styles.css). */
  colors: Partial<Record<Token, string>>;
}

export const PALETTES: Palette[] = [
  {
    id: "midnight", name: "Midnight", hint: "the original: deep blue and gold",
    colors: {},
  },
  {
    id: "dusk", name: "Dusk", hint: "warm plum with peach",
    colors: { night: "#1d1626", panel: "#251c31", raise: "#31253f", line: "#3f3050", moon: "#f5ecf6", dim: "#b8a3c4", faint: "#806d8f", gold: "#ffb38a", live: "#7ee0b5", warn: "#ffc06b", bad: "#ff7a95" },
  },
  {
    id: "forest", name: "Forest", hint: "soft greens, easy on the eyes",
    colors: { night: "#111a16", panel: "#16221d", raise: "#1e2d27", line: "#2a3c34", moon: "#e6f2ea", dim: "#9db5a8", faint: "#667c70", gold: "#e9c46a", live: "#74e3a4", warn: "#f4a261", bad: "#ef7b7b" },
  },
  {
    id: "rose", name: "Rose", hint: "dark rose with pink",
    colors: { night: "#1f1418", panel: "#2a1b21", raise: "#36232b", line: "#472e39", moon: "#fbe9ef", dim: "#cba4b3", faint: "#906c7b", gold: "#ff9ebd", live: "#7fe0b0", warn: "#ffb86b", bad: "#ff6f7d" },
  },
  {
    id: "daylight", name: "Daylight", hint: "light background, dark text", light: true,
    colors: { night: "#f3f1ec", panel: "#ffffff", raise: "#e9e6ef", line: "#d6d2e0", moon: "#1d1b2a", dim: "#504d65", faint: "#86839b", gold: "#a8650f", live: "#1a8f57", warn: "#b85d07", bad: "#c9304a" },
  },
  {
    id: "contrast", name: "High contrast", hint: "black and white, bright accents",
    colors: { night: "#000000", panel: "#0b0b0b", raise: "#1c1c1c", line: "#6a6a6a", moon: "#ffffff", dim: "#e2e2e2", faint: "#b4b4b4", gold: "#ffd34d", live: "#4dff9a", warn: "#ffab40", bad: "#ff6b7a" },
  },
];

export interface FontChoice {
  id: string;
  name: string;
  /** Empty for the built-in font. */
  stack: string;
}

export const FONTS: FontChoice[] = [
  { id: "brand", name: "Hangar", stack: "" },
  { id: "system", name: "System", stack: '"Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif' },
  { id: "readable", name: "Easy to read", stack: 'Verdana, Tahoma, "Segoe UI", sans-serif' },
  { id: "book", name: "Book", stack: 'Georgia, Cambria, "Times New Roman", serif' },
  { id: "mono", name: "Typewriter", stack: '"Cascadia Mono", Consolas, "Courier New", monospace' },
];

export const SIZES = [
  { id: "s", name: "Small", zoom: 0.9 },
  { id: "m", name: "Normal", zoom: 1 },
  { id: "l", name: "Large", zoom: 1.12 },
  { id: "xl", name: "Larger", zoom: 1.25 },
  { id: "xxl", name: "Largest", zoom: 1.4 },
] as const;

export interface Appearance {
  palette: string;
  font: string;
  size: string;
  /** Simple layout: hides the extras marked data-advanced. */
  simple: boolean;
  /** Calm motion: no animations or transitions. */
  calm: boolean;
  /** Notes as a button of its own in the side panel. It is a tab of Tasks either way. */
  railNotes: boolean;
  /** A short list of the current chats in the side panel. */
  railChats: boolean;
}

export const DEFAULT_APPEARANCE: Appearance = { palette: "midnight", font: "brand", size: "m", simple: false, calm: false, railNotes: false, railChats: false };

const KEY = "hangar.appearance";

/** Reads a saved appearance, keeping only values this version knows. */
export function parseAppearance(raw: string | null): Appearance {
  let v: Partial<Appearance> = {};
  try {
    v = raw ? JSON.parse(raw) : {};
  } catch {
    v = {};
  }
  const d = DEFAULT_APPEARANCE;
  return {
    palette: PALETTES.some((p) => p.id === v.palette) ? v.palette! : d.palette,
    font: FONTS.some((f) => f.id === v.font) ? v.font! : d.font,
    size: SIZES.some((s) => s.id === v.size) ? v.size! : d.size,
    simple: typeof v.simple === "boolean" ? v.simple : d.simple,
    calm: typeof v.calm === "boolean" ? v.calm : d.calm,
    railNotes: typeof v.railNotes === "boolean" ? v.railNotes : d.railNotes,
    railChats: typeof v.railChats === "boolean" ? v.railChats : d.railChats,
  };
}

function read(): Appearance {
  try {
    return parseAppearance(localStorage.getItem(KEY));
  } catch {
    return DEFAULT_APPEARANCE;
  }
}

let current: Appearance = typeof window === "undefined" ? DEFAULT_APPEARANCE : read();
const listeners = new Set<() => void>();

/** Sets the variables and flags on <html>. Safe to call before React renders. */
export function applyAppearance(a: Appearance = current): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const pal = PALETTES.find((p) => p.id === a.palette) ?? PALETTES[0];
  for (const t of TOKENS) {
    const c = pal.colors[t];
    if (c) root.style.setProperty(`--color-${t}`, c);
    else root.style.removeProperty(`--color-${t}`);
  }
  root.toggleAttribute("data-light", !!pal.light);
  root.style.colorScheme = pal.light ? "light" : "dark";
  const font = FONTS.find((f) => f.id === a.font);
  if (font?.stack) root.style.setProperty("--font-sans", font.stack);
  else root.style.removeProperty("--font-sans");
  const zoom = SIZES.find((s) => s.id === a.size)?.zoom ?? 1;
  root.style.zoom = zoom === 1 ? "" : String(zoom);
  if (a.simple) root.dataset.simple = "1";
  else delete root.dataset.simple;
  if (a.calm) root.dataset.motion = "calm";
  else delete root.dataset.motion;
}

export function setAppearance(patch: Partial<Appearance>): void {
  current = { ...current, ...patch };
  try {
    localStorage.setItem(KEY, JSON.stringify(current));
  } catch {
    // Not saved this time; still applied.
  }
  applyAppearance(current);
  listeners.forEach((l) => l());
}

export function getAppearance(): Appearance {
  return current;
}

export function useAppearance(): Appearance {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => current,
    () => DEFAULT_APPEARANCE,
  );
}

/** True when motion should hold still: Calm motion here, or "reduce motion" in Windows. */
export function calmMotion(): boolean {
  if (current.calm) return true;
  return typeof window !== "undefined" && !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
}

const REDUCE = "(prefers-reduced-motion: reduce)";

/** calmMotion() as a hook: follows the Calm switch and the Windows setting while mounted. */
export function useCalmMotion(): boolean {
  const calm = useAppearance().calm;
  const reduce = useSyncExternalStore(
    (l) => {
      const q = typeof window === "undefined" ? undefined : window.matchMedia?.(REDUCE);
      q?.addEventListener("change", l);
      return () => q?.removeEventListener("change", l);
    },
    () => typeof window !== "undefined" && !!window.matchMedia?.(REDUCE).matches,
    () => false,
  );
  return calm || reduce;
}
