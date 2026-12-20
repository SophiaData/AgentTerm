import { useEffect, useState } from "react";
import {
  createLatestRequestGuard,
  type LatestRequestGuard,
} from "./latestRequest";

export {
  createLatestRequestGuard,
  type LatestRequestGuard,
} from "./latestRequest";

/**
 * One stable guard per component instance. Mount activates it and unmount (or
 * the StrictMode cleanup) disposes it, so `mountedRef.current` checks become
 * `guard.active` and request sequence checks become `guard.isCurrent(seq)`.
 */
export function useLatestRequestGuard(): LatestRequestGuard {
  const [guard] = useState<LatestRequestGuard>(createLatestRequestGuard);
  useEffect(() => {
    guard.activate();
    return () => guard.dispose();
  }, [guard]);
  return guard;
}
