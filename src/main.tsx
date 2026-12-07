import React from "react";
import ReactDOM from "react-dom/client";
import "./styles.css";
import { applyAppearance } from "./lib/appearance";

// Before the first paint, so the chosen look never flashes.
applyAppearance();
import App from "./App";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
