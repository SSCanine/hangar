// A yes to a text on a card counts only for text you could see: until the box has been scrolled to
// its end, the yes stays off.
import { useCallback, useEffect, useState } from "react";

/** `key` names the card. Put `box` and `onScroll` on the scrolling element. */
export function useReadAll(key: string | undefined) {
  const [el, setEl] = useState<HTMLElement | null>(null);
  const [read, setRead] = useState(false);
  const [long, setLong] = useState(false);
  const look = useCallback(() => {
    if (!el) return;
    if (el.scrollHeight > el.clientHeight + 2) setLong(true);
    if (el.scrollTop + el.clientHeight >= el.scrollHeight - 4) setRead(true);
  }, [el]);
  useEffect(() => {
    setRead(false);
    setLong(false);
    if (!el) return;
    el.scrollTop = 0;
    // After the first drawing, and again when the window changes size.
    const o = new ResizeObserver(look);
    o.observe(el);
    return () => o.disconnect();
  }, [key, el, look]);
  return { box: setEl, onScroll: look, read, long };
}
