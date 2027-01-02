import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { Project } from "./projects/types";
import BoardPanel from "./board/BoardPanel";
import type { BoardTask } from "./board/types";
import type { WorktreeReviewRequest } from "./worktree/types";
import type { SessionInfo } from "./terminal/types";
import {
  acceptSnapshot,
  actionsBlocked,
  emptyPlan,
  hasTeamEvents,
  hasUnresolvedExternalReceipt,
  isSourcedPlanTaskId,
  isTeambitionPlanTaskId,
  isTeambitionSource,
  isReservation,
  mainTaskCapacityProblem,
  normalizeGitHubIssueReference,
  parseTeambitionSourceId,
  phaseLabels,
  requestOrder,
  STATUS_POLL_INTERVAL_MS,
  STATUS_POLL_LIMIT_MS,
  type MainTaskCapacity,
  type GitHubIssuePreview,
  type PlanInput,
  type Preview,
  type QueueItem,
  type ManualReconciliationResult,
  type SourcePlan,
  type WorkbenchView,
} from "./workbenchState";
import { TaskCard } from "./TaskCard";
import { QueueList } from "./QueueList";
import { PlanForm } from "./PlanForm";
import TaskHistory from "./TaskHistory";
import type { ModelingInput } from "./ModelingDraftForm";
import {
  EVENT_RELOAD_DEBOUNCE_MS,
  useDebouncedEventRefresh,
} from "./shared/async/useDebouncedEventRefresh";

export { TaskCard, QueueList, PlanForm };

