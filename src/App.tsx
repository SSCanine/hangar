import { DotMailSync } from "./components/DotMail";
import { useEffect } from "react";
import { TitleBar } from "./components/TitleBar";
import { Rail } from "./components/Rail";
import { CommandPalette } from "./components/CommandPalette";
import { ProcessPanel } from "./components/ProcessPanel";
import { AssistantDock } from "./components/AssistantDock";
import { ToolEditor } from "./components/ToolEditor";
import { ConfirmDialog, Toasts } from "./components/Overlays";
import { WhatsNew } from "./components/WhatsNew";
import { ChatRequests } from "./components/ChatRequests";
import { RoomAlerts } from "./components/RoomAlerts";
import { PartnerAlerts } from "./components/CrewPartner";
import { AssistViewer } from "./components/AssistViewer";
import { ContextMenu } from "./components/ContextMenu";
import { PictureHost } from "./components/PictureLibrary";
import { CloseSession } from "./components/CloseSession";
import { HomeView } from "./views/HomeView";
import { ThemeView } from "./views/ThemeView";
import { ProjectsView } from "./views/ProjectsView";
import { SettingsView } from "./views/SettingsView";
import { SystemView } from "./views/SystemView";
import { carryStar } from "./lib/starred";
import { TokensView } from "./views/TokensView";
import { ChatsView } from "./views/ChatsView";
import { CrewView } from "./views/CrewView";
import { useAppearance } from "./lib/appearance";
import { NotesView } from "./views/NotesView";
import { CalendarView, CalendarAlerts } from "./views/CalendarView";
import { TasksView } from "./views/TasksView";
import { HandoffsView } from "./views/HandoffsView";
import { CodexAsks } from "./components/CodexAsks";
import { CrewHeld } from "./components/CrewHeld";
import { crew } from "./lib/crew";
import { InboxPanel } from "./components/InboxPanel";
import { ConversationModal } from "./components/ConversationModal";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { inTauri } from "./lib/api";
import { getBrief, readInbox } from "./lib/brief";
import { hookSettings } from "./lib/noticesCore";
import { chatSoundOf, markRead, quietNow, raiseNotice, syncNotices, useNoticeSettings } from "./lib/notices";
import { openNotice } from "./lib/noticeOpen";
import { NotificationsView } from "./views/NotificationsView";
import { ToolHost } from "./views/ToolHost";
import { api, errText } from "./lib/api";
import { speech } from "./lib/speech";
import { spokenWatch } from "./lib/spokenWatch";
import { refreshRegistry, refreshStatus, refreshTasks } from "./lib/actions";
import { useStore } from "./lib/store";
import { pushMachine } from "./lib/sysHistory";
import { addVoiceDraft } from "./lib/voiceDraft";
import { draftOf, putDraft } from "./lib/drafts";
import { conversation } from "../packages/core/skydive";
import { cueUrl, VOICE_WATCH_MS } from "./lib/voiceHotkey";

function usePolling() {
  const starting = useStore((s) => Object.keys(s.starting).length > 0);
  useEffect(() => {
    void refreshRegistry().then(refreshStatus);
  }, []);
  useEffect(() => {
    const t = setInterval(refreshStatus, starting ? 1500 : 5000);
    return () => clearInterval(t);
  }, [starting]);
  useEffect(() => {
    const tick = () => {
      // A failed reading keeps the last numbers (shown dimmed) and the reason, for the title bar.
      api
        .gpu()
        .then((gpu) => useStore.getState().set({ gpu, gpuErr: null }))
        .catch((e) => useStore.getState().set({ gpuErr: errText(e) || "no reading" }));
      api
        .sys()
        .then((sys) => {
          const s = useStore.getState();
          s.set({ sys });
          pushMachine(sys, s.gpu);
        })
        .catch(() => {});
    };
    tick();
    const t = setInterval(tick, 3000);
    return () => clearInterval(t);
  }, []);
}

/** Chats you just spoke to with the voice hotkey: their next reply is read aloud (brief). */
const voiceWatch = spokenWatch(VOICE_WATCH_MS);

/** The voice hotkey (src-tauri/src/voice.rs) asks this window to play its cues and to watch
    for the reply to what you said. */
