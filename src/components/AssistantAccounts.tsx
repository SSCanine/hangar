import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { inTauri } from "../lib/api";
import { chooseProfile, useCodexProfile, type CodexProfile } from "../lib/codexProfile";

// Sign-in details live only for the lifetime of the visible control.
export function ProfileAddress({ profile }: { profile: CodexProfile }) {
  const [address, setAddress] = useState<string | null>();
  const [shared, setShared] = useState(false);
  const alternate = profile === 1 ? 2 : 1;
  useEffect(() => {
    let sequence = 0;
    async function identify() {
      const attempt = ++sequence;
      setAddress(undefined);
      setShared(false);
      const read = (slot: number) => inTauri
        ? invoke<string | null>("codex_profile_address", { profile: slot }).catch(() => null)
        : Promise.resolve(null);
      const selected = await read(profile);
      if (sequence !== attempt) return;
      setAddress(selected);
      if (!selected) return;
      const second = await read(alternate);
      if (sequence === attempt) setShared(second?.toLowerCase() === selected.toLowerCase());
    }
    void identify();
    window.addEventListener("focus", identify);
    return () => {
      sequence++;
      window.removeEventListener("focus", identify);
    };
  }, [profile, alternate]);
  return <div role="status" className="min-w-0 basis-full text-xs text-dim">
    {address ? <>Signed in as <bdi className="break-all select-text text-moon">{address}</bdi></>
      : address === undefined ? "Checking account..." : "Email unavailable"}
    {shared && <p className="text-gold mt-1">Codex {alternate} uses this email too.</p>}
  </div>;
}

export function ProfilePicker({ disabled = false }: { disabled?: boolean }) {
  const profile = useCodexProfile();
  return <div className="flex flex-col gap-1.5 min-w-0"><div role="group" aria-label="Codex account" className="flex gap-2">
    {([1, 2] as const).map(n =>
      <button key={n} disabled={disabled} aria-pressed={profile === n}
        className="border rounded-lg px-3 py-1.5 text-[13px] border-line aria-pressed:text-gold aria-pressed:border-gold aria-pressed:bg-gold/10"
        onClick={() => chooseProfile(n)}>Codex {n}</button>)}
  </div>
    {!disabled && <ProfileAddress key={profile} profile={profile} />}
  </div>;
}

export function AssistantAccounts() {
  const profile = useCodexProfile();
  const [busy, setBusy] = useState("");
  const [message, setMessage] = useState("");
  const [status, setStatus] = useState<{slot: CodexProfile; value: string}>();
  useEffect(() => {
    let active = true;
    if (inTauri && !busy) {
      setStatus(undefined);
      void invoke<boolean>("codex_connected", { profile })
        .then(ok => active && setStatus({slot: profile, value: ok ? "Connected" : "Signed out"}))
        .catch(e => active && setStatus({slot: profile, value: String(e)}));
    }
    return () => { active = false; };
  }, [profile, busy]);
  async function login(engine: string) {
    setMessage("");
    setBusy(engine);
    try {
      await invoke("assistant_login", { engine: engine.toLowerCase(), profile });
      if (engine === "Claude") setMessage("Claude sign-in complete.");
    } catch (e) {
      setMessage(String(e));
    } finally {
      setBusy("");
    }
  }
  const current = status?.slot === profile ? status.value : inTauri ? "Checking…" : "Preview";
  return <div className="space-y-3">
    <p className="text-dim text-[13px]">Install Codex CLI or native Claude Code on this PC. Each opens its own browser sign-in.</p>
    <div className="flex items-center gap-3 flex-wrap">
      <ProfilePicker disabled={!!busy}/>
      <span className="text-[13px] text-dim" role="status">{current}</span>
    </div>
    <p className="text-[12px] text-dim">The selected Codex account supplies the meter and new chats. Existing chats keep their original account. Both accounts are visible to this Windows user.</p>
    <div className="flex flex-wrap gap-2">
      {["Claude", "Codex"].map(engine => <button key={engine} disabled={!!busy || (engine === "Codex" && current === "Connected")}
        onClick={() => void login(engine)}
        className="rounded-lg border border-line bg-raise hover:border-gold px-4 py-2 disabled:opacity-60">
        {busy === engine ? "Signing in…" : engine === "Codex" && current === "Connected" ? "Codex " + profile + " connected" : "Sign in to " + engine}
      </button>)}
    </div>
    <p role="status" className="text-[13px] text-moon">{busy ? "Finish sign-in in your browser." : message}</p>
  </div>;
}
