import type { AcpSnapshot } from "./types";

export type AcpSnapshotFeed = ReturnType<typeof createAcpSnapshotFeed>;

export function createAcpSnapshotFeed() {
  let current: AcpSnapshot | null = null;
  const listeners = new Set<() => void>();
  return {
    read: () => current,
    publish(snapshot: AcpSnapshot) {
      current = snapshot;
      for (const listener of listeners) listener();
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
