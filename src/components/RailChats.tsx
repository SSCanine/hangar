// The short list of current chats in the side panel (Settings > Appearance switches it on).
import clsx from "clsx";
import { Star } from "lucide-react";
import { useEffect } from "react";
import { useShallow } from "zustand/react/shallow";
import { api } from "../lib/api";
import { colorOf } from "../lib/chatColors";
import { currentChats } from "../lib/railChats";
import { isStarred } from "../lib/starred";
import { useStore } from "../lib/store";
import { useLocalRows } from "../localChat/Local.tsx";
import { STAGES, needsYou, stageOf } from "./ChatCards";

export function RailChats() {
  const s = useStore(useShallow((st) => ({ list: st.chatList, names: st.chatNames, colors: st.chatColors, stars: st.starredChats, open: st.openChat, onChats: st.view.type === "chats", set: st.set })));
  const { onChats, set } = s;
  const locals = useLocalRows();

  // The Chats page keeps the list itself while it is open.
  useEffect(() => {
    if (onChats) return;
    let alive = true;
    const look = () => {
      if (document.hidden) return;
      // A failed look keeps the chats that were there.
      void api.chatsList(false).then((list) => alive && set({ chatList: list, chatsWaiting: list.filter(needsYou).length }), () => {});
    };
    look();
    const t = setInterval(look, 10_000);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, [onChats, set]);

  const { shown, more } = currentChats([...locals, ...(s.list ?? [])], s.names, stageOf, s.stars);
  return (
    <section aria-label="Current chats" className="px-2.5 pb-2 shrink-0">
      <div className="px-2.5 pt-1 pb-1.5 text-[12px] text-faint">Current chats</div>
      <div className="space-y-0.5 max-h-[34vh] overflow-y-auto">
        {!shown.length && <p className="px-2.5 pb-1 text-[12.5px] text-faint">{s.list ? "None open right now." : "Looking…"}</p>}
        {shown.map((c) => {
          const stage = STAGES[stageOf(c)];
          const active = onChats && s.open?.id === c.id;
          return (
            <button
              key={c.id}
              onClick={() => set({ view: { type: "chats" }, chatFocus: { id: c.id } })}
              aria-current={active || undefined}
              title={`${c.name || c.id}: ${stage.title}`}
              className={clsx("w-full flex items-center gap-2.5 h-8 px-2.5 rounded-lg text-left text-[13.5px] transition-colors", active ? "bg-raise text-moon" : "text-dim hover:text-moon hover:bg-raise/50")}
            >
              <stage.icon size={13} className="shrink-0" style={{ color: stage.hex }} role="img" aria-label={stage.title} />
              <span className="truncate" style={{ color: colorOf(s.colors, c)?.hex }}>{c.name || c.id}</span>
              {isStarred(s.stars, c) && <Star size={11} className="ml-auto shrink-0 text-gold" fill="currentColor" role="img" aria-label="Starred" />}
            </button>
          );
        })}
        {more > 0 && (
          <button onClick={() => set({ view: { type: "chats" } })} className="w-full h-7 px-2.5 rounded-lg text-left text-[12.5px] text-faint hover:text-moon hover:bg-raise/50">
            {more} more in Chats
          </button>
        )}
      </div>
    </section>
  );
}
