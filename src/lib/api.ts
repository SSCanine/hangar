// Thin wrappers over the Rust commands. Outside Tauri (plain browser on the
// Vite dev server) a mock answers instead, so the UI can be previewed safely.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openUrl as tauriOpenUrl } from "@tauri-apps/plugin-opener";
import type { ChatSession, ClaudeConversation, Note, NoteFields, PhoneStatus, RemoteStatus, GpuStats, LoadedModel, Overview, Registry, RolesConfig, SysStats, Tool, ToolStatus } from "./types";
import type { ProcSnapshot } from "./procmatch";
import type { ChatRequest } from "./chatRequests";
import type { CodexAsk } from "./codexAsk";
import { answerMockAsk, mockAsks, mockRequests, mockChats, mockConversation, mockInbox, mockProjectList, mockProjects } from "./chatMocks";
import { mockChatThumbs, mockFile, mockToolPictures } from "./pictureMocks";
import type { ChatThumbs } from "./chatThumbs";
import type { SaidAt, SearchChat, SearchFound, Who } from "./chatSearchCore";
import { mockCodexApp, mockDuetChats, mockSaid, mockSearch } from "./chatSearchMock";
import type { DuetChange, DuetLog } from "./duetCore";
import type { ChatProjects, ProjectRef } from "./chatProjects";
import type { Task, TaskFields } from "./tasks";
import { mockPanelSessions, type PanelSession, type PanelSettings, type PanelStatus } from "./sessionsPanel";
import { VOICE_DEFAULTS, type HotkeyCheck, type VoiceSettings, type VoiceStatus } from "./voiceHotkey";
import type { Kept } from "./kept";
import type { OnScreen } from "./voiceTarget";

// Browser preview: two kept voice messages to look at and try the buttons on.
let mockKept: Kept[] = [
  { id: String(Date.now() - 60_000), state: "unsent", reason: "You stopped it before it was sent", text: "Add a coupon box under the cart total.", rough: false, seconds: 6, to: { id: "demo", title: "coupon flow", project: "shop" }, seen: false, sound: false },
  { id: String(Date.now() - 3_600_000), state: "sent", reason: "", text: "Run the tests again.", rough: false, seconds: 3, to: { id: "demo", title: "coupon flow", project: "shop" }, seen: false, sound: false },
];
const keptWatch = new Set<() => void>();
function mockKeep(id: string, patch: Partial<Kept> | null) {
  mockKept = mockKept.flatMap((k) => (k.id !== id ? [k] : patch ? [{ ...k, ...patch }] : []));
  keptWatch.forEach((f) => f());
}
let mockVoice: VoiceSettings = { ...VOICE_DEFAULTS };

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** `hangar://pty` events: output, output from before this window joined, the phone joining or leaving ("on"/"off"), the end. */
export type PtyKind = "data" | "replay" | "phone" | "exit";

export interface SentResult {
  /** Differs from the id you sent to when the chat had to continue as a new session. */
  id: string;
  session_id: string;
  /** Claude was busy, so the message waits in its queue until the current step ends. */
  queued: boolean;
}

export interface RegistryPayload {
  path: string;
  registry: Registry;
  /** Your own pictures: "tools/<id>" or "themes/<id>" -> data URL. */
  pictures?: Record<string, string>;
}

export type LocalPathKind = "file" | "dir" | "missing" | "invalid";

export interface ChatEvent {
  id: string;
  kind: "delta" | "think" | "done" | "error";
  text: string;
}

// A few notes for the Notes page in a plain browser (npm run dev).
const mockNotes: Note[] = [
  { id: "a1", text: "Idea: a dark theme for the phone page\nMaybe follow the system setting.", color: "gold", pinned: true, project: "Hangar", created: "2026-12-06T18:00:00.000Z", updated: "2026-12-06T18:05:00.000Z", deleted: null },
  { id: "b2", text: "Try the new image model", color: "", pinned: false, project: "", created: "2026-12-05T10:00:00.000Z", updated: "2026-12-05T10:00:00.000Z", deleted: null },
];

// A few tasks for the Tasks page in a plain browser (npm run dev).
const mockTasks: Task[] = [
  { id: 1, title: "Try the new export on a big project", project: "D:/Projects/notes-app", who: "me", status: "open", priority: "high", next: "Export a project over 1 GB and open the result", notes: "", log: [], created: "2026-12-06T18:00:00.000Z", updated: "2026-12-06T18:00:00.000Z", done_note: "", chat: "" },
  { id: 2, title: "Add tests for the settings file", project: "D:/Projects/notes-app", who: "claude", status: "open", priority: "normal", next: "Cover a missing and a damaged file", notes: "Follow the pattern in the store tests.", log: [{ at: "2026-12-06T19:00:00.000Z", text: "Handed to Claude" }], created: "2026-12-06T18:30:00.000Z", updated: "2026-12-06T19:00:00.000Z", done_note: "", chat: "" },
  { id: 3, title: "Update the README screenshots", project: "Hangar", who: "claude", status: "done", priority: "low", next: "", notes: "", log: [], created: "2026-12-05T10:00:00.000Z", updated: "2026-12-05T12:00:00.000Z", done_note: "Replaced all four images.", chat: "" },
];

const mockPanel: PanelSettings = { hotkey: "" };

