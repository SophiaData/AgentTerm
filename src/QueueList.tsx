import { memo, useEffect, useState } from "react";
import { queueStateLabel, type QueueItem } from "./workbenchState";

/** Stable empty fallback: `queue ?? []` would re-run the reset effect every render. */
const EMPTY_QUEUE: QueueItem[] = [];

function isWorkflowQueueItem(item: QueueItem): boolean {
  return item.summary?.trim().startsWith("workflow:") === true;
}

function externalQueueOwner(item: QueueItem): string | null {
  if (item.taskId.startsWith("teambition-plan:")) {
    return "来源任务需从看板来源入口处理后再预留。";
  }
  if (isWorkflowQueueItem(item)) {
    return "工作流队列项需在工作流入口取消。";
  }
  return null;
}

function QueueListView({
  queue,
  busy = false,
  onCancel,
  onPromote,
}: {
  queue?: QueueItem[] | null;
  busy?: boolean;
  onCancel?: (
    item: QueueItem,
  ) => Promise<boolean | undefined> | boolean | undefined;
  onPromote?: (
    item: QueueItem,
  ) => Promise<boolean | undefined> | boolean | undefined;
}) {
  const items = queue ?? EMPTY_QUEUE;
  const [confirmation, setConfirmation] = useState<QueueItem | null>(null);
  const [pendingKey, setPendingKey] = useState<string | null>(null);
  const [promotingKey, setPromotingKey] = useState<string | null>(null);
  const queueKey = (item: QueueItem) => `${item.taskId}\u0000${item.requestId}`;

  useEffect(() => {
    if (
      pendingKey &&
      !items.some(
        (item) => `${item.taskId}\u0000${item.requestId}` === pendingKey,
      )
    ) {
      setPendingKey(null);
    }
    if (
      promotingKey &&
      !items.some(
        (item) => `${item.taskId}\u0000${item.requestId}` === promotingKey,
      )
    ) {
      setPromotingKey(null);
    }
  }, [items, pendingKey, promotingKey]);

  function requestPromote(item: QueueItem) {
    if (busy || item.position !== 1 || item.state !== "queued" || !onPromote)
      return;
    const key = queueKey(item);
    setPromotingKey(key);
    void Promise.resolve(onPromote(item)).then(
      (success) => {
        if (success === false) {
          setPromotingKey((current) => (current === key ? null : current));
        }
      },
      () => setPromotingKey((current) => (current === key ? null : current)),
    );
  }

  function requestCancel(item: QueueItem) {
    if (
      busy ||
      item.state !== "queued" ||
      !onCancel ||
      isWorkflowQueueItem(item)
    )
      return;
    setConfirmation(item);
  }

  function confirmCancel(item: QueueItem) {
    if (isWorkflowQueueItem(item)) {
      setConfirmation(null);
      return;
    }
    setConfirmation(null);
    const key = queueKey(item);
    setPendingKey(key);
    const result = onCancel?.(item);
    void Promise.resolve(result).then(
      (success) => {
        if (success === false) {
          setPendingKey((current) => (current === key ? null : current));
        }
      },
      () => {
        setPendingKey((current) => (current === key ? null : current));
      },
    );
  }

  return (
    <section className="task-section" aria-labelledby="queue-title">
      <div className="section-heading">
        <h2 id="queue-title">排队任务</h2>
        <span className="section-caption">
          FIFO · 按提交顺序等待空闲主任务槽
        </span>
      </div>
      {items.length === 0 ? (
        <p className="tool-detail">当前没有排队任务。</p>
      ) : (
        <ol className="task-steps queue-list">
          {items.map((item) => {
            const pending = pendingKey === queueKey(item);
            const promoting = promotingKey === queueKey(item);
            const externalOwner = externalQueueOwner(item);
            const cancellable =
              item.state === "queued" &&
              !!onCancel &&
              !isWorkflowQueueItem(item);
            const promotable =
              item.position === 1 &&
              item.state === "queued" &&
              !!onPromote &&
              externalOwner === null;
            const displayedState = pending ? "cancelling" : item.state;
            return (
              <li key={`${item.position}-${item.taskId}-${item.requestId}`}>
                <span
                  className="step-number"
                  aria-label={`队列位置 ${item.position}`}
                >
                  {String(item.position).padStart(2, "0")}
                </span>
                <div className="step-body">
                  <div className="artifact-topline">
                    <div>
                      <strong>
                        {item.summary?.trim() || "未命名排队任务"}
                      </strong>
                      <span className="badge">
                        {queueStateLabel(displayedState)}
                      </span>
                    </div>
                    <button
                      type="button"
                      className="ghost-button"
                      disabled={busy || pending || promoting || !cancellable}
                      title={
                        cancellable
                          ? "取消排队后仍保留任务历史"
                          : isWorkflowQueueItem(item)
                            ? "工作流队列项需在工作流入口取消"
                            : "状态未核实，暂不能操作"
                      }
                      onClick={() => requestCancel(item)}
                    >
                      {pending ? "正在取消排队…" : "取消排队"}
                    </button>
                    {promotable ? (
                      <button
                        type="button"
                        className="ghost-button"
                        disabled={busy || pending || promoting}
                        onClick={() => requestPromote(item)}
                        title="只补全计划并预留队首，不启动 CLI"
                      >
                        {promoting ? "正在预留…" : "补全计划并预留"}
                      </button>
                    ) : null}
                    {externalOwner ? (
                      <p className="tool-detail">{externalOwner}</p>
                    ) : null}
                  </div>
                  <p className="task-id">任务 {item.taskId}</p>
                  {item.owner?.trim() ? (
                    <p className="task-assignee">负责人 · {item.owner}</p>
                  ) : null}
                  {confirmation && queueKey(confirmation) === queueKey(item) ? (
                    <div
                      className="task-notice notice-attention"
                      role="alert"
                      aria-label="取消排队确认"
                    >
                      <p>
                        只取消这项排队请求，不删除任务文档、产物或历史记录。
                      </p>
                      <div className="action-row">
                        <button
                          type="button"
                          className="ghost-button"
                          disabled={busy}
                          onClick={() => setConfirmation(null)}
                        >
                          保留排队
                        </button>
                        <button
                          type="button"
                          className="danger-button"
                          disabled={busy}
                          onClick={() => confirmCancel(item)}
                        >
                          确认取消排队
                        </button>
                      </div>
                    </div>
                  ) : null}
                </div>
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}

export const QueueList = memo(QueueListView);
