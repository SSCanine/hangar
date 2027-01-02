// Your own pictures for tools and themes (registry/pictures). Without one, a theme keeps its line icon
// and a tool shows none.
import clsx from "clsx";
import { useEffect, useState } from "react";
import { useCalmMotion } from "../lib/appearance";
import { imageUrl } from "../lib/chatImages";
import { themeIcon } from "../lib/icons";
import { viewBox } from "../lib/pictureCrop";
import { useLibrary, type Moving } from "../lib/pictures";
import { useStore } from "../lib/store";
import type { Theme } from "../lib/types";

/** A picture; one that moves plays over its still copy, unless Calm motion is on. */
export function PictureImg({ src, moving, size, className }: { src: string; moving?: Moving; size?: number; className?: string }) {
  const calm = useCalmMotion();
  const path = calm ? undefined : moving?.path;
  const [url, setUrl] = useState("");
  useEffect(() => {
    let live = true;
    setUrl("");
    if (path) imageUrl(path).then((u) => live && setUrl(u), () => {});
    return () => {
      live = false;
    };
  }, [path]);
  const style = url && moving ? ({ objectViewBox: viewBox(moving.crop, moving.w, moving.h) } as React.CSSProperties) : undefined;
  return <img src={url || src} width={size} height={size} alt="" draggable={false} style={style} className={className} />;
}

function Mark({ src, id, size, className }: { src: string; id: string; size: number; className?: string }) {
  const moving = useLibrary((s) => s.moving[id]);
  return <PictureImg src={src} moving={moving} size={size} className={clsx("shrink-0 object-contain", className)} />;
}

/** `size` is the line icon's. A picture needs a little more room to read (`big`). */
export function ThemeMark({ theme, size, big = 24, className }: { theme: Theme; size: number; big?: number; className?: string }) {
  const src = useStore((s) => s.pictures[`themes/${theme.id}`]);
  if (src) return <Mark src={src} id={`themes/${theme.id}`} size={big} className={className} />;
  const Icon = themeIcon(theme.icon || theme.id);
  return <Icon size={size} style={{ color: theme.color }} className={clsx("shrink-0", className)} />;
}

export function ToolMark({ id, size = 32, className }: { id: string; size?: number; className?: string }) {
  const src = useStore((s) => s.pictures[`tools/${id}`]);
  return src ? <Mark src={src} id={`tools/${id}`} size={size} className={className} /> : null;
}
