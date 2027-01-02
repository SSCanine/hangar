import { SoundPickerView } from "./SoundPickerView";
import { AssistantAccounts } from "../components/AssistantAccounts";
import clsx from "clsx";
import { AudioLines, Bell, BellRing, CheckCircle2, FolderOpen, MessagesSquare, Play, Plus, Send, Trash2, Volume2, X, XCircle } from "lucide-react";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useState } from "react";
import { api, errText, type ChatMode } from "../lib/api";
import { ensureRunning } from "../lib/actions";
import { AppearanceCard } from "../components/AppearanceCard";
import { PicturesCard } from "../components/PictureLibrary";
import { RemoteCard } from "../components/RemoteCard";
import { SessionsPanelCard } from "../components/SessionsPanelCard";
import { VoiceDevices } from "../../packages/core/VoiceDevicePicker";
import { VoiceHotkeyCard } from "../components/VoiceHotkeyCard";
import { UpdatesCard } from "../components/UpdatesCard";
import { hookSettings } from "../lib/chatSounds";
import { ChatSoundsCard } from "../components/ChatSoundsCard";
import { playChime, speak } from "../lib/speech";
import { useStore } from "../lib/store";
import { useDuet } from "../lib/duet";
import { DUET_URL, needsDefault, type DuetAccount, type DuetSettings } from "../lib/duetCore";
import { KOKORO_VOICES } from "../lib/voice";

const STYLES = [
  { id: "bell", name: "Bell", hint: "soft glass bell" },
  { id: "marimba", name: "Marimba", hint: "short wooden notes" },
  { id: "glass", name: "Glass", hint: "high and very quiet" },
] as const;

const READ_MODES = [
  { id: "full", name: "Full reply", hint: "every word Claude wrote" },
  { id: "brief", name: "Brief", hint: "a few sentences: what happened and what you need to do" },
] as const;

const CHAT_MODES: { id: ChatMode; name: string; hint: string }[] = [
  { id: "default", name: "Ask me", hint: "Claude asks before edits and commands; answer in the chat's Terminal (recommended)" },
  { id: "acceptEdits", name: "Allow edits", hint: "file edits go ahead; commands still ask" },
  { id: "bypassPermissions", name: "Never ask", hint: "everything runs without asking (risky)" },
];

const CODEX_MODES = [
  { ask: true, name: "Ask me", hint: "a pop-up with Allow and Deny when Codex needs to go outside the chat's folder or use the internet" },
  { ask: false, name: "Stay in the folder", hint: "Codex can't ask: anything outside the chat's folder fails" },
];

// Kokoro voice ids start with accent + gender: af = American woman, bm = British man, ...
const GROUPS: Record<string, string> = { af: "American, female", am: "American, male", bf: "British, female", bm: "British, male" };

function voiceLabel(id: string): string {
  const name = id.split("_")[1] ?? id;
  return name.charAt(0).toUpperCase() + name.slice(1);
}

function Toggle({ on, onChange, label, hint }: { on: boolean; onChange: (v: boolean) => void; label: string; hint?: string }) {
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
        {hint && <span className="block text-[12.5px] text-dim">{hint}</span>}
      </span>
    </label>
  );
}

function Card({ icon, title, children }: { icon: React.ReactNode; title: string; children: React.ReactNode }) {
  return (
    <section className="rounded-2xl border border-line bg-panel/50 p-6 mb-5">
      <h2 className="flex items-center gap-2.5 text-[17px] font-semibold mb-3">
        {icon} {title}
      </h2>
      {children}
    </section>
  );
}

/** Settings > Claude Duet: turn hand-off cards on, list the Google accounts connected to Claude, and
 *  pick which one Duet works in. With two or more accounts and none picked, it asks you to pick. */
