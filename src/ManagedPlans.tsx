import {
  useEffect,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
} from "react";
import ManagedPlanEditor from "./ManagedPlanEditor";
import ManagedRunRecovery, { type RecoveryStatus } from "./ManagedRunRecovery";
import {
  acceptPlanDelivery,
  cancelPlanRun,
  cancelManagedClaim,
  claimPlan,
  confirmPlan,
  createDraft,
  finishManagedAttempt,
  listPlans,
  planError,
  previewPlanFile,
  readManagedAttempt,
  readManagedAttemptHistory,
  readManagedClaim,
  readPlan,
  readPlanRun,
  readPlanRunHistory,
  recoverManagedClaim,
  inspectPlanRecovery,
  recoverPlanRun,
  savePlan,
  runPlan,
  type PlanRun,
  type ManagedAttempt,
  type PlanDraft,
  type ManagedClaim,
  type PlanList,
  type PlanView,
} from "./managedPlan";
import { displayPath } from "./projects/displayPath";
import type { Project } from "./projects/types";
import "./ManagedPlans.css";

const statuses: Record<PlanView["state"], string> = {
  saved: "待批准",
  approved: "方案已批准",
  approvalStale: "方案批准已失效",
  superseded: "历史版本",
};

function PlanDetails({ view, run }: { view: PlanView; run?: PlanRun | null }) {
  const { goal, scope, criteria, items, acceptance } = view.spec.input;
  const claimCheck = view.state === "approved" ? view.claimCheck : undefined;
  const confirmed = view.events.find(
    (event) =>
      event.kind === "planApproved" &&
      event.change?.type === "approval" &&
      event.change.receipt.plan.revision === view.planRevision,
  );
  return (
    <>
      <div className="managed-plan-status" role="status" aria-label="方案状态">
        <strong>{statuses[view.state]}</strong>
        <span>
          {run?.status === "passed"
            ? "脚本验收已通过"
            : run?.status === "failed"
              ? "脚本验收未通过"
              : run?.status === "blocked"
                ? "脚本验收待核实"
                : "脚本验收尚未执行"}
        </span>
        {view.approval && confirmed && (
          <span>
            本机确认于{" "}
            <time dateTime={confirmed.at}>
              {new Date(confirmed.at).toLocaleString("zh-CN")}
            </time>
          </span>
        )}
      </div>
      {view.approval?.baseCommit && (
        <p className="task-path">已批准的代码基线 {view.approval.baseCommit}</p>
      )}
      {claimCheck && (
        <div className="task-summary" role="status" aria-label="领取前核对">
          {claimCheck.status === "available" && (
            <>
              <p>核对时本机执行位置空闲。</p>
              <p>
                无前置依赖的工作项：
                {claimCheck.binding.initialItemIds.join("、")}
              </p>
            </>
          )}
          {claimCheck.status === "occupied" && <p>已有主任务占用执行位置。</p>}
          {claimCheck.status === "unavailable" && (
            <p>暂时无法核对执行位置。{claimCheck.reason}</p>
          )}
        </div>
      )}
      {!view.contractFilesCurrent &&
        (view.state === "superseded" ? (
          <p>项目中的验收文件已与此历史版本的记录不同。</p>
        ) : (
          <p role="alert" className="inline-error">
            验收文件与当前方案记录不同。请核对文件，或在编辑中重新读取文件摘要并保存修订。
          </p>
        ))}
      <section className="managed-plan-section" aria-label="目标与范围">
        <h2>目标</h2>
        <p className="task-summary">{goal}</p>
        <h2>范围</h2>
        <p className="task-summary">{scope}</p>
      </section>
      <section className="managed-plan-section">
        <h2>验收条件</h2>
        <ul>
          {Object.entries(criteria).map(([id, description]) => (
            <li key={id}>
              <code>{id}</code> {description}
            </li>
          ))}
        </ul>
      </section>
      <section className="managed-plan-section">
        <h2>任务分工</h2>
        {items.map((item) => (
          <div key={item.id} className="managed-plan-facts">
            <h3>
              {item.id} · {item.role}
            </h3>
            <p className="task-summary">{item.goal}</p>
            <dl className="task-facts">
              {item.dependsOn.length > 0 && (
                <>
                  <dt>依赖</dt>
                  <dd>{item.dependsOn.join("、")}</dd>
                </>
              )}
              <dt>允许写入</dt>
              <dd>{item.writePaths.join("、") || "只读"}</dd>
              <dt>产物</dt>
              <dd>{item.outputs.join("、")}</dd>
              <dt>验收条件</dt>
              <dd>{item.criterionIds.join("、")}</dd>
            </dl>
          </div>
        ))}
      </section>
      <section className="managed-plan-section">
        <h2>验收契约 · 版本 {acceptance.revision}</h2>
        {acceptance.checks.map((check) => (
          <div key={check.id} className="managed-plan-facts">
            <h3>
              {check.id} · {check.timeoutSeconds} 秒
            </h3>
            <p className="task-summary">{check.assertion}</p>
            <p>覆盖条件 {check.criterionIds.join("、")}</p>
            <dl className="task-facts">
              {[
                { label: "脚本", files: [check.script] },
                { label: "依赖文件", files: check.dependencies },
                { label: "基准文件", files: check.fixtures },
              ]
                .filter(({ files }) => files.length > 0)
                .map(({ label, files }) => (
                  <div key={label} className="managed-plan-file-row">
                    <dt>{label}</dt>
                    <dd>
                      {files.map((file) => (
                        <div key={file.path}>
                          <code>{file.path}</code>
                          <small className="task-path">{file.sha256}</small>
                        </div>
                      ))}
                    </dd>
                  </div>
                ))}
            </dl>
          </div>
        ))}
      </section>
    </>
  );
}