const mock = {
  running: new Set<string>(),
  async registry(): Promise<RegistryPayload> {
    const res = await fetch("/registry/tools.example.json").catch(() => null);
    const registry = res && res.ok ? await res.json() : { version: 1, themes: [], tools: [] };
    return { path: "registry/tools.json (preview)", registry, pictures: { ...mockToolPictures } };
  },
};

export const api = {
  registry: (): Promise<RegistryPayload> => (inTauri ? invoke("registry_get") : mock.registry()),
  upsertTool: (tool: Tool, previousId?: string): Promise<void> =>
    inTauri ? invoke("registry_upsert", { tool, previousId: previousId ?? null }) : Promise.resolve(),
  deleteTool: (id: string): Promise<void> => (inTauri ? invoke("registry_delete", { id }) : Promise.resolve()),

  statusAll: async (): Promise<ToolStatus[]> => {
    if (inTauri) return invoke("status_all");
    const { registry } = await mock.registry();
    return registry.tools.map((t, i) => ({
      id: t.id,
      running: mock.running.has(t.id) || i % 3 === 0,
      via: "tcp" as const,
      ms: 3,
    }));
  },
  start: (id: string): Promise<void> => {
    if (inTauri) return invoke("tool_start", { id });
    mock.running.add(id);
    return Promise.resolve();
  },
  stop: (id: string, confirmed = false): Promise<number> => {
    if (inTauri) return invoke("tool_stop", { id, confirmed });
    mock.running.delete(id);
    return Promise.resolve(1);
  },
  focus: (id: string): Promise<"focused" | "started"> =>
    inTauri ? invoke("tool_focus", { id }) : Promise.resolve("focused"),
  token: (id: string): Promise<string | null> => (inTauri ? invoke("tool_token", { id }) : Promise.resolve(null)),
  log: (id: string): Promise<string> => (inTauri ? invoke("tool_log", { id }) : Promise.resolve("(preview: no log)")),

  gpu: (): Promise<GpuStats> =>
    inTauri
      ? invoke("gpu_stats")
      : Promise.resolve({ name: "NVIDIA GeForce RTX 4070", util: 7, mem_used: 3120, mem_total: 12282, temp: 44, power: 41 }),
  sys: (): Promise<SysStats> =>
    inTauri
      ? invoke("sys_stats")
      : Promise.resolve({ cpu: 14, threads: 16, mem_used: 14800, mem_total: 32700, commit_used: 21200, commit_total: 52000 }),
  overview: (): Promise<Overview> => (inTauri ? invoke("system_overview") : Promise.resolve(mockOverview())),
  openSystemApp: (app: "taskmgr" | "resmon" | "storage"): Promise<void> => (inTauri ? invoke("open_system_app", { app }) : Promise.resolve()),
  procs: (): Promise<ProcSnapshot> => (inTauri ? invoke("proc_list") : Promise.resolve(mockProcs())),
  killProcs: (pids: number[]): Promise<number> => (inTauri ? invoke("proc_kill", { pids }) : Promise.resolve(pids.length)),
  projects: (): Promise<unknown> => (inTauri ? invoke("projects_get") : Promise.resolve({ groups: [] })),
  pathExists: (paths: string[]): Promise<boolean[]> =>
    inTauri ? invoke("path_exists", { paths }) : Promise.resolve(paths.map(() => true)),
  openFolder: (path: string): Promise<void> => (inTauri ? invoke("open_folder", { path }) : Promise.resolve()),
  /** Shows a file (selected) or a folder in Explorer. */
  revealPath: (path: string): Promise<void> => (inTauri ? invoke("open_folder", { path }) : Promise.reject(new Error("Not in Hangar"))),
  /** What each path in a reply points at on this PC. */
  localPathsInfo: (paths: string[]): Promise<LocalPathKind[]> =>
    inTauri ? invoke("local_paths_info", { paths }) : Promise.resolve(paths.map((p) => (/missing|gone/i.test(p) ? "missing" : /\.\w+$/.test(p) ? "file" : "dir"))),
  /** Shows a file or folder in Explorer, or with openFile opens a document in its own app. */
  revealLocal: (path: string, openFile: boolean): Promise<void> => (inTauri ? invoke("reveal_local", { path, openFile }) : Promise.resolve()),
  homeDir: (): Promise<string> => (inTauri ? invoke("home_dir") : Promise.resolve("C:\\Users\\you")),
  openFile: (path: string): Promise<void> => (inTauri ? invoke("open_file", { path }) : Promise.resolve()),
  clipboardSet: (text: string): Promise<void> => (inTauri ? invoke("clipboard_set", { text }) : navigator.clipboard.writeText(text)),
  openUrl: (url: string): Promise<void> => (inTauri ? tauriOpenUrl(url) : (window.open(url, "_blank"), Promise.resolve())),

  models: (base: string): Promise<string[]> =>
    inTauri ? invoke("llm_models", { base }) : Promise.resolve(["preview-model"]),
  chatStart: (
    id: string,
    base: string,
    model: string,
    messages: { role: string; content: string }[],
    extra?: Record<string, unknown>,
  ): Promise<void> => (inTauri ? invoke("chat_start", { id, base, model, messages, extra: extra ?? null }) : Promise.resolve()),
  chatCancel: (id: string): Promise<void> => (inTauri ? invoke("chat_cancel", { id }) : Promise.resolve()),
  chatsList: (all: boolean): Promise<ChatSession[]> => (inTauri ? Promise.allSettled([
    invoke<ChatSession[]>("chats_list", { all }),
    invoke<ChatSession[]>("codex_chats_list"),
  ]).then(([a,b]) => {
    if (a.status === "rejected" && b.status === "rejected") throw a.reason;
    return [...(a.status === "fulfilled" ? a.value : []), ...(b.status === "fulfilled" ? b.value : [])].sort((x,y) => y.updated - x.updated);
  }) : Promise.resolve(mockChats())),
  /** Types `text` into a background session (live or finished) as your next message. */
  /** What's on the Windows clipboard for a chat message: copied files (their paths), an image (saved as PNG), else text. */
  clipboardGrab: (): Promise<{ files: string[]; text: string | null }> => (inTauri ? invoke("clipboard_grab") : Promise.resolve({ files: [], text: null })),
  /** Saves a dropped file that has no path on disk (base64 bytes); returns where it went. */
  attachSave: (name: string, data: string): Promise<string> => invoke("attach_save", { name, data }),
  /** A picture's bytes, for showing it in a chat. Outside the app (browser preview) Hangar's own mark stands in. */
  imageRead: (path: string): Promise<ArrayBuffer> =>
    inTauri ? invoke<ArrayBuffer>("image_read", { path }) : Promise.resolve(mockFile(path) ?? fetch("/hangar-mark.png").then((r) => r.arrayBuffer())),
  onDrop: (cb: (e: { token: string; paths: string[] }) => void): Promise<UnlistenFn> =>
    inTauri ? listen<{ token: string; paths: string[] }>("hangar://drop", (e) => cb(e.payload)) : Promise.resolve(() => {}),
  chatsSend: (id: string, sessionId: string, cwd: string, name: string, text: string, idleOnly = false): Promise<SentResult> =>
    inTauri ? id.startsWith("codex:") ? invoke("codex_chat_send", { id, text, idleOnly }) : invoke("chats_send", { id, sessionId, cwd, name, text }) : Promise.resolve({ id, session_id: sessionId, queued: false }),
  /** A Claude Code transcript as you / Claude messages, with tool calls as short lines. */
  sessionRead: (sessionId: string, cwd: string, timeline = false, limit = 400): Promise<ClaudeConversation> =>
    inTauri ? sessionId.startsWith("codex:") ? invoke(timeline ? "codex_timeline" : "codex_session_read", { id: sessionId, limit, tools: true }) : invoke("session_read", { sessionId, cwd, limit, tools: true }) : Promise.resolve(mockConversation(sessionId, limit)),
  /** Every chat on this PC where these words were said (chat_search.rs). */
  chatSearch: (text: string, who: Who): Promise<SearchFound> => (inTauri ? invoke("chat_search", { text, who }) : Promise.resolve(mockSearch(text, who))),
  /** Message `n` of a found chat with the ones around it, in full. */
  chatSearchSaid: (key: string, n: number, before: number, after: number): Promise<SaidAt[]> =>
    inTauri ? invoke("chat_search_said", { key, n, before, after }) : Promise.resolve(mockSaid(key, n, before, after)),
  /** [size, modified ms] of a transcript, or null before it exists. Cheap enough to poll. */
  sessionStamp: (sessionId: string, cwd: string): Promise<[number, number] | null> =>
    inTauri ? sessionId.startsWith("codex:") ? invoke("codex_session_stamp", { id: sessionId }) : invoke("session_stamp", { sessionId, cwd }) : Promise.resolve([1, 1]),
  chatsStop: (id: string): Promise<void> => invoke(id.startsWith("codex:") ? "codex_chat_stop" : "chats_stop", { id }),
  /** The model a chat started in this folder will use (from Claude Code's settings). */
  chatsDefaultModel: (cwd: string): Promise<{ model: string; source: string }> =>
    inTauri ? invoke("chats_default_model", { cwd }) : Promise.resolve({ model: "fable", source: "C:\\Users\\me\\.claude\\settings.json" }),
  /** Chat color tags saved on the PC (shared with the phone page); null = nothing saved yet. */
  chatColorsGet: (): Promise<Record<string, string> | null> => (inTauri ? invoke("chat_colors_get") : Promise.resolve(null)),
  chatColorSet: (id: string, sessionId: string, color: string | null): Promise<Record<string, string>> => invoke("chat_color_set", { id, sessionId, color }),
  /** Names given to chats in Hangar (shared with the phone page): session id or job id -> name. */
  chatNamesGet: (): Promise<Record<string, string>> => (inTauri ? invoke("chat_names_get") : Promise.resolve({})),
  chatNameSet: (id: string, sessionId: string, name: string): Promise<Record<string, string>> => invoke("chat_name_set", { id, sessionId, name }),
  chatColorsImport: (colors: Record<string, string>): Promise<Record<string, string>> => invoke("chat_colors_import", { colors }),
  /** Pictures on chats and project folders: key -> path of Hangar's own small copy. */
  chatThumbsGet: (): Promise<ChatThumbs> => (inTauri ? invoke("chat_thumbs_get") : Promise.resolve(mockChatThumbs())),
  /** Sets one picture (base64 JPEG or PNG) or takes it off (null). scope: "chat" (key = session or job id) or "project" (key = folder). */
  chatThumbSet: (scope: "chat" | "project", key: string, data: string | null): Promise<ChatThumbs> => invoke("chat_thumb_set", { scope, key, data }),
  /** A chat that goes on under a new id keeps its picture. */
  chatThumbMove: (from: string[], to: string): Promise<ChatThumbs> => invoke("chat_thumb_move", { from, to }),
  /** Each chat's project, worked out from the folders it worked in (cached on the PC). */
  chatProjectsGet: (chats: { id: string; session_id: string; cwd: string }[]): Promise<ChatProjects> =>
    inTauri ? invoke("chat_projects_get", { chats }) : Promise.resolve(mockProjects()),
  /** Picks a chat's project by hand ("" = none); null hands it back to the automatic pick. */
  chatProjectSet: (key: string, project: string | null): Promise<void> => invoke("chat_project_set", { key, project }),
  chatProjectsList: (): Promise<ProjectRef[]> => (inTauri ? invoke("chat_projects_list") : Promise.resolve(mockProjectList())),
  chatEffort: (id: string, effort: string): Promise<void> => inTauri ? invoke("codex_chat_effort", { id, effort }) : Promise.resolve(),
  chatsNew: (cwd: string, name: string, prompt: string, engine = "claude", profile = 1, effort = "", model = ""): Promise<string> => invoke(engine === "codex" ? "codex_chat_new" : "new_claude_chat", { cwd, name, prompt, profile, effort, model }),
  /** How many tokens a chat reads again with its next message (0 = not known). */
  chatContext: (id: string, sessionId: string, cwd: string): Promise<number> => (inTauri ? invoke("chat_context", { id, sessionId, cwd }) : Promise.resolve(184_000)),
  chatsOpenExternal: (id: string, title: string): Promise<void> => invoke("chats_open_external", { id, title }),
  /** Stops the chat if needed and moves its files to ~/.claude/chat-archive. Returns that folder ("" if nothing was on disk). */
  /** What closing a session would end: whether it runs, and every process it started. */
  chatsProcs: (sessionId: string): Promise<SessionProcs> =>
    inTauri ? invoke("chats_procs", { sessionId }) : Promise.resolve({ running: true, kind: "background", worker: 1, procs: [{ pid: 4242, name: "node.exe", cmd: "node server.js", ports: [3999], mem: 120, via: "env", refused: null, yours: false, close: true, why: "only this chat used it (:3999)" }] }),
  /** Ends the session, closes the programs only it was using, then archives and wipes it (note kept, rest to the Recycle Bin). */
  chatsClose: (id: string, sessionId: string, cwd: string, name: string): Promise<Closed> =>
    inTauri
      ? invoke("chats_close", { id, sessionId, cwd, name })
      : Promise.resolve({ ended: true, killed: [], left: [], kept: [], archived: "", wiped: null, wipe_error: "" }),
  /** The conversation's transcript file ("" when not found). */
  sessionPath: (sessionId: string, cwd: string): Promise<string> => (inTauri ? invoke("session_path", { sessionId, cwd }) : Promise.resolve("")),
  /** How chats Hangar starts handle Claude's permission prompts. */
  chatModeGet: (): Promise<ChatMode> => (inTauri ? invoke("chat_mode_get") : Promise.resolve("default")),
  chatModeSet: (mode: ChatMode): Promise<ChatMode> => (inTauri ? invoke("chat_mode_set", { mode }) : Promise.resolve(mode)),
  /** The folder new chats start in, from Settings ("" = the home folder). */
  chatFolderGet: (): Promise<string> => (inTauri ? invoke("chat_folder_get") : Promise.resolve("")),
  chatFolderSet: (folder: string): Promise<string> => (inTauri ? invoke("chat_folder_set", { folder }) : Promise.resolve(folder)),
  /** Check for updates: look on GitHub, install (pull + build in the background), follow, restart. */
  updateCheck: (): Promise<UpdateState> => (inTauri ? invoke("update_check") : Promise.resolve({ stage: "current", message: "Hangar is up to date.", changes: [], log: [], step: "" })),
  updateInstall: (): Promise<UpdateState> => (inTauri ? invoke("update_install") : Promise.resolve({ stage: "built", message: "", changes: [], log: [], step: "" })),
  updateStatus: (): Promise<UpdateState> => (inTauri ? invoke("update_status") : Promise.resolve({ stage: "idle", message: "", changes: [], log: [], step: "" })),
  /** whenIdle: refused while a Codex chat is working. */
  updateRestart: (whenIdle = false): Promise<void> => (inTauri ? invoke("update_restart", { whenIdle }) : Promise.resolve()),
  updateRestartCancel: (): Promise<void> => (inTauri ? invoke("update_restart_cancel") : Promise.resolve()),
  /** Codex may ask to go outside its sandbox; else such a step fails. */
  codexAskGet: (): Promise<boolean> => (inTauri ? invoke("codex_ask_get") : Promise.resolve(false)),
  codexAskSet: (on: boolean): Promise<boolean> => (inTauri ? invoke("codex_ask_set", { on }) : Promise.resolve(on)),
  /** What Codex asks right now (components/CodexAsks.tsx). */
  codexAsks: (): Promise<CodexAsk[]> => (inTauri ? invoke("codex_asks") : Promise.resolve(mockAsks())),
  codexAskAnswer: (id: string, yes: boolean): Promise<void> => (inTauri ? invoke("codex_ask_answer", { id, yes }) : Promise.resolve(answerMockAsk(id))),
  /** How many Codex chats are in a turn. */
  codexWorking: (): Promise<number> => (inTauri ? invoke("codex_working") : Promise.resolve(0)),
  /** What chats ask the owner to allow (components/ChatRequests.tsx). */
  chatRequests: (): Promise<ChatRequest[]> => (inTauri ? invoke("chat_requests") : Promise.resolve(mockRequests())),
  chatRequestAnswer: (id: string, allow: boolean, route?: {session: string; target: string; destination: string}): Promise<string> => (inTauri ? invoke("chat_request_answer", { id, allow, ...route }) : Promise.resolve("")),
  chatsDone: (id: string, sessionId: string, cwd: string, name: string): Promise<string> =>
    inTauri ? invoke("chats_done", { id, sessionId, cwd, name }) : Promise.resolve(""),
  /** Done, then keeps only a short Haiku note and the usage numbers; the rest goes to the Recycle Bin. */
  chatsDoneWipe: (id: string, sessionId: string, cwd: string, name: string): Promise<Wiped> =>
    inTauri ? invoke("chats_done_wipe", { id, sessionId, cwd, name }) : Promise.resolve({ folder: "", note: "", replies: 0, freed: 0, recycled: [], left: [] }),
  /** Chats finished with Done & wipe: name, date and the note kept of each, newest first. */
  chatsPast: (): Promise<PastChat[]> => (inTauri ? invoke("chats_past") : Promise.resolve([])),
  /** Archived chats not wiped yet, biggest first, with sizes. Changes nothing. */
  chatsWipePlan: (): Promise<WipePlanRow[]> => (inTauri ? invoke("chats_wipe_plan") : Promise.resolve([])),
  /** Wipes the listed archive folders one by one; progress comes on the hangar://wipe event. */
  chatsWipeArchived: (folders: string[]): Promise<unknown[]> => invoke("chats_wipe_archived", { folders }),
  /** Job ids of chats in the chat archive. */
  chatsArchived: (): Promise<string[]> => (inTauri ? invoke("chats_archived") : Promise.resolve([])),
  phoneStatus: (): Promise<PhoneStatus> =>
    inTauri ? invoke("phone_status") : Promise.resolve({ running: false, pid: 0, cwd: "", started: 0, url: "" }),
  phoneStart: (cwd: string): Promise<PhoneStatus> => invoke("phone_start", { cwd }),
  phoneStop: (): Promise<PhoneStatus> => invoke("phone_stop"),
  remoteStatus: (): Promise<RemoteStatus> =>
    inTauri
      ? invoke("remote_status")
      : Promise.resolve({ enabled: false, running: false, port: 3622, urls: ["http://192.168.0.20:3622"], devices: [], error: "", pairing: null, away: false, away_running: false, away_online: false }),
  remoteSet: (enabled: boolean): Promise<RemoteStatus> => invoke("remote_set", { enabled }),
  remotePair: (): Promise<RemoteStatus> => invoke("remote_pair"),
  remotePairCancel: (): Promise<RemoteStatus> => invoke("remote_pair_cancel"),
  notesList: (): Promise<Note[]> => (inTauri ? invoke("notes_list") : Promise.resolve(mockNotes)),
  notesAdd: (fields: NoteFields): Promise<Note> => invoke("notes_add", { fields }),
  notesUpdate: (id: string, fields: NoteFields): Promise<{ note: Note; conflict?: boolean }> =>
    invoke<Note & { conflict?: boolean }>("notes_update", { id, fields }).then(({ conflict, ...note }) => ({ note, conflict })),
  notesDelete: (id: string, deleted: boolean): Promise<Note> => invoke("notes_delete", { id, deleted }),
  /** The task list (tasks.json), shared with `hangar.exe task ...`. */
  tasksList: (): Promise<Task[]> => (inTauri ? invoke("tasks_list") : Promise.resolve(mockTasks)),
  /** Adds a task. `existing`: the same open task was already there, so it got a log note instead. */
  tasksAdd: (fields: TaskFields): Promise<{ task: Task; existing?: boolean }> =>
    invoke<Task & { existing?: boolean }>("tasks_add", { fields }).then(({ existing, ...task }) => ({ task, existing })),
  tasksUpdate: (id: number, fields: TaskFields): Promise<Task> => invoke("tasks_update", { id, fields }),
  tasksDone: (id: number, note: string): Promise<Task> => invoke("tasks_done", { id, note }),
  tasksNote: (id: number, text: string): Promise<Task> => invoke("tasks_note", { id, text }),
  tasksDrop: (id: number, note: string): Promise<Task> => invoke("tasks_drop", { id, note }),
  /** This hangar.exe's full path, for the `task` commands in prompts. */
  tasksCli: (): Promise<string> => (inTauri ? invoke("tasks_cli") : Promise.resolve("C:/Program Files/Hangar/hangar.exe")),
  /** Settings > Claude chats > Keep a task list. */
  chatTasksGet: (): Promise<boolean> => (inTauri ? invoke("chat_tasks_get") : Promise.resolve(true)),
  chatTasksSet: (on: boolean): Promise<boolean> => (inTauri ? invoke("chat_tasks_set", { on }) : Promise.resolve(on)),
  /** Settings > Claude Duet (raw; clean it with cleanSettings). In a plain browser it lives in localStorage. */
  chatDuetGet: (): Promise<unknown> => (inTauri ? invoke("chat_duet_get") : Promise.resolve(JSON.parse(localStorage.getItem("hangar.duetMock") ?? "{}"))),
  chatDuetSet: (settings: unknown): Promise<unknown> =>
    inTauri ? invoke("chat_duet_set", { settings }) : (localStorage.setItem("hangar.duetMock", JSON.stringify(settings)), Promise.resolve(settings)),
  /** Where every Duet card stands (duet_log.rs). In a plain browser the page keeps it (lib/duet.ts). */
  duetLogGet: (): Promise<DuetLog> => invoke("duet_log_get"),
  duetLogPut: (changes: Record<string, DuetChange>, keep: boolean): Promise<DuetLog> => invoke("duet_log_put", { changes, keep }),
  /** The chats from the Codex app and its terminal, newest first, without their messages. Read only. */
  codexAppChats: (): Promise<SearchChat[]> => (inTauri ? invoke("codex_app_chats") : Promise.resolve(mockCodexApp())),
  /** Every chat with Duet cards in it; `snippet` is the whole message. */
  duetFind: (): Promise<SearchChat[]> => (inTauri ? invoke("chat_search_duet") : Promise.resolve(mockDuetChats())),
  remoteAway: (on: boolean): Promise<RemoteStatus> => invoke("remote_away", { on }),
  remoteAwayReset: (): Promise<RemoteStatus> => invoke("remote_away_reset"),
  remoteViewOnly: (id: string, on: boolean): Promise<RemoteStatus> => invoke("remote_view_only", { id, on }),
  remoteRevoke: (id: string): Promise<RemoteStatus> => invoke("remote_revoke", { id }),
  ptyOpen: (key: string, program: string, args: string[], cwd: string, cols: number, rows: number): Promise<boolean> =>
    inTauri ? invoke("pty_open", { key, program, args, cwd, cols, rows }) : Promise.resolve(false),
  ptyWrite: (key: string, data: string): Promise<void> => (inTauri ? invoke("pty_write", { key, data }) : Promise.resolve()),
  ptyResize: (key: string, cols: number, rows: number): Promise<void> =>
    inTauri ? invoke("pty_resize", { key, cols, rows }) : Promise.resolve(),
  ptyClose: (key: string): Promise<void> => (inTauri ? invoke("pty_close", { key }) : Promise.resolve()),
  onPty: (cb: (e: { key: string; kind: PtyKind; data: string }) => void): Promise<UnlistenFn> =>
    inTauri ? listen<{ key: string; kind: PtyKind; data: string }>("hangar://pty", (e) => cb(e.payload)) : Promise.resolve(() => {}),
  onChat: (cb: (e: ChatEvent) => void): Promise<UnlistenFn> =>
    inTauri ? listen<ChatEvent>("hangar://chat", (e) => cb(e.payload)) : Promise.resolve(() => {}),
  tts: async (text: string, voice: string, speed = 1): Promise<Blob> => {
    const buf = await invoke<ArrayBuffer>("tts", { text, voice, speed });
    return new Blob([buf], { type: "audio/wav" });
  },
  roles: (): Promise<{ path: string; config: RolesConfig }> =>
    inTauri
      ? invoke("roles_get")
      : fetch("/registry/model-roles.example.json").then(async (r) => ({ path: "registry/model-roles.json (preview)", config: (await r.json()) as RolesConfig })),
  saveRoles: (config: RolesConfig): Promise<void> => (inTauri ? invoke("roles_save", { config }) : Promise.resolve()),
  openRoles: (): Promise<void> => (inTauri ? invoke("roles_open") : Promise.resolve()),
  ollamaLoaded: (host: string): Promise<LoadedModel[]> => (inTauri ? invoke("ollama_loaded", { host }) : Promise.resolve([])),
  ollamaUnload: (host: string): Promise<LoadedModel[]> => (inTauri ? invoke("ollama_unload", { host }) : Promise.resolve([])),
  ttsVoices: (): Promise<string[]> =>
    inTauri
      ? invoke("tts_voices")
      : // Browser mock; ?voiceMock=missing shows the "no voice server" state.
        Promise.resolve(location.search.includes("voiceMock=missing") ? [] : ["af_heart", "am_michael"]),
  hookStatus: (): Promise<{ installed: boolean; events: string[]; settings?: string }> =>
    inTauri ? invoke("hook_status") : Promise.resolve({ installed: true, events: ["Stop", "Notification"] }),
  inboxRead: (knownSig: string | null): Promise<{ sig: string; items: InboxItem[] | null }> =>
    inTauri ? invoke("inbox_read", { knownSig }) : Promise.resolve({ sig: "x", items: knownSig === "x" ? null : mockInbox() }),
  /** A Windows notification for something Hangar noticed itself (the hook shows Claude Code's own). */
  noticePopup: (id: string, title: string, text: string, source: string): Promise<void> => (inTauri ? invoke("notice_popup", { id, title, text, source }) : Promise.resolve()),
  inboxClear: (): Promise<void> => (inTauri ? invoke("inbox_clear") : Promise.resolve()),
  // Sessions panel (src-tauri/src/panel.rs). In a plain browser, ?panel shows it with made-up rows.
  panelGet: (): Promise<PanelStatus> => (inTauri ? invoke("panel_settings_get") : Promise.resolve({ settings: { ...mockPanel }, error: null })),
  panelSet: (settings: PanelSettings): Promise<PanelStatus> => {
    if (inTauri) return invoke("panel_settings_set", { settings });
    mockPanel.hotkey = settings.hotkey;
    return Promise.resolve({ settings: { ...mockPanel }, error: null });
  },
  panelSessions: (): Promise<PanelSession[]> => (inTauri ? invoke("panel_sessions") : Promise.resolve(mockPanelSessions(Date.now()))),
  panelSend: (session: PanelSession, text: string): Promise<string> => (inTauri ? invoke("panel_send", { session, text }) : Promise.resolve("Sent")),
  panelClose: (): Promise<void> => (inTauri ? invoke("panel_close") : Promise.resolve()),
  // Voice hotkey (src-tauri/src/voice.rs). In a plain browser the settings live in memory.
  /** Whether a reply came after a spoken message that had to wait in line. */
  spokenAnswer: (sessionId: string, cwd: string, said: string, at: number, reply: string): Promise<boolean> =>
    inTauri ? invoke("spoken_answer", { sessionId, cwd, said, since: new Date(at).toISOString(), reply }) : Promise.resolve(true),
  voiceGet: (): Promise<VoiceStatus> => (inTauri ? invoke("voice_settings_get") : Promise.resolve({ settings: { ...mockVoice }, error: null, folder: mockVoice.keep_dir || "C:\\Hangar\\voice-messages" })),
  voiceSet: (settings: VoiceSettings): Promise<VoiceStatus> => {
    if (inTauri) return invoke("voice_settings_set", { settings });
    mockVoice = { ...settings };
    return Promise.resolve({ settings: { ...mockVoice }, error: null, folder: mockVoice.keep_dir || "C:\\Hangar\\voice-messages" });
  },
  /** Keeps spoken messages in another folder ("" = Hangar's own) and takes the others along. */
  voiceKeepFolder: (folder: string): Promise<VoiceStatus> => {
    if (inTauri) return invoke("voice_keep_folder", { folder });
    return api.voiceSet({ ...mockVoice, keep_dir: folder });
  },
  /** The Chats page says what is on screen: a spoken message goes there. */
  voiceOnScreen: (view: OnScreen): Promise<void> => (inTauri ? invoke("voice_on_screen", { view }) : Promise.resolve()),
  /** A voice call in a chat is on: the stop key ends it. */
  voiceCallOn: (on: boolean): Promise<void> => (inTauri ? invoke("voice_call_on", { on }) : Promise.resolve()),
  /** A chat was closed: a spoken message with no chat open doesn't go back to it. */
  voiceForgetChat: (id: string): Promise<void> => (inTauri ? invoke("voice_forget_chat", { id }) : Promise.resolve()),
  /** Waits for the next key or combination. Labels while keys are held come through onVoiceLearn. */
  voiceLearnHotkey: (): Promise<HotkeyCheck> =>
    inTauri ? invoke("voice_learn_hotkey") : new Promise((r) => setTimeout(() => r({ combo: "Ctrl+Alt+K", cancelled: false, error: null, warning: null }), 1200)),
  voiceLearnCancel: (): Promise<void> => (inTauri ? invoke("voice_learn_cancel") : Promise.resolve()),
  onVoiceLearn: (cb: (live: string) => void): (() => void) => {
    if (!inTauri) return () => {};
    const un = listen<string>("hangar://voice-learn", (e) => cb(e.payload));
    return () => void un.then((f) => f());
  },
  /** Spoken messages kept on this PC, newest first (voice_keep.rs). */
  voiceKept: (): Promise<Kept[]> => (inTauri ? invoke("voice_kept") : Promise.resolve(mockKept.map((k) => ({ ...k })))),
  voiceKeptBytes: (): Promise<number> => (inTauri ? invoke("voice_kept_bytes") : Promise.resolve(9_400_000)),
  voiceKeptSend: (id: string, view: OnScreen | null): Promise<string> =>
    inTauri ? invoke("voice_kept_send", { id, view }) : (mockKeep(id, { state: "sent", reason: "" }), Promise.resolve("sent")),
  voiceKeptSeen: (id: string, taken: boolean): Promise<void> =>
    inTauri ? invoke("voice_kept_seen", { id, taken }) : Promise.resolve(mockKeep(id, { seen: true })),
  voiceKeptDelete: (id: string): Promise<void> => (inTauri ? invoke("voice_kept_delete", { id }) : Promise.resolve(mockKeep(id, null))),
  voiceKeptSound: async (id: string): Promise<Blob> => new Blob([await invoke<ArrayBuffer>("voice_kept_sound", { id })], { type: "audio/wav" }),
  voiceKeepText: (text: string, view: OnScreen, reason: string): Promise<void> =>
    inTauri ? invoke("voice_keep_text", { text, view, reason }) : Promise.resolve(),
  onVoiceKept: (cb: () => void): (() => void) => {
    if (!inTauri) {
      keptWatch.add(cb);
      return () => void keptWatch.delete(cb);
    }
    const un = listen("hangar://voice-kept", cb);
    return () => void un.then((f) => f());
  },
  /** Mic names the speech server can open (starts Hangar's speech server if needed). */
  voiceMics: (): Promise<string[]> => (inTauri ? invoke("voice_mics") : Promise.resolve(["Microphone (USB Audio)", "Headset Microphone"])),
  /** Waits (up to 10 s) for the next key or mouse button; null = Esc or nothing pressed. */
  voiceCaptureButton: (): Promise<{ name: string; warning: string | null } | null> =>
    inTauri ? invoke("voice_capture_button") : Promise.resolve({ name: "Mouse4", warning: null }),
  notifySettings: (settings: Record<string, unknown>): Promise<void> =>
    inTauri ? invoke("notify_settings_set", { settings }) : Promise.resolve(),
  stt: (endpoint: string, audioB64: string, mime: string): Promise<string> =>
    invoke("stt", { endpoint, audioB64, mime }),
};

