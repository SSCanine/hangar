import React from "react";
import ReactDOM from "react-dom/client";
import "./styles.css";
import { applyAppearance } from "./lib/appearance";

// Before the first paint, so the chosen look never flashes.
applyAppearance();
import App from "./App";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { AssistAskWindow, AssistBar, AssistBorder } from "./components/AssistWindows";
import { SessionsPanel } from "./components/SessionsPanel";
import { VoiceHud } from "./components/VoiceHud";

// Remote help's small windows load this same page and show only their part.
const label = (window as { __TAURI_INTERNALS__?: { metadata?: { currentWindow?: { label?: string } } } }).__TAURI_INTERNALS__?.metadata?.currentWindow?.label;
const part = label?.startsWith("assist-") ? label.slice(7) : new URLSearchParams(location.search).get("assist");
// So does the Sessions panel (?panel previews it in a plain browser).
const isPanel = label === "sessions-panel" || new URLSearchParams(location.search).has("panel");
// And the voice hotkey's HUD (?hud previews it).
const isHud = label === "voice-hud" || new URLSearchParams(location.search).has("hud");
const Root = isHud ? VoiceHud : isPanel ? SessionsPanel : part === "ask" ? AssistAskWindow : part === "bar" ? AssistBar : part === "border" ? AssistBorder : App;

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary>
      <Root />
    </ErrorBoundary>
  </React.StrictMode>,
);
