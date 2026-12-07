// What was sent with a chat message: pictures as thumbnails that open in a viewer (zoom, pan,
// next and previous), other files as chips that show the file in its folder.

import clsx from "clsx";
import { ChevronLeft, ChevronRight, FileText, FolderOpen, ImageOff, Maximize, X, ZoomIn, ZoomOut } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../lib/api";
import { isImage, shownName } from "../lib/attachText";
import { imageUrl } from "../lib/chatImages";

/** The picture's URL once its tile has come near the screen ("" while loading, null when it can't be shown). */
function usePicture(path: string, ref: React.RefObject<HTMLElement | null>): string | null {
  const [url, setUrl] = useState<string | null>("");
  useEffect(() => {
    let live = true;
    const load = () => imageUrl(path).then((u) => live && setUrl(u), () => live && setUrl(null));
    const el = ref.current;
    if (!el || typeof IntersectionObserver === "undefined") {
      void load();
      return () => { live = false; };
    }
    const seen = new IntersectionObserver((es) => {
      if (es.some((e) => e.isIntersecting)) {
        seen.disconnect();
        void load();
      }
    }, { rootMargin: "400px 0px" });
    seen.observe(el);
    return () => { live = false; seen.disconnect(); };
  }, [path, ref]);
  return url;
}

function Thumb({ path, solo, onOpen }: { path: string; solo: boolean; onOpen: () => void }) {
  const ref = useRef<HTMLButtonElement>(null);
  const url = usePicture(path, ref);
  return (
    <button
      ref={ref}
      title={url === null ? `${shownName(path)} can't be shown (moved or deleted?)` : `${shownName(path)}: click to enlarge`}
      onClick={url ? onOpen : undefined}
      className={clsx(
        "shrink-0 rounded-xl overflow-hidden bg-night grid place-items-center text-faint transition",
        solo ? "w-[240px] h-[240px]" : "w-[120px] h-[120px]",
        url ? "cursor-zoom-in hover:ring-2 hover:ring-gold/70" : "cursor-default",
      )}
    >
      {url ? <img src={url} alt={shownName(path)} draggable={false} className="w-full h-full object-cover" /> : url === null ? <ImageOff size={20} /> : null}
    </button>
  );
}

export function ChatAttachments({ files }: { files: string[] }) {
  const [open, setOpen] = useState<number | null>(null);
  if (!files.length) return null;
  const pictures = files.filter(isImage);
  const others = files.filter((p) => !isImage(p));
  const solo = files.length === 1 && pictures.length === 1;
  return (
    <div className="flex flex-col items-end gap-1.5">
      {pictures.length > 0 && (
        <div className="flex flex-wrap justify-end gap-1.5">
          {pictures.map((p, i) => (
            <Thumb key={p + i} path={p} solo={solo} onOpen={() => setOpen(i)} />
          ))}
        </div>
      )}
      {others.length > 0 && (
        <div className="flex flex-wrap justify-end gap-1.5">
          {others.map((p, i) => (
            <button
              key={p + i}
              title={`${p}\nClick to show it in its folder`}
              onClick={() => void api.openFolder(p)}
              className="flex items-center gap-1.5 h-7 px-2 rounded-lg bg-night text-[12.5px] max-w-[260px] text-dim hover:text-moon"
            >
              <FileText size={13} className="shrink-0" />
              <span className="truncate">{shownName(p)}</span>
            </button>
          ))}
        </div>
      )}
      {open !== null && <ImageViewer paths={pictures} start={open} onClose={() => setOpen(null)} />}
    </div>
  );
}

const MAX_ZOOM = 8;
type View = { s: number; x: number; y: number };
const FIT: View = { s: 1, x: 0, y: 0 };

/** Full-window picture viewer. Wheel or +/- zooms, drag moves, double-click zooms in and back,
 *  arrow keys go to the other pictures of the same message, Esc closes. */
