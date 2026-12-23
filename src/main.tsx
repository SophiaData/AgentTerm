import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import ErrorBoundary from "./ErrorBoundary";
import { applyDocumentTheme, loadStoredTheme } from "./theme";
import "./styles.css";
import "./styles/runtime.css";
import "./styles/handoff.css";
import "./styles/orchestrator.css";
import "@xterm/xterm/css/xterm.css";

// macOS uses the overlay title bar; expose it so the rail can make room
// for the traffic lights instead of letting them cover the logo.
if (/Mac/i.test(navigator.platform || navigator.userAgent)) {
  document.documentElement.dataset.platform = "macos";
}

const root = document.getElementById("root");

if (!root) {
  throw new Error("AgentTerm root element is missing");
}

applyDocumentTheme(loadStoredTheme());

createRoot(root).render(
  <StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </StrictMode>,
);
