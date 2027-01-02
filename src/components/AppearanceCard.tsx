import clsx from "clsx";
import { Palette as PaletteIcon, RotateCcw } from "lucide-react";
import { DEFAULT_APPEARANCE, FONTS, PALETTES, SIZES, setAppearance, useAppearance } from "../lib/appearance";

/** Settings > Appearance: palette, font, text size, simple layout and calm motion. */
export function AppearanceCard() {
  const a = useAppearance();
  const changed = JSON.stringify(a) !== JSON.stringify(DEFAULT_APPEARANCE);
  return (
    <section className="rounded-2xl border border-line bg-panel/50 p-6 mb-5">
      <h2 className="flex items-center gap-2.5 text-[17px] font-semibold mb-1">
        <PaletteIcon size={18} className="text-gold" /> Appearance
        {changed && (
          <button
            onClick={() => setAppearance(DEFAULT_APPEARANCE)}
            className="ml-auto flex items-center gap-1.5 h-7 px-2.5 rounded-lg text-[12.5px] font-normal text-dim border border-line hover:text-moon"
          >
            <RotateCcw size={13} /> Back to the original look
          </button>
        )}
      </h2>
      <p className="text-[12.5px] text-dim mb-4">Saved on this computer and applied right away.</p>

      <div className="text-[13px] text-dim mb-2">Colors</div>
      <div className="grid grid-cols-3 gap-2 mb-5">
        {PALETTES.map((p) => {
          const c = { ...PALETTES[0].colors, ...p.colors };
          const night = c.night ?? "var(--color-night)";
          const on = a.palette === p.id;
          return (
            <button
              key={p.id}
              onClick={() => setAppearance({ palette: p.id })}
              aria-pressed={on}
              className={clsx("rounded-xl border p-2.5 text-left transition-colors", on ? "border-gold" : "border-line hover:border-faint")}
            >
              <div className="h-10 rounded-lg mb-2 flex items-end gap-1 p-1.5" style={{ background: p.id === "midnight" ? "#161a2e" : night }}>
                {(p.id === "midnight" ? ["#1c2139", "#ede9f7", "#f2c66d", "#6ee7a8"] : [c.panel, c.moon, c.gold, c.live]).map((col, i) => (
                  <span key={i} className="flex-1 h-3 rounded" style={{ background: col }} />
                ))}
              </div>
              <div className="text-[13.5px] font-medium">{p.name}</div>
              <div className="text-[11.5px] text-dim leading-snug">{p.hint}</div>
            </button>
          );
        })}
      </div>

      <div className="text-[13px] text-dim mb-2">Font</div>
      <div className="flex flex-wrap gap-2 mb-5">
        {FONTS.map((f) => (
          <button
            key={f.id}
            onClick={() => setAppearance({ font: f.id })}
            aria-pressed={a.font === f.id}
            style={f.stack ? { fontFamily: f.stack } : { fontFamily: '"Bricolage Grotesque Variable", system-ui, sans-serif' }}
            className={clsx("h-9 px-3.5 rounded-lg border text-[14px] transition-colors", a.font === f.id ? "border-gold bg-raise text-moon" : "border-line text-dim hover:text-moon")}
          >
            {f.name}
          </button>
        ))}
      </div>

      <div className="text-[13px] text-dim mb-2">Text and button size</div>
      <div className="flex rounded-lg border border-line overflow-hidden w-fit mb-5">
        {SIZES.map((s, i) => (
          <button
            key={s.id}
            onClick={() => setAppearance({ size: s.id })}
            aria-pressed={a.size === s.id}
            title={s.name}
            className={clsx("h-9 px-3.5 flex items-center gap-1.5 transition-colors", i && "border-l border-line", a.size === s.id ? "bg-raise text-moon" : "text-dim hover:text-moon")}
          >
            <span style={{ fontSize: 11 + i * 2.5 }}>Aa</span>
            <span className="text-[12.5px]">{s.name}</span>
          </button>
        ))}
      </div>

      <Switch
        on={a.simple}
        onChange={(simple) => setAppearance({ simple })}
        label="Simple layout"
        hint="A cleaner screen: hides the CPU, RAM and GPU meters, the System button and other extras. Everything still works."
      />
      <Switch
        on={a.calm}
        onChange={(calm) => setAppearance({ calm })}
        label="Calm motion"
        hint="No flames, pulses or sliding: everything holds still."
      />
      <Switch
        on={a.railNotes}
        onChange={(railNotes) => setAppearance({ railNotes })}
        label="Notes in the side panel"
        hint="Notes is a tab of Tasks. Turn this on to give it a button of its own as well."
      />
      <Switch
        on={a.railChats}
        onChange={(railChats) => setAppearance({ railChats })}
        label="Chats in the side panel"
        hint="A short list of the chats that are open now, on every page. The ones that need you come first."
      />
    </section>
  );
}

function Switch({ on, onChange, label, hint }: { on: boolean; onChange: (v: boolean) => void; label: string; hint: string }) {
  return (
    <label className="flex items-start gap-3 py-2 cursor-pointer">
      <button
        role="switch"
        aria-checked={on}
        onClick={() => onChange(!on)}
        className={clsx("mt-0.5 w-9 h-5 rounded-full relative transition-colors shrink-0", on ? "bg-gold" : "bg-line")}
      >
        <span className={clsx("absolute top-0.5 w-4 h-4 rounded-full bg-night transition-all", on ? "left-[18px]" : "left-0.5")} />
      </button>
      <span>
        <span className="block text-[14px]">{label}</span>
        <span className="block text-[12.5px] text-dim">{hint}</span>
      </span>
    </label>
  );
}
