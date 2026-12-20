import { useEffect, useRef } from "react";
import { listen } from "@tauri-apps/api/event";

/** Coalesces bursts of daemon change events into one refresh call. */
export const EVENT_RELOAD_DEBOUNCE_MS = 120;

export type DebouncedEventRefreshOptions = {
  /** Quiet period after the last event before `refresh` runs. */
  delayMs: number;
  /** Runs once after every listener of this subscription is registered. */
  onSubscribed?: () => void;
  /** Receives a subscription failure; registered listeners are still cleaned up. */
  onError?: (cause: unknown) => void;
};

/**
 * Subscribes to Tauri events and calls `refresh` once after a quiet period.
 * The timer, late-resolving `listen` promises and unlisten handles are all
 * owned by one effect: a new `events` list or unmount tears them down, so
 * callers no longer hand-write debounce timers and disposed flags.
 */
export function useDebouncedEventRefresh(
  events: readonly string[],
  refresh: () => void,
  options: DebouncedEventRefreshOptions,
): void {
  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;
  const optionsRef = useRef(options);
  optionsRef.current = options;
  // Arrays are usually inline literals; the joined names are the real key.
  const key = events.join("\n");
  useEffect(() => {
    let disposed = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let unlisteners: Array<() => void> = [];
    const schedule = () => {
      if (disposed) return;
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        refreshRef.current();
      }, optionsRef.current.delayMs);
    };
    const names = key.length === 0 ? [] : key.split("\n");
    void Promise.all(names.map((name) => listen(name, schedule)))
      .then((stops) => {
        if (disposed) {
          stops.forEach((stop) => stop());
          return;
        }
        unlisteners = stops;
        optionsRef.current.onSubscribed?.();
      })
      .catch((cause: unknown) => {
        if (!disposed) optionsRef.current.onError?.(cause);
      });
    return () => {
      disposed = true;
      if (timer !== null) clearTimeout(timer);
      timer = null;
      unlisteners.forEach((stop) => stop());
      unlisteners = [];
    };
  }, [key]);
}
