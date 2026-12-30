export const VERIFICATION_RECORDS_LIMIT = 20;
export const CODEX_VERIFICATION_STORAGE_PREFIX =
  "agentterm-codex-verification-targets";
const MAX_PROJECT_IDENTIFIER_LENGTH = 4096;
const MAX_STORED_JSON_LENGTH = 64 * 1024;
const MAX_MEMORY_RECORDS = VERIFICATION_RECORDS_LIMIT * 2;
const STORAGE_UNAVAILABLE_WARNING =
  "浏览器本地存储不可用，待核对记录无法持久化，仅在当前会话内存中保留。";
const STORAGE_CORRUPT_WARNING =
  "本地待核对记录损坏或无效，异常内容已忽略；为保护原有存储不会写回，当前核对仅在内存中保留。";
const STORAGE_LIMIT_WARNING =
  `本地最多保存 ${VERIFICATION_RECORDS_LIMIT} 条待核对记录，` +
  "超出部分仅在当前窗口核对，无法持久化。";

type VerificationAction = "steer" | "interrupt";

export type VerificationRecord = {
  action: VerificationAction;
  threadId: string;
  turnId: string;
};

type ProjectVerificationState = {
  records: VerificationRecord[];
  pending: VerificationRecord[];
  persisted: VerificationRecord[];
  warning: string;
  canPersist: boolean;
};

type StartVerificationResult =
  | { kind: "invalid" }
  | { kind: "capacity"; record: VerificationRecord }
  | { kind: "pending"; record: VerificationRecord }
  | {
      kind: "existing";
      requestId: number;
      record: VerificationRecord;
    }
  | { kind: "staged"; requestId: number; record: VerificationRecord };

type ParsedVerification = {
  records: VerificationRecord[];
  pending: VerificationRecord[];
  persisted: VerificationRecord[];
  warning: string;
  valid: boolean;
};

type PendingCandidate = {
  projectPath: string;
  record: VerificationRecord;
  staged: boolean;
};

const CORRUPT_STORE: ParsedVerification = {
  records: [],
  pending: [],
  persisted: [],
  warning: STORAGE_CORRUPT_WARNING,
  valid: false,
};
const projectStates = new Map<string, ProjectVerificationState>();
const subscribers = new Map<string, Set<() => void>>();
const pendingCandidates = new Map<number, PendingCandidate>();
let nextRequestId = 0;

function isUuid(value: unknown): value is string {
  return (
    typeof value === "string" &&
    /^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$/.test(
      value,
    )
  );
}

function normalizeVerificationRecord(
  value: unknown,
): VerificationRecord | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const { action, threadId, turnId } = value as Record<string, unknown>;
  const normalizedAction =
    action === "steer" || action === "interrupt" ? action : null;
  if (!normalizedAction || !isUuid(threadId) || !isUuid(turnId)) return null;
  return { action: normalizedAction, threadId, turnId };
}

export function verificationKey(record: VerificationRecord) {
  return `${record.action}:${record.threadId}:${record.turnId}`;
}

export function verificationTurnKey(threadId: string, turnId: string) {
  return `${threadId}:${turnId}`;
}

function verificationStorageKey(projectPath: string) {
  if (
    projectPath.length === 0 ||
    projectPath.length > MAX_PROJECT_IDENTIFIER_LENGTH
  ) {
    return null;
  }
  for (let index = 0; index < projectPath.length; index += 1) {
    if (projectPath.charCodeAt(index) < 32) return null;
  }
  return `${CODEX_VERIFICATION_STORAGE_PREFIX}:${projectPath}`;
}

function uniqueVerificationRecords(records: VerificationRecord[]) {
  const unique = new Map<string, VerificationRecord>();
  for (const record of records) {
    const key = verificationKey(record);
    if (!unique.has(key)) unique.set(key, record);
  }
  return [...unique.values()];
}

function selectPersistedVerificationRecords(
  records: VerificationRecord[],
  pending: VerificationRecord[],
) {
  return uniqueVerificationRecords([...pending, ...records]).slice(
    0,
    VERIFICATION_RECORDS_LIMIT,
  );
}

