import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import {
  daemonCompatibilityIssues,
  sameCompatibilityIssues,
  type DaemonHealthSnapshot,
} from "./daemonCompatibility";

export const DAEMON_COMPATIBILITY_POLL_MS = 30_000;

/**
 * Polls Tauri `daemon_status` (GET /healthz) and reports why this client and
 * the running agenttermd may not understand each other. Any failure or an
 * unknown command shape yields no issues: an offline daemon is already shown
 * by the shell's connection banner.
 */
export function useDaemonCompatibilityIssues(): string[] {
  const [issues, setIssues] = useState<string[]>([]);
  useEffect(() => {
    let alive = true;
    let inFlight = false;
    const check = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const status = await invoke<DaemonHealthSnapshot | null>(
          "daemon_status",
        );
        if (!alive) return;
        const next = daemonCompatibilityIssues(status);
        setIssues((previous) =>
          sameCompatibilityIssues(previous, next) ? previous : next,
        );
      } catch {
        // Reuse the previous empty array so a daemon that keeps failing does
        // not trigger a fresh render every poll.
        if (alive)
          setIssues((previous) => (previous.length === 0 ? previous : []));
      } finally {
        inFlight = false;
      }
    };
    void check();
    const timer = window.setInterval(
      () => void check(),
      DAEMON_COMPATIBILITY_POLL_MS,
    );
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, []);
  return issues;
}
