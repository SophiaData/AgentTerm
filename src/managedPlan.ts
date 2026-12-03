export interface FileReference {
  path: string;
  sha256: string;
}

export interface WorkItem {
  id: string;
  goal: string;
  role: string;
  dependsOn: string[];
  writePaths: string[];
  outputs: string[];
  criterionIds: string[];
}

interface Check<Reference> {
  id: string;
  criterionIds: string[];
  assertion: string;
  script: Reference;
  dependencies: Reference[];
  fixtures: Reference[];
  timeoutSeconds: number;
}

export interface PlanInput {
  requestId: string;
  title: string;
  goal: string;
  scope: string;
  criteria: Record<string, string>;
  items: WorkItem[];
  acceptance: { revision: number; checks: Check<FileReference>[] };
}

export interface PlanVersion {
  taskId: string;
  revision: number;
  planDigest: string;
}

export type ClaimCheck =
  | {
      status: "available";
      binding: {
        plan: PlanVersion;
        projectRegistrationId: string;
        contractRevision: number;
        contractDigest: string;
        observedLedgerRevision: number;
        observedGeneration: number;
        initialItemIds: string[];
      };
    }
  | { status: "occupied" }
  | { status: "unavailable"; reason: string };

export interface ManagedClaim {
  ticket: { taskId: string; generation: number; ledgerRevision: number };
  projectId: string;
  requestId: string;
  planRevision: number;
  recoveryRequired: boolean;
  reserved: boolean;
}

export interface ManagedAttempt {
  identity: {
    dispatchId: string;
    taskId: string;
    itemId: string;
    generation: number;
    planRevision: number;
  };
  startedAt: string;
  process: { pid: number } | null;
  outcome: {
    finishedAt: string;
    exitCode: number | null;
    status: "reported" | "failed" | "unknown";
    diagnostic: string | null;
    artifacts: { path: string; sha256: string; bytes: number }[];
    patch?: { before: string; after: string };
  } | null;
}

export interface PlanRun {
  taskId: string;
  generation: number;
  planRevision: number;
  round: number;
  status: "running" | "passed" | "failed" | "blocked";
  attempts: ManagedAttempt[];
  candidateCommit: string | null;
  candidateDigest: string | null;
  acceptance: {
    status: "passed" | "failed" | "blocked";
    checks: {
      checkId: string;
      status: string;
      exitCode: number | null;
      assertions: {
        criterionId: string;
        status: string;
        observed: unknown;
        expected: unknown;
        message: string;
      }[];
    }[];
  } | null;
  diagnostic: string | null;
}

export function runPlan(
  ticket: ManagedClaim["ticket"],
  retryItem: string | null = null,
) {
  return invoke<PlanRun>("run_managed_plan", { ticket, retryItem });
}

export function readPlanRun() {
  return invoke<PlanRun | null>("read_managed_plan_run", {});
}

export function readPlanRunHistory(
  projectId: string,
  requestId: string,
  revision: number,
) {
  return invoke<PlanRun | null>("read_managed_plan_history", {
    projectId,
    requestId,
    revision,
  });
}

export function previewPlanFile(
  projectId: string,
  requestId: string,
  run: PlanRun,
  path: string,
) {
  return invoke<string>("preview_managed_plan_file", {
    request: {
      projectId,
      requestId,
      revision: run.planRevision,
      generation: run.generation,
      round: run.round,
      path,
    },
  });
}

export async function cancelPlanRun(ticket: ManagedClaim["ticket"]) {
  await invoke<void>("cancel_managed_plan_run", { ticket });
  return null;
}

export function acceptPlanDelivery(ticket: ManagedClaim["ticket"]) {
  return invoke<boolean>("accept_managed_plan_delivery", { ticket });
}

export function inspectPlanRecovery(ticket: ManagedClaim["ticket"]) {
  return invoke<import("./ManagedRunRecovery").RecoveryStatus>(
    "inspect_managed_plan_recovery",
    { ticket },
  );
}

export function recoverPlanRun(ticket: ManagedClaim["ticket"]) {
  return invoke<ManagedClaim>("recover_managed_plan_run", { ticket });
}

