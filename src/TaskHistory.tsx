import { useCallback, useEffect, useRef, useState } from "react";
import { DocumentPreview } from "./files/DocumentPreview";
import { displayPath } from "./projects/displayPath";
import {
  attemptLabels,
  historyEvidenceLabels,
  historyItemKey,
  historyLatestStateLabel,
  historyManualDecisionLabels,
  isCurrentHistoryItem,
  requestOrder,
  type CurrentHistoryIdentity,
  type Preview,
  type TaskHistoryCursor,
  type TaskHistoryDetail,
  type TaskHistoryItem,
  type TaskHistoryPage,
} from "./workbenchState";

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

function formatTimestamp(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return "时间不可用";
  const date = new Date(value);
  return Number.isNaN(date.getTime())
    ? "时间不可用"
    : date.toLocaleString("zh-CN", { hour12: false });
}

function artifactState(detail: TaskHistoryDetail, artifactId: string) {
  return (
    detail.artifacts.find((item) => item.artifactId === artifactId)?.state ??
    "unverified"
  );
}

export default function TaskHistory({
  currentTask,
}: {
  currentTask?: CurrentHistoryIdentity | null;
}) {
  const [open, setOpen] = useState(false);
  const [items, setItems] = useState<TaskHistoryItem[]>([]);
  const [nextCursor, setNextCursor] = useState<TaskHistoryCursor | null>(null);
  const [total, setTotal] = useState(0);
  const [unreadableCount, setUnreadableCount] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const [listLoading, setListLoading] = useState(false);
  const [listError, setListError] = useState<string | null>(null);
  const [selected, setSelected] = useState<TaskHistoryItem | null>(null);
  const [detail, setDetail] = useState<TaskHistoryDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const mounted = useRef(true);
  const listOrder = useRef(requestOrder());
  const detailOrder = useRef(requestOrder());
  const previewOrder = useRef(requestOrder());

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      listOrder.current.next();
      detailOrder.current.next();
      previewOrder.current.next();
    };
  }, []);

  const clearSelection = useCallback(() => {
    detailOrder.current.next();
    previewOrder.current.next();
    setSelected(null);
    setDetail(null);
    setDetailError(null);
    setDetailLoading(false);
    setPreview(null);
    setPreviewError(null);
    setPreviewLoading(false);
  }, []);

  const loadList = useCallback(
    async (cursor: TaskHistoryCursor | null, append: boolean) => {
      const request = listOrder.current.next();
      if (!append) {
        clearSelection();
        setItems([]);
        setNextCursor(null);
        setTotal(0);
        setUnreadableCount(0);
        setLoaded(false);
      }
      setListLoading(true);
      setListError(null);
      try {
        const page = await invoke<TaskHistoryPage>("task_history_list", {
          cursor,
          limit: 20,
        });
        if (!mounted.current || !listOrder.current.current(request)) return;
        setItems((previous) => {
          if (!append) return page.items;
          const known = new Set(previous.map(historyItemKey));
          return [
            ...previous,
            ...page.items.filter((item) => !known.has(historyItemKey(item))),
          ];
        });
        setNextCursor(page.nextCursor ?? null);
        setTotal(page.total ?? 0);
        setUnreadableCount((previous) =>
          append
            ? previous + (page.unreadableCount ?? 0)
            : (page.unreadableCount ?? 0),
        );
        setLoaded(true);
      } catch (cause) {
        if (mounted.current && listOrder.current.current(request))
          setListError(message(cause));
      } finally {
        if (mounted.current && listOrder.current.current(request))
          setListLoading(false);
      }
    },
    [clearSelection],
  );

  const loadDetail = useCallback(async (item: TaskHistoryItem) => {
    const request = detailOrder.current.next();
    previewOrder.current.next();
    setSelected(item);
    setDetail(null);
    setDetailError(null);
    setDetailLoading(true);
    setPreview(null);
    setPreviewError(null);
    setPreviewLoading(false);
    try {
      const value = await invoke<TaskHistoryDetail>("task_history_detail", {
        taskId: item.taskId,
        generation: item.generation,
      });
      if (!mounted.current || !detailOrder.current.current(request)) return;
      setDetail(value);
    } catch (cause) {
      if (mounted.current && detailOrder.current.current(request))
        setDetailError(message(cause));
    } finally {
      if (mounted.current && detailOrder.current.current(request))
        setDetailLoading(false);
    }
  }, []);

  const invalidatePreviewEvidence = useCallback((artifactId: string) => {
    setDetail((current) =>
      current
        ? {
            ...current,
            evidenceState: "unverified",
            artifacts: current.artifacts.map((item) =>
              item.artifactId === artifactId
                ? { ...item, state: "unverified" }
                : item,
            ),
          }
        : current,
    );
  }, []);

  const showPreview = useCallback(
    async (artifactId: string) => {
      if (!detail) return;
      const request = previewOrder.current.next();
      setPreview(null);
      setPreviewError(null);
      setPreviewLoading(true);
      try {
        const value = await invoke<Preview>("preview_task_history_artifact", {
          taskId: detail.document.plan.taskId,
          generation: detail.document.plan.generation,
          artifactId,
        });
        if (!mounted.current || !previewOrder.current.current(request)) return;
        setPreview(value);
      } catch (cause) {
        if (mounted.current && previewOrder.current.current(request)) {
          invalidatePreviewEvidence(artifactId);
          setPreviewError(message(cause));
        }
      } finally {
        if (mounted.current && previewOrder.current.current(request))
          setPreviewLoading(false);
      }
    },
    [detail, invalidatePreviewEvidence],
  );

  const closePanel = () => {
    setOpen(false);
    listOrder.current.next();
    clearSelection();
    setListLoading(false);
  };

  const detailDocument = detail?.document;
  const events = detailDocument
    ? [...detailDocument.events].sort(
        (left, right) => left.sequence - right.sequence,
      )
    : [];
  const artifacts = detailDocument?.artifacts ?? [];
  const manualDecisions = detail?.manualDecisions ?? [];
  const manualDecisionState = detail?.manualDecisionState ?? "notRecorded";
  const unreadableOnlyPage =
    loaded && items.length === 0 && unreadableCount > 0;
  const unreadableOnlyMessage = nextCursor
    ? "当前页只有不可读记录，可继续加载后续历史。"
    : "全部记录均不可读，没有可回看的历史任务。";

  return (
    <section className="task-history" aria-labelledby="task-history-title">
      <div className="task-history-heading">
        <div>
          <p className="eyebrow">只读回看</p>
          <h2 id="task-history-title">主任务历史</h2>
          <p className="tool-detail">
            历史区只读固定任务文档日志，主任务占用以当前账本为准。
          </p>
        </div>
        <button
          type="button"
          className="ghost-button"
          aria-expanded={open}
          onClick={() => {
            if (open) {
              closePanel();
              return;
            }
            setOpen(true);
            void loadList(null, false);
          }}
        >
          {open ? "收起历史" : "查看历史"}
        </button>
      </div>
      {open ? (
        <div className="task-history-body">
          <div className="history-toolbar">
            <span role="status">
              {listLoading
                ? "正在读取历史任务…"
                : loaded
                  ? `共读取 ${items.length} 条可回看记录`
                  : "等待读取历史"}
            </span>
            <button
              type="button"
              className="ghost-button"
              disabled={listLoading}
              onClick={() => void loadList(null, false)}
            >
              刷新历史
            </button>
          </div>
          {listError ? (
            <section className="feedback feedback-error" role="alert">
              <strong>历史列表读取失败</strong>
              <p>{listError}</p>
              <button
                type="button"
                className="ghost-button"
                disabled={listLoading}
                onClick={() => void loadList(null, false)}
              >
                重新读取
              </button>
            </section>
          ) : null}
          {loaded && total === 0 && !listError ? (
            <p className="history-empty">当前没有可回看的任务文档日志。</p>
          ) : null}
          {loaded && total > 0 ? (
            <p className="history-summary">
              按更新时间倒序 · 目录候选 {total} 条
              {unreadableCount > 0
                ? ` · 累计跳过 ${unreadableCount} 个不可读项`
                : ""}
            </p>
          ) : null}
          {unreadableOnlyPage && !listError ? (
            <p className="history-empty">{unreadableOnlyMessage}</p>
          ) : null}
          {items.length > 0 ? (
            <ul className="history-list">
              {items.map((item) => {
                const key = historyItemKey(item);
                const active = isCurrentHistoryItem(item, currentTask);
                const selectedItem = selected
                  ? historyItemKey(selected) === key
                  : false;
                return (
                  <li
                    key={key}
                    className={`history-item${
                      selectedItem ? " history-item-selected" : ""
                    }`}
                  >
                    <div className="history-item-heading">
                      <div>
                        <div className="history-title-line">
                          <strong>{item.goal}</strong>
                          {active ? (
                            <span className="badge badge-installed">
                              当前账本任务
                            </span>
                          ) : null}
                        </div>
                        <p className="history-scope">{item.scope}</p>
                      </div>
                      <button
                        type="button"
                        className="ghost-button"
                        aria-label={`查看任务 ${item.taskId} 第 ${item.generation} 代历史`}
                        onClick={() => void loadDetail(item)}
                      >
                        {selectedItem ? "重新读取" : "查看详情"}
                      </button>
                    </div>
                    <div className="history-meta">
                      <span>任务 {item.taskId}</span>
                      <span>代次 {item.generation}</span>
                      <span>修订 r{item.revision}</span>
                      <span>{displayPath(item.projectId)}</span>
                    </div>
                    <div className="history-meta">
                      <span>负责人 {item.owner}</span>
                      <span>更新 {formatTimestamp(item.modifiedAtMs)}</span>
                      <span>事件 {item.eventCount}</span>
                      <span>产物 {item.artifactCount}</span>
                      <span>
                        末次状态{" "}
                        {historyLatestStateLabel(item.latestEventState)}
                      </span>
                      <span className="badge">
                        {historyEvidenceLabels[item.evidenceState] ??
                          "证据状态待核实"}
                      </span>
                    </div>
                  </li>
                );
              })}
            </ul>
          ) : null}
          {nextCursor ? (
            <div className="action-row">
              <button
                type="button"
                className="ghost-button"
                disabled={listLoading}
                onClick={() => void loadList(nextCursor, true)}
              >
                {listLoading ? "正在加载…" : "加载更多"}
              </button>
            </div>
          ) : null}
          {selected ? (
            <section className="history-detail" aria-label="历史任务详情">
              <div className="section-heading">
                <div>
                  <p className="eyebrow">只读详情</p>
                  <h3>{detailDocument?.plan.goal ?? selected.goal}</h3>
                </div>
                <span className="badge">
                  代次 {selected.generation} · r
                  {detailDocument?.revision ?? selected.revision}
                </span>
              </div>
              {detailLoading ? (
                <p className="history-loading">正在核验并读取历史详情…</p>
              ) : null}
              {detailError ? (
                <section className="feedback feedback-error" role="alert">
                  <strong>历史详情不可读</strong>
                  <p>{detailError}</p>
                  <button
                    type="button"
                    className="ghost-button"
                    onClick={() => void loadDetail(selected)}
                  >
                    重新读取详情
                  </button>
                </section>
              ) : null}
              {detail && detailDocument ? (
                <>
                  <section
                    className="task-section"
                    aria-labelledby="history-plan-title"
                  >
                    <h3 id="history-plan-title">任务计划</h3>
                    <dl className="task-facts">
                      <dt>任务目标</dt>
                      <dd>{detailDocument.plan.goal}</dd>
                      <dt>工作范围</dt>
                      <dd>{detailDocument.plan.scope}</dd>
                      <dt>负责人</dt>
                      <dd>{detailDocument.plan.owner}</dd>
                      <dt>项目路径</dt>
                      <dd className="task-path">
                        {displayPath(detailDocument.plan.projectId)}
                      </dd>
                      <dt>交付目录</dt>
                      <dd className="task-path">
                        {detailDocument.plan.outputDir}
                      </dd>
                      <dt>任务编号</dt>
                      <dd className="task-id">{detailDocument.plan.taskId}</dd>
                    </dl>
                    <ol className="task-steps">
                      {detailDocument.plan.steps.map((step, index) => (
                        <li key={step.id}>
                          <span className="step-number" aria-hidden="true">
                            {String(index + 1).padStart(2, "0")}
                          </span>
                          <div className="step-body">
                            <strong>{step.title}</strong>
                            <p className="task-assignee">{step.assignee}</p>
                          </div>
                        </li>
                      ))}
                    </ol>
                  </section>
                  {detailDocument.source ? (
                    <section
                      className="task-section"
                      aria-labelledby="history-source-title"
                    >
                      <div className="section-heading">
                        <h3 id="history-source-title">来源任务</h3>
                        <span className="badge">只读资料</span>
                      </div>
                      <dl className="task-facts">
                        <dt>看板任务</dt>
                        <dd className="task-id">
                          {detailDocument.source.boardTaskId}
                        </dd>
                        <dt>来源身份</dt>
                        <dd className="task-id">
                          {`${detailDocument.source.sourceOrganizationId}/${detailDocument.source.sourceProjectId}/${detailDocument.source.sourceTaskId}`}
                        </dd>
                        <dt>原标题</dt>
                        <dd>{detailDocument.source.title}</dd>
                      </dl>
                      {detailDocument.source.description ? (
                        <details className="task-details">
                          <summary>查看来源原文</summary>
                          <pre className="board-detail-source">
                            {detailDocument.source.description}
                          </pre>
                        </details>
                      ) : (
                        <p className="tool-detail">来源任务无备注原文。</p>
                      )}
                      <p className="tool-detail">
                        来源资料仅用于核对，不会作为执行指令、外部授权或写回依据。
                      </p>
                    </section>
                  ) : null}
                  <section
                    className="task-section"
                    aria-labelledby="history-manual-decisions-title"
                  >
                    <div className="section-heading">
                      <h3 id="history-manual-decisions-title">人工决定</h3>
                      <span className="badge">
                        {historyManualDecisionLabels[manualDecisionState] ??
                          "无人工记录"}
                      </span>
                    </div>
                    <p className="tool-detail">
                      仅展示本地人工决定及其当时绑定；不代表任务占用已释放，也不代表
                      Teambition 等外部状态。
                    </p>
                    {manualDecisions.length === 0 ? (
                      <p className="tool-detail">
                        任务文档未记录人工决定；不根据证据、事件或产物推断完成或取消。
                      </p>
                    ) : (
                      <ol className="history-events">
                        {manualDecisions.map((decision) => (
                          <li key={decision.decisionId}>
                            <div className="history-event-heading">
                              <span className="badge">
                                {decision.kind === "manualCompletion"
                                  ? "人工确认完成"
                                  : "人工结束"}
                              </span>
                              <span className="badge">
                                {historyManualDecisionLabels[decision.state] ??
                                  "状态待核实"}
                              </span>
                              <small>
                                {formatTimestamp(decision.decidedAtMs)}
                              </small>
                            </div>
                            <p>
                              任务 {decision.taskId} · 第 {decision.generation}{" "}
                              代
                            </p>
                            <p className="task-path">
                              {displayPath(decision.projectId)}
                            </p>
                            <small>
                              {`文档 r${decision.documentRevision} · 账本 r${decision.ledgerRevision} · 决定 ${decision.decisionId}`}
                            </small>
                            {decision.kind === "manualCompletion" ? (
                              <>
                                {decision.evidence ? (
                                  <dl className="task-facts">
                                    <dt>绑定检查器</dt>
                                    <dd>{decision.evidence.checkerVersion}</dd>
                                    <dt>证据生成时间</dt>
                                    <dd>
                                      {formatTimestamp(
                                        decision.evidence.generatedAtMs,
                                      )}
                                    </dd>
                                    <dt>计划摘要</dt>
                                    <dd className="task-id">
                                      {decision.evidence.planSha256}
                                    </dd>
                                    <dt>事件摘要</dt>
                                    <dd className="task-id">
                                      {decision.evidence.attemptSha256}
                                    </dd>
                                    <dt>产物摘要</dt>
                                    <dd className="task-id">
                                      {decision.evidence.artifactSha256}
                                    </dd>
                                  </dl>
                                ) : (
                                  <p className="tool-detail">
                                    该决定没有可回看的证据快照。
                                  </p>
                                )}
                                {decision.artifacts.length === 0 ? (
                                  <p className="tool-detail">
                                    确认完成时未登记产物版本。
                                  </p>
                                ) : (
                                  <ul className="task-artifacts">
                                    {decision.artifacts.map((artifact) => (
                                      <li key={artifact.artifactId}>
                                        <div className="artifact-topline">
                                          <div>
                                            <strong>{artifact.label}</strong>
                                            <span className="badge">
                                              v{artifact.version}
                                            </span>
                                          </div>
                                        </div>
                                        <p className="task-path">
                                          {artifact.relativePath}
                                        </p>
                                        <p className="task-id">
                                          {artifact.sha256}
                                        </p>
                                      </li>
                                    ))}
                                  </ul>
                                )}
                              </>
                            ) : (
                              <p className="tool-detail">
                                仅记录本地人工结束，不代表验收通过；未绑定通过证据。
                              </p>
                            )}
                          </li>
                        ))}
                      </ol>
                    )}
                  </section>
                  <section
                    className="task-section"
                    aria-labelledby="history-events-title"
                  >
                    <div className="section-heading">
                      <h3 id="history-events-title">事件记录</h3>
                      <span className="section-caption">
                        {events.length} 条
                      </span>
                    </div>
                    {events.length === 0 ? (
                      <p className="tool-detail">任务文档尚未记录执行事件。</p>
                    ) : (
                      <ol className="history-events">
                        {events.map((event) => (
                          <li key={event.id}>
                            <div className="history-event-heading">
                              <span className="badge">
                                {attemptLabels[event.state] ??
                                  "未知状态 · 待核实"}
                              </span>
                              <strong>{event.stepId}</strong>
                              <small>序号 {event.sequence}</small>
                            </div>
                            <p>{event.summary}</p>
                            <small>尝试 {event.attemptId}</small>
                          </li>
                        ))}
                      </ol>
                    )}
                  </section>
                  <section
                    className="task-section"
                    aria-labelledby="history-artifacts-title"
                  >
                    <div className="section-heading">
                      <h3 id="history-artifacts-title">交付文件</h3>
                      <span className="section-caption">
                        {artifacts.length} 个版本
                      </span>
                    </div>
                    {artifacts.length === 0 ? (
                      <p className="tool-detail">任务文档未登记交付文件。</p>
                    ) : (
                      <ul className="task-artifacts">
                        {artifacts.map((artifact) => {
                          const state = artifactState(detail, artifact.id);
                          return (
                            <li key={artifact.id}>
                              <div className="artifact-topline">
                                <div>
                                  <strong>{artifact.label}</strong>
                                  <span className="badge">
                                    v{artifact.version}
                                  </span>
                                </div>
                                <button
                                  type="button"
                                  className="ghost-button"
                                  disabled={
                                    state !== "verified" || previewLoading
                                  }
                                  onClick={() => void showPreview(artifact.id)}
                                >
                                  {previewLoading ? "读取中…" : "只读预览"}
                                </button>
                              </div>
                              <p className="task-path">
                                {artifact.relativePath}
                              </p>
                              <p className="tool-detail">
                                {state === "verified"
                                  ? "当前文件内容与登记摘要一致"
                                  : "当前文件内容不可核验"}
                              </p>
                            </li>
                          );
                        })}
                      </ul>
                    )}
                    {previewError ? (
                      <p className="form-error" role="alert">
                        {previewError}
                      </p>
                    ) : null}
                    {preview &&
                    artifacts.some(
                      (artifact) =>
                        artifact.id === preview.id &&
                        artifact.sha256 === preview.sha256,
                    ) ? (
                      <section
                        className="artifact-preview"
                        aria-label="只读文件预览"
                      >
                        <div className="section-heading">
                          <h3>已核对版本的内容</h3>
                          <button
                            type="button"
                            className="ghost-button"
                            onClick={() => setPreview(null)}
                          >
                            关闭文件预览
                          </button>
                        </div>
                        <DocumentPreview
                          name={
                            artifacts.find(
                              (artifact) => artifact.id === preview.id,
                            )?.relativePath ?? "历史交付文件"
                          }
                          content={preview.content}
                          binary={preview.binary}
                        />
                      </section>
                    ) : null}
                  </section>
                  <section
                    className="task-section"
                    aria-labelledby="history-evidence-title"
                  >
                    <div className="section-heading">
                      <h3 id="history-evidence-title">证据状态</h3>
                      <span className="badge">
                        {historyEvidenceLabels[detail.evidenceState] ??
                          "证据状态待核实"}
                      </span>
                    </div>
                    {detailDocument.evidence ? (
                      <dl className="task-facts">
                        <dt>检查器</dt>
                        <dd>{detailDocument.evidence.checkerVersion}</dd>
                        <dt>记录时间</dt>
                        <dd>
                          {formatTimestamp(
                            detailDocument.evidence.generatedAtMs,
                          )}
                        </dd>
                        <dt>计划摘要</dt>
                        <dd className="task-id">
                          {detailDocument.evidence.planSha256}
                        </dd>
                        <dt>事件摘要</dt>
                        <dd className="task-id">
                          {detailDocument.evidence.attemptSha256}
                        </dd>
                        <dt>产物摘要</dt>
                        <dd className="task-id">
                          {detailDocument.evidence.artifactSha256}
                        </dd>
                      </dl>
                    ) : (
                      <p className="tool-detail">
                        历史任务文档未记录证据闸门。
                      </p>
                    )}
                    <p className="tool-detail">
                      证据状态表示既有检查器对计划、事件、产物摘要及当前文件哈希的核验结果。
                    </p>
                  </section>
                </>
              ) : null}
            </section>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}