function DuetSettingsCard() {
  const { settings, loaded, load, save } = useDuet();
  const toast = useStore((s) => s.toast);
  useEffect(() => void load(), [load]);
  // Account rows being typed; saved when a box loses focus.
  const [rows, setRows] = useState<DuetAccount[]>([]);
  useEffect(() => setRows(settings.accounts.length ? settings.accounts : settings.enabled ? [{ label: "", email: "" }] : []), [settings]);

  const put = (next: DuetSettings) => void save(next).catch((e) => toast(errText(e), "bad"));
  const saveRows = (list: DuetAccount[]) => {
    const typed = list.filter((a) => a.email.trim());
    const bad = typed.find((a) => !/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(a.email.trim()));
    if (bad) return toast(`"${bad.email}" doesn't look like an email address`, "bad");
    const next = typed.map((a) => ({ label: a.label.trim() || a.email.trim(), email: a.email.trim() }));
    if (JSON.stringify(next) === JSON.stringify(settings.accounts)) return;
    put({ ...settings, accounts: next });
  };
  const edit = (i: number, field: keyof DuetAccount, value: string) => setRows((rs) => rs.map((r, j) => (j === i ? { ...r, [field]: value } : r)));
  const remove = (i: number) => {
    const next = rows.filter((_, j) => j !== i);
    setRows(next);
    saveRows(next);
  };
  const several = settings.accounts.length > 1;
  const ask = settings.enabled && needsDefault(settings);
  const input = "h-9 px-2.5 rounded-lg bg-night border border-line focus:border-gold focus:outline-none text-[13.5px] min-w-0";

  return (
    <Card icon={<Send size={18} className="text-gold" />} title="Claude Duet">
      <p className="text-[13px] text-dim mb-2">
        Claude Duet is Anthropic's cloud agent (
        <button onClick={() => void api.openUrl(DUET_URL)} className="text-gold underline underline-offset-2">
          claude.ai/duet
        </button>
        ), included on paid Claude plans. It works through the connectors on your Claude account, such as Gmail and Google Drive. Duet never sends email or messages for you: it writes them out for you to send.
      </p>
      {loaded && (
        <Toggle
          on={settings.enabled}
          onChange={(v) => put({ ...settings, enabled: v })}
          label="Offer Duet hand-offs in chats"
          hint="Chats Hangar starts can suggest web research, email drafting and similar cloud tasks as a card: Send to Duet copies the prompt and opens Duet for you to paste, and Pull result brings the answer back into the chat. Applies to chats started after you change it."
        />
      )}
      {settings.enabled && (
        <div className="mt-3">
          <div className="text-[13px] text-dim mb-1">Google accounts connected to Claude</div>
          <p className="text-[12px] text-faint mb-2">
            Add each Google account you've connected to Claude (on claude.ai: Settings, then Connectors, and Duet's own settings). If you use more than one, Hangar asks which one Duet should use, and every card shows the account it goes to, so your accounts don't get mixed up.
          </p>
          {ask && (
            <div className="mb-3 rounded-xl border border-gold bg-gold/10 p-3">
              <div className="text-[13.5px] font-medium mb-1.5">You have {settings.accounts.length} accounts. Which one should Duet use for these tools?</div>
              <div className="flex flex-col gap-1">
                {settings.accounts.map((a) => (
                  <button key={a.email} onClick={() => put({ ...settings, default: a.email })} className="text-left h-8 px-2.5 rounded-lg hover:bg-raise text-[13px]">
                    <span className="text-moon">{a.label}</span> {a.label !== a.email && <span className="text-dim">· {a.email}</span>}
                  </button>
                ))}
              </div>
              <div className="text-[12px] text-dim mt-1">You can still switch accounts on any card before sending it.</div>
            </div>
          )}
          <div className="flex flex-col gap-1.5">
            {rows.map((r, i) => {
              const isDefault = several && !!r.email.trim() && settings.default.toLowerCase() === r.email.trim().toLowerCase();
              return (
                <div key={i} className="flex items-center gap-1.5">
                  <input value={r.label} onChange={(e) => edit(i, "label", e.target.value)} onBlur={() => saveRows(rows)} placeholder="Name (Work, School...)" className={clsx(input, "w-[150px]")} />
                  <input value={r.email} onChange={(e) => edit(i, "email", e.target.value)} onBlur={() => saveRows(rows)} placeholder="you@example.com" spellCheck={false} className={clsx(input, "flex-1")} />
                  {several && r.email.trim() && (
                    <button
                      onClick={() => put({ ...settings, default: r.email.trim() })}
                      title="Duet works in this account unless a card says otherwise"
                      className={clsx("h-9 px-2.5 rounded-lg text-[12.5px] shrink-0", isDefault ? "bg-gold/15 text-gold" : "text-dim hover:text-moon hover:bg-raise")}
                    >
                      {isDefault ? "Default" : "Make default"}
                    </button>
                  )}
                  <button title="Remove" onClick={() => remove(i)} className="w-9 h-9 grid place-items-center rounded-lg text-dim hover:text-bad hover:bg-raise shrink-0">
                    <Trash2 size={14} />
                  </button>
                </div>
              );
            })}
          </div>
          <button onClick={() => setRows((rs) => [...rs, { label: "", email: "" }])} className="mt-2 h-8 px-2.5 rounded-lg flex items-center gap-1.5 text-[13px] text-dim hover:text-moon hover:bg-raise">
            <Plus size={14} /> Add an account
          </button>
          <p className="text-[12px] text-faint mt-2">
            Duet saves each result in a Google Drive folder called "Duet Inbox" in the account the card names. Pull result reads it through your Claude chats' own Google Drive connector, so if that connector is signed in to a different account, share that folder with it, or paste Duet's reply into the chat yourself.
          </p>
        </div>
      )}
    </Card>
  );
}