async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  const { invoke: call } = await import("@tauri-apps/api/core");
  return call<T>(command, args);
}
function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function isTauriBridgeUnavailable(error: string): boolean {
  return /reading ['"]invoke['"]/.test(error);
}

function selectedTaskIdFromResponse(value: unknown): string | null {
  if (!value || typeof value !== "object") return null;
  const selectedTaskId = (value as { selectedTaskId?: unknown }).selectedTaskId;
  return typeof selectedTaskId === "string" ? selectedTaskId : null;
}

const SOURCE_PLAN_CAPACITY_BLOCKER =
  "当前没有可立即预留的主任务槽，或 FIFO 队列已有等待项；来源任务不能通过普通队列保留来源身份，请先释放槽位并处理队列后再试。";

type PreviewBinding = {
  value: Preview;
  taskId: string;
  generation: number;
  artifactVersion: number;
};

export default function TaskWorkbench({
  projects,
  projectBusy,
  projectError,
  draft,
  onDraftChange,
  onAddProject,
  onRefreshProjects,
  currentSession,
  initialBoardTaskId,
  boardExpanded = false,
  onBoardTaskSelected,
  onOpenWorktreeReview,
}: {
  projects: Project[];
  projectBusy: boolean;
  projectError: string | null;
  draft: PlanInput;
  onDraftChange: (input: PlanInput) => void;
  onAddProject: () => void;
  onRefreshProjects: () => void;
  currentSession: SessionInfo | null;
  initialBoardTaskId?: string | null;
  boardExpanded?: boolean;
  onBoardTaskSelected?: (taskId: string | null) => void;
  onOpenWorktreeReview: (request: WorktreeReviewRequest) => void;
}) {
  const [view, setView] = useState<WorkbenchView | null>(null);
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [sourcePlan, setSourcePlan] = useState<SourcePlan | null>(
    null,
  );
  const [sourceDraft, setSourceDraft] = useState<PlanInput | null>(null);
  const [githubReference, setGithubReference] = useState("");
  const [githubPreviewing, setGithubPreviewing] = useState(false);
  const [githubInputError, setGithubInputError] = useState<string | null>(null);
  const [preview, setPreview] = useState<PreviewBinding | null>(null);
  const [updated, setUpdated] = useState<string | null>(null);
  const [pollExpired, setPollExpired] = useState(false);
  const [capacityDraft, setCapacityDraft] = useState("");
  const [capacityBusy, setCapacityBusy] = useState(false);
  const [capacityError, setCapacityError] = useState<string | null>(null);
  const [capacityNotice, setCapacityNotice] = useState<string | null>(null);
  const [newTaskOpen, setNewTaskOpen] = useState(false);
  const [queuedPromotion, setQueuedPromotion] = useState<QueueItem | null>(
    null,
  );
  const [pushSubscribed, setPushSubscribed] = useState(false);
  const [subscriptionError, setSubscriptionError] = useState<string | null>(
    null,
  );
  const order = useRef(requestOrder());
  const mutation = useRef(false);
  const blockingRead = useRef(false);
  const loadRequest = useRef<number | null>(null);
  const mounted = useRef(true);
  const trailingRefresh = useRef(false);
  const loadRef = useRef<
    | ((quiet?: boolean, allowDuringMutation?: boolean) => Promise<boolean>)
    | null
  >(null);
  const draftRef = useRef(draft);
  const selectedTaskIdRef = useRef<string | null>(selectedTaskId);
  useLayoutEffect(() => {
    selectedTaskIdRef.current = selectedTaskId;
  }, [selectedTaskId]);
  useLayoutEffect(() => {
    draftRef.current = draft;
  }, [draft]);
  useEffect(() => {
    if (!sourcePlan) return;
    document
      .getElementById("teambition-plan-form")
      ?.scrollIntoView?.({ block: "start" });
  }, [sourcePlan]);
  const statusPoll = useRef<ReturnType<typeof setInterval> | null>(null);
  const statusPollInFlight = useRef(false);
  const flushQueuedRefresh = useCallback(() => {
    if (
      !mounted.current ||
      mutation.current ||
      blockingRead.current ||
      loadRequest.current !== null ||
      statusPollInFlight.current ||
      !trailingRefresh.current
    )
      return;
    trailingRefresh.current = false;
    void loadRef.current?.(true);
  }, []);
  const load = useCallback(
    async (quiet = false, allowDuringMutation = false): Promise<boolean> => {
      if (!mounted.current) return false;
      if (!quiet && blockingRead.current) {
        trailingRefresh.current = true;
        return false;
      }
      if (
        quiet &&
        (loadRequest.current !== null ||
          blockingRead.current ||
          mutation.current ||
          statusPollInFlight.current)
      ) {
        trailingRefresh.current = true;
        return false;
      }
      if (!quiet && mutation.current && !allowDuringMutation) {
        trailingRefresh.current = true;
        return false;
      }
      trailingRefresh.current = false;
      const request = order.current.next();
      loadRequest.current = request;
      if (!quiet) {
        blockingRead.current = true;
        setLoading(true);
      }
      try {
        const requestedTaskId = selectedTaskIdRef.current;
        const next = await invoke<WorkbenchView>(
          "workbench_snapshot",
          requestedTaskId ? { selectedTaskId: requestedTaskId } : undefined,
        );
        if (!mounted.current || !order.current.current(request)) return false;
        setView((previous) => acceptSnapshot(previous, next));
        const nextSelectedTaskId =
          next.selectedTaskId ?? next.ledger.active?.taskId ?? null;
        selectedTaskIdRef.current = nextSelectedTaskId;
        setSelectedTaskId(nextSelectedTaskId);
        setReadError(null);
        if (!quiet && next.dispatchActive) setPollExpired(false);
        setUpdated(
          new Date().toLocaleTimeString([], {
            hour: "2-digit",
            minute: "2-digit",
            second: "2-digit",
          }),
        );
        return true;
      } catch (cause) {
        if (mounted.current && order.current.current(request))
          setReadError(message(cause));
        return false;
      } finally {
        if (mounted.current && loadRequest.current === request) {
          loadRequest.current = null;
          if (!quiet) {
            blockingRead.current = false;
            setLoading(false);
          }
        }
        flushQueuedRefresh();
      }
    },
    [flushQueuedRefresh],
  );
  loadRef.current = load;
  const stopStatusPolling = useCallback(() => {
    if (statusPoll.current !== null) {
      clearInterval(statusPoll.current);
      statusPoll.current = null;
    }
  }, []);
  const pollStatus = useCallback(async () => {
    if (
      !mounted.current ||
      statusPollInFlight.current ||
      loadRequest.current !== null ||
      mutation.current
    )
      return;
    const request = order.current.next();
    statusPollInFlight.current = true;
    try {
      const requestedTaskId = selectedTaskIdRef.current;
      const next = await invoke<WorkbenchView>(
        "workbench_snapshot",
        requestedTaskId ? { selectedTaskId: requestedTaskId } : undefined,
      );
      if (mounted.current && order.current.current(request)) {
        setView((previous) => acceptSnapshot(previous, next));
        const nextSelectedTaskId =
          next.selectedTaskId ?? next.ledger.active?.taskId ?? null;
        selectedTaskIdRef.current = nextSelectedTaskId;
        setSelectedTaskId(nextSelectedTaskId);
        setReadError(null);
      }
    } catch (cause) {
      if (mounted.current && order.current.current(request))
        setReadError(message(cause));
    } finally {
      statusPollInFlight.current = false;
      flushQueuedRefresh();
    }
  }, [flushQueuedRefresh, selectedTaskId]);
  const pollingTasks =
    view?.ledger.activeTasks.filter((task) => task.dispatchActive) ?? [];
  const pollingTask =
    pollingTasks.length > 0
      ? pollingTasks
          .map((task) => `${task.taskId}:${task.generation}`)
          .join("|")
      : view?.dispatchActive && view.ledger.active
        ? `${view.ledger.active.taskId}:${view.ledger.generation}`
        : undefined;
  useEffect(() => {
    setPollExpired(false);
  }, [pollingTask]);
  useEffect(() => {
    if (!pollingTask || pollExpired) return;
    const startedAt = Date.now();
    statusPoll.current = setInterval(() => {
      if (Date.now() - startedAt >= STATUS_POLL_LIMIT_MS) {
        stopStatusPolling();
        if (mounted.current) setPollExpired(true);
        return;
      }
      void pollStatus();
    }, STATUS_POLL_INTERVAL_MS);
    return stopStatusPolling;
  }, [pollingTask, pollExpired, pollStatus, stopStatusPolling]);
  const refreshForEvent = useCallback(() => {
    trailingRefresh.current = true;
    flushQueuedRefresh();
  }, [flushQueuedRefresh]);
  useDebouncedEventRefresh(["workbench:changed"], refreshForEvent, {
    delayMs: EVENT_RELOAD_DEBOUNCE_MS,
    onSubscribed: () => {
      setPushSubscribed(true);
      setSubscriptionError(null);
      void loadRef.current?.();
    },
    onError: (cause) => {
      setPushSubscribed(false);
      setSubscriptionError(message(cause));
      void loadRef.current?.();
    },
  });
  useEffect(() => {
    mounted.current = true;
    const requests = order.current;
    const refreshOnFocus = () => {
      if (!mutation.current && !blockingRead.current) void load();
    };
    window.addEventListener("focus", refreshOnFocus);
    return () => {
      mounted.current = false;
      loadRequest.current = null;
      blockingRead.current = false;
      stopStatusPolling();
      requests.next();
      window.removeEventListener("focus", refreshOnFocus);
    };
  }, [load, stopStatusPolling]);
  const act = useCallback(
    async (
      command: string,
      args?: Record<string, unknown>,
      success = "操作已保存。",
    ) => {
      if (mutation.current || blockingRead.current) return;
      mutation.current = true;
      setBusy(true);
      setActionError(null);
      setNotice(null);
      setPreview(null);
      order.current.next();
      if (loadRequest.current !== null || statusPollInFlight.current) {
        trailingRefresh.current = true;
      }
      loadRequest.current = null;
      try {
        const response = await invoke<unknown>(command, args);
        if (!mounted.current) return;
        const responseSelectedTaskId = selectedTaskIdFromResponse(response);
        if (responseSelectedTaskId) {
          selectedTaskIdRef.current = responseSelectedTaskId;
          setSelectedTaskId(responseSelectedTaskId);
        }
        if (await load(false, true)) {
          setNotice(success);
          return true;
        }
      } catch (cause) {
        if (!mounted.current) return;
        await load(false, true);
        if (mounted.current) setActionError(message(cause));
      } finally {
        mutation.current = false;
        if (mounted.current) setBusy(false);
        flushQueuedRefresh();
      }
      return false;
    },
    [flushQueuedRefresh, load],
  );
  const ticket = useCallback(() => {
    if (!view?.ledger.active) return {};
    return {
      taskId: view.ledger.active.taskId,
      generation: view.ledger.active.generation,
      expectedRevision: view?.ledger.revision,
    };
  }, [view]);
  const showPreview = useCallback(
    async (id: string) => {
      if (mutation.current || blockingRead.current) return;
      mutation.current = true;
      const request = order.current.next();
      if (loadRequest.current !== null || statusPollInFlight.current) {
        trailingRefresh.current = true;
      }
      loadRequest.current = null;
      setPreview(null);
      setActionError(null);
      setNotice(null);
      setBusy(true);
      const currentTicket = ticket();
      const activeTask = view?.ledger.active;
      const generation = view?.ledger.active?.generation;
      const artifactVersion = view?.document?.artifacts.find(
        (item) => item.id === id,
      )?.version;
      try {
        const value = await invoke<Preview>("preview_task_artifact", {
          ...currentTicket,
          artifactId: id,
        });
        if (
          mounted.current &&
          order.current.current(request) &&
          activeTask &&
          generation !== undefined &&
          artifactVersion !== undefined
        ) {
          setPreview({
            value,
            taskId: activeTask.taskId,
            generation,
            artifactVersion,
          });
        }
      } catch (cause) {
        if (mounted.current && order.current.current(request)) {
          await load(false, true);
          if (mounted.current) setActionError(message(cause));
        }
      } finally {
        mutation.current = false;
        if (mounted.current) setBusy(false);
        flushQueuedRefresh();
      }
    },
    [flushQueuedRefresh, load, ticket, view],
  );
  const active = view?.ledger.active;
  const activeTasks = view?.ledger.activeTasks ?? (active ? [active] : []);
  const activeCount = view?.ledger.activeCount ?? activeTasks.length;
  const capacitySummary = view
    ? `当前 ${activeCount}/${view.ledger.capacity} 占用 · ${view.ledger.queueCount} 项排队 · revision ${view.ledger.revision}`
    : "";
  const capacity = capacityDraft || String(view?.ledger.capacity ?? 1);
  useEffect(() => {
    if (view) {
      setCapacityDraft(String(view.ledger.capacity));
      setCapacityError(null);
    }
  }, [view?.ledger.capacity]);
  const selectTask = useCallback(
    (taskId: string) => {
      if (mutation.current || blockingRead.current) return;
      if (taskId === selectedTaskIdRef.current) return;
      selectedTaskIdRef.current = taskId;
      setSelectedTaskId(taskId);
      void load();
    },
    [load],
  );
  const submitCapacity = useCallback(async () => {
    if (!view || mutation.current || capacityBusy) return;
    const parsed = Number(capacityDraft);
    const problem = mainTaskCapacityProblem(parsed);
    if (problem) {
      setCapacityError(problem);
      setCapacityNotice(null);
      return;
    }
    mutation.current = true;
    setCapacityBusy(true);
    setCapacityError(null);
    setCapacityNotice(null);
    setBusy(true);
    order.current.next();
    try {
      const result = await invoke<MainTaskCapacity>("set_main_task_capacity", {
        expectedRevision: view.ledger.revision,
        capacity: parsed,
      });
      if (!mounted.current) return;
      await load(false, true);
      if (mounted.current) {
        setCapacityNotice(
          `主任务容量已设为 ${result.capacity}，当前 ${result.activeCount} 项运行、${result.queueCount} 项排队。`,
        );
      }
    } catch (cause) {
      if (!mounted.current) return;
      await load(false, true);
      if (mounted.current) {
        setCapacityDraft(String(view.ledger.capacity));
        setCapacityError(message(cause));
      }
    } finally {
      mutation.current = false;
      if (mounted.current) {
        setBusy(false);
        setCapacityBusy(false);
      }
      flushQueuedRefresh();
    }
  }, [capacityBusy, capacityDraft, flushQueuedRefresh, load, view]);
  const visiblePreview =
    preview &&
    active &&
    view &&
    preview.taskId === active.taskId &&
    preview.generation === active.generation &&
    view.document?.artifacts.some(
      (item) =>
        item.id === preview.value.id &&
        item.version === preview.artifactVersion &&
        item.sha256 === preview.value.sha256,
    )
      ? preview.value
      : null;
  useEffect(() => {
    if (preview && !visiblePreview) setPreview(null);
  }, [preview, visiblePreview]);
  const ledgerRevision = view?.ledger.revision;
  const needsAttachPlan = Boolean(
    view &&
    active &&
    selectedTaskId === active.taskId &&
    !view.document &&
    isReservation(active.phase) &&
    !active.recoveryRequired,
  );
  const activePlanPending = Boolean(
    view &&
    ((view.queue?.length ?? 0) > 0 ||
      activeTasks.length >= view.ledger.capacity),
  );
  const showNewPlanButton = Boolean(
    view &&
    !sourcePlan &&
    !queuedPromotion &&
    !needsAttachPlan &&
    !newTaskOpen &&
    (activeTasks.length > 0 || (view.queue?.length ?? 0) > 0),
  );
  const showPlanForm = Boolean(
    sourcePlan ||
    queuedPromotion ||
    needsAttachPlan ||
    newTaskOpen ||
    (view && activeTasks.length === 0),
  );
  const blocked = actionsBlocked(
    busy || githubPreviewing,
    loading,
    readError,
  );
  const needsSetup = readError?.includes("尚未初始化");
  const syncMessage = loading
    ? "正在读取任务…"
    : updated
      ? `最近核对 ${updated} · ${
          pushSubscribed ? "实时状态推送已连接" : "返回窗口时自动核对"
        }`
      : "等待读取任务";

  const queueActions = useMemo(() => {
    return {
      onCancel: (item: QueueItem) =>
        act(
          "cancel_queued_workbench_task",
          {
            taskId: item.taskId,
            requestId: item.requestId,
            expectedRevision: ledgerRevision,
          },
          "已取消排队，任务文档和历史记录仍然保留。",
        ),
      onPromote: (item: QueueItem) => {
        const currentDraft = draftRef.current;
        setSourcePlan(null);
        setQueuedPromotion(item);
        setNewTaskOpen(true);
        onDraftChange({
          ...currentDraft,
          projectId: item.projectId ?? currentDraft.projectId,
          goal: currentDraft.goal.trim() || (item.summary?.trim() ?? ""),
        });
        setActionError(null);
        setNotice("请补全队首任务的计划范围，确认后才会显式预留一个槽位。");
        return false;
      },
    };
  }, [ledgerRevision, act, onDraftChange]);

  const cardActions = useMemo(() => {
    return {
      onReference: (relativePath: string, label: string) =>
        void act(
          "reference_task_artifact",
          { ...ticket(), relativePath, label },
          "文件版本已保存，可以查看内容。",
        ),
      onCreateDataPack: (
        kind: "readonly_diagnostic" | "modeling",
        modeling?: ModelingInput,
      ) =>
        void act(
          "create_data_workflow_pack",
          { ...ticket(), pack: { kind, modeling } },
          kind === "readonly_diagnostic"
            ? "只读排障说明、SQL 和证据模板已生成并登记为任务产物。"
            : modeling?.migration
              ? "建模草稿与迁移、切换、回滚方案已登记，等待复核。"
              : "建模设计、字段、调度和 SQL 草稿已生成并登记为任务产物。",
        ),
      onRunReadonlyQuery: (query: {
        engine: string;
        scope: string;
        sql: string;
      }) =>
        void act(
          "run_readonly_data_query",
          {
            ...ticket(),
            query,
          },
          "查询记录已保存。请打开任务产物查看状态和作业号。",
        ),
      onRefreshReadonlyQuery: (artifactId: string) =>
        void act(
          "refresh_readonly_query_evidence",
          { ...ticket(), artifactId },
          "已按原作业号核对结果，请查看任务产物。",
        ),
      onGenerateDiagnosticReport: (input: {
        evidenceArtifactIds: string[];
        conclusion: string;
        limitations: string[];
        pendingItems: string[];
      }) => {
        const expectedDocumentRevision = view?.document?.revision;
        if (expectedDocumentRevision == null) return;
        void act(
          "generate_diagnostic_report",
          {
            ...ticket(),
            expectedDocumentRevision,
            input,
          },
          "排障报告已生成并登记为任务产物，固定标记为待复核。",
        );
      },
      onRecordAuthorization: (input: Record<string, unknown>) =>
        void act(
          "record_task_authorization",
          { ...ticket(), input },
          "具体对象授权已登记，并绑定当前产物版本。",
        ),
      onExecuteExternalOperation: (input: Record<string, unknown>) =>
        void act(
          "execute_authorized_external_operation",
          { ...ticket(), input },
          "外部操作记录已保存。请在回执中查看结果。",
        ),
      onReconcileExternalReceipt: (
        receiptId: string,
        result: ManualReconciliationResult,
        basis: string,
      ) => {
        const expectedDocumentRevision = view?.document?.revision;
        if (expectedDocumentRevision == null) return;
        void act(
          "reconcile_external_receipt",
          {
            ...ticket(),
            expectedDocumentRevision,
            input: { receiptId, result, basis },
          },
          "人工核实结论已登记；原回执保持不变，请继续核对任务占用和处理方式。",
        );
      },
      onPreview: (id: string) => void showPreview(id),
      onClosePreview: () => setPreview(null),
      onCancel: () =>
        void act(
          "cancel_main_task_reservation",
          ticket(),
          "任务已取消，计划和文件记录已保留。",
        ),
      onRecover: (release: boolean) =>
        void act(
          "recover_main_task_reservation",
          { ...ticket(), release },
          release
            ? "已结束本次安排，可以登记下一项任务。"
            : "任务已接回，可以继续整理计划和文件。",
        ),
      onResumeAfterRecovery: () =>
        void act(
          "resume_main_task_after_recovery",
          ticket(),
          hasTeamEvents(view?.document?.events ?? [])
            ? "旧执行尝试已确认退出，任务已安全接回；不会自动重放，请按条件回复所问步骤、明确继续后续步骤或人工核对。"
            : "旧执行尝试已确认退出，任务已接回，可以继续派发。",
        ),
      onComplete: (ledgerRevision: number, documentRevision: number) =>
        void act(
          "release_completed_task",
          {
            ...ticket(),
            expectedRevision: ledgerRevision,
            expectedDocumentRevision: documentRevision,
          },
          "任务已确认完成并释放，可以安排下一项任务。",
        ),
      onManualEnd: (ledgerRevision: number, documentRevision: number) =>
        void act(
          "manual_end_task",
          {
            ...ticket(),
            expectedRevision: ledgerRevision,
            expectedDocumentRevision: documentRevision,
          },
          "已人工结束并释放任务；这不代表步骤或任务验收通过，可以安排下一项任务。",
        ),
      onRefresh: () => {
        setActionError(null);
        setNotice(null);
        void load();
      },
      onAssociateSession: () =>
        void act(
          "associate_task_session",
          { ...ticket(), sessionId: currentSession?.id },
          "当前 CLI 会话已关联到任务记录。",
        ),
      onReassociateSession: () =>
        void act(
          "reassociate_task_session_after_recovery",
          {
            ...ticket(),
            previousSessionId: view?.document?.sessionLink?.id,
            sessionId: currentSession?.id,
          },
          "已关联当前会话，原关联记录保留；可明确启动新的执行尝试。",
        ),
      onDispatch: () =>
        void act(
          "dispatch_controlled_task",
          { ...ticket(), sessionId: currentSession?.id },
          "受控执行已提交，正在跟踪执行与停止状态。",
        ),
      onDispatchTeam: () =>
        act(
          "dispatch_team_task",
          { ...ticket(), sessionId: currentSession?.id, reply: null },
          "自动拆解请求已提交，仅表示已受理；正在回读团队进度。",
        ),
      onReplyTeam: (reply: string) =>
        act(
          "dispatch_team_task",
          { ...ticket(), sessionId: currentSession?.id, reply },
          "回复已提交，仅表示已受理；系统只重试当前所问步骤。",
        ),
      onStop: () =>
        void act(
          "request_stop_controlled_task",
          ticket(),
          "停止请求已记录，系统正在核实受控进程是否已结束。",
        ),
    };
  }, [view, currentSession, act, showPreview, load, ticket]);

  const missingSourcedDocument = Boolean(
    view &&
    active &&
    !view.document &&
    isReservation(active.phase) &&
    isSourcedPlanTaskId(active.taskId),
  );
  const sourceTaskExists = activeTasks.some((task) => {
    if (!sourcePlan) return false;
    if (sourcePlan.kind === "github") return task.taskId === sourcePlan.taskId;
    return (
      task.projectId === sourcePlan.projectId &&
      isTeambitionPlanTaskId(task.taskId)
    );
  });
  let sourcePlanBlocker: string | null = null;
  if (sourcePlan) {
    if (readError) {
      sourcePlanBlocker = "当前任务状态无法确认，请重新读取后再操作。";
    } else if (!view) {
      sourcePlanBlocker = "正在读取任务状态，请稍后再操作。";
    } else if (sourceTaskExists) {
      sourcePlanBlocker =
        sourcePlan.kind === "github"
          ? "该 GitHub Issue 已绑定当前活动任务，不能重复导入；请先处理对应预留。"
          : "来源任务已有活动占用；请先取消对应预留，再重新从看板进入。";
    } else if (
      (view.queue ?? []).some((item) =>
        isSourcedPlanTaskId(item.taskId),
      )
    ) {
      sourcePlanBlocker =
        "已有来源排障任务在排队，请先处理或取消后再进入新的来源计划。";
    } else if (
      activeTasks.length >= view.ledger.capacity ||
      (view.queue?.length ?? 0) > 0
    ) {
      sourcePlanBlocker = SOURCE_PLAN_CAPACITY_BLOCKER;
    } else if (view.ledger.revision !== sourcePlan.ledgerRevision) {
      sourcePlanBlocker =
        sourcePlan.kind === "github"
          ? "工作台状态已变化，请取消当前 GitHub 预览后重新只读预览。"
          : "工作台状态已变化，请取消来源计划后重新从看板任务进入。";
    } else if (
      sourcePlan.kind === "teambition" &&
      !projects.some((project) => project.id === sourcePlan.projectId)
    ) {
      sourcePlanBlocker = "来源看板任务所属项目尚未在本机登记。";
    }
  }
  const planBlocker = sourcePlan
    ? sourcePlanBlocker
    : missingSourcedDocument
      ? "来源任务计划尚未落档，请先取消当前预留，再重新从看板任务进入。"
      : null;

  const startTeambitionPlan = useCallback(
    (task: BoardTask, boardRevision: number) => {
      if (
        sourcePlan &&
        sourcePlan.kind === "teambition" &&
        sourcePlan.boardTaskId === task.id
      )
        return;
      if (mutation.current || blockingRead.current || busy) return;
      if (readError || !view || loading) {
        setActionError("任务状态尚未确认，请先重新读取后再进入排障计划。");
        return;
      }
      const parsed = parseTeambitionSourceId(task.sourceTaskId);
      if (
        task.sourceSystem !== "teambition" ||
        !parsed ||
        task.status !== "Todo" ||
        task.activeAttemptId ||
        task.writerLeaseId
      ) {
        setActionError(
          "仅 Todo、无占用且来源身份完整的 Teambition 看板任务可进入排障计划。",
        );
        return;
      }
      if (sourcePlan) {
        setActionError("请先取消当前来源计划，再选择其他看板任务。");
        return;
      }
      if (
        activeTasks.some(
          (item) =>
            item.projectId === task.projectId &&
            isTeambitionPlanTaskId(item.taskId),
        )
      ) {
        setActionError("来源任务已有活动占用，请先取消对应预留后再重新进入。");
        return;
      }
      if (
        (view.queue ?? []).some((item) =>
          isSourcedPlanTaskId(item.taskId),
        )
      ) {
        setActionError(
          "已有来源排障任务在排队，请先处理或取消后再进入新的来源计划。",
        );
        return;
      }
      if (
        activeTasks.length >= view.ledger.capacity ||
        (view.queue?.length ?? 0) > 0
      ) {
        setActionError(SOURCE_PLAN_CAPACITY_BLOCKER);
        return;
      }
      if (!projects.some((project) => project.id === task.projectId)) {
        setActionError("来源看板任务所属项目尚未在本机登记。");
        return;
      }
      setQueuedPromotion(null);
      setNewTaskOpen(false);
      setSourceDraft({
        ...emptyPlan(),
        projectId: task.projectId,
        goal: task.title,
        owner: "主 Agent",
        scope: "",
        outputDir: ".",
      });
      setSourcePlan({
        kind: "teambition",
        boardTaskId: task.id,
        projectId: task.projectId,
        sourceSystem: "teambition",
        sourceOrganizationId: parsed.sourceOrganizationId,
        sourceProjectId: parsed.sourceProjectId,
        sourceTaskId: parsed.sourceTaskId,
        title: task.title,
        description: task.sourceDescription ?? null,
        boardRevision,
        ledgerRevision: view.ledger.revision,
      });
      setActionError(null);
      setNotice(
        "来源资料已带入，请确认本地目标、工作范围、负责人和已有交付目录。",
      );
    },
    [activeTasks, busy, loading, projects, readError, sourcePlan, view],
  );

  const cancelSourcePlan = useCallback(() => {
    if (mutation.current) return;
    if (sourcePlan?.kind === "github") {
      setGithubReference("");
      setGithubInputError(null);
    }
    setSourcePlan(null);
    setSourceDraft(null);
    setActionError(null);
    setNotice(null);
  }, [sourcePlan]);

  const previewGitHubIssue = useCallback(async () => {
    if (mutation.current || blockingRead.current || busy) return;
    if (readError || !view || loading) {
      setGithubInputError("任务状态尚未确认，请先刷新后再只读预览 GitHub Issue。");
      return;
    }
    if (sourcePlan) {
      setGithubInputError("请先取消当前来源计划，再预览其他来源任务。");
      return;
    }
    const reference = normalizeGitHubIssueReference(githubReference);
    if (!reference) {
      setGithubInputError(
        "请输入 owner/repo#number，或 https://github.com/owner/repo/issues/number。",
      );
      return;
    }
    mutation.current = true;
    order.current.next();
    setGithubPreviewing(true);
    setGithubInputError(null);
    setActionError(null);
    setNotice(null);
    try {
      const preview = await invoke<GitHubIssuePreview>("preview_github_issue", {
        reference,
      });
      if (!mounted.current) return;
      setSourceDraft({
        ...emptyPlan(),
        projectId: projects.length === 1 ? projects[0].id : "",
        owner: "主 Agent",
        outputDir: ".",
      });
      setSourcePlan({
        kind: "github",
        ...preview,
        ledgerRevision: view.ledger.revision,
      });
      setNewTaskOpen(false);
      setQueuedPromotion(null);
      setNotice(
        "GitHub Issue 已完成只读预览；请选择本地项目，填写目标和工作范围并显式确认。",
      );
    } catch (cause) {
      if (mounted.current) setGithubInputError(message(cause));
    } finally {
      mutation.current = false;
      if (mounted.current) setGithubPreviewing(false);
      flushQueuedRefresh();
    }
  }, [
    busy,
    flushQueuedRefresh,
    githubReference,
    loading,
    projects,
    readError,
    sourcePlan,
    view,
  ]);

  useEffect(() => {
    if (!queuedPromotion) return;
    const stillQueued = view?.queue?.some(
      (item) =>
        item.taskId === queuedPromotion.taskId &&
        item.requestId === queuedPromotion.requestId &&
        item.state === "queued",
    );
    if (view && !stillQueued) {
      setQueuedPromotion(null);
      setNewTaskOpen(false);
    }
  }, [queuedPromotion, view]);

  const planSubmit = useCallback(
    (input: PlanInput) => {
      if (mutation.current || blockingRead.current) return;
      if (queuedPromotion) {
        if (!view) return;
        void act(
          "prepare_and_promote_next_queued_workbench_task",
          {
            expectedRevision: view.ledger.revision,
            input,
          },
          "队首计划已核对并预留，尚未启动 CLI。",
        ).then((saved) => {
          if (saved && mounted.current) {
            setQueuedPromotion(null);
            setNewTaskOpen(false);
            onDraftChange(emptyPlan());
          }
        });
        return;
      }
      if (sourcePlan) {
        if (planBlocker) {
          setActionError(planBlocker);
          return;
        }
        setSourceDraft({ ...input });
        void (async () => {
          if (!view) return;
          const saved =
            sourcePlan.kind === "github"
              ? await act(
                  "reserve_github_issue_plan",
                  {
                    reference: sourcePlan.reference,
                    expectedContentSha256: sourcePlan.contentSha256,
                    expectedLedgerRevision: sourcePlan.ledgerRevision,
                    input,
                  },
                  "已重新核对 GitHub Issue 并导入本地排障计划；尚未派发、未写回 GitHub。",
                )
              : await act(
                  "reserve_teambition_plan",
                  {
                    boardTaskId: sourcePlan.boardTaskId,
                    expectedBoardRevision: sourcePlan.boardRevision,
                    expectedLedgerRevision: view.ledger.revision,
                    input,
                  },
                  "已按来源任务预留本地排障计划；尚未派发、未写回看板。",
                );
          if (saved && mounted.current) {
            setSourcePlan(null);
            setSourceDraft(null);
            if (sourcePlan.kind === "github") {
              setGithubReference("");
              setGithubInputError(null);
            }
          }
        })();
        return;
      }
      onDraftChange({ ...input });
      const submitPlan = needsAttachPlan
        ? act(
            "attach_task_plan",
            { ...ticket(), input },
            "任务计划已保存。自动执行尚未开放，可先添加交付文件。",
          )
        : view &&
            (activeTasks.length >= view.ledger.capacity ||
              (view.queue?.length ?? 0) > 0)
          ? (() => {
              const requestId =
                typeof crypto !== "undefined" && "randomUUID" in crypto
                  ? crypto.randomUUID()
                  : `queue-${Date.now()}`;
              const taskId = `queued-${requestId}`;
              return act(
                "enqueue_workbench_task",
                {
                  taskId,
                  projectId: input.projectId,
                  requestId,
                  summary: input.goal,
                  sourceSessionId:
                    currentSession?.projectPath === input.projectId
                      ? currentSession.id
                      : null,
                },
                "当前任务槽已满，任务已加入 FIFO 排队；不会自动预留或派发。",
              );
            })()
          : act(
              "create_workbench_task",
              { input },
              "任务计划已保存。自动执行尚未开放，可先添加交付文件。",
            );
      void submitPlan.then((saved) => {
        if (saved && mounted.current) onDraftChange(emptyPlan());
      });
    },
    [
      act,
      activeTasks,
      currentSession?.id,
      currentSession?.projectPath,
      needsAttachPlan,
      onDraftChange,
      planBlocker,
      queuedPromotion,
      sourcePlan,
      ticket,
      view,
    ],
  );
  const planDraft = sourcePlan ? (sourceDraft ?? emptyPlan()) : draft;
  const activeSource = view?.document?.source;
  return (
    <section
      className="workbench"
      aria-labelledby="workbench-title"
      aria-busy={loading || busy}
    >
      <div className="workbench-header">
        <div>
          <h1 id="workbench-title">任务工作台</h1>
          <p className="tool-detail">整理计划，跟进执行，核对每一次交付。</p>
        </div>
        <div className="workbench-toolbar">
          <span className="occupancy">
            <span
              className={`status-dot ${activeCount > 0 ? "occupied" : ""}`}
            />
            {readError || !view
              ? "状态待确认"
              : activeCount > 0
                ? `${activeCount} 项当前任务`
                : "可以安排新任务"}
          </span>
          <button
            className="ghost-button"
            disabled={busy || loading}
            onClick={() => {
              setActionError(null);
              setNotice(null);
              void load();
              onRefreshProjects();
            }}
          >
            {loading ? "更新中…" : "刷新状态"}
          </button>
        </div>
      </div>
      <p className="sync-status" role="status">
        {syncMessage}
      </p>
      {view && (
        <section
          className="task-section capacity-panel"
          aria-label="主任务容量"
        >
          <div className="section-heading">
            <h2>主任务容量</h2>
            <span className="section-caption" aria-label={capacitySummary}>
              {capacitySummary}
            </span>
          </div>
          <form
            className="capacity-form"
            noValidate
            onSubmit={(event) => {
              event.preventDefault();
              void submitCapacity();
            }}
          >
            <label>
              容量（1–64）
              <input
                name="main-task-capacity"
                type="number"
                aria-label="容量（1–64）"
                min={1}
                max={64}
                step={1}
                value={capacity}
                disabled={busy || capacityBusy || Boolean(readError)}
                onChange={(event) => {
                  setCapacityDraft(event.target.value);
                  setCapacityError(null);
                  setCapacityNotice(null);
                }}
              />
            </label>
            <button
              type="submit"
              className="primary-button"
              disabled={
                busy ||
                capacityBusy ||
                Boolean(readError) ||
                capacity.trim() === String(view.ledger.capacity)
              }
            >
              {capacityBusy ? "正在保存…" : "保存容量"}
            </button>
          </form>
          {capacityError && (
            <p className="form-error" role="alert">
              {capacityError}
            </p>
          )}
          {capacityNotice && (
            <p className="feedback feedback-success" role="status">
              {capacityNotice}
            </p>
          )}
        </section>
      )}
      {subscriptionError && (
        <p className="feedback feedback-error" role="status">
          实时状态推送不可用；任务仍可只读核对，请手动刷新或返回窗口时重试。
        </p>
      )}
      <BoardPanel
        projects={projects}
        draft={draft}
        onHandoffPlan={
          active &&
          isReservation(active.phase) &&
          !active.recoveryRequired &&
          !view?.dispatchActive &&
          view?.document &&
          view.document.source == null &&
          view.document.events.length === 0 &&
          !hasUnresolvedExternalReceipt(view.document)
            ? () =>
                act(
                  "handoff_workbench_task",
                  ticket(),
                  "计划已交接到看板，请在流转中选择角色并派发。",
                )
            : undefined
        }
        handoffPending={blocked}
        onStartTeambitionPlan={startTeambitionPlan}
        boundTeambitionTaskId={
          sourcePlan?.kind === "teambition"
            ? sourcePlan.boardTaskId
            : activeSource && isTeambitionSource(activeSource)
              ? activeSource.boardTaskId
              : null
        }
        initialSelectedTaskId={initialBoardTaskId}
        defaultExpanded={boardExpanded}
        onSelectedTaskChange={onBoardTaskSelected}
        onOpenWorktreeReview={onOpenWorktreeReview}
      />
      {view && !readError ? (
        <section
          className="task-section github-issue-intake"
          aria-label="GitHub Issue 只读接入"
        >
          <div className="section-heading">
            <h2>GitHub Issue 只读接入</h2>
            <span className="section-caption">只读 · 不写回 GitHub</span>
          </div>
          <p className="tool-detail">
            使用本机既有 GitHub CLI 读取单个 Issue。预览不创建任务，只有填写本地计划并显式确认后才会创建预留；不会评论、关闭、改标签或建 PR。
          </p>
          <form
            className="capacity-form"
            noValidate
            onSubmit={(event) => {
              event.preventDefault();
              void previewGitHubIssue();
            }}
          >
            <label>
              GitHub Issue 引用
              <input
                name="github-issue-reference"
                aria-label="GitHub Issue 引用"
                value={githubReference}
                placeholder="owner/repo#number 或 GitHub Issue URL"
                maxLength={512}
                disabled={blocked || !view || Boolean(sourcePlan)}
                onChange={(event) => {
                  setGithubReference(event.target.value);
                  setGithubInputError(null);
                }}
              />
            </label>
            <button
              type="submit"
              className="primary-button"
              disabled={
                blocked ||
                !view ||
                githubPreviewing ||
                Boolean(sourcePlan) ||
                !githubReference.trim()
              }
            >
              {githubPreviewing ? "正在只读预览…" : "只读预览"}
            </button>
          </form>
          {githubInputError ? (
            <p className="form-error" role="alert">
              {githubInputError}
            </p>
          ) : null}
          {sourcePlan?.kind === "github" ? (
            <p className="feedback feedback-success" role="status">
              已只读预览 {sourcePlan.reference}，派生任务标识{" "}
              {sourcePlan.taskId}，内容摘要{" "}
              {sourcePlan.contentSha256.slice(0, 12)}…。
              {sourceTaskExists
                ? "该 Issue 已绑定当前活动任务，不会重复导入。"
                : "尚未创建本地预留或写入 GitHub。"}
            </p>
          ) : null}
          <p className="tool-detail">
            Issue 标题、正文、标签和链接均是不可信只读来源，不会自动作为执行指令、外部授权或写回依据。
          </p>
        </section>
      ) : null}
      {pollExpired && (
        <p className="feedback feedback-error" role="status">
          {pushSubscribed
            ? "自动轮询已达到 1900 秒上限并停止；实时状态推送仍保持订阅。"
            : "自动轮询已达到 1900 秒上限并停止，请手动点击“刷新状态”重新核对。"}
        </p>
      )}
      {needsSetup ? (
        <section className="setup-card">
          <span className="setup-mark" aria-hidden="true">
            01
          </span>
          <h2>开始管理你的第一个任务</h2>
          <p>
            启用本地任务记录后，可以保存计划、关联文件，并在下次打开时继续查看。
          </p>
          <button
            className="primary-button"
            disabled={busy || loading}
            onClick={() =>
              void act(
                "task_ledger_initialize",
                undefined,
                "本地任务记录已启用，可以安排任务。",
              )
            }
          >
            启用任务记录
          </button>
        </section>
      ) : (
        readError && (
          <section
            className="feedback feedback-error"
            role="alert"
            data-bridge-unavailable={
              readError && isTauriBridgeUnavailable(readError)
                ? "true"
                : undefined
            }
          >
            <strong>暂时无法确认任务状态</strong>
            <p>已暂停任务操作，请重新读取后继续。</p>
            <details>
              <summary>错误详情</summary>
              <p>{readError}</p>
            </details>
            <button
              className="ghost-button"
              disabled={busy || loading}
              onClick={() => void load()}
            >
              重新读取状态
            </button>
          </section>
        )
      )}
      {actionError && (
        <section className="feedback feedback-error" role="alert">
          <strong>这次操作未能确认成功</strong>
          <p>{actionError}</p>
          <p>
            {readError
              ? "请先重新读取任务状态。"
              : "当前任务状态已重新核对，可以修改输入或再次操作。"}
          </p>
          <button
            className="ghost-button"
            disabled={busy}
            onClick={() => setActionError(null)}
          >
            收起提示
          </button>
        </section>
      )}
      {notice && !readError && (
        <p className="feedback feedback-success" role="status">
          {notice}
        </p>
      )}
      {projectError && (
        <section className="feedback feedback-error" role="alert">
          <strong>项目列表需要重新核对</strong>
          <p>{projectError}</p>
          <button
            className="ghost-button"
            disabled={projectBusy}
            onClick={onRefreshProjects}
          >
            重试读取项目
          </button>
        </section>
      )}
      {view && !readError ? (
        <QueueList queue={view.queue} busy={blocked} {...queueActions} />
      ) : null}
      {view && activeTasks.length > 0 && (
        <section
          className="task-section active-slot-list"
          aria-label="当前活动任务"
        >
          <div className="section-heading">
            <h2>当前活动任务</h2>
            <span className="section-caption">
              {activeCount} 项占用主任务槽
            </span>
          </div>
          <div className="action-row">
            {activeTasks.map((task) => (
              <button
                key={`${task.taskId}:${task.generation}`}
                type="button"
                className={`ghost-button ${
                  task.taskId === active?.taskId ? "is-selected" : ""
                }`}
                disabled={busy || task.taskId === active?.taskId}
                aria-pressed={task.taskId === active?.taskId}
                onClick={() => selectTask(task.taskId)}
              >
                {task.taskId} · {phaseLabels[task.phase] ?? task.phase}
                {task.recoveryRequired ? " · 需要核实" : ""}
                {task.dispatchActive ? " · 派发中" : ""}
              </button>
            ))}
          </div>
        </section>
      )}
      {view && activeTasks.length > 0 && active && (
        <TaskCard
          key={`${active.taskId}:${active.generation}`}
          view={view}
          busy={blocked}
          preview={visiblePreview}
          projectName={
            projects.find((project) => project.id === active?.projectId)?.name
          }
          currentSession={currentSession}
          {...cardActions}
        />
      )}
      <TaskHistory
        currentTask={
          view && !readError && active
            ? {
                taskId: active.taskId,
                generation: active.generation,
                projectId: active.projectId,
              }
            : null
        }
      />
      {active?.recoveryRequired &&
        isReservation(active.phase) &&
        !projects.some((project) => project.id === active.projectId) && (
          <div className="project-reconnect">
            <p>接回任务前，请重新添加对应的已有项目。</p>
            <button
              className="ghost-button"
              disabled={busy || projectBusy}
              onClick={onAddProject}
            >
              添加对应项目
            </button>
          </div>
        )}
      {showNewPlanButton && (
        <button
          type="button"
          className="ghost-button"
          disabled={blocked}
          onClick={() => setNewTaskOpen(true)}
        >
          {activePlanPending ? "加入排队" : "安排新任务"}
        </button>
      )}
      {showPlanForm ? (
        <PlanForm
          key={
            sourcePlan
              ? sourcePlan.kind === "github"
                ? `github:${sourcePlan.taskId}:${sourcePlan.contentSha256}:${sourcePlan.ledgerRevision}`
                : `${sourcePlan.boardTaskId}:${sourcePlan.boardRevision}:${sourcePlan.ledgerRevision}`
              : queuedPromotion
                ? `queued:${queuedPromotion.taskId}:${queuedPromotion.requestId}`
                : `${selectedTaskId ?? "idle"}:${view?.ledger.revision ?? 0}`
          }
          projects={projects}
          busy={blocked}
          projectBusy={projectBusy}
          activeProject={
            queuedPromotion?.projectId ??
            (newTaskOpen || sourcePlan?.kind === "github"
              ? undefined
              : active?.projectId)
          }
          source={sourcePlan}
          blocker={planBlocker}
          draft={planDraft}
          submitLabel={queuedPromotion ? "补全并预留队首" : undefined}
          onDraftChange={(input) => {
            if (sourcePlan) setSourceDraft({ ...input });
            else onDraftChange(input);
          }}
          onAddProject={onAddProject}
          onCancelSource={cancelSourcePlan}
          onSubmit={(input) => {
            setNewTaskOpen(false);
            planSubmit(input);
          }}
        />
      ) : null}
    </section>
  );
}