function useVoiceHotkey() {
  useEffect(() => {
    if (!inTauri) return;
    const sound = listen<string>("hangar://voice-sound", (e) => {
      const url = cueUrl(e.payload);
      if (url) void new Audio(url).play().catch(() => {});
    });
    const sent = listen<{ session_id: string; queued?: string | null; at?: number }>("hangar://voice-sent", (e) =>
      voiceWatch.said(e.payload.session_id, e.payload.queued, Date.now(), e.payload.at));
    // A call that was on when this page was loaded again is over.
    void api.voiceCallOn(false).catch(() => {});
    const draft = listen<string>("hangar://voice-draft", (e) => {
      const seen = addVoiceDraft(e.payload, { read: () => draftOf("new-chat")?.text ?? "", write: (text) => putDraft("new-chat", { text }) });
      if (!seen) useStore.getState().toast("What you said is waiting in New chat", "info");
    });
    const hangUp = listen("hangar://voice-stop-call", () => conversation.current?.close());
    type Chat = { id: string; session_id: string };
    const moved = listen<{ from: Chat; to: Chat }>("hangar://chat-moved", ({ payload: p }) => {
      const s = useStore.getState();
      s.set({ starredChats: carryStar(s.starredChats, p.from, p.to) });
    });
    const wrote = listen<{ id: string; session_id: string }>("hangar://wrote-to", (e) => speech.movedOn(e.payload.id, e.payload.session_id));
    return () => {
      void sound.then((f) => f());
      void sent.then((f) => f());
      void wrote.then((f) => f());
      void moved.then((f) => f());
      void hangUp.then((f) => f());
      void draft.then((f) => f());
    };
  }, []);
}

/** Messages from Claude Code sessions (hooks/hangar_notify.py writes them). */
function useInbox() {
  useEffect(() => {
    let sig: string | null = null;
    let lastAt = 0;
    let first = true;
    let checking = Promise.resolve();
    const tick = async () => {
      const res = await api.inboxRead(sig).catch(() => null);
      if (!res) return;
      sig = res.sig;
      if (!res.items) return;
      const s = useStore.getState();
      s.set({ inbox: res.items });
      const newest = res.items.length ? res.items[res.items.length - 1] : null;
      if (!first && (s.inboxView === "brief" || s.readAloud === "brief")) {
        // Brief in use: make it while the chime plays, so the bell and the voice have it ready.
        for (const m of res.items) if (m.at > lastAt && m.kind === "done") void getBrief(m);
      }
      if (!first) {
        // Every reply that came in is read, one after another. A chat you spoke to by voice is read
        // as a brief, also with auto-read off. Whose answer it is can take a look in the transcript,
        // so the replies go through that check in order.
        const auto = s.autoReadInbox;
        for (const m of res.items) {
          if (m.at <= lastAt || m.kind !== "done") continue;
          checking = checking.then(async () => {
            const sid = m.session_id;
            const mine = await voiceWatch.take(sid, Date.now(), (said, at) => api.spokenAnswer(sid ?? "", m.cwd ?? "", said, at, m.text));
            if (auto && !quietNow()) readInbox(m, undefined, "next");
            else if (mine) readInbox(m, "brief", "next");
          }).catch(() => {});
        }
      }
      lastAt = newest?.at ?? lastAt;
      first = false;
    };
    void tick();
    const t = setInterval(tick, 2000);
    return () => clearInterval(t);
  }, []);
  // Keep the hook's settings file (notify.json) in step, from the start.
  const kinds = useNoticeSettings((s) => s.kinds);
  const quiet = useNoticeSettings((s) => s.quiet);
  const style = useStore((s) => s.chimeStyle);
  const colorSounds = useStore((s) => s.colorSounds);
  useEffect(() => {
    // A dragged volume slider changes many times a second.
    const t = setTimeout(() => void api.notifySettings(hookSettings({ kinds, quiet }, style, colorSounds)).catch(() => {}), 200);
    return () => clearTimeout(t);
  }, [kinds, quiet, style, colorSounds]);
}

/** What has no screen part of its own to notice it: Codex turns that end, and updates. */
function useOtherNotices() {
  useEffect(() => {
    if (!inTauri) return;
    const done = listen<{ id: string; name: string; cwd: string; failed: boolean; text: string }>("hangar://codex-done", ({ payload: c }) =>
      raiseNotice({ kind: "codex-done", key: `codex-done:${c.id}:${Date.now()}`, title: c.name || "A Codex chat", text: c.failed ? "Codex didn't finish this turn." : c.text || "Done.", open: { to: "chat", id: c.id, name: c.name, cwd: c.cwd }, ...chatSoundOf(c.id) }));
    let was: string | null = null;
    const look = async () => {
      const u = await api.updateStatus().catch(() => null);
      if (!u) return;
      if (was && was !== u.stage && (u.stage === "built" || u.stage === "failed"))
        raiseNotice({ kind: "update", key: `update:${Date.now()}`, title: u.stage === "built" ? "Hangar's update is ready" : "Hangar's update didn't install", text: u.stage === "built" ? "Restart Hangar to use it." : u.message, open: { to: "update" } });
      was = u.stage;
    };
    void look();
    const t = setInterval(look, 5000);
    return () => {
      clearInterval(t);
      void done.then((f) => f());
    };
  }, []);
}