export function SettingsView() {
  const s = useStore();
  const [pickerOpen, setPickerOpen] = useState(false);
  useEffect(() => {
    // Older windows may still have the former standalone view saved.
    if (s.view.type === "soundpicker") {
      s.go({type:"settings", section:"soundpicker"});
      return;
    }
    if (s.view.type !== "settings" || s.view.section !== "soundpicker") return;
    setPickerOpen(true);
    const frame = requestAnimationFrame(() => document.getElementById("settings-sound-picker")?.scrollIntoView({block:"start"}));
    return () => cancelAnimationFrame(frame);
  }, [s.view, s.go]);
  const { set } = s;
  const [voices, setVoices] = useState<string[]>([]);
  // "missing" = no voice server answered and Hangar couldn't start one, so read-aloud can't work yet.
  const [voiceState, setVoiceState] = useState<"checking" | "ready" | "missing">("checking");
  const [hook, setHook] = useState<{ installed: boolean; events: string[]; settings?: string } | null>(null);

  useEffect(() => {
    api.hookStatus().then(setHook).catch(() => setHook(null));
  }, []);

  const findVoices = useCallback(async () => {
    setVoiceState("checking");
    try {
      let v = await api.ttsVoices();
      // Kokoro is off: it is a light CPU server, so start it to list the voices.
      if (!v.length && (await ensureRunning("kokoro", 45_000))) v = await api.ttsVoices();
      setVoices(v);
      setVoiceState(v.length ? "ready" : "missing");
    } catch {
      setVoiceState("missing");
    }
  }, []);
  useEffect(() => void findVoices(), [findVoices]);

  // The hook reads these from notify.json.
  useEffect(() => {
    void api.notifySettings(hookSettings(s));
  }, [s.chime, s.chimeWaiting, s.chimeStyle, s.popups, s.colorSounds]);

  const [mode, setMode] = useState<ChatMode | null>(null);
  useEffect(() => void api.chatModeGet().then(setMode).catch(() => setMode("default")), []);
  const pickMode = (m: ChatMode) => api.chatModeSet(m).then(setMode).catch((e) => s.toast(errText(e), "bad"));

  const [codexAsk, setCodexAsk] = useState<boolean | null>(null);
  useEffect(() => void api.codexAskGet().then(setCodexAsk).catch(() => setCodexAsk(false)), []);
  const pickCodexAsk = (on: boolean) => api.codexAskSet(on).then(setCodexAsk).catch((e) => s.toast(errText(e), "bad"));

  // The folder new chats start in ("" = the home folder). Typed values save when the box loses focus.
  const [folder, setFolder] = useState("");
  const [savedFolder, setSavedFolder] = useState("");
  useEffect(() => void api.chatFolderGet().then((f) => (setFolder(f), setSavedFolder(f))).catch(() => {}), []);
  const saveFolder = (f: string) => {
    if (f.trim() === savedFolder) return;
    api
      .chatFolderSet(f)
      .then((v) => (setFolder(v), setSavedFolder(v), s.toast(v ? "New chats start in " + v : "New chats start in your home folder", "ok")))
      .catch((e) => (setFolder(savedFolder), s.toast(errText(e), "bad")));
  };

  // Keep a task list: chats Hangar starts check and add tasks (Tasks page) through hangar.exe.
  const [trackTasks, setTrackTasks] = useState<boolean | null>(null);
  useEffect(() => void api.chatTasksGet().then(setTrackTasks).catch(() => setTrackTasks(true)), []);
  const pickTrack = (on: boolean) => api.chatTasksSet(on).then(setTrackTasks).catch((e) => s.toast(errText(e), "bad"));

  const english = voices.filter((v) => GROUPS[v.slice(0, 2)]);
  const list = english.length ? english : KOKORO_VOICES.map((v) => v.id);
  const current = s.ttsVoice.kokoro ?? "af_heart";

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[760px] mx-auto px-10 pt-10 pb-16">
        <h1 className="text-[34px] leading-none font-semibold tracking-[-0.02em] mb-2" style={{ fontVariationSettings: '"wdth" 90' }}>
          Settings
        </h1>
        <p data-advanced className="text-dim mb-8">Your phone, assistant accounts, workspace, chimes and the voice that reads replies to you. Changes save right away.</p>

        <Card icon={<MessagesSquare size={18} className="text-gold" />} title="Assistant accounts">
          <AssistantAccounts />
        </Card>
        <UpdatesCard />
        <AppearanceCard />
        <PicturesCard />
        <RemoteCard />

        <Card icon={<MessagesSquare size={18} className="text-gold" />} title="Chat permissions and workspace">
          <p className="text-[13px] text-dim mb-3">
            How chats that Hangar starts (from the Chats page or the phone) handle permission.
          </p>
          <div className="text-[13px] text-dim mb-2">Claude</div>
          <div className="grid grid-cols-3 gap-2">
            {CHAT_MODES.map((m) => (
              <button
                key={m.id}
                onClick={() => void pickMode(m.id)}
                className={clsx(
                  "rounded-xl border px-3 py-2.5 text-left transition-colors",
                  mode === m.id ? (m.id === "bypassPermissions" ? "border-bad bg-bad/10" : "border-gold bg-gold/10") : "border-line hover:border-faint",
                )}
              >
                <div className="text-[14px] font-medium">{m.name}</div>
                <div className="text-[12px] text-dim">{m.hint}</div>
              </button>
            ))}
          </div>
          {mode === "bypassPermissions" && (
            <p className="text-[12.5px] text-bad mt-2">
              Claude can edit and delete files and run any command in that folder without asking, and so can anyone with a paired phone. Only use this in folders you can afford to lose.
            </p>
          )}
          <div className="mt-4">
            <div className="text-[13px] text-dim mb-2">Codex</div>
            <div className="grid grid-cols-2 gap-2">
              {CODEX_MODES.map((m) => (
                <button key={m.name} aria-pressed={codexAsk === m.ask} onClick={() => void pickCodexAsk(m.ask)} className={clsx("rounded-xl border px-3 py-2.5 text-left transition-colors", codexAsk === m.ask ? "border-gold bg-gold/10" : "border-line hover:border-faint")}>
                  <div className="text-[14px] font-medium">{m.name}</div>
                  <div className="text-[12px] text-dim">{m.hint}</div>
                </button>
              ))}
            </div>
            <p className="text-[12px] text-dim mt-1.5">Either way Codex can change files and run commands in the chat's folder without asking. A change here counts from your next message.</p>
          </div>
          <div className="mt-4">
            <div className="text-[13px] text-dim mb-2">Default workspace for Claude and Codex</div>
            <div className="flex items-center gap-1.5 h-9 px-2.5 rounded-lg bg-night border border-line focus-within:border-gold">
              <input
                value={folder}
                onChange={(e) => setFolder(e.target.value)}
                onBlur={() => saveFolder(folder)}
                onKeyDown={(e) => e.key === "Enter" && (e.currentTarget as HTMLInputElement).blur()}
                placeholder="Your home folder"
                spellCheck={false}
                className="flex-1 min-w-0 bg-transparent text-[13.5px] focus:outline-none"
              />
              <button
                title="Pick a folder"
                onClick={() => void pickFolder({ directory: true, defaultPath: folder || undefined }).then((d) => typeof d === "string" && saveFolder(d))}
                className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise"
              >
                <FolderOpen size={14} />
              </button>
              {folder && (
                <button title="Use my home folder" onClick={() => (setFolder(""), saveFolder(""))} className="w-7 h-7 grid place-items-center rounded-md text-dim hover:text-moon hover:bg-raise">
                  <X size={14} />
                </button>
              )}
            </div>
            <p className="text-[12px] text-dim mt-1.5">New desktop chats use this folder and its project instructions. You can change it per chat. Phone access also starts here.</p>
          </div>
          <div className="mt-3">
            <Toggle
              on={trackTasks ?? true}
              onChange={(v) => void pickTrack(v)}
              label="Keep a task list"
              hint="Chats Hangar starts check the open tasks for their folder, and log anything they leave open on the Tasks page. Chats you start elsewhere are not affected."
            />
          </div>
        </Card>

        <DuetSettingsCard />
        <SessionsPanelCard />
        <section className="rounded-xl border border-line p-4 bg-panel">
          <h3 className="font-semibold text-moon mb-1">Chat voice devices</h3>
          <p className="text-dim text-xs mb-3">For ChatGPT Live and local speech in your chats. Choices are saved on this device. Start a new call to apply changes.</p>
          <VoiceDevices preferred={async () => (await api.voiceGet()).settings.mic} />
        </section>
        <VoiceHotkeyCard />

        <section id="settings-sound-picker" className="scroll-mt-5 rounded-2xl border border-line bg-panel/50 p-6 mb-5">
          <h2>
            <button type="button" aria-expanded={pickerOpen} aria-controls="sound-picker-tools"
              onClick={() => {
                setPickerOpen(!pickerOpen);
                if (pickerOpen && s.view.type === "settings" && s.view.section) s.go({type:"settings"});
              }}
              className="flex items-center gap-2.5 w-full text-left font-semibold text-[17px] hover:text-gold">
              <AudioLines size={18} className="text-gold" /> Sound picker
              <span aria-hidden="true" className="ml-auto font-normal text-gold text-[13px]">{pickerOpen ? "Hide" : "Open"}</span>
            </button>
          </h2>
          <div id="sound-picker-tools" hidden={!pickerOpen}>{pickerOpen && <SoundPickerView />}</div>
          {!pickerOpen && <p className="text-[13.5px] text-dim mt-2">Find, preview and add sounds to a project.</p>}
        </section>
        <Card icon={<BellRing size={18} className="text-gold" />} title="Chat sounds">
          <ChatSoundsCard />
        </Card>

        <Card icon={<Bell size={18} className="text-gold" />} title="Chimes">
          <Toggle on={s.chime} onChange={(v) => set({ chime: v })} label="Chime when Claude finishes" hint="Every Claude Code session (VS Code and background jobs) and Hangar's assistant." />
          <Toggle
            on={s.popups}
            onChange={(v) => set({ popups: v })}
            label="Show a Windows notification"
            hint="Says which conversation it came from. Click it, or Open conversation, to jump into that chat in Hangar."
          />
          <Toggle on={s.chimeWaiting} onChange={(v) => set({ chimeWaiting: v })} label="Chime when Claude is waiting for you" hint="A permission prompt or a question. A lower chime, or the chat's own sound." />
          <div className="mt-4">
            <div className="text-[13px] text-dim mb-2">Chime style</div>
            <div className="grid grid-cols-3 gap-2">
              {STYLES.map((st) => (
                <button
                  key={st.id}
                  onClick={() => {
                    set({ chimeStyle: st.id });
                    playChime("done", st.id);
                  }}
                  className={clsx(
                    "rounded-xl border px-3 py-2.5 text-left transition-colors",
                    s.chimeStyle === st.id ? "border-gold bg-gold/10" : "border-line hover:border-faint",
                  )}
                >
                  <div className="text-[14px] font-medium">{st.name}</div>
                  <div className="text-[12px] text-dim">{st.hint}</div>
                </button>
              ))}
            </div>
            <div className="flex gap-2 mt-3">
              <button onClick={() => playChime("done")} className="h-8 px-3 rounded-lg bg-raise hover:bg-line text-[13px] flex items-center gap-1.5">
                <Play size={13} /> Test "done"
              </button>
              <button onClick={() => playChime("waiting")} className="h-8 px-3 rounded-lg bg-raise hover:bg-line text-[13px] flex items-center gap-1.5">
                <Play size={13} /> Test "waiting"
              </button>
            </div>
          </div>
        </Card>

        <Card icon={<Volume2 size={18} className="text-gold" />} title="Voice">
          <p className="text-[13px] text-dim mb-3">
            Kokoro reads replies aloud: a small open-source voice that runs on the CPU, so it never touches the GPU.
          </p>
          {voiceState === "missing" && (
            <div className="mb-3 rounded-lg border border-line bg-night/60 px-3 py-2.5 text-[13px]">
              <p className="font-medium">No voice server on this PC, so read-aloud is off.</p>
              <p className="text-dim mt-1">
                To add one, run Kokoro-FastAPI on port 8880, for example{" "}
                <code className="text-[12px]">docker run -p 8880:8880 ghcr.io/remsky/kokoro-fastapi-cpu:latest</code>, or set{" "}
                <code className="text-[12px]">HANGAR_TTS_URL</code> to another Kokoro-compatible server. Then press Check again.
              </p>
              <button
                onClick={() => void findVoices()}
                className="mt-2 h-8 px-3 rounded-lg border border-line hover:border-gold text-[13px]"
              >
                Check again
              </button>
            </div>
          )}
          {voiceState === "checking" && <p className="text-[13px] text-dim mb-3">Looking for the voice server…</p>}
          <div className="grid grid-cols-[1fr_auto] gap-3 items-end">
            <label className="block">
              <span className="text-[13px] text-dim">Voice</span>
              <select
                value={current}
                disabled={voiceState !== "ready"}
                onChange={(e) => set({ ttsProvider: "kokoro", ttsVoice: { ...s.ttsVoice, kokoro: e.target.value } })}
                className="mt-1 w-full h-9 px-2 rounded-lg bg-night border border-line focus:outline-none focus:border-gold disabled:opacity-50"
              >
                {Object.entries(GROUPS).map(([prefix, label]) => {
                  const group = list.filter((v) => v.startsWith(prefix));
                  return group.length ? (
                    <optgroup key={prefix} label={label}>
                      {group.map((v) => (
                        <option key={v} value={v}>
                          {voiceLabel(v)}
                        </option>
                      ))}
                    </optgroup>
                  ) : null;
                })}
              </select>
            </label>
            <button
              disabled={voiceState !== "ready"}
              title={voiceState === "ready" ? undefined : "Needs a voice server (see above)"}
              onClick={() => {
                set({ ttsProvider: "kokoro" });
                void speak("settings:preview", "Hi. This is how I'll read your replies. Claude finished the job, and everything checked out.", { label: "Voice preview" });
              }}
              className="h-9 px-4 rounded-lg bg-gold text-night font-medium text-[13px] flex items-center gap-1.5 disabled:opacity-40 disabled:cursor-not-allowed"
            >
              <Play size={13} /> Preview
            </button>
          </div>
          <label className="block mt-4">
            <span className="text-[13px] text-dim">Speed: {s.ttsSpeed.toFixed(2)}x</span>
            <input
              type="range"
              min={0.7}
              max={1.5}
              step={0.05}
              value={s.ttsSpeed}
              onChange={(e) => set({ ttsSpeed: Number(e.target.value) })}
              className="w-full accent-[var(--color-gold)]"
            />
          </label>
          <div className="mt-4">
            <div className="text-[13px] text-dim mb-2">Read aloud for Claude Code replies</div>
            <div className="grid grid-cols-2 gap-2">
              {READ_MODES.map((m) => (
                <button
                  key={m.id}
                  onClick={() => set({ readAloud: m.id })}
                  className={clsx(
                    "rounded-xl border px-3 py-2.5 text-left transition-colors",
                    s.readAloud === m.id ? "border-gold bg-gold/10" : "border-line hover:border-faint",
                  )}
                >
                  <div className="text-[14px] font-medium">{m.name}</div>
                  <div className="text-[12px] text-dim">{m.hint}</div>
                </button>
              ))}
            </div>
            <p className="text-[12px] text-faint mt-1.5">
              Used by the play button under the bell, auto-read and the notification's Read aloud. Briefs come from your local model (the Quick job in Ollama); with none running, Hangar cuts a short version from the reply itself.
            </p>
          </div>
          <div className="mt-2">
            <Toggle
              on={s.autoReadInbox}
              onChange={(v) => set({ autoReadInbox: v })}
              label="Read new Claude Code replies aloud automatically"
              hint="Off: press play on a message when you want it. When several finish, they are read one after another."
            />
            <Toggle on={s.autoSpeak} onChange={(v) => set({ autoSpeak: v })} label="Read Hangar assistant replies aloud automatically" />
          </div>
        </Card>

        <Card icon={hook?.installed ? <CheckCircle2 size={18} className="text-live" /> : <XCircle size={18} className="text-bad" />} title="Claude Code hook">
          {hook?.installed ? (
            <p className="text-[13.5px] text-dim">
              Installed in your Claude Code settings on {hook.events.join(" and ")}. Each finished reply or wait plays a chime and lands under the bell, even when Hangar is closed.
            </p>
          ) : (
            <p className="text-[13.5px] text-dim">
              Not installed. Ask Claude to add Hangar's notification hook (hooks/hangar_notify.py) to the Stop and Notification events in ~/.claude/settings.json.
            </p>
          )}
        </Card>
      </div>
    </div>
  );
}
