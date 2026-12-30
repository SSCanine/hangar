import { selectInput } from "./voiceAudio.ts";

export type Endpoint = { id: string; label: string };
export type Route = { input: Endpoint; output: Endpoint; volume: number };
export const system = { id: "", label: "Windows default" };
export const hotkey = { id: "hotkey", label: "Voice hotkey mic" };
const storageKey = "chatVoice.devices.v1";
type Device = Pick<MediaDeviceInfo, "kind" | "deviceId" | "label">;

function endpoint(value: unknown, fallback: Endpoint): Endpoint {
  if (!value || typeof value !== "object" || !("id" in value) || !("label" in value)
    || typeof value.id !== "string" || typeof value.label !== "string") return fallback;
  return { id: value.id, label: value.label };
}

export function route(): Route {
  const raw = localStorage.getItem(storageKey);
  const saved = raw ? JSON.parse(raw) : {};
  return {
    input: endpoint(saved.input, hotkey),
    output: endpoint(saved.output, system),
    volume: typeof saved.volume === "number" ? Math.min(100, Math.max(0, saved.volume)) : 85,
  };
}

export function saveRoute(next: Route) {
  localStorage.setItem(storageKey, JSON.stringify(next));
  window.dispatchEvent(new Event("voice-devices-changed"));
}

export function choices(devices: Device[], kind: "audioinput" | "audiooutput"): Endpoint[] {
  return devices.filter(d => d.kind === kind && d.deviceId && d.label &&
      d.deviceId !== "default" && d.deviceId !== "communications")
    .map(d => ({ id: d.deviceId, label: d.label }));
}

// A driver reinstall can rotate the device ID. Rebind only an unambiguous full name.
export function resolve(devices: Device[], kind: "audioinput" | "audiooutput", saved: Endpoint) {
  if (!saved.id) return "";
  const list = choices(devices, kind);
  if (list.some(d => d.id === saved.id)) return saved.id;
  const matches = list.filter(d => d.label === saved.label);
  if (matches.length === 1) return matches[0].id;
  throw new Error(kind === "audioinput"
    ? "Selected microphone unavailable. Refresh the device list and choose a mic."
    : "Selected output unavailable. Refresh the device list and choose speakers.");
}

export async function deviceList(ask: boolean) {
  const media = navigator.mediaDevices;
  if (!media?.enumerateDevices) throw new Error("Audio devices are unavailable in this window.");
  const list = await media.enumerateDevices();
  if (!ask || list.some(d => d.kind === "audioinput" && d.label && d.deviceId !== "default")) return list;
  // WebView may redact device names until the first permission grant.
  const permission = await media.getUserMedia({ audio: true });
  try { return await media.enumerateDevices(); }
  finally { permission.getTracks().forEach(t => t.stop()); }
}

export async function inputId(saved: Endpoint, preferred: () => Promise<string>) {
  if (!saved.id) return undefined;
  if (saved.id === hotkey.id) {
    const name = (await preferred()).trim();
    return name ? selectInput(await deviceList(true), name) : undefined;
  }
  return resolve(await deviceList(true), "audioinput", saved);
}

export async function setOutput(audio: HTMLMediaElement, settings = route()) {
  audio.volume = settings.volume / 100;
  if (!settings.output.id) return;
  if (typeof audio.setSinkId !== "function") throw new Error("This WebView cannot switch speakers. Choose Windows default.");
  const id = await resolve(await deviceList(false), "audiooutput", settings.output);
  try { await audio.setSinkId(id); }
  catch { throw new Error("Windows did not open that output. Check device access or select another output."); }
}
