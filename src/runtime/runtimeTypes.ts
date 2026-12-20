export type RuntimeWorkerSlot = {
  runId: string;
  role: string;
  loopIndex: number;
  leaseEpoch: number;
  pid: number;
};

export type ProviderRateLimit = {
  provider: string;
  state: string;
  httpStatus: number | null;
  reason: string;
  attempts: number;
  backoffMs: number;
  retryAt: number;
  recordedAt: number;
};

export type RuntimeStatus = {
  revision: number;
  generatedAt: number;
  maxWorkers: number;
  activeWorkers: number;
  workers: RuntimeWorkerSlot[];
  rateLimits: ProviderRateLimit[];
  runningRuns: number;
  pausedRuns: number;
  waitingApprovalRuns: number;
  queuedRuns: number;
};

export function normalizeRuntimeStatus(raw: unknown): RuntimeStatus | null {
  if (!raw || typeof raw !== "object") return null;
  const value = raw as Record<string, unknown>;
  if (
    typeof value.revision !== "number" ||
    typeof value.maxWorkers !== "number" ||
    typeof value.activeWorkers !== "number" ||
    !Array.isArray(value.workers) ||
    !Array.isArray(value.rateLimits)
  ) {
    return null;
  }
  return value as unknown as RuntimeStatus;
}

export function formatCountdown(milliseconds: number): string {
  const totalSeconds = Math.max(0, Math.ceil(milliseconds / 1000));
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

export const RATE_LIMIT_STATE_LABELS: Record<string, string> = {
  RATE_LIMITED: "429 退避中",
  QUOTA_EXHAUSTED: "配额受限",
};