export type ChatMode = "default" | "acceptEdits" | "bypassPermissions";

export interface UpdateState {
  stage: "idle" | "checking" | "ready" | "current" | "updating" | "built" | "failed";
  message: string;
  changes: string[];
  log: string[];
  step: string;
  /** A chat asked for it: restart by itself once it is built and nothing is working. */
  restart?: boolean;
  /** The chat that asked, to open again afterwards. */
  return_to?: string;
}

export interface InboxItem {
  id: string;
  at: number;
  kind: "done" | "waiting";
  session_id: string;
  cwd: string;
  project: string;
  title?: string;
  text: string;
}

export interface SessionProc {
  pid: number;
  name: string;
  cmd: string;
  ports: number[];
  mem: number;
  /** "child" runs under the session; "env" was started by it and outlived its parent. */
  via: "child" | "env";
  refused: string | null;
  /** A desktop app you likely use yourself. */
  yours: boolean;
  /** Hangar's call: close it with the chat, or leave it open. */
  close: boolean;
  /** Why, in plain words. */
  why: string;
}

export interface SessionProcs {
  running: boolean;
  kind: string;
  worker: number | null;
  procs: SessionProc[];
}

export interface Closed {
  ended: boolean;
  killed: string[];
  left: string[];
  /** "name (pid): why" of each program left open because something else still uses it. */
  kept: string[];
  archived: string;
  wiped: Wiped | null;
  /** Why the wipe didn't happen; the chat is then archived only. */
  wipe_error: string;
}

