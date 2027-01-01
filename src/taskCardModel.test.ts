import { describe, expect, it } from "vitest";
import { taskCardModel } from "./taskCardModel";
import type {
  AttemptEvent,
  ExternalReceipt,
  WorkbenchView,
} from "./workbenchState";

const linkedSession = {
  id: "session-1",
  toolId: "claude",
  toolName: "Claude Code",
  projectPath: "/project",
};

function reservationView(): WorkbenchView {
  return {
    ledger: {
      revision: 5,
      generation: 1,
      capacity: 1,
      activeCount: 1,
      queueCount: 0,
      active: {
        taskId: "task-1",
        projectId: "/project",
        generation: 1,
        phase: "reserved",
        recoveryRequired: false,
        dispatchActive: false,
      },
      activeTasks: [
        {
          taskId: "task-1",
          projectId: "/project",
          generation: 1,
          phase: "reserved",
          recoveryRequired: false,
          dispatchActive: false,
        },
      ],
    },
    selectedTaskId: "task-1",
    document: null,
  };
}

const plannerStart: AttemptEvent = {
  id: "1:3:2:start",
  sequence: 10,
  attemptId: "1:3:2",
  stepId: "planner",
  state: "running",
  summary: "规划中",
  team: {},
};
const plannerReported: AttemptEvent = {
  ...plannerStart,
  id: "1:3:2:result",
  sequence: 11,
  state: "reported",
  summary: "规划已回报",
  team: {
    assignments: [
      {
        title: "核对模型差异",
        assignee: "数据工程师",
        acceptance: "交付差异清单",
      },
      { title: "补充回归", assignee: "测试工程师", acceptance: "新增测试通过" },
    ],
    sessionHash: "a".repeat(64),
  },
};
const agentBlocked: AttemptEvent = {
  id: "1:5:3:result",
  sequence: 13,
  attemptId: "1:5:3",
  stepId: "agent-1",
  state: "blocked",
  summary: "请确认要核对的范围",
  team: { sessionHash: "b".repeat(64) },
};

function externalReceipt(
  overrides: Partial<ExternalReceipt> = {},
): ExternalReceipt {
  return {
    receiptId: "receipt-1",
    operationKind: "teambition_create",
    externalSystem: "teambition",
    externalObject: "task-1",
    action: "create",
    authorizationId: "auth-1",
    idempotencyKey: "request-1",
    status: "UNKNOWN",
    detail: "结果待核实",
    artifactBindingSha256: "a".repeat(64),
    recordedAtMs: 1,
    awaitingResult: true,
    ...overrides,
  };
}

function blockedTeamView(): WorkbenchView {
  return {
    ledger: {
      revision: 5,
      generation: 1,
      capacity: 1,
      activeCount: 1,
      queueCount: 0,
      active: {
        taskId: "task-1",
        projectId: "/project",
        generation: 1,
        phase: "waitingInput",
        recoveryRequired: false,
        dispatchActive: false,
      },
      activeTasks: [
        {
          taskId: "task-1",
          projectId: "/project",
          generation: 1,
          phase: "waitingInput",
          recoveryRequired: false,
          dispatchActive: false,
        },
      ],
    },
    selectedTaskId: "task-1",
    document: {
      revision: 4,
      plan: {
        taskId: "task-1",
        generation: 1,
        projectId: "/project",
        goal: "核对 SQL 草稿",
        owner: "数据工程师",
        scope: "仅本地分析",
        outputDir: "/project/reports",
        steps: [{ id: "worker", title: "执行", assignee: "执行 Agent" }],
      },
      events: [plannerStart, plannerReported, agentBlocked],
      artifacts: [],
      sessionLink: { ...linkedSession },
    },
    allProcessesExited: true,
  };
}