/** Embedded tools ask Hangar to open a Claude chat, or to show the "Close & wipe" dialog for
 * one. Only pages served from a registered embedded tool's address are listened to; closing still
 * waits for your click in Hangar's own dialog. */
function useToolMessages() {
  useEffect(() => {
    const onMessage = (e: MessageEvent) => {
      const d = e.data as { type?: string; id?: unknown; session_id?: unknown; name?: unknown; cwd?: unknown } | null;
      if (!d || (d.type !== "hangar:open-chat" && d.type !== "hangar:close-chat") || typeof d.id !== "string" || !/^[0-9a-f-]{8,64}$/i.test(d.id)) return;
      const s = useStore.getState();
      const embedded = (s.registry?.tools ?? []).filter((t) => t.embed && t.url).map((t) => {
        try {
          return new URL(t.url!).origin;
        } catch {
          return "";
        }
      });
      if (!embedded.includes(e.origin)) return;
      const str = (v: unknown) => (typeof v === "string" ? v.slice(0, 300) : undefined);
      if (d.type === "hangar:close-chat") {
        const sid = str(d.session_id) ?? "";
        if (!/^[0-9a-f-]{8,64}$/i.test(sid)) return;
        return s.set({ closing: { id: d.id, session_id: sid, name: str(d.name) ?? "", cwd: str(d.cwd) ?? "" } });
      }
      s.set({ chatFocus: { id: d.id, session_id: str(d.session_id), name: str(d.name), cwd: str(d.cwd) }, view: { type: "chats" } });
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, []);
}

/** hangar:// links from Windows notifications: open a conversation or read a message aloud. */
function useLinks() {
  useEffect(() => {
    if (!inTauri) return;
    const handle = async (raw: string | null) => {
      if (!raw) return;
      await invoke("take_pending_url").catch(() => null); // consumed
      let u: URL;
      try {
        u = new URL(raw.replace(/^hangar:\/\//, "http://hangar/"));
      } catch {
        return;
      }
      const [kind, id] = u.pathname.split("/").filter(Boolean);
      const s = useStore.getState();
      if (kind === "notice" && id) openNotice(id);
      else if (kind === "chat" && id) {
        const q = u.searchParams;
        s.set({ chatFocus: { id: decodeURIComponent(id), session_id: q.get("session") ?? undefined, cwd: q.get("cwd") ?? undefined, name: q.get("name") ?? undefined }, view: { type: "chats" } });
      } else if (kind === "session" && id) {
        const itemId = u.searchParams.get("item");
        const item = s.inbox.find((m) => m.id === itemId);
        s.set({ inboxOpen: false, conversation: { sessionId: decodeURIComponent(id), cwd: u.searchParams.get("cwd") ?? item?.cwd, title: item?.title } });
        if (item) markRead(item.id);
      } else if (kind === "read" && id) {
        // The inbox may still be loading right after a cold start.
        for (let i = 0; i < 20; i++) {
          const item = useStore.getState().inbox.find((m) => m.id === id);
          if (item) return void readInbox(item);
          await new Promise((r) => setTimeout(r, 300));
        }
      }
    };
    void invoke<string | null>("take_pending_url").then(handle);
    const un = listen<string>("hangar://open-url", (e) => void handle(e.payload));
    return () => {
      void un.then((f) => f());
    };
  }, []);
}

/** The Crew badge in the rail: messages and proposals waiting on you. */
function useCrewBadge() {
  useEffect(() => {
    if (!inTauri) return;
    const tick = async () => {
      const st = await crew.status().catch(() => null);
      let n = 0;
      if (st?.running) {
        const [g, p] = await Promise.all([crew.suggestions().catch(() => null), crew.proposals().catch(() => null)]);
        const asks = (g ?? []).filter((x) => x.state === "waiting");
        const votes = (p ?? []).filter((x) => x.can_vote);
        n = asks.length + votes.length;
        if (g) syncNotices("crew-ask:", asks.map((x) => ({ kind: "crew-request", key: `crew-ask:${x.id}`, title: `${x.peer_name} suggests a message for ${x.share_title}`, text: x.text, open: { to: "crew" } })));
        if (p) syncNotices("crew-vote:", votes.map((x) => ({ kind: "crew-request", key: `crew-vote:${x.id}:${x.head}`, title: `${x.from_name} proposes a change to ${x.share_title}`, text: x.title, open: { to: "crew" } })));
      }
      if (useStore.getState().crewWaiting !== n) useStore.getState().set({ crewWaiting: n });
    };
    void tick();
    const t = setInterval(tick, 8000);
    const un = listen("hangar://crew", () => void tick());
    return () => {
      clearInterval(t);
      void un.then((f) => f());
    };
  }, []);
}

/** The task list, for the Tasks page and its rail badge. Claude chats add tasks from the command
 * line, so re-read the file when Hangar comes back into focus and every 10 seconds. */
function useTasks() {
  useEffect(() => {
    void refreshTasks();
    const t = setInterval(() => !document.hidden && void refreshTasks(), 10_000);
    const onFocus = () => void refreshTasks();
    window.addEventListener("focus", onFocus);
    return () => {
      clearInterval(t);
      window.removeEventListener("focus", onFocus);
    };
  }, []);
}

function useShortcuts() {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const s = useStore.getState();
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        s.set({ paletteOpen: !s.paletteOpen });
      } else if (mod && e.key.toLowerCase() === "j") {
        e.preventDefault();
        s.set({ dockOpen: !s.dockOpen });
      } else if (mod && e.key.toLowerCase() === "b") {
        e.preventDefault();
        s.set({ railOpen: !s.railOpen });
      } else if (mod && e.key.toLowerCase() === "w" && s.view.type === "tool") {
        e.preventDefault();
        s.closeTab(s.view.id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}

export default function App() {
  usePolling();
  useShortcuts();
  useInbox();
  useVoiceHotkey();
  useLinks();
  useToolMessages();
  useCrewBadge();
  useOtherNotices();
  useTasks();
  const view = useStore((s) => s.view);
  const dockOpen = useStore((s) => s.dockOpen);
  const railOpen = useStore((s) => s.railOpen);
  const registry = useStore((s) => s.registry);
  const registryError = useStore((s) => s.registryError);
  const registryPath = useStore((s) => s.registryPath);

  const railNotes = useAppearance().railNotes;
  return (
    <div className="h-full flex flex-col">
      <TitleBar />
      <div className="flex-1 flex min-h-0">
        {railOpen && <Rail />}
        <main className="relative flex-1 min-w-0">
          {registryError && (
            <div className="m-6 rounded-xl border border-bad/40 bg-bad/10 p-4">
              <p className="font-medium">The tool list didn't load.</p>
              <p className="text-dim mt-1 selectable">{registryError}</p>
              <p className="text-dim mt-1">Fix the file, then press Ctrl K and choose “Reload the tool list”.</p>
            </div>
          )}
          {registry && view.type === "home" && <HomeView />}
          {registry && view.type === "theme" && <ThemeView id={view.id} />}
          {view.type === "projects" && <ProjectsView />}
          {(view.type === "settings" || view.type === "soundpicker") && <SettingsView />}
          {view.type === "system" && <SystemView />}
          {view.type === "tokens" && <TokensView />}
          {view.type === "chats" && <ChatsView />}
          {view.type === "crew" && <CrewView />}
          {view.type === "notes" && (railNotes ? <NotesView /> : <TasksView key="notes" start="notes" />)}
          {view.type === "calendar" && <CalendarView />}
          {view.type === "notifications" && <NotificationsView />}
          {view.type === "handoffs" && <HandoffsView />}
          {view.type === "tasks" && <TasksView />}
          <ToolHost />
          {registry && view.type === "tool" && !registry.tools.some((t) => t.id === view.id) && (
            <div className="p-10 text-dim">That tool isn't in the tool list ({registryPath}).</div>
          )}
        </main>
        {dockOpen && <AssistantDock />}
      </div>
      <CommandPalette />
      <ProcessPanel />
      <InboxPanel />
      <ConversationModal />
      <ToolEditor />
      <PictureHost />
      <CloseSession />
      <WhatsNew />
      <ConfirmDialog />
      <ContextMenu />
      <DotMailSync />
      <CalendarAlerts />
      <Toasts />
      <CodexAsks />
      <CrewHeld />
      <ChatRequests />
      <RoomAlerts />
      <PartnerAlerts />
      <AssistViewer />
    </div>
  );
}