function parseStoredVerificationRecords(
  raw: string | null,
): ParsedVerification {
  if (raw === null) {
    return {
      records: [],
      pending: [],
      persisted: [],
      warning: "",
      valid: true,
    };
  }
  if (raw.length === 0 || raw.length > MAX_STORED_JSON_LENGTH) {
    return CORRUPT_STORE;
  }
  try {
    const value = JSON.parse(raw) as Record<string, unknown> | null;
    if (
      !value ||
      typeof value !== "object" ||
      Array.isArray(value) ||
      value.version !== 1 ||
      !Array.isArray(value.records) ||
      (value.pending !== undefined && !Array.isArray(value.pending))
    ) {
      return CORRUPT_STORE;
    }
    const records = new Map<string, VerificationRecord>();
    const pending = new Map<string, VerificationRecord>();
    let invalid =
      value.records.length > VERIFICATION_RECORDS_LIMIT ||
      (Array.isArray(value.pending) &&
        value.pending.length > VERIFICATION_RECORDS_LIMIT);
    for (const item of value.records.slice(0, VERIFICATION_RECORDS_LIMIT)) {
      const record = normalizeVerificationRecord(item);
      if (!record) {
        invalid = true;
        continue;
      }
      const key = verificationKey(record);
      if (records.has(key)) {
        invalid = true;
        continue;
      }
      records.set(key, record);
    }
    if (Array.isArray(value.pending)) {
      for (const item of value.pending.slice(0, VERIFICATION_RECORDS_LIMIT)) {
        const record = normalizeVerificationRecord(item);
        if (!record) {
          invalid = true;
          continue;
        }
        const key = verificationKey(record);
        if (pending.has(key)) {
          invalid = true;
          continue;
        }
        pending.set(key, record);
      }
    }
    const storedRecords = [...records.values()];
    const storedPending = [...pending.values()];
    const restoredRecords = uniqueVerificationRecords([
      ...storedRecords,
      ...storedPending,
    ]);
    const persisted = selectPersistedVerificationRecords(
      restoredRecords,
      storedPending,
    );
    const overflow = restoredRecords.length > VERIFICATION_RECORDS_LIMIT;
    return {
      records: restoredRecords,
      pending: storedPending,
      persisted,
      warning: invalid
        ? STORAGE_CORRUPT_WARNING
        : overflow
          ? STORAGE_LIMIT_WARNING
          : "",
      valid: !invalid,
    };
  } catch {
    return CORRUPT_STORE;
  }
}

export function getProjectVerificationState(
  projectPath: string,
): ProjectVerificationState {
  const cached = projectStates.get(projectPath);
  if (cached) return cached;
  let state: ProjectVerificationState = {
    records: [],
    pending: [],
    persisted: [],
    warning: STORAGE_UNAVAILABLE_WARNING,
    canPersist: false,
  };
  const storageKey = verificationStorageKey(projectPath);
  if (storageKey) {
    try {
      if (typeof localStorage !== "undefined") {
        const parsed = parseStoredVerificationRecords(
          localStorage.getItem(storageKey),
        );
        state = {
          records: parsed.records,
          pending: parsed.pending,
          persisted: parsed.persisted,
          warning: parsed.warning,
          canPersist: parsed.valid,
        };
      }
    } catch {
      state = {
        records: [],
        pending: [],
        persisted: [],
        warning: STORAGE_UNAVAILABLE_WARNING,
        canPersist: false,
      };
    }
  }
  projectStates.set(projectPath, state);
  return state;
}

function notifySubscribers(projectPath: string) {
  subscribers.get(projectPath)?.forEach((listener) => listener());
}

export function subscribeProjectVerifications(
  projectPath: string,
  listener: () => void,
) {
  const listeners = subscribers.get(projectPath) ?? new Set<() => void>();
  listeners.add(listener);
  subscribers.set(projectPath, listeners);
  return () => {
    listeners.delete(listener);
  };
}

function setProjectVerificationState(
  projectPath: string,
  nextState: ProjectVerificationState,
) {
  const pending = uniqueVerificationRecords(nextState.pending);
  let saved: ProjectVerificationState = {
    ...nextState,
    pending,
    persisted: [],
  };
  const storageKey = verificationStorageKey(projectPath);
  if (nextState.canPersist && storageKey) {
    try {
      const persisted = selectPersistedVerificationRecords(
        nextState.records,
        pending,
      );
      const persistedKeys = new Set(persisted.map(verificationKey));
      const persistedPending = pending.filter((record) =>
        persistedKeys.has(verificationKey(record)),
      );
      const stored: {
        version: number;
        records: VerificationRecord[];
        pending?: VerificationRecord[];
      } = {
        version: 1,
        records: persisted,
      };
      if (persistedPending.length > 0) stored.pending = persistedPending;
      localStorage.setItem(
        storageKey,
        JSON.stringify(stored),
      );
      const overflow =
        uniqueVerificationRecords([...nextState.records, ...pending]).length >
        VERIFICATION_RECORDS_LIMIT;
      saved = {
        ...nextState,
        pending: persistedPending,
        persisted,
        warning: overflow
          ? STORAGE_LIMIT_WARNING
          : nextState.warning === STORAGE_LIMIT_WARNING
            ? ""
            : nextState.warning,
      };
    } catch {
      saved = {
        ...nextState,
        pending,
        persisted: [],
        warning: STORAGE_UNAVAILABLE_WARNING,
        canPersist: false,
      };
    }
  }
  projectStates.set(projectPath, saved);
  notifySubscribers(projectPath);
  return saved;
}

