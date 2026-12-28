import { useState } from "react";
import { deliveryEvidence } from "./boardDetailModel";
import type {
  ParallelWorkflowAssignment,
  ReviewedDelivery,
} from "./botCommsTypes";
import type { ParallelWorkflowGroup } from "./types";
import {
  clampMaxLoopsDraft,
  type WorkflowWorkspaceModel,
} from "./useWorkflowWorkspace";

type Draft = Omit<
  ParallelWorkflowAssignment,
  "verificationArgv" | "budgets"
> & {
  verification: string;
};

const blank = (): Draft => ({
  worktreeId: "",
  instruction: "",
  verification: "",
  coderCli: "claude",
  reviewerCli: "codex",
});

function assignment(
  draft: Draft,
  maxLoops: number,
): ParallelWorkflowAssignment | null {
  const { verification, ...fields } = draft;
  try {
    const argv: unknown = JSON.parse(verification);
    if (
      !draft.worktreeId ||
      !draft.instruction.trim() ||
      !Array.isArray(argv) ||
      !argv.length ||
      !argv.every((item) => typeof item === "string") ||
      !argv[0].trim()
    ) {
      return null;
    }
    return {
      ...fields,
      instruction: draft.instruction.trim(),
      verificationArgv: argv,
      budgets: { maxLoops },
    };
  } catch {
    return null;
  }
}

function ParallelGroup({
  group,
  model,
}: {
  group: ParallelWorkflowGroup;
  model: WorkflowWorkspaceModel;
}) {
  const { snapshot, automation, worktrees, attempts, busy } = model;
  const [confirmed, setConfirmed] = useState<string[]>([]);
  const entries = group.runs.map((run) => {
    const tree = worktrees.find((item) => item.id === run.worktreeId);
    const lease = automation?.leases?.find((item) => item.runId === run.id);
    const events = snapshot?.taskEvents ?? [];
    const approval = [...events]
      .reverse()
      .find(
        (event) =>
          event.kind === "ManagedReviewerApproved" &&
          event.taskId === group.taskId &&
          event.worktreeId === run.worktreeId &&
          deliveryEvidence(event, events)?.runId === run.id,
      );
    const evidence = approval ? deliveryEvidence(approval, events) : null;
    const ready =
      run.status === "WAITING_APPROVAL" &&
      run.pauseReason === "REVIEW_APPROVED_AWAITING_HUMAN" &&
      !!tree &&
      !tree.archived &&
      lease?.ownerRole === "HUMAN" &&
      lease.worktreeId === tree.id &&
      lease.childPid === null &&
      lease.childStartTs === null &&
      evidence?.check === 0;
    const stopped =
      ["PAUSED", "INTERRUPTED", "FAILED"].includes(run.status) &&
      !!automation?.leases &&
      !lease &&
      !!tree &&
      !tree.writerLeaseId &&
      !attempts.some(
        (attempt) =>
          attempt.worktreeId === run.worktreeId && attempt.status === "Running",
      );
    const key = run.id + ":" + evidence?.commitSha;
    return { run, tree, lease, evidence, ready, stopped, key };
  });
  const bothReady = entries.every((entry) => entry.ready);
  const bothStopped = entries.every((entry) => entry.stopped);
  const allConfirmed =
    bothReady && entries.every((entry) => confirmed.includes(entry.key));
  const delivered = group.runs.every((run) => run.status === "DONE");
  function approve() {
    if (!allConfirmed) return;
    const deliveries = entries.flatMap(
      ({ run, evidence }): ReviewedDelivery[] =>
        evidence ? [{ runId: run.id, commitSha: evidence.commitSha }] : [],
    );
    if (deliveries.length === 2)
      void model.finalizeParallelWorkflow(deliveries);
  }

  return (
    <section
      className="workflow-runs workflow-parallel"
      aria-label="并行组状态"
    >
      <div className="workflow-section-heading">
        <strong>
          {group.released
            ? delivered
              ? "并行组已交付"
              : "并行组已放弃"
            : bothReady
              ? "并行组待双项终审"
              : bothStopped
                ? "并行组待处置"
                : "并行组占用中"}
        </strong>
        <span>{group.groupId}</span>
      </div>
      <ol>
        {entries.map(({ run, tree, lease, evidence, ready, key }, index) => (
          <li key={run.id}>
            <div>
              <strong>分工 {index + 1}</strong>
              <span>{run.status}</span>
            </div>
            <p>运行 {run.id}</p>
            <p>Worktree {tree?.branch ?? run.worktreeId}</p>
            {run.pauseReason ? <p>{run.pauseReason}</p> : null}
            {evidence ? (
              <>
                <p>
                  提交 <code>{evidence.commitSha}</code>
                </p>
                <p>项目验收退出码 {evidence.check ?? "未知"}</p>
                {evidence.summary ? <p>{evidence.summary}</p> : null}
              </>
            ) : null}
            {tree ? (
              <button
                type="button"
                className="at-subtle-button"
                onClick={() => model.openWorktree(tree, run.id)}
              >
                查看分工 {index + 1} 复核分支
              </button>
            ) : null}
            {!group.released && lease ? (
              <button
                type="button"
                className="at-subtle-button"
                disabled={busy}
                onClick={() => void model.pauseParallelRun(lease)}
              >
                停止分工 {index + 1}
              </button>
            ) : null}
            {!group.released && ready ? (
              <label>
                <input
                  type="checkbox"
                  disabled={busy}
                  checked={confirmed.includes(key)}
                  onChange={(event) => {
                    const checked = event.target.checked;
                    setConfirmed((current) =>
                      checked
                        ? [...current, key]
                        : current.filter((item) => item !== key),
                    );
                  }}
                />
                已核对分工 {index + 1} 的提交与验收
              </label>
            ) : null}
          </li>
        ))}
      </ol>
      {!group.released ? (
        <div className="workflow-rule-controls">
          <button
            type="button"
            className="at-subtle-button"
            disabled={busy || !allConfirmed}
            onClick={approve}
          >
            双项人工终审放行
          </button>
          <button
            type="button"
            className="at-subtle-button"
            disabled={busy || !bothStopped}
            onClick={() => void model.abandonParallelWorkflow(group.groupId)}
          >
            放弃并行组
          </button>
        </div>
      ) : null}
    </section>
  );
}

