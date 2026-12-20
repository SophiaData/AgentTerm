import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { normalizeRuntimeStatus, type RuntimeStatus } from "./runtimeTypes";

export function useRuntimeStatus() {
  const [status, setStatus] = useState<RuntimeStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const mounted = useRef(true);

  const refresh = useCallback(async () => {
    try {
      const next = normalizeRuntimeStatus(await invoke("runtime_status"));
      if (!mounted.current) return;
      setStatus((current) =>
        current && next && next.revision < current.revision ? current : next,
      );
      setError(null);
    } catch (cause) {
      if (!mounted.current) return;
      setStatus(null);
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }, []);

  useEffect(() => {
    mounted.current = true;
    let disposed = false;
    let unlisten: UnlistenFn | null = null;
    void refresh();
    void listen("runtime:changed", () => {
      if (!disposed) void refresh();
    })
      .then((handler) => {
        if (disposed) handler();
        else unlisten = handler;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      mounted.current = false;
      unlisten?.();
    };
  }, [refresh]);

  return { status, error, refresh };
}