function hasActivePendingRequest(projectPath: string, key: string) {
  for (const pending of pendingCandidates.values()) {
    if (
      pending.projectPath === projectPath &&
      verificationKey(pending.record) === key
    ) {
      return true;
    }
  }
  return false;
}

export function startVerification(
  projectPath: string,
  action: VerificationAction,
  threadId: string,
  turnId: string,
): StartVerificationResult {
  if (!isUuid(threadId) || !isUuid(turnId)) return { kind: "invalid" };
  const record: VerificationRecord = { action, threadId, turnId };
  const key = verificationKey(record);
  const state = getProjectVerificationState(projectPath);
  if (
    hasActivePendingRequest(projectPath, key) ||
    state.pending.some((item) => verificationKey(item) === key)
  ) {
    return { kind: "pending", record };
  }
  if (state.pending.length >= VERIFICATION_RECORDS_LIMIT) {
    return { kind: "capacity", record };
  }
  const existing = state.records.find((item) => verificationKey(item) === key);
  const requestId = ++nextRequestId;
  const pending = [...state.pending, record];
  if (existing) {
    pendingCandidates.set(requestId, {
      projectPath,
      record: existing,
      staged: false,
    });
    setProjectVerificationState(projectPath, { ...state, pending });
    return { kind: "existing", requestId, record: existing };
  }
  pendingCandidates.set(requestId, { projectPath, record, staged: true });
  setProjectVerificationState(projectPath, {
    ...state,
    records: [...state.records, record],
    pending,
  });
  return { kind: "staged", requestId, record };
}

export function markVerificationSubmitted(result: StartVerificationResult) {
  if (result.kind !== "existing" && result.kind !== "staged") return;
  const pending = pendingCandidates.get(result.requestId);
  if (!pending) return;
  pendingCandidates.delete(result.requestId);
  const state = getProjectVerificationState(pending.projectPath);
  const key = verificationKey(pending.record);
  const nextPending = state.pending.filter(
    (record) => verificationKey(record) !== key,
  );
  const nextRecords =
    state.records.length > MAX_MEMORY_RECORDS
      ? [
          ...state.records.slice(0, VERIFICATION_RECORDS_LIMIT),
          ...state.records.slice(-VERIFICATION_RECORDS_LIMIT),
        ]
      : state.records;
  if (
    nextPending.length === state.pending.length &&
    nextRecords === state.records
  ) {
    return;
  }
  setProjectVerificationState(pending.projectPath, {
    ...state,
    records: nextRecords,
    pending: nextPending,
  });
}

export function cancelVerificationCandidate(result: StartVerificationResult) {
  if (result.kind !== "existing" && result.kind !== "staged") return;
  const pending = pendingCandidates.get(result.requestId);
  if (!pending) return;
  pendingCandidates.delete(result.requestId);
  const state = getProjectVerificationState(pending.projectPath);
  const key = verificationKey(pending.record);
  const nextPending = state.pending.filter(
    (record) => verificationKey(record) !== key,
  );
  const nextRecords = pending.staged
    ? state.records.filter((record) => verificationKey(record) !== key)
    : state.records;
  if (
    nextPending.length === state.pending.length &&
    nextRecords.length === state.records.length
  ) {
    return;
  }
  setProjectVerificationState(pending.projectPath, {
    ...state,
    records: nextRecords,
    pending: nextPending,
  });
}

export function removeVerificationRecord(
  projectPath: string,
  record: VerificationRecord,
) {
  const state = getProjectVerificationState(projectPath);
  const key = verificationKey(record);
  const active = hasActivePendingRequest(projectPath, key);
  const nextRecords = state.records.filter(
    (item) => verificationKey(item) !== key,
  );
  const nextPending = active
    ? state.pending
    : state.pending.filter((item) => verificationKey(item) !== key);
  if (
    nextRecords.length === state.records.length &&
    nextPending.length === state.pending.length
  ) {
    return;
  }
  setProjectVerificationState(projectPath, {
    ...state,
    records: nextRecords,
    pending: nextPending,
  });
}

export function acknowledgeRestoredVerification(
  projectPath: string,
  record: VerificationRecord,
) {
  const key = verificationKey(record);
  if (hasActivePendingRequest(projectPath, key)) return;
  const state = getProjectVerificationState(projectPath);
  const nextPending = state.pending.filter(
    (item) => verificationKey(item) !== key,
  );
  if (nextPending.length === state.pending.length) return;
  setProjectVerificationState(projectPath, {
    ...state,
    pending: nextPending,
  });
}
