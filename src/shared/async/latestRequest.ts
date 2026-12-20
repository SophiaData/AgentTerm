/**
 * Guards async results against stale completions. `begin()` starts a request and
 * returns its sequence number; `isCurrent(seq)` is true only for the newest
 * request while the owner is mounted. `invalidate()` supersedes every in-flight
 * request (a newer snapshot or a dependency change). `activate()` / `dispose()`
 * track mount state so an unmounted component never publishes a late result.
 */
export type LatestRequestGuard = {
  begin(): number;
  isCurrent(seq: number): boolean;
  invalidate(): void;
  activate(): void;
  dispose(): void;
  readonly active: boolean;
};

export function createLatestRequestGuard(): LatestRequestGuard {
  let latest = 0;
  let active = false;
  return {
    begin() {
      latest += 1;
      return latest;
    },
    isCurrent(seq) {
      return active && seq === latest;
    },
    invalidate() {
      latest += 1;
    },
    activate() {
      active = true;
    },
    dispose() {
      active = false;
      latest += 1;
    },
    get active() {
      return active;
    },
  };
}
