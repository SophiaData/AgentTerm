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