export interface Wiped {
  folder: string;
  /** The note file ("" when there was no conversation left to write it from). */
  note: string;
  replies: number;
  /** Bytes sent to the Recycle Bin. */
  freed: number;
  recycled: string[];
  /** Paths the Recycle Bin refused; still where they were. */
  left: string[];
}

export interface PastChat {
  id: string;
  session_id: string;
  name: string;
  cwd: string;
  date: string;
  note: string;
  text: string;
  wiped_at: number;
}

export interface WipePlanRow {
  folder: string;
  id: string;
  name: string;
  date: string;
  bytes: number;
  has_text: boolean;
}

export function errText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return JSON.stringify(e);
}

function mockProcs(): ProcSnapshot {
  const row = (pid: number, name: string, cmd: string, cwd: string, cpu: number, mem: number, ports: number[] = [], vram = 0, ppid: number | null = 1) => ({
    pid, ppid, name, exe: "", cmd, cwd, cpu, mem, ports, vram, gpu_load: vram ? 20 : 0, gpu: vram > 0,
  });
  return {
    self_pid: 999999,
    rows: [
      row(4100, "python.exe", "python.exe main.py --listen", "D:/AI/ComfyUI", 6.2, 2310, [8188], 5200),
      row(4101, "python.exe", "python.exe app.py", "D:/Projects/notes-app", 0.4, 410, [5000]),
      row(4102, "node.exe", "node server.mjs", "D:/Projects/dashboard", 0.1, 120, [8000]),
      row(4103, "python.exe", "python.exe scratch_test.py", "D:/Projects/_scratch", 12.5, 260),
      row(5000, "chrome.exe", "chrome.exe", "", 3.1, 1800, [], 300),
      row(5001, "chrome.exe", "chrome.exe --type=renderer", "", 1.2, 900),
      row(5002, "obs64.exe", "obs64.exe", "", 9.4, 900, [], 600),
    ],
  };
}

