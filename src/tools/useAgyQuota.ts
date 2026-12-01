import { useCallback, useEffect, useRef, useState } from "react";
import type { AgyQuotaSnapshot } from "./types";

type Invoke = <T>(
  command: string,
  args?: Record<string, unknown>,
) => Promise<T>;

async function defaultInvoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(command, args);
}

export type AgyQuotaState = {
  quota: AgyQuotaSnapshot | null;
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
};

export function useAgyQuota(
  shouldTrack: boolean,
  openSessionCount: number,
  invoke: Invoke = defaultInvoke,
): AgyQuotaState {
  const [quota, setQuota] = useState<AgyQuotaSnapshot | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const inFlight = useRef(false);
  const mounted = useRef(true);
  const lastSessionCount = useRef(0);
  const initialized = useRef(false);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const refresh = useCallback(async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    if (mounted.current) {
      setLoading(true);
      setError(null);
    }
    try {
      const next = await invoke<AgyQuotaSnapshot>("get_agy_quota", {});
      if (mounted.current) {
        setQuota(next);
        setError(null);
      }
    } catch (cause) {
      if (mounted.current) {
        const detail = cause instanceof Error ? cause.message : String(cause);
        setError(detail);
      }
    } finally {
      inFlight.current = false;
      if (mounted.current) {
        setLoading(false);
      }
    }
  }, [invoke]);

  useEffect(() => {
    const previousCount = lastSessionCount.current;
    lastSessionCount.current = openSessionCount;
    if (!shouldTrack) return;
    const sessionOpened = openSessionCount > previousCount;
    if (!initialized.current || sessionOpened) {
      initialized.current = true;
      void refresh();
    }
  }, [shouldTrack, openSessionCount, refresh]);

  return { quota, loading, error, refresh };
}