export interface PlanView {
  spec: {
    taskId: string;
    projectId: string;
    planDigest: string;
    input: PlanInput;
  };
  planRevision: number;
  latestRevision: number;
  state: "saved" | "approved" | "approvalStale" | "superseded";
  acceptanceStatus: "notRun";
  contractFilesCurrent: boolean;
  approval?: { plan: PlanVersion; baseCommit?: string };
  claimCheck?: ClaimCheck;
  events: {
    sequence: number;
    at: string;
    kind: "specSaved" | "specRevised" | "planApproved";
    change?:
      | { type: "approval"; receipt: { plan: PlanVersion } }
      | { type: "revision"; revision: number };
  }[];
}

export interface PlanList {
  entries: { requestId: string; title: string }[];
  unavailable: number;
}

export type CheckDraft = Check<string>;
export type DraftRow<T> = T & { rowKey: string };

export interface PlanDraft {
  requestId: string;
  title: string;
  goal: string;
  scope: string;
  criteria: DraftRow<{ id: string; description: string }>[];
  items: DraftRow<WorkItem>[];
  checks: DraftRow<CheckDraft>[];
}

async function invoke<T>(command: string, args: Record<string, unknown>) {
  const { invoke: call } = await import("@tauri-apps/api/core");
  return call<T>(command, args);
}

export function listPlans(projectId: string) {
  return invoke<PlanList>("list_managed_task_specs", { projectId });
}

export function readPlan(
  projectId: string,
  requestId: string,
  revision?: number,
) {
  return invoke<PlanView>("read_managed_task_spec", {
    projectId,
    requestId,
    revision: revision ?? null,
  });
}

function version(view: PlanView): PlanVersion {
  return {
    taskId: view.spec.taskId,
    revision: view.planRevision,
    planDigest: view.spec.planDigest,
  };
}

export function confirmPlan(projectId: string, view: PlanView) {
  return invoke<PlanView | null>("confirm_managed_task_plan", {
    projectId,
    requestId: view.spec.input.requestId,
    expected: version(view),
  });
}

export function readManagedClaim() {
  return invoke<ManagedClaim | null>("read_managed_task_claim", {});
}

export function claimPlan(projectId: string, view: PlanView) {
  const check = view.claimCheck;
  if (view.state !== "approved" || check?.status !== "available") {
    throw new Error("请重新核对当前方案和执行位置。");
  }
  return invoke<ManagedClaim>("claim_managed_task", {
    projectId,
    request: {
      requestId: view.spec.input.requestId,
      expected: version(view),
      observedLedgerRevision: check.binding.observedLedgerRevision,
      observedGeneration: check.binding.observedGeneration,
    },
  });
}

export function recoverManagedClaim(ticket: ManagedClaim["ticket"]) {
  return invoke<ManagedClaim>("recover_managed_task_claim", { ticket });
}

export async function cancelManagedClaim(ticket: ManagedClaim["ticket"]) {
  await invoke<void>("cancel_managed_task_claim", { ticket });
  return null;
}

export function startManagedAttempt(ticket: ManagedClaim["ticket"]) {
  return invoke<ManagedAttempt>("start_managed_artifact_attempt", { ticket });
}

export function readManagedAttempt({
  taskId,
  generation,
}: ManagedClaim["ticket"]) {
  return invoke<ManagedAttempt | null>("read_managed_artifact_attempt", {
    taskId,
    generation,
  });
}

export function readManagedAttemptHistory(
  projectId: string,
  requestId: string,
  revision: number,
) {
  return invoke<ManagedAttempt | null>("read_managed_artifact_history", {
    projectId,
    requestId,
    revision,
  });
}

export async function finishManagedAttempt(ticket: ManagedClaim["ticket"]) {
  await invoke<void>("finish_managed_artifact_preview", { ticket });
  return null;
}

export const planError = (error: unknown) =>
  error instanceof Error ? error.message : String(error);

export function newRow<T>(value: T): DraftRow<T> {
  return { ...value, rowKey: crypto.randomUUID() };
}

export function newItem(id = "", criterionIds: string[] = []): WorkItem {
  return {
    id,
    role: "执行",
    goal: "",
    dependsOn: [],
    writePaths: [],
    outputs: [],
    criterionIds,
  };
}

export function newCheck(id = "", criterionIds: string[] = []): CheckDraft {
  return {
    id,
    criterionIds,
    assertion: "",
    script: "",
    dependencies: [],
    fixtures: [],
    timeoutSeconds: 30,
  };
}