function mockOverview(): Overview {
  const wave = (i: number) => Math.max(0, Math.min(100, 12 + 30 * Math.abs(Math.sin(Date.now() / 4000 + i)) + Math.random() * 8));
  const disk = (mount: string, label: string, kind: "SSD" | "HDD", tb: number, freeTb: number) => ({
    mount, label, fs: "NTFS", kind, total: tb * 1e12, free: freeTb * 1e12, removable: false,
    read_bps: Math.random() * 40e6, write_bps: Math.random() * 12e6,
  });
  return {
    host: { name: "DESKTOP-PREVIEW", os: "Windows 11", uptime_s: 3 * 86400 + 4 * 3600 + 120, cpu: "Preview CPU (8 cores)", cores: 8, threads: 16 },
    cores: Array.from({ length: 16 }, (_, i) => wave(i)),
    cpu_mhz: 3400 + Math.round(Math.random() * 900),
    gpu: {
      name: "NVIDIA GeForce RTX 4070", driver: "560.00", util: 8, mem_util: 1, mem_used: 5725, mem_total: 12282, temp: 43,
      power: 37, power_limit: 200, fan: 0, clock_gr: 360, clock_mem: 10501, clock_gr_max: 2760, clock_mem_max: 10501,
      pstate: "P0", encoder: 0, decoder: 2, pcie_gen: 4, pcie_width: 16,
    },
    disks: [disk("C:\\", "Windows", "SSD", 1, 0.41), disk("D:\\", "Data", "SSD", 2, 0.9)],
    nets: [{ name: "Ethernet", rx_bps: Math.random() * 3e6, tx_bps: Math.random() * 6e5, total_rx: 9e11, total_tx: 2e11 }],
  };
}
