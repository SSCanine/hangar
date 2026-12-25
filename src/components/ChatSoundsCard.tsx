// Settings > Chat sounds: a sound for each chat color, for chats without one, and for each Crew friend.
import { Play } from "lucide-react";
import { useEffect, useState } from "react";
import { CHAT_COLORS } from "../lib/chatColors";
import { PLAIN, SOUNDS, withSound } from "../lib/chatSounds";
import { crew } from "../lib/crew";
import { playChime, playSound } from "../lib/speech";
import { useStore } from "../lib/store";

export function ChatSoundsCard() {
  const set = useStore((s) => s.set);
  const colors = useStore((s) => s.colorSounds);
  const people = useStore((s) => s.personSounds);
  const style = useStore((s) => s.chimeStyle);
  const [friends, setFriends] = useState<string[]>([]);
  useEffect(() => void crew.peers().then((p) => setFriends(p.filter((x) => x.confirmed).map((x) => x.name)), () => {}), []);
  const names = [...new Set([...friends, ...Object.keys(people)])];
  const usual = SOUNDS.find((s) => s.id === style)?.label ?? "Bell";
  const pickColor = (key: string) => (sound: string | null) => set({ colorSounds: withSound(colors, key, sound) });

  return (
    <div>
      <p className="text-[13px] text-dim mb-3">Hear which chat finished without looking. Give a chat its color from its right-click menu.</p>
      {CHAT_COLORS.map((c) => (
        <SoundRow key={c.id} name={c.name} hex={c.hex} sound={colors[c.id] ?? null} usual={usual} onPick={pickColor(c.id)} hear={() => playChime("done")} />
      ))}
      <SoundRow name="No color" sound={colors[PLAIN] ?? null} usual={usual} onPick={pickColor(PLAIN)} hear={() => playChime("done")} />
      {names.length > 0 && (
        <>
          <h3 className="mt-5 mb-1 text-[14.5px] font-semibold">Crew friends</h3>
          <p className="text-[12.5px] text-dim mb-2">When they write in a room you don't have open.</p>
          {names.map((name) => (
            <SoundRow key={name} name={name} sound={people[name] ?? null} usual={usual} onPick={(s) => set({ personSounds: withSound(people, name, s) })} hear={() => playChime("waiting")} />
          ))}
        </>
      )}
    </div>
  );
}

/** One line: who or what, its sound, and Play. "Usual" is the chime style below; `hear` plays it. */
function SoundRow({ name, hex, sound, usual, onPick, hear }: { name: string; hex?: string; sound: string | null; usual: string; onPick: (sound: string | null) => void; hear: () => void }) {
  const test = (id: string | null) => (id === null ? hear() : playSound(id));
  return (
    <div className="flex items-center gap-2.5 h-10">
      <span className="w-3.5 h-3.5 shrink-0 rounded-full border border-line" style={{ background: hex }} />
      <span className="flex-1 min-w-0 truncate text-[14px]">{name}</span>
      <select
        aria-label={`Sound for ${name}`}
        value={sound ?? ""}
        onChange={(e) => {
          const id = e.target.value || null;
          onPick(id);
          test(id);
        }}
        className="h-8 w-[210px] px-2 rounded-lg bg-night border border-line text-[13px] focus:outline-none focus:border-gold"
      >
        <option value="">Usual ({usual})</option>
        {SOUNDS.map((s) => (
          <option key={s.id} value={s.id}>
            {s.label}
          </option>
        ))}
        <option value="none">No sound</option>
      </select>
      <button onClick={() => test(sound)} disabled={sound === "none"} title="Play" aria-label={`Play the sound for ${name}`} className="w-8 h-8 shrink-0 grid place-items-center rounded-full bg-gold/20 text-gold hover:bg-gold/30 disabled:opacity-40">
        <Play size={13} fill="currentColor" />
      </button>
    </div>
  );
}