export function createDraft(plan?: PlanInput): PlanDraft {
  return {
    requestId: plan?.requestId ?? crypto.randomUUID(),
    title: plan?.title ?? "",
    goal: plan?.goal ?? "",
    scope: plan?.scope ?? "",
    criteria: plan
      ? Object.entries(plan.criteria).map(([id, description]) =>
          newRow({ id, description }),
        )
      : [newRow({ id: "C1", description: "" })],
    items: (plan?.items ?? [newItem("work", ["C1"])]).map(newRow),
    checks: plan
      ? plan.acceptance.checks.map((check) =>
          newRow({
            ...check,
            script: check.script.path,
            dependencies: check.dependencies.map(({ path }) => path),
            fixtures: check.fixtures.map(({ path }) => path),
          }),
        )
      : [newRow(newCheck("check", ["C1"]))],
  };
}

const cleanLines = (values: string[]) =>
  values.map((value) => value.trim()).filter(Boolean);
const pathsOnly = (values: string[]) => values.filter(Boolean);

function checkReferences<Reference>(checks: Check<Reference>[]) {
  return checks.flatMap((check) => [
    check.script,
    ...check.dependencies,
    ...check.fixtures,
  ]);
}

function checkComparable(check: Check<FileReference>) {
  const reference = ({ path, sha256 }: FileReference) => [path, sha256];
  return [
    check.id,
    check.criterionIds,
    check.assertion,
    reference(check.script),
    check.dependencies.map(reference),
    check.fixtures.map(reference),
    check.timeoutSeconds,
  ];
}

export async function savePlan(
  projectId: string,
  draft: PlanDraft,
  base: PlanView | null,
  rereadFiles: boolean,
) {
  const criteria = Object.fromEntries(
    draft.criteria.map(({ id, description }) => [id.trim(), description]),
  );
  if (Object.keys(criteria).length !== draft.criteria.length)
    throw new Error("验收条件编号重复。");
  const items = draft.items.map((item) => ({
    id: item.id.trim(),
    role: item.role,
    goal: item.goal,
    dependsOn: cleanLines(item.dependsOn),
    writePaths: pathsOnly(item.writePaths),
    outputs: pathsOnly(item.outputs),
    criterionIds: cleanLines(item.criterionIds),
  }));
  const paths = draft.checks.map((check) => ({
    id: check.id.trim(),
    criterionIds: cleanLines(check.criterionIds),
    assertion: check.assertion,
    script: check.script,
    dependencies: pathsOnly(check.dependencies),
    fixtures: pathsOnly(check.fixtures),
    timeoutSeconds: check.timeoutSeconds,
  }));
  const former = base?.spec.input;
  const digests = new Map<string, string>();
  if (former && !rereadFiles) {
    for (const { path, sha256 } of checkReferences(former.acceptance.checks))
      digests.set(path, sha256);
  }
  const needed = Array.from(new Set(checkReferences(paths))).filter(
    (path) => !digests.has(path),
  );
  if (needed.length) {
    const hashes = await invoke<Record<string, string>>(
      "read_managed_task_file_digests",
      {
        projectId,
        paths: needed,
      },
    );
    for (const path of needed) {
      const sha256 = Object.hasOwn(hashes, path) && hashes[path];
      if (!sha256 || !/^[a-f0-9]{64}$/.test(sha256))
        throw new Error(`缺少验收文件摘要：${path}`);
      digests.set(path, sha256);
    }
  }
  const reference = (path: string): FileReference => ({
    path,
    sha256: digests.get(path) ?? "",
  });
  const checks = paths.map((check) => ({
    ...check,
    script: reference(check.script),
    dependencies: check.dependencies.map(reference),
    fixtures: check.fixtures.map(reference),
  }));
  const contractChanged =
    !!former &&
    (Object.keys(former.criteria).length !== Object.keys(criteria).length ||
      Object.entries(criteria).some(
        ([id, value]) => former.criteria[id] !== value,
      ) ||
      JSON.stringify(checks.map(checkComparable)) !==
        JSON.stringify(former.acceptance.checks.map(checkComparable)));
  const input: PlanInput = {
    requestId: draft.requestId,
    title: draft.title,
    goal: draft.goal,
    scope: draft.scope,
    criteria,
    items,
    acceptance: {
      revision: (former?.acceptance.revision ?? 1) + Number(contractChanged),
      checks,
    },
  };
  return base
    ? invoke<PlanView>("revise_managed_task_spec", {
        projectId,
        expected: version(base),
        input,
      })
    : invoke<PlanView>("save_managed_task_spec", { projectId, input });
}
