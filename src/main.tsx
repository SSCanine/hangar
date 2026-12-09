import React from "react";
import ReactDOM from "react-dom/client";
import "./styles.css";
import { applyAppearance } from "./lib/appearance";

// Before the first paint, so the chosen look never flashes.
applyAppearance();
import App from "./App";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { AssistAskWindow, AssistBar, AssistBorder } from "./components/AssistWindows";

// Remote help's small windows load this same page and show only their part.
const label = (window as { __TAURI_INTERNALS__?: { metadata?: { currentWindow?: { label?: string } } } }).__TAURI_INTERNALS__?.metadata?.currentWindow?.label;
const part = label?.startsWith("assist-") ? label.slice(7) : new URLSearchParams(location.search).get("assist");
const Root = part === "ask" ? AssistAskWindow : part === "bar" ? AssistBar : part === "border" ? AssistBorder : App;

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary>
      <Root />
    </ErrorBoundary>
  </React.StrictMode>,
);
