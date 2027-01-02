// Your own pictures for tools and themes (registry/pictures). Without one, a theme keeps its line icon
// and a tool shows none.
import clsx from "clsx";
import { themeIcon } from "../lib/icons";
import { useStore } from "../lib/store";
import type { Theme } from "../lib/types";

function Picture({ src, size, className }: { src: string; size: number; className?: string }) {
  return <img src={src} width={size} height={size} alt="" draggable={false} className={clsx("shrink-0 object-contain", className)} />;
}

/** `size` is the line icon's. A picture needs a little more room to read (`big`). */
export function ThemeMark({ theme, size, big = 24, className }: { theme: Theme; size: number; big?: number; className?: string }) {
  const src = useStore((s) => s.pictures[`themes/${theme.id}`]);
  if (src) return <Picture src={src} size={big} className={className} />;
  const Icon = themeIcon(theme.icon || theme.id);
  return <Icon size={size} style={{ color: theme.color }} className={clsx("shrink-0", className)} />;
}

export function ToolMark({ id, size = 32, className }: { id: string; size?: number; className?: string }) {
  const src = useStore((s) => s.pictures[`tools/${id}`]);
  return src ? <Picture src={src} size={size} className={className} /> : null;
}
