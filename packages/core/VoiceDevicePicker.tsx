import { useEffect, useRef, useState } from "react";
import { choices, defaults, deviceList, hotkey, route, saveRoute, setOutput, system, type Endpoint, type Route } from "./voiceDevices.ts";
import { wav } from "./voiceAudio.ts";

function problem(error: unknown) {
  return error instanceof Error ? error.message : "Check microphone and speaker access.";
}

function readSettings() {
  try { return route(); }
  catch { return null; }
}

export function VoiceDevices({ preferred }: { preferred: () => Promise<string> }) {
  const [settings, setSettings] = useState(readSettings);
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  const [name, setName] = useState("");
  const [issue, setIssue] = useState("");
  const [refreshing, setRefreshing] = useState(false);
  const test = useRef<HTMLAudioElement | null>(null);
  const canRoute = typeof HTMLMediaElement.prototype.setSinkId === "function";

  async function refresh(ask: boolean) {
    setRefreshing(true);
    try {
      const list = await deviceList(ask);
      setDevices(list);
      setName(await preferred());
      setIssue("");
    } catch (e) { setIssue(problem(e)); }
    finally { setRefreshing(false); }
  }

  useEffect(() => {
    const read = () => void refresh(false);
    const sync = () => setSettings(readSettings());
    read();
    navigator.mediaDevices?.addEventListener("devicechange", read);
    window.addEventListener("voice-devices-changed", sync);
    return () => {
      navigator.mediaDevices?.removeEventListener("devicechange", read);
      window.removeEventListener("voice-devices-changed", sync);
      test.current?.pause();
      test.current = null;
    };
  }, []);

  function update(change: Partial<Route>) {
    try {
      const next = { ...(settings ?? defaults), ...change };
      saveRoute(next);
      if (test.current) test.current.pause();
      test.current = null;
      setIssue("");
    } catch { setIssue("Could not save this audio selection."); }
  }

  if (!settings) return <div className="mb-2 text-warn" role="alert">
    <p>Cannot read saved audio settings. Reset and reselect your devices before using voice.</p>
    <button type="button" className="text-moon hover:text-gold" onClick={() => update(defaults)}>Reset chat voice devices</button>
    {issue && <p>{issue}</p>}
  </div>;

  async function check() {
    if (!settings) return;
    test.current?.pause();
    const sample = Float32Array.from({ length: 8000 }, (_, i) =>
      0.14 * Math.sin(Math.PI * i / 8000) * Math.sin(2 * Math.PI * 520 * i / 16000));
    const audio = test.current = new Audio("data:audio/wav;base64," + wav([sample], 16000));
    try {
      setIssue("");
      await setOutput(audio, settings);
      if (test.current === audio) await audio.play();
    } catch (e) { if (test.current === audio) setIssue(problem(e)); }
  }

  const mics = choices(devices, "audioinput");
  const outputs = choices(devices, "audiooutput");
  function picker(field: "input" | "output", title: string, options: Endpoint[]) {
    if (!settings) return null;
    const chosen = settings[field];
    return <label className="min-w-0 grid gap-1">
      <span>{title}</span>
      <select aria-label={title} className="min-w-0 w-full h-8 rounded-md bg-night border border-line px-2 text-moon"
        value={chosen.id} onChange={e => {
          const value = options.find(d => d.id === e.target.value);
          if (value) update({ [field]: value });
        }}>
        {!options.some(d => d.id === chosen.id) && <option value={chosen.id}>{chosen.label} (check device)</option>}
        {options.map(d => <option key={d.id} value={d.id}>{d.label}</option>)}
      </select>
    </label>;
  }
  return <div className="grid gap-2 text-xs text-dim mb-2">
    <div className="grid grid-cols-2 gap-2">
      {picker("input", "Microphone", [{ ...hotkey, label: "Voice hotkey · " + (name || system.label) }, system, ...mics])}
      {picker("output", "Speaker / headphones", [system, ...(canRoute ? outputs : [])])}
    </div>
    <div className="flex gap-3 items-center flex-wrap">
      <button className="hover:text-gold text-moon" type="button" onClick={() => void refresh(true)} disabled={refreshing}
        title="Allow microphone access to list audio devices. No audio is saved or sent.">
        {mics.length ? "Refresh devices" : "Allow and list devices"}
      </button>
      <label className="flex items-center gap-2">Volume
        <input type="range" className="w-24 accent-gold" aria-label="Chat voice volume" min={0} max={100}
          value={settings.volume} onChange={e => update({ volume: e.target.valueAsNumber })} />
        {settings.volume}%
      </label>
      <button className="hover:text-gold text-moon" type="button" onClick={() => void check()}>Test speakers</button>
    </div>
    {!canRoute && <p>Output follows Windows. This WebView cannot select a different device.</p>}
    {issue && <p role="alert" className="text-warn">{issue}</p>}
  </div>;
}