function ProjectPlans({
  project,
  projects,
  onProject,
  onBack,
  claim,
  attempt,
  pipeline,
  claimPanel,
  claimChange,
  onClaim,
  onStartAttempt,
  onRetry,
}: {
  project: Project;
  projects: Project[];
  onProject: (id: string) => void;
  onBack: () => void;
  claim: ManagedClaim | null;
  attempt: ManagedAttempt | null;
  pipeline: PlanRun | null;
  claimPanel: ReactNode;
  claimChange: number;
  onClaim: (projectId: string, view: PlanView) => Promise<void>;
  onStartAttempt: (ticket: ManagedClaim["ticket"]) => Promise<void>;
  onRetry: (ticket: ManagedClaim["ticket"], itemId: string) => Promise<void>;
}) {
  const [reloadList, setReloadList] = useState(0);
  const [catalog, setCatalog] = useState<PlanList | null>(null);
  const [catalogError, setCatalogError] = useState("");
  const [view, setView] = useState<PlanView | null>(null);
  const [pastAttempt, setPastAttempt] = useState<ManagedAttempt | null>(null);
  const [pastPipeline, setPastPipeline] = useState<PlanRun | null>(null);
  const [preview, setPreview] = useState<{
    path: string;
    content: string;
  } | null>(null);
  const [draft, setDraft] = useState<PlanDraft | null>(null);
  const [rereadFiles, setRereadFiles] = useState(false);
  const [error, setError] = useState("");
  const [feedback, setFeedback] = useState("");
  const [needsReload, setNeedsReload] = useState(false);
  const [busy, setBusy] = useState(false);
  const inFlight = useRef(false);
  const region = useRef<HTMLElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const lastClaimChange = useRef(claimChange);
  const projectId = project.id;
  const requestId = view?.spec.input.requestId;
  const isEditing = !!draft;
  const matchingClaim =
    claim &&
    claim.projectId === projectId &&
    claim.ticket.taskId === view?.spec.taskId
      ? claim
      : null;
  const visibleAttempt = matchingClaim ? attempt : pastAttempt;
  const selectedPipeline =
    pipeline?.taskId === view?.spec.taskId &&
    pipeline?.planRevision === view?.planRevision
      ? pipeline
      : pastPipeline;
  const currentPipeline =
    selectedPipeline?.taskId === view?.spec.taskId &&
    selectedPipeline?.planRevision === view?.planRevision
      ? selectedPipeline
      : null;
  const currentAttempt =
    visibleAttempt?.identity.taskId === view?.spec.taskId &&
    visibleAttempt?.identity.planRevision === view?.planRevision
      ? visibleAttempt
      : null;
  useEffect(() => {
    if (region.current) region.current.scrollTop = 0;
    heading.current?.focus({ preventScroll: true });
  }, [requestId, isEditing]);
  useEffect(() => {
    let obsolete = false;
    void listPlans(projectId).then(
      (value) => {
        if (!obsolete) setCatalog(value);
      },
      (reason: unknown) => {
        if (!obsolete) setCatalogError(planError(reason));
      },
    );
    return () => {
      obsolete = true;
    };
  }, [projectId, reloadList]);

  async function run(action: () => Promise<void>, blockOnError = false) {
    if (inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setError("");
    setFeedback("");
    try {
      await action();
    } catch (reason) {
      setError(planError(reason));
      if (blockOnError) setNeedsReload(true);
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }

  function refreshCatalog() {
    setCatalogError("");
    setCatalog(null);
    setReloadList((count) => count + 1);
  }

  function open(request: string, revision?: number) {
    void run(async () => {
      const loaded = await readPlan(projectId, request, revision);
      if (
        loaded.spec.projectId !== projectId ||
        loaded.spec.input.requestId !== request ||
        (revision !== undefined && loaded.planRevision !== revision)
      )
        throw new Error("任务或版本身份不一致，请重新读取。");
      setView(loaded);
      setPreview(null);
      setNeedsReload(false);
    }, true);
  }

  useEffect(() => {
    if (lastClaimChange.current !== claimChange && !inFlight.current) {
      lastClaimChange.current = claimChange;
      if (view && !draft) open(view.spec.input.requestId);
    }
  });

  function edit(input = view?.spec.input) {
    setError("");
    setFeedback("");
    setRereadFiles(false);
    setDraft(createDraft(input));
  }

  function onSave(event: FormEvent) {
    event.preventDefault();
    if (
      !draft ||
      (view && (needsReload || view.planRevision !== view.latestRevision))
    )
      return;
    void run(async () => {
      const saved = await savePlan(projectId, draft, view, rereadFiles);
      if (
        saved.spec.projectId !== projectId ||
        saved.spec.input.requestId !== draft.requestId
      )
        throw new Error("保存回执的任务身份不一致，请返回列表核对。");
      setView(saved);
      setDraft(null);
      setNeedsReload(false);
      setFeedback("任务方案已保存");
    });
  }

  function approve(plan: PlanView) {
    if (
      needsReload ||
      plan.state !== "saved" ||
      plan.planRevision !== plan.latestRevision ||
      !plan.contractFilesCurrent
    )
      return;
    void run(async () => {
      const approved = await confirmPlan(projectId, plan);
      if (approved === null) {
        setFeedback("已取消方案确认");
        return;
      }
      if (
        approved.spec.projectId !== projectId ||
        approved.spec.taskId !== plan.spec.taskId ||
        approved.spec.input.requestId !== plan.spec.input.requestId ||
        approved.planRevision !== plan.planRevision ||
        approved.spec.planDigest !== plan.spec.planDigest
      )
        throw new Error("批准回执的版本已变化，请重新读取。");
      setView(approved);
    }, true);
  }

  function claimCurrent(plan: PlanView) {
    if (needsReload || claim || plan.claimCheck?.status !== "available") return;
    void run(async () => {
      await onClaim(projectId, plan);
      const refreshed = await readPlan(projectId, plan.spec.input.requestId);
      if (
        refreshed.spec.taskId !== plan.spec.taskId ||
        refreshed.spec.projectId !== projectId
      )
        throw new Error("领取后读取的任务身份不一致，请重新读取。");
      setView(refreshed);
    }, true);
  }

  function openExecutionHistory(requestId: string, revision: number) {
    void run(async () => {
      const prior = await readPlanRunHistory(projectId, requestId, revision);
      setPastPipeline(prior);
      if (prior) return;
      const history = await readManagedAttemptHistory(
        projectId,
        requestId,
        revision,
      );
      setPastAttempt(history);
      if (!history) setFeedback("此任务还没有运行记录");
    });
  }

  function closeDetail() {
    setView(null);
    setPastAttempt(null);
    setPastPipeline(null);
    setPreview(null);
    setDraft(null);
    setError("");
    setFeedback("");
    setNeedsReload(false);
    refreshCatalog();
  }

  return (
    <section ref={region} className="managed-plans" aria-label="任务方案">
      <div className="managed-plans-content">
        <header className="managed-plans-header">
          <div>
            <button
              type="button"
              className="ghost-button"
              disabled={busy || !!draft}
              onClick={view ? closeDetail : onBack}
            >
              {view ? "返回方案列表" : "返回工作"}
            </button>
            <h1 ref={heading} tabIndex={-1}>
              {draft
                ? view
                  ? "编辑任务方案"
                  : "新建任务方案"
                : (view?.spec.input.title ?? "任务方案")}
            </h1>
            {(view || draft) && (
              <p className="task-path">{displayPath(project.path)}</p>
            )}
          </div>
          {!view && !draft && (
            <button
              type="button"
              className="primary-button"
              disabled={busy}
              onClick={() => edit()}
            >
              新建任务方案
            </button>
          )}
        </header>
        {claimPanel}
        {draft ? (
          <ManagedPlanEditor
            draft={draft}
            onChange={setDraft}
            editing={!!view}
            rereadFiles={rereadFiles}
            onRereadFiles={setRereadFiles}
            error={error}
            disabled={!!view && needsReload}
            busy={busy}
            onSubmit={onSave}
            onCancel={() => {
              setDraft(null);
              setError("");
            }}
          />
        ) : view ? (
          <article aria-label="任务方案详情">
            <div className="managed-plan-controls">
              <label>
                <span>方案版本</span>
                <select
                  value={view.planRevision}
                  disabled={busy}
                  onChange={(event) =>
                    open(
                      view.spec.input.requestId,
                      Number(event.currentTarget.value),
                    )
                  }
                >
                  {Array.from(
                    { length: view.latestRevision },
                    (_, index) => view.latestRevision - index,
                  ).map((number) => (
                    <option value={number} key={number}>
                      版本 {number}
                      {number === view.latestRevision ? "（当前）" : ""}
                    </option>
                  ))}
                </select>
              </label>
              <div className="action-row">
                <button
                  type="button"
                  className="ghost-button"
                  disabled={busy}
                  onClick={() => open(view.spec.input.requestId)}
                >
                  重新读取当前方案
                </button>
                {!matchingClaim && view.approval && (
                  <button
                    type="button"
                    className="ghost-button"
                    disabled={busy}
                    onClick={() =>
                      openExecutionHistory(
                        view.spec.input.requestId,
                        view.planRevision,
                      )
                    }
                  >
                    读取最近运行记录
                  </button>
                )}
                {view.planRevision === view.latestRevision && (
                  <>
                    <button
                      type="button"
                      className="ghost-button"
                      disabled={
                        busy ||
                        needsReload ||
                        claim?.ticket.taskId === view.spec.taskId
                      }
                      onClick={() => edit()}
                    >
                      编辑方案
                    </button>
                    {view.state === "saved" && (
                      <button
                        type="button"
                        className="primary-button"
                        disabled={
                          busy || needsReload || !view.contractFilesCurrent
                        }
                        onClick={() => approve(view)}
                      >
                        确认方案
                      </button>
                    )}
                    {view.claimCheck?.status === "available" && !claim && (
                      <button
                        type="button"
                        className="primary-button"
                        disabled={busy || needsReload}
                        onClick={() => claimCurrent(view)}
                      >
                        领取任务
                      </button>
                    )}
                    {matchingClaim?.reserved &&
                      !matchingClaim.recoveryRequired &&
                      matchingClaim.planRevision === view.planRevision &&
                      view.state === "approved" && (
                        <button
                          type="button"
                          className="primary-button"
                          disabled={busy || needsReload}
                          onClick={() =>
                            void run(
                              () => onStartAttempt(matchingClaim.ticket),
                              true,
                            )
                          }
                        >
                          运行任务
                        </button>
                      )}
                  </>
                )}
              </div>
            </div>
            {error && (
              <p className="inline-error" role="alert">
                {error}
              </p>
            )}
            {feedback && <p role="status">{feedback}</p>}
            <PlanDetails view={view} run={currentPipeline} />
            {currentPipeline && (
              <section
                className="managed-plan-section"
                aria-label="任务运行结果"
              >
                <h2>任务运行 · 第 {currentPipeline.round} 轮</h2>
                {currentPipeline.diagnostic && (
                  <p role="alert">{currentPipeline.diagnostic}</p>
                )}
                {currentPipeline.candidateDigest && (
                  <div className="action-row">
                    {Array.from(
                      new Set(
                        view.spec.input.items.flatMap((item) => [
                          ...item.writePaths,
                          ...item.outputs,
                        ]),
                      ),
                    ).map((path) => (
                      <button
                        key={path}
                        type="button"
                        className="ghost-button"
                        disabled={busy}
                        onClick={() =>
                          void run(async () =>
                            setPreview({
                              path,
                              content: await previewPlanFile(
                                projectId,
                                view.spec.input.requestId,
                                currentPipeline,
                                path,
                              ),
                            }),
                          )
                        }
                      >
                        查看 {path}
                      </button>
                    ))}
                  </div>
                )}
                {preview && (
                  <details open>
                    <summary>{preview.path}</summary>
                    <pre className="task-summary">{preview.content}</pre>
                  </details>
                )}
                <ul>
                  {currentPipeline.attempts.map((item) => (
                    <li key={item.identity.dispatchId}>
                      {item.identity.itemId} ·{" "}
                      {item.outcome?.status === "reported"
                        ? "已收到产物"
                        : "待核实"}
                      {item.process && ` · 进程 ${item.process.pid}`}
                    </li>
                  ))}
                </ul>
                {currentPipeline.acceptance?.checks
                  .flatMap((check) => check.assertions)
                  .map((assertion) => (
                    <p key={assertion.criterionId}>
                      {assertion.criterionId} ·{" "}
                      {assertion.status === "passed" ? "通过" : "未通过"}
                      {assertion.status !== "passed" &&
                        ` · 实际 ${JSON.stringify(assertion.observed)}，要求 ${JSON.stringify(assertion.expected)}`}
                    </p>
                  ))}
                {currentPipeline.status === "failed" &&
                  currentPipeline.round < 3 &&
                  matchingClaim && (
                    <div className="action-row">
                      {view.spec.input.items
                        .filter((item) =>
                          currentPipeline.acceptance?.checks.some((check) =>
                            check.assertions.some(
                              (assertion) =>
                                assertion.status === "failed" &&
                                item.criterionIds.includes(
                                  assertion.criterionId,
                                ),
                            ),
                          ),
                        )
                        .map((item) => (
                          <button
                            key={item.id}
                            type="button"
                            className="ghost-button"
                            disabled={busy}
                            onClick={() =>
                              void run(
                                () => onRetry(matchingClaim.ticket, item.id),
                                true,
                              )
                            }
                          >
                            重做 {item.id} 及其下游
                          </button>
                        ))}
                    </div>
                  )}
              </section>
            )}
            {currentAttempt && (
              <section
                className="managed-plan-section"
                aria-label="工作项运行记录"
              >
                <h2>工作项运行记录</h2>
                <p>
                  {currentAttempt.identity.itemId} ·{" "}
                  {currentAttempt.outcome?.status === "reported"
                    ? "已收到产物"
                    : currentAttempt.outcome?.status === "failed"
                      ? "执行未通过"
                      : "等待核实运行结果"}
                </p>
                {currentAttempt.process && (
                  <p>进程编号 {currentAttempt.process.pid}</p>
                )}
                {currentAttempt.outcome?.exitCode !== null &&
                  currentAttempt.outcome?.exitCode !== undefined && (
                    <p>退出码 {currentAttempt.outcome.exitCode}</p>
                  )}
                {currentAttempt.outcome?.diagnostic && (
                  <p role="status">{currentAttempt.outcome.diagnostic}</p>
                )}
                {currentAttempt.outcome?.patch && (
                  <p className="task-path">
                    工作区提交 {currentAttempt.outcome.patch.after}
                  </p>
                )}
                {!!currentAttempt.outcome?.artifacts.length && (
                  <ul>
                    {currentAttempt.outcome.artifacts.map((file) => (
                      <li key={file.path}>
                        {file.path} · {file.bytes} 字节
                      </li>
                    ))}
                  </ul>
                )}
              </section>
            )}
          </article>
        ) : (
          <>
            <div className="managed-plan-controls">
              <label>
                <span>项目</span>
                <select
                  disabled={busy}
                  value={projectId}
                  onChange={(event) => onProject(event.currentTarget.value)}
                >
                  {projects.map((item) => (
                    <option value={item.id} key={item.id}>
                      {item.name}
                    </option>
                  ))}
                </select>
              </label>
              <span className="task-path">{displayPath(project.path)}</span>
              <button
                type="button"
                className="ghost-button"
                disabled={busy}
                onClick={refreshCatalog}
              >
                刷新方案列表
              </button>
            </div>
            {catalogError && (
              <p className="inline-error" role="alert">
                {catalogError}
              </p>
            )}
            {error && (
              <p className="inline-error" role="alert">
                {error}
              </p>
            )}
            {!catalog && !catalogError && <p role="status">正在读取方案…</p>}
            {!!catalog?.unavailable && (
              <p role="status">
                有 {catalog.unavailable} 条本机方案记录暂时无法读取。
              </p>
            )}
            {catalog?.entries.length === 0 && <p>此项目还没有任务方案。</p>}
            {!!catalog?.entries.length && (
              <ul className="managed-plan-list" aria-label="项目方案列表">
                {catalog.entries.map((entry) => (
                  <li key={entry.requestId}>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => open(entry.requestId)}
                    >
                      {entry.title}
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </>
        )}
      </div>
    </section>
  );
}

export default function ManagedPlans({
  projects,
  preferredProjectId,
  onBack,
  onAddProject,
  loading,
}: {
  projects: Project[];
  preferredProjectId?: string | null;
  onBack: () => void;
  onAddProject: () => void;
  loading: boolean;
}) {
  const [projectId, setProjectId] = useState(preferredProjectId);
  const [claim, setClaim] = useState<ManagedClaim | null>(null);
  const [attempt, setAttempt] = useState<ManagedAttempt | null>(null);
  const [pipeline, setPipeline] = useState<PlanRun | null>(null);
  const [delivered, setDelivered] = useState(false);
  const [runActive, setRunActive] = useState(false);
  const [recovery, setRecovery] = useState<RecoveryStatus | null>(null);
  const [recoveryError, setRecoveryError] = useState("");
  const [inspecting, setInspecting] = useState(false);
  const [attemptError, setAttemptError] = useState("");
  const [claimError, setClaimError] = useState("");
  const [claimBusy, setClaimBusy] = useState(false);
  const [claimChange, setClaimChange] = useState(0);
  const claimRead = useRef(0);
  const changing = useRef(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    const id = ++claimRead.current;
    void readManagedClaim().then(
      (value) => {
        if (id === claimRead.current) setClaim(value);
      },
      (error: unknown) => {
        if (id === claimRead.current) setClaimError(planError(error));
      },
    );
    return () => {
      mounted.current = false;
      claimRead.current++;
    };
  }, []);

  useEffect(() => {
    if (!claim || claim.reserved) return;
    let current = true;
    void readPlanRun()
      .then(async (result) => {
        if (current) setPipeline(result);
        return result ? null : readManagedAttempt(claim.ticket);
      })
      .then(
        (value) => {
          if (current) setAttempt(value);
        },
        (error: unknown) => {
          if (current) setAttemptError(planError(error));
        },
      );
    return () => {
      current = false;
    };
  }, [claim, claimChange]);

  async function changeClaim(
    action: () => Promise<ManagedClaim | null>,
    fromDetail = false,
  ) {
    if (changing.current) throw new Error("正在核对本次领取，请稍等。");
    changing.current = true;
    claimRead.current++;
    setClaimBusy(true);
    setClaimError("");
    setRecovery(null);
    setRecoveryError("");
    try {
      const updated = await action();
      if (mounted.current) {
        setClaim(updated);
        if (!updated || updated.reserved) {
          setAttempt(null);
          setAttemptError("");
        }
        if (!fromDetail) setClaimChange((change) => change + 1);
      }
    } catch (error) {
      if (mounted.current) {
        setClaimError(planError(error));
        try {
          const current = await readManagedClaim();
          if (mounted.current) setClaim(current);
        } catch {
          // Preserve the most recently verified claim when the readback fails.
        }
      }
      throw error;
    } finally {
      changing.current = false;
      if (mounted.current) setClaimBusy(false);
    }
  }

  async function inspectRecovery(ticket: ManagedClaim["ticket"]) {
    if (changing.current) return;
    changing.current = true;
    const read = ++claimRead.current;
    setInspecting(true);
    setRecoveryError("");
    try {
      const observed = await inspectPlanRecovery(ticket);
      if (mounted.current && read === claimRead.current) setRecovery(observed);
    } catch (reason) {
      if (mounted.current && read === claimRead.current)
        setRecoveryError(planError(reason));
    } finally {
      changing.current = false;
      if (mounted.current) setInspecting(false);
    }
  }

  async function runClaim(ticket: ManagedClaim["ticket"]) {
    setRunActive(true);
    try {
      await changeClaim(async () => {
        setAttemptError("");
        setDelivered(false);
        const done = await runPlan(ticket);
        if (mounted.current) setPipeline(done);
        return readManagedClaim();
      }, true);
    } finally {
      if (mounted.current) setRunActive(false);
    }
  }

  async function retryClaim(ticket: ManagedClaim["ticket"], item: string) {
    setRunActive(true);
    try {
      await changeClaim(async () => {
        const done = await runPlan(ticket, item);
        if (mounted.current) setPipeline(done);
        return readManagedClaim();
      }, true);
    } finally {
      if (mounted.current) setRunActive(false);
    }
  }

  const claimPanel = (claim || claimError || attemptError || delivered) && (
    <section className="task-notice" aria-label="本机领取记录">
      {runActive && <p role="status">正在执行工作项并收集脚本验收结果…</p>}
      {delivered && <p role="status">已接收本次交付</p>}
      {claim && (
        <>
          <p role="status">
            {claim.recoveryRequired
              ? "上次领取待核实"
              : claim.reserved
                ? "任务方案已领取"
                : "任务已进入运行流程"}
            {" · 版本 "}
            {claim.planRevision}
          </p>
          {claim.reserved && (
            <div className="action-row">
              {claim.recoveryRequired && (
                <button
                  type="button"
                  className="ghost-button"
                  disabled={claimBusy}
                  onClick={() =>
                    void changeClaim(() =>
                      recoverManagedClaim(claim.ticket),
                    ).catch(() => {})
                  }
                >
                  接回领取
                </button>
              )}
              <button
                type="button"
                className="ghost-button"
                disabled={claimBusy}
                onClick={() =>
                  void changeClaim(() =>
                    cancelManagedClaim(claim.ticket),
                  ).catch(() => {})
                }
              >
                取消领取
              </button>
            </div>
          )}
          {!claim.reserved && attempt?.outcome?.exitCode != null && (
            <button
              type="button"
              className="ghost-button"
              disabled={claimBusy}
              onClick={() =>
                void changeClaim(() =>
                  finishManagedAttempt(claim.ticket),
                ).catch(() => {})
              }
            >
              结束试运行并释放位置
            </button>
          )}
          {!claim.reserved && (
            <button
              type="button"
              className="ghost-button"
              disabled={claimBusy}
              onClick={() => void changeClaim(readManagedClaim).catch(() => {})}
            >
              重新读取运行状态
            </button>
          )}
          {!claim.reserved && claim.recoveryRequired && (
            <ManagedRunRecovery
              status={recovery}
              busy={claimBusy || inspecting}
              error={recoveryError}
              onInspect={() => void inspectRecovery(claim.ticket)}
              onRecover={() =>
                void changeClaim(() => recoverPlanRun(claim.ticket)).catch(
                  () => {},
                )
              }
            />
          )}
          {pipeline?.taskId === claim.ticket.taskId &&
            pipeline.generation === claim.ticket.generation &&
            pipeline.status !== "running" && (
              <div className="action-row">
                {pipeline.status === "passed" && (
                  <button
                    type="button"
                    className="primary-button"
                    disabled={claimBusy}
                    onClick={() =>
                      void changeClaim(async () => {
                        if (await acceptPlanDelivery(claim.ticket)) {
                          setDelivered(true);
                          return null;
                        }
                        return readManagedClaim();
                      }).catch(() => {})
                    }
                  >
                    接收交付
                  </button>
                )}
                <button
                  type="button"
                  className="ghost-button"
                  disabled={claimBusy}
                  onClick={() =>
                    void changeClaim(() => cancelPlanRun(claim.ticket)).catch(
                      () => {},
                    )
                  }
                >
                  结束本次运行
                </button>
              </div>
            )}
        </>
      )}
      {claimError && (
        <>
          <p className="inline-error" role="alert">
            {claimError}
          </p>
          <button
            type="button"
            className="ghost-button"
            disabled={claimBusy}
            onClick={() => void changeClaim(readManagedClaim).catch(() => {})}
          >
            重新读取领取状态
          </button>
        </>
      )}
      {attemptError && (
        <p className="inline-error" role="alert">
          {attemptError}
        </p>
      )}
    </section>
  );
  const project = projects.find((item) => item.id === projectId) ?? projects[0];
  if (project)
    return (
      <ProjectPlans
        key={project.id}
        project={project}
        projects={projects}
        onProject={setProjectId}
        onBack={onBack}
        claim={claim}
        attempt={attempt}
        pipeline={pipeline}
        claimChange={claimChange}
        claimPanel={claimPanel}
        onClaim={(id, plan) => changeClaim(() => claimPlan(id, plan), true)}
        onStartAttempt={runClaim}
        onRetry={retryClaim}
      />
    );
  return (
    <section className="managed-plans" aria-label="任务方案">
      <div className="managed-plans-content">
        <button type="button" className="ghost-button" onClick={onBack}>
          返回工作
        </button>
        <h1>任务方案</h1>
        {claimPanel}
        {loading ? (
          <p role="status">正在读取项目…</p>
        ) : (
          <p>登记项目目录后即可新建任务方案。</p>
        )}
        <button
          type="button"
          className="primary-button"
          disabled={loading}
          onClick={onAddProject}
        >
          添加项目
        </button>
      </div>
    </section>
  );
}