function ImageViewer({ paths, start, onClose }: { paths: string[]; start: number; onClose: () => void }) {
  const [i, setI] = useState(start);
  const [url, setUrl] = useState<string | null>("");
  const [view, setView] = useState<View>(FIT);
  const [smooth, setSmooth] = useState(false);
  const stage = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; y: number; ox: number; oy: number } | null>(null);
  const path = paths[i];
  const many = paths.length > 1;

  useEffect(() => {
    let live = true;
    setUrl("");
    setView(FIT);
    imageUrl(path).then((u) => live && setUrl(u), () => live && setUrl(null));
    return () => { live = false; };
  }, [path]);

  const clamp = useCallback((v: View): View => {
    const r = stage.current?.getBoundingClientRect();
    if (!r || v.s <= 1) return FIT;
    const mx = (r.width * (v.s - 1)) / 2;
    const my = (r.height * (v.s - 1)) / 2;
    return { s: v.s, x: Math.min(mx, Math.max(-mx, v.x)), y: Math.min(my, Math.max(-my, v.y)) };
  }, []);

  /** Zooms to `s`, keeping the spot at (cx, cy) on screen where it is (the middle when not given). */
  const zoomTo = useCallback((s: number, cx?: number, cy?: number, animate = true) => {
    setSmooth(animate);
    setView((v) => {
      const r = stage.current?.getBoundingClientRect();
      if (!r) return v;
      const next = Math.min(MAX_ZOOM, Math.max(1, s));
      const px = (cx ?? r.left + r.width / 2) - (r.left + r.width / 2);
      const py = (cy ?? r.top + r.height / 2) - (r.top + r.height / 2);
      const k = next / v.s;
      return clamp({ s: next, x: px - (px - v.x) * k, y: py - (py - v.y) * k });
    });
  }, [clamp]);

  const step = useCallback((d: number) => setI((n) => (n + d + paths.length) % paths.length), [paths.length]);

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      else if (e.key === "ArrowRight" && many) step(1);
      else if (e.key === "ArrowLeft" && many) step(-1);
      else if (e.key === "+" || e.key === "=") zoomTo(view.s * 1.5);
      else if (e.key === "-") zoomTo(view.s / 1.5);
      else if (e.key === "0") zoomTo(1);
      else return;
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [onClose, many, step, zoomTo, view.s]);

  // Wheel zoom has to be a non-passive listener to stop the page behind from scrolling.
  useEffect(() => {
    const el = stage.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      setSmooth(false);
      setView((v) => {
        const r = el.getBoundingClientRect();
        const next = Math.min(MAX_ZOOM, Math.max(1, v.s * Math.exp(-e.deltaY * 0.0015)));
        const px = e.clientX - (r.left + r.width / 2);
        const py = e.clientY - (r.top + r.height / 2);
        const k = next / v.s;
        return clamp({ s: next, x: px - (px - v.x) * k, y: py - (py - v.y) * k });
      });
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, [clamp]);

  const tool = "w-9 h-9 grid place-items-center rounded-lg text-moon/80 hover:text-moon hover:bg-white/10 disabled:opacity-30 disabled:hover:bg-transparent";
  return createPortal(
    <div className="fixed inset-0 z-[70] bg-black/90 flex flex-col select-none" role="dialog" aria-label="Picture">
      <div className="h-12 shrink-0 flex items-center gap-1 px-3 text-moon">
        <span className="truncate text-[13.5px] max-w-[40%]" title={path}>{shownName(path)}</span>
        {many && <span className="ml-2 text-[12.5px] text-dim tabular-nums">{i + 1} of {paths.length}</span>}
        <span className="flex-1" />
        <button className={tool} title="Zoom out (-)" disabled={view.s <= 1} onClick={() => zoomTo(view.s / 1.5)}><ZoomOut size={17} /></button>
        <span className="w-12 text-center text-[12.5px] text-dim tabular-nums">{Math.round(view.s * 100)}%</span>
        <button className={tool} title="Zoom in (+)" disabled={view.s >= MAX_ZOOM} onClick={() => zoomTo(view.s * 1.5)}><ZoomIn size={17} /></button>
        <button className={tool} title="Fit to window (0)" disabled={view.s <= 1} onClick={() => zoomTo(1)}><Maximize size={16} /></button>
        <button className={tool} title="Show in folder" onClick={() => void api.openFolder(path)}><FolderOpen size={17} /></button>
        <button className={tool} title="Close (Esc)" onClick={onClose}><X size={18} /></button>
      </div>
      <div
        ref={stage}
        className={clsx("relative flex-1 min-h-0 overflow-hidden", view.s > 1 ? (drag.current ? "cursor-grabbing" : "cursor-grab") : "cursor-zoom-in")}
        onMouseDown={(e) => {
          if (e.button !== 0) return;
          // A click on the empty space around a picture that is not zoomed closes the viewer.
          if (e.target === e.currentTarget && view.s <= 1) return onClose();
          drag.current = { x: e.clientX, y: e.clientY, ox: view.x, oy: view.y };
          setSmooth(false);
        }}
        onMouseMove={(e) => {
          const d = drag.current;
          if (!d || view.s <= 1) return;
          setView((v) => clamp({ s: v.s, x: d.ox + e.clientX - d.x, y: d.oy + e.clientY - d.y }));
        }}
        onMouseUp={() => { drag.current = null; }}
        onMouseLeave={() => { drag.current = null; }}
        onDoubleClick={(e) => zoomTo(view.s > 1 ? 1 : 2.5, e.clientX, e.clientY)}
      >
        {url ? (
          <img
            src={url}
            alt={shownName(path)}
            draggable={false}
            className="absolute inset-0 m-auto max-w-full max-h-full object-contain"
            style={{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.s})`, transition: smooth ? "transform .18s ease-out" : "none" }}
          />
        ) : (
          <div className="absolute inset-0 grid place-items-center text-dim text-[13.5px] pointer-events-none">
            {url === null ? "This picture can't be shown. It may have been moved or deleted." : "Loading…"}
          </div>
        )}
        {many && (
          <>
            <button title="Previous (Left arrow)" onMouseDown={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()} onClick={() => step(-1)} className="absolute left-3 top-1/2 -translate-y-1/2 w-10 h-10 grid place-items-center rounded-full bg-black/50 text-moon hover:bg-black/80">
              <ChevronLeft size={20} />
            </button>
            <button title="Next (Right arrow)" onMouseDown={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()} onClick={() => step(1)} className="absolute right-3 top-1/2 -translate-y-1/2 w-10 h-10 grid place-items-center rounded-full bg-black/50 text-moon hover:bg-black/80">
              <ChevronRight size={20} />
            </button>
          </>
        )}
      </div>
    </div>,
    document.body,
  );
}