function ParallelDispatch({ model }: { model: WorkflowWorkspaceModel }) {
  const { worktrees, busy, maxLoopsInput } = model;
  const available = worktrees.filter((tree) => !tree.archived);
  const [drafts, setDrafts] = useState(() => [blank(), blank()]);
  const [first, second] = drafts.map((draft) =>
    assignment(draft, clampMaxLoopsDraft(maxLoopsInput)),
  );
  const valid =
    first &&
    second &&
    first.worktreeId !== second.worktreeId &&
    available.some((tree) => tree.id === first.worktreeId) &&
    available.some((tree) => tree.id === second.worktreeId);
  function update(index: number, value: Partial<Draft>) {
    setDrafts((current) =>
      current.map((item, i) => (i === index ? { ...item, ...value } : item)),
    );
  }
  return (
    <section
      className="workflow-rule-card workflow-parallel"
      aria-label="并行分工派发"
    >
      <strong>并行分工</strong>
      <div className="workflow-parallel-fields">
        {drafts.map((draft, index) => (
          <fieldset key={index} disabled={busy}>
            <legend>分工 {index + 1}</legend>
            <label>
              Worktree
              <select
                value={draft.worktreeId}
                onChange={(event) =>
                  update(index, { worktreeId: event.target.value })
                }
              >
                <option value="">选择 Worktree</option>
                {available.map((tree) => (
                  <option key={tree.id} value={tree.id}>
                    {tree.branch}
                  </option>
                ))}
              </select>
            </label>
            <label>
              任务指令
              <textarea
                rows={3}
                value={draft.instruction}
                onChange={(event) =>
                  update(index, { instruction: event.target.value })
                }
              />
            </label>
            <label>
              验收命令（JSON 参数数组）
              <input
                value={draft.verification}
                placeholder='["python","scripts/check.py"]'
                onChange={(event) =>
                  update(index, { verification: event.target.value })
                }
              />
            </label>
            {(["coderCli", "reviewerCli"] as const).map((role) => (
              <label key={role}>
                {role === "coderCli" ? "执行工具" : "复核工具"}
                <select
                  value={draft[role]}
                  onChange={(event) =>
                    update(index, { [role]: event.target.value })
                  }
                >
                  <option value="claude">Claude Code</option>
                  <option value="codex">Codex</option>
                </select>
              </label>
            ))}
          </fieldset>
        ))}
      </div>
      <button
        type="button"
        className="at-subtle-button"
        disabled={busy || !valid}
        onClick={() => {
          if (valid && first && second)
            void model.dispatchParallelWorkflow(crypto.randomUUID(), [
              first,
              second,
            ]);
        }}
      >
        派发两项并行分工
      </button>
    </section>
  );
}

export default function ParallelWorkflow({
  model,
}: {
  model: WorkflowWorkspaceModel;
}) {
  const { snapshot, selectedTask, worktrees } = model;
  if (!selectedTask) return null;
  const groups =
    snapshot?.parallelGroups?.filter(
      (group) => group.taskId === selectedTask.id,
    ) ?? [];
  const active = groups.some((group) => !group.released);
  const available = worktrees.filter((tree) => !tree.archived);
  return (
    <>
      {groups.map((group) => (
        <ParallelGroup key={group.groupId} group={group} model={model} />
      ))}
      {!active && selectedTask.status !== "Done" && available.length >= 2 ? (
        <ParallelDispatch model={model} />
      ) : null}
      {!active && selectedTask.status !== "Done" && available.length < 2 ? (
        <p>并行分工需要先在看板关联两个独立 Worktree。</p>
      ) : null}
    </>
  );
}
