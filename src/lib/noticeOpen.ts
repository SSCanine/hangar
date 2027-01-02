// A click on a notice, on the Notifications page or in Windows: marks it read and opens its source.
// A tool that stopped is shown, not started: starting one can load the GPU.
import { showCalendarDay } from "../views/CalendarView";
import { findNotice, markRead } from "./notices";
import type { Target } from "./noticesCore";
import { openRoom } from "./roomWatch";
import { toolById, useStore } from "./store";

function open({ to, id, name, cwd }: Target) {
  const s = useStore.getState();
  if (to === "conversation" && id) s.set({ inboxOpen: false, conversation: { sessionId: id, cwd, title: name } });
  else if (to === "chat" || to === "conversation") s.set({ view: { type: "chats" }, ...(id ? { chatFocus: { id, session_id: id.startsWith("codex:") ? id : undefined, name, cwd } } : {}) });
  else if (to === "room") openRoom(id ?? null);
  else if (to === "crew") s.go({ type: "crew" });
  else if (to === "calendar") showCalendarDay(id ?? "");
  else if (to === "update") s.go({ type: "settings" });
  else if (to === "assistant") s.set({ dockOpen: true });
  else if (to === "tool") {
    const tool = toolById(s, id ?? "");
    const shown = (tool?.part_of && toolById(s, tool.part_of)) || tool;
    if (shown) s.go({ type: "theme", id: shown.theme });
    else s.toast("That tool isn't in the tool list anymore.", "info");
  }
}

export function openNotice(id: string) {
  const n = findNotice(id);
  // A Windows notification can outlive the list: then the page is the next best thing.
  if (!n) return useStore.getState().go({ type: "notifications" });
  markRead(id);
  open(n.open);
}
