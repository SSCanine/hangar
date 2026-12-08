import React from "react";
import ReactDOM from "react-dom/client";
import "./styles.css";
import { applyAppearance } from "./lib/appearance";

// Before the first paint, so the chosen look never flashes.
applyAppearance();
import App from "./App";
import { ErrorBoundary } from "./components/ErrorBoundary";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);
