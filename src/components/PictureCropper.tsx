// Cuts a square out of a picture: drag to move it, scroll or use the slider to zoom, quarter turns.
// What is inside the frame is what gets used. The numbers live in lib/pictureCrop.ts.

import { RotateCcw, RotateCw, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { errText } from "../lib/api";
import { clampCrop, sideOf, sides, sliderOf, zoomCrop, type Crop } from "../lib/pictureCrop";
import { draw, type Drawn } from "../lib/pictureDraw";

const W = 520;
const H = 340;
const FRAME = 300;
const FX = (W - FRAME) / 2;
const FY = (H - FRAME) / 2;

export function PictureCropper({
  bytes,
  moving,
  name: startName,
  start,
  title,
  note,
  action,
  onSave,
  onCancel,
}: {
  bytes: Uint8Array<ArrayBuffer>;
  moving: boolean;
  /** Shown in a box to change; null for a picture that already has a name. */
  name: string | null;
  /** The crop it had. */
  start?: Crop;
  title: string;
  note: string;
  action: string;
  onSave: (picture: Drawn, crop: Crop, name: string) => Promise<void>;
  onCancel: () => void;
}) {
  const [picture, setPicture] = useState<Drawn | null>(null);
  const [crop, setCrop] = useState<Crop>(start ?? { x: 0, y: 0, side: 0, turns: 0 });
  const [name, setName] = useState(startName ?? "");
  const [busy, setBusy] = useState(false);
  const [bad, setBad] = useState("");
  const canvas = useRef<HTMLCanvasElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; y: number; crop: Crop } | null>(null);
  const placed = useRef(!!start);

  // Opened again for every quarter turn. Without a crop to go back to, it starts with the biggest
  // square in the middle.
  useEffect(() => {
    let live = true;
    draw(bytes, crop.turns).then(
      (d) => {
        if (!live) return;
        const { width: w, height: h } = d.pic;
        const side = Math.min(w, h);
        setCrop((c) => clampCrop(placed.current ? c : { ...c, side, x: (w - side) / 2, y: (h - side) / 2 }, w, h, !moving));
        placed.current = true;
        setPicture(d);
      },
      () => live && setBad("Hangar couldn't open that picture."),
    );
    return () => {
      live = false;
    };
  }, [bytes, crop.turns, moving]);

  const [w, h] = picture ? [picture.pic.width, picture.pic.height] : [1, 1];
  const range = sides(w, h, !moving);

  useEffect(() => {
    const g = canvas.current?.getContext("2d");
    if (!g || !picture) return;
    const k = FRAME / crop.side;
    g.clearRect(0, 0, W, H);
    g.imageSmoothingQuality = "high";
    g.drawImage(picture.pic, FX - crop.x * k, FY - crop.y * k, w * k, h * k);
  }, [picture, crop, w, h]);

  useEffect(() => stage.current?.focus(), []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      onCancel();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onCancel]);

  const move = (dx: number, dy: number, from = crop) => setCrop(clampCrop({ ...from, x: from.x - (dx * from.side) / FRAME, y: from.y - (dy * from.side) / FRAME }, w, h, !moving));
  const zoom = (by: number, fx = 0.5, fy = 0.5) => setCrop((c) => zoomCrop(c, c.side / by, fx, fy, w, h, !moving));
  function turn(by: number) {
    setPicture(null);
    placed.current = false;
    setCrop((c) => ({ ...c, turns: (c.turns + by) % 4 }));
  }

  // React listens for the wheel without being able to stop the page from scrolling.
  const wheel = useRef(zoom);
  wheel.current = zoom;
  useEffect(() => {
    const el = stage.current;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const r = el!.getBoundingClientRect();
      wheel.current(e.deltaY < 0 ? 1.1 : 1 / 1.1, (e.clientX - r.left - FX) / FRAME, (e.clientY - r.top - FY) / FRAME);
    };
    el?.addEventListener("wheel", onWheel, { passive: false });
    return () => el?.removeEventListener("wheel", onWheel);
  }, []);

  function onKeyDown(e: React.KeyboardEvent) {
    const step = e.shiftKey ? 40 : 8;
    const keys: Record<string, () => void> = {
      ArrowLeft: () => move(-step, 0),
      ArrowRight: () => move(step, 0),
      ArrowUp: () => move(0, -step),
      ArrowDown: () => move(0, step),
      "+": () => zoom(1.1),
      "=": () => zoom(1.1),
      "-": () => zoom(1 / 1.1),
    };
    if (!picture || !keys[e.key]) return;
    e.preventDefault();
    keys[e.key]();
  }

  async function save() {
    if (!picture || busy) return;
    setBusy(true);
    setBad("");
    try {
      await onSave(picture, crop, name.trim() || "Picture");
    } catch (e) {
      setBad(errText(e));
      setBusy(false);
    }
  }

  const iconBtn = "w-8 h-8 grid place-items-center rounded-lg text-dim hover:text-moon hover:bg-raise disabled:opacity-40";
  return (
    <div className="fixed inset-0 z-[56] bg-night/75 grid place-items-center" onMouseDown={onCancel}>
      <form
        role="dialog"
        aria-modal
        aria-label={title}
        className="w-[562px] max-w-[96vw] max-h-[96vh] overflow-y-auto rounded-2xl bg-panel border border-line p-5"
        onMouseDown={(e) => e.stopPropagation()}
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <header className="flex items-center gap-3 mb-3">
          <h2 className="flex-1 text-[17px] font-semibold truncate">{title}</h2>
          <button type="button" onClick={onCancel} className={iconBtn} aria-label="Close">
            <X size={16} />
          </button>
        </header>
        {startName !== null && (
          <label className="flex items-center gap-3 mb-3 text-[13px] text-dim">
            Name
            <input value={name} onChange={(e) => setName(e.target.value)} maxLength={80} className="flex-1 h-9 px-3 rounded-lg bg-night border border-line text-[13.5px] text-moon focus:outline-none focus:border-gold" />
          </label>
        )}
        <div
          ref={stage}
          tabIndex={0}
          role="group"
          aria-label="Picture. Arrow keys move it, plus and minus zoom."
          onKeyDown={onKeyDown}
          onPointerDown={(e) => {
            e.currentTarget.setPointerCapture(e.pointerId);
            drag.current = { x: e.clientX, y: e.clientY, crop };
          }}
          onPointerMove={(e) => drag.current && move(e.clientX - drag.current.x, e.clientY - drag.current.y, drag.current.crop)}
          onPointerUp={() => (drag.current = null)}
          onPointerCancel={() => (drag.current = null)}
          className="relative mx-auto overflow-hidden rounded-xl bg-night border border-line focus-visible:border-gold outline-none select-none touch-none cursor-grab active:cursor-grabbing"
          style={{ width: W, height: H }}
        >
          <canvas ref={canvas} width={W} height={H} className="absolute inset-0" />
          <div className="absolute border-2 border-gold pointer-events-none" style={{ left: FX, top: FY, width: FRAME, height: FRAME, boxShadow: "0 0 0 999px rgba(8,10,20,.62)" }} />
          {!picture && <div className="absolute inset-0 grid place-items-center text-dim text-[13.5px]">{bad || "Opening the picture…"}</div>}
        </div>
        <div className="flex items-center gap-2 mt-3 text-[13px] text-dim">
          {!moving && (
            <>
              <button type="button" className={iconBtn} disabled={!picture} title="Turn left" aria-label="Turn left" onClick={() => turn(3)}>
                <RotateCcw size={15} />
              </button>
              <button type="button" className={iconBtn} disabled={!picture} title="Turn right" aria-label="Turn right" onClick={() => turn(1)}>
                <RotateCw size={15} />
              </button>
            </>
          )}
          <label className="flex-1 flex items-center gap-3">
            Zoom
            <input
              type="range"
              min={0}
              max={1}
              step={0.01}
              disabled={!picture}
              value={picture ? sliderOf(crop.side, range) : 0}
              onChange={(e) => zoom(crop.side / sideOf(Number(e.target.value), range))}
              className="flex-1 accent-[var(--color-gold)]"
            />
          </label>
        </div>
        <p role="status" className={`mt-3 text-[12.5px] ${bad ? "text-bad" : "text-dim"}`}>
          {bad || `Drag to move, scroll to zoom. ${moving ? "It shows its first frame here and moves where you use it. " : ""}${note}`}
        </p>
        <div className="flex justify-end gap-2 mt-4">
          <button type="button" onClick={onCancel} className="h-9 px-4 rounded-lg text-dim hover:text-moon hover:bg-raise">
            Cancel
          </button>
          <button disabled={!picture || busy} className="h-9 px-4 rounded-lg bg-gold text-night font-medium disabled:opacity-50">
            {busy ? "Saving…" : action}
          </button>
        </div>
      </form>
    </div>
  );
}