describe("taskCardModel", () => {
  it("returns null when there is no active task to render", () => {
    const view = reservationView();
    view.ledger.active = null;
    expect(taskCardModel(view, null)).toBeNull();
  });

  it("derives reservation-only capabilities without inventing a plan", () => {
    const view = reservationView();
    const before = JSON.stringify(view);
    const model = taskCardModel(view, linkedSession);
    expect(model).not.toBeNull();
    expect(model!.document).toBeNull();
    expect(model!.editable).toBe(true);
    expect(model!.reserved).toBe(true);
    expect(model!.canCancelReservation).toBe(true);
    expect(model!.canRecover).toBe(false);
    expect(model!.canDispatch).toBe(false);
    expect(model!.canStop).toBe(false);
    expect(model!.attempts).toEqual([]);
    expect(model!.teamMode).toBe(false);
    expect(model!.assignments).toEqual([]);
    expect(model!.exchanges).toEqual([]);
    expect(model!.replyBlocker).toBeNull();
    expect(model!.canReplyTeam).toBe(false);
    expect(model!.teamNotice).toBeNull();
    expect(model!.teamSteps.map((step) => step.id)).toEqual([
      "planner",
      "team-reviewer",
    ]);
    expect(JSON.stringify(view)).toBe(before);
  });

  it("keeps recovery-required reservations read-only until attempts are verified", () => {
    const untouched = reservationView();
    untouched.ledger.active!.phase = "recoveredReserved";
    untouched.ledger.active!.recoveryRequired = true;
    const waiting = taskCardModel(
      {
        ...untouched,
        recovery: {
          attempts: [
            {
              attemptId: "a",
              stepId: "worker",
              observation: "alive",
              safeToResume: false,
            },
          ],
          allExited: false,
        },
      },
      null,
    );
    expect(waiting!.editable).toBe(false);
    expect(waiting!.reserved).toBe(true);
    expect(waiting!.canRecover).toBe(true);
    expect(waiting!.canManuallyCompleteRecovery).toBe(false);

    const withEvents = blockedTeamView();
    withEvents.ledger.active!.phase = "recoveredReserved";
    withEvents.ledger.active!.recoveryRequired = true;
    const verified = taskCardModel(
      {
        ...withEvents,
        recovery: {
          attempts: [
            {
              attemptId: "a",
              stepId: "worker",
              observation: "exited",
              safeToResume: false,
            },
          ],
          allExited: true,
        },
      },
      null,
    );
    expect(verified!.canRecover).toBe(false);
    expect(verified!.canManuallyCompleteRecovery).toBe(true);
  });

  it("derives team assignments, step order and the reply gate from the latest attempt", () => {
    const view = blockedTeamView();
    const model = taskCardModel(view, { ...linkedSession })!;
    expect(model.teamMode).toBe(true);
    expect(model.assignments.map((item) => item.title)).toEqual([
      "核对模型差异",
      "补充回归",
    ]);
    expect(model.teamSteps.map((step) => step.id)).toEqual([
      "planner",
      "agent-1",
      "agent-2",
      "team-reviewer",
    ]);
    expect(model.teamSteps[1].acceptance).toBe("交付差异清单");
    expect(model.latestAttempt?.attemptId).toBe("1:5:3");
    expect(model.latestIsBlockedTeam).toBe(true);
    expect(model.replyRounds).toBe(0);
    expect(model.replyBlocker).toBeNull();
    expect(model.canReplyTeam).toBe(true);
    expect(model.teamNotice).toContain("最新尝试等待你的补充");
    expect(model.teamAttention).toBe(true);
    expect(model.canTeamDispatch).toBe(false);
    expect(model.canContinueTeam).toBe(false);
    expect(model.canManuallyEndTask).toBe(true);
    expect(model.teamLive).toBe(false);
  });

  it("separates evidence-backed completion from manual release and unresolved receipts", () => {
    const waiting = blockedTeamView();
    waiting.evidenceValid = true;
    expect(taskCardModel(waiting, { ...linkedSession })!.canCompleteTask).toBe(
      true,
    );

    const notExited = blockedTeamView();
    notExited.evidenceValid = true;
    notExited.allProcessesExited = false;
    const notExitedModel = taskCardModel(notExited, { ...linkedSession })!;
    expect(notExitedModel.canCompleteTask).toBe(false);
    expect(notExitedModel.canManuallyEndTask).toBe(false);

    const withoutEvents = reservationView();
    withoutEvents.ledger.active!.phase = "waitingInput";
    withoutEvents.evidenceValid = true;
    withoutEvents.allProcessesExited = true;
    expect(
      taskCardModel(withoutEvents, { ...linkedSession })!.canCompleteTask,
    ).toBe(false);

    const recovered = blockedTeamView();
    recovered.ledger.active!.phase = "recoveredReserved";
    recovered.evidenceValid = true;
    const recoveredModel = taskCardModel(recovered, {
      ...linkedSession,
    })!;
    expect(recoveredModel.canCompleteTask).toBe(false);
    expect(recoveredModel.canManuallyEndTask).toBe(true);

    const pending = blockedTeamView();
    pending.document!.externalReceipts = [
      {
        receiptId: "receipt-1",
        operationKind: "teambition_create",
        externalSystem: "teambition",
        externalObject: "task-1",
        action: "create",
        authorizationId: "auth-1",
        idempotencyKey: "request-1",
        status: "UNKNOWN",
        detail: "结果待核实",
        artifactBindingSha256: "a".repeat(64),
        recordedAtMs: 1,
        awaitingResult: true,
      },
    ];
    const pendingModel = taskCardModel(pending, { ...linkedSession })!;
    expect(pendingModel.pendingExternalReceipt).toBe(true);
    expect(pendingModel.canCompleteTask).toBe(false);
    expect(pendingModel.canManuallyEndTask).toBe(false);

    const uncertain = blockedTeamView();
    uncertain.ledger.active!.phase = "recoveryRequired";
    uncertain.ledger.active!.recoveryRequired = true;
    uncertain.recovery = {
      attempts: [
        {
          attemptId: "1:3:2",
          stepId: "planner",
          observation: "launchUncertain",
          safeToResume: false,
        },
      ],
      allExited: false,
    };
    expect(
      taskCardModel(uncertain, { ...linkedSession })!
        .canManuallyCompleteRecovery,
    ).toBe(false);
  });

  it("blocks the reply when the bound session is not the linked one", () => {
    const model = taskCardModel(blockedTeamView(), null)!;
    expect(model.latestIsBlockedTeam).toBe(true);
    expect(model.replyBlocker).toEqual(expect.any(String));
    expect(model.canReplyTeam).toBe(false);
  });

  it("uses effective unresolved receipts without treating missing eligibility as permission", () => {
    const pending = reservationView();
    pending.document = {
      ...blockedTeamView().document!,
      events: [],
      sessionLink: { ...linkedSession },
      externalReceipts: [externalReceipt()],
    };
    const blocked = taskCardModel(pending, linkedSession)!;
    expect(blocked.externalReceiptReconciliation).toEqual([]);
    expect(blocked.pendingExternalReceipt).toBe(true);
    expect(blocked.canCancelReservation).toBe(false);
    expect(blocked.canDispatch).toBe(false);
    expect(blocked.canTeamDispatch).toBe(false);

    pending.document.externalReceipts = [
      externalReceipt({
        manualReconciliation: {
          result: "MANUAL_VERIFIED_SUCCEEDED",
          basis: "已人工核对外部状态",
          recordedAtMs: 2,
        },
      }),
    ];
    const unlocked = taskCardModel(pending, linkedSession)!;
    expect(unlocked.pendingExternalReceipt).toBe(false);
    expect(unlocked.canCancelReservation).toBe(true);
    expect(unlocked.canDispatch).toBe(true);
    expect(unlocked.canTeamDispatch).toBe(true);

    const reply = blockedTeamView();
    reply.document!.externalReceipts = [externalReceipt()];
    expect(taskCardModel(reply, linkedSession)!.canReplyTeam).toBe(false);
    reply.document!.externalReceipts = [
      externalReceipt({
        manualReconciliation: {
          result: "MANUAL_VERIFIED_FAILED",
          basis: "已人工核对失败",
          recordedAtMs: 2,
        },
      }),
    ];
    expect(taskCardModel(reply, linkedSession)!.canReplyTeam).toBe(true);

    const continuation = blockedTeamView();
    continuation.ledger.active!.phase = "recoveredReserved";
    continuation.document!.events = [plannerStart, plannerReported];
    continuation.document!.externalReceipts = [externalReceipt()];
    expect(taskCardModel(continuation, linkedSession)!.canContinueTeam).toBe(
      false,
    );
    continuation.document!.externalReceipts = [
      externalReceipt({
        manualReconciliation: {
          result: "MANUAL_VERIFIED_SUCCEEDED",
          basis: "已人工核对成功",
          recordedAtMs: 2,
        },
      }),
    ];
    expect(taskCardModel(continuation, linkedSession)!.canContinueTeam).toBe(
      true,
    );
  });

  it("blocks reservation cancel and recovery for events or unresolved receipts", () => {
    const executed = reservationView();
    executed.document = {
      ...blockedTeamView().document!,
      events: [plannerStart],
    };
    const executedModel = taskCardModel(executed, null)!;
    expect(executedModel.canCancelReservation).toBe(false);
    expect(executedModel.cancelReservationBlocker).toContain("执行记录");

    const pending = reservationView();
    pending.document = {
      ...blockedTeamView().document!,
      events: [],
      externalReceipts: [
        {
          receiptId: "receipt-1",
          operationKind: "teambition_create",
          externalSystem: "teambition",
          externalObject: "task-1",
          action: "teambition_create",
          authorizationId: "auth-1",
          idempotencyKey: "request-1",
          status: "UNKNOWN",
          detail: "结果待核实",
          artifactBindingSha256: "a".repeat(64),
          recordedAtMs: 1,
          awaitingResult: true,
        },
      ],
    };
    const pendingModel = taskCardModel(pending, null)!;
    expect(pendingModel.canCancelReservation).toBe(false);
    expect(pendingModel.cancelReservationBlocker).toContain("外部回执");

    const recovering = {
      ...pending,
      ledger: {
        ...pending.ledger,
        active: {
          ...pending.ledger.active!,
          phase: "recoveredReserved",
          recoveryRequired: true,
        },
      },
    };
    const recoveringModel = taskCardModel(recovering, null)!;
    expect(recoveringModel.canRecover).toBe(false);
    expect(recoveringModel.reservationRecoveryBlocker).toContain("外部回执");

    const dispatched = blockedTeamView();
    dispatched.ledger.active!.phase = "recoveryRequired";
    dispatched.ledger.active!.recoveryRequired = true;
    dispatched.recovery = {
      attempts: [
        {
          attemptId: "1:3:2",
          stepId: "planner",
          observation: "exited",
          safeToResume: true,
        },
      ],
      allExited: true,
    };
    expect(taskCardModel(dispatched, null)!.canResumeAfterRecovery).toBe(true);
    dispatched.document!.externalReceipts = pending.document!.externalReceipts;
    const blockedResume = taskCardModel(dispatched, null)!;
    expect(blockedResume.canResumeAfterRecovery).toBe(false);
    expect(blockedResume.recoveryResumeBlocker).toContain("外部回执");
  });

  it("keeps the real recovery path for recovered tasks with events and gates dispatchActive", () => {
    const recovered = reservationView();
    recovered.ledger.active!.phase = "recoveredReserved";
    recovered.ledger.active!.recoveryRequired = true;
    recovered.document = {
      ...blockedTeamView().document!,
      events: [plannerStart],
    };
    recovered.recovery = {
      attempts: [
        {
          attemptId: "1:3:2",
          stepId: "planner",
          observation: "exited",
          safeToResume: true,
        },
      ],
      allExited: true,
    };
    recovered.allProcessesExited = true;
    const recoveredModel = taskCardModel(recovered, null)!;
    expect(recoveredModel.canRecover).toBe(false);
    expect(recoveredModel.recoveryResumePath).toBe(true);
    expect(recoveredModel.canResumeAfterRecovery).toBe(true);
    expect(recoveredModel.canManuallyCompleteRecovery).toBe(true);
    expect(recoveredModel.reservationRecoveryBlocker).toContain("执行记录");

    recovered.dispatchActive = true;
    const runningModel = taskCardModel(recovered, null)!;
    expect(runningModel.canResumeAfterRecovery).toBe(false);
    expect(runningModel.canManuallyCompleteRecovery).toBe(false);
    expect(runningModel.recoveryResumeBlocker).toContain("受控执行");

    const reserved = reservationView();
    reserved.ledger.active!.phase = "reserved";
    reserved.ledger.active!.recoveryRequired = true;
    reserved.document = {
      ...blockedTeamView().document!,
      events: [plannerStart],
    };
    reserved.recovery = recovered.recovery;
    const reservedModel = taskCardModel(reserved, null)!;
    expect(reservedModel.canRecover).toBe(false);
    expect(reservedModel.recoveryResumePath).toBe(false);
    expect(reservedModel.canResumeAfterRecovery).toBe(false);
    expect(reservedModel.canManuallyCompleteRecovery).toBe(false);

    const cancellation = reservationView();
    cancellation.dispatchActive = true;
    const cancellationModel = taskCardModel(cancellation, null)!;
    expect(cancellationModel.canCancelReservation).toBe(false);
    expect(cancellationModel.cancelReservationBlocker).toContain("受控执行");

    const recovery = reservationView();
    recovery.ledger.active!.phase = "recoveredReserved";
    recovery.ledger.active!.recoveryRequired = true;
    recovery.dispatchActive = true;
    const recoveryModel = taskCardModel(recovery, null)!;
    expect(recoveryModel.canRecover).toBe(false);
    expect(recoveryModel.reservationRecoveryBlocker).toContain("受控执行");
  });

  it("offers Codex team dispatch, reply and continuation while rejecting unsupported tools", () => {
    const codex = {
      ...linkedSession,
      toolId: "codex",
      toolName: "Codex",
    };
    const reserved = reservationView();
    const blocked = blockedTeamView();
    reserved.document = {
      ...blocked.document!,
      events: [],
      sessionLink: { ...codex },
    };
    expect(taskCardModel(reserved, codex)!.canTeamDispatch).toBe(true);
    expect(
      taskCardModel(
        {
          ...reserved,
          document: {
            ...reserved.document,
            sessionLink: { ...codex, toolId: "agy", toolName: "Agy" },
          },
        },
        { ...codex, toolId: "agy", toolName: "Agy" },
      )!.canTeamDispatch,
    ).toBe(false);

    const reply = blockedTeamView();
    reply.document!.sessionLink = { ...codex };
    expect(taskCardModel(reply, codex)!.canReplyTeam).toBe(true);
    expect(
      taskCardModel(reply, { ...codex, id: "session-2" })!.canReplyTeam,
    ).toBe(false);

    const continuation = blockedTeamView();
    continuation.ledger.active!.phase = "recoveredReserved";
    continuation.document!.events = [plannerStart, plannerReported];
    continuation.document!.sessionLink = { ...codex };
    expect(taskCardModel(continuation, codex)!.canContinueTeam).toBe(true);
    expect(
      taskCardModel(continuation, {
        ...codex,
        toolId: "claude",
        toolName: "Claude Code",
      })!.canContinueTeam,
    ).toBe(false);
  });
});
