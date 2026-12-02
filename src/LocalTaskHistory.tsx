import { useEffect, useRef, useState } from "react";
import DeliveryIcon from "./DeliveryIcon";
import {
  attemptLabels,
  latestAttempts,
  type Preview,
  type TaskDocument,
} from "./workbenchState";

export interface LocalHistoryItem {
  taskId: string;
  generation: number;
  projectId: string;
  title: string;
  owner: string;
}
interface HistoryPage {
  items: LocalHistoryItem[];
  before: number | null;
  unreadable: number;
}
function validItem(value: unknown): value is LocalHistoryItem {
  if (!value || typeof value !== "object") return false;
  const item = value as LocalHistoryItem;
  return (
    Number.isSafeInteger(item.generation) &&
    item.generation > 0 &&
    [item.taskId, item.projectId, item.title, item.owner].every(
      (text) => typeof text === "string" && text.trim().length > 0,
    ) &&
    !item.taskId.startsWith("teambition-")
  );
}
async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timeout = window.setTimeout(
      () => reject(new Error("读取历史超时，请重试；原记录保留")),
      10_000,
    );
    void import("@tauri-apps/api/core")
      .then(({ invoke: call }) => call<T>(command, args))
      .then(resolve, reject)
      .finally(() => window.clearTimeout(timeout));
  });
}

export function useLocalTaskHistory(enabled: boolean, revision: number) {
  const [page, setPage] = useState<HistoryPage>({
    items: [],
    before: null,
    unreadable: 0,
  });
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const serial = useRef(0);
  const paging = useRef(false);
  const read = async (more = false) => {
    if (!enabled || (more && (paging.current || page.before === null))) return;
    const ticket = ++serial.current;
    const before = more ? page.before : null;
    paging.current = true;
    setBusy(true);
    try {
      const next = await invoke<HistoryPage>("local_task_history", {
        before,
      });
      if (
        !next ||
        !Array.isArray(next.items) ||
        next.items.length > 20 ||
        !next.items.every(validItem) ||
        next.items.some(
          (item) => before !== null && item.generation >= before,
        ) ||
        new Set(next.items.map((item) => item.generation)).size !==
          next.items.length ||
        !Number.isSafeInteger(next.unreadable) ||
        next.unreadable < 0 ||
        (next.before !== null &&
          (!Number.isSafeInteger(next.before) ||
            next.before <= 0 ||
            (before !== null && next.before >= before) ||
            next.items.some((item) => item.generation < next.before!)))
      )
        throw new Error("历史任务未返回有效记录");
      if (ticket !== serial.current) return;
      setPage((prior) => ({
        ...next,
        items: more
          ? [
              ...new Map(
                [...prior.items, ...next.items].map((item) => [
                  `${item.generation}:${item.taskId}`,
                  item,
                ]),
              ).values(),
            ]
          : next.items,
        unreadable: more ? prior.unreadable + next.unreadable : next.unreadable,
      }));
      setError("");
    } catch (error) {
      if (ticket === serial.current) setError(String(error));
    } finally {
      if (ticket === serial.current) {
        paging.current = false;
        setBusy(false);
      }
    }
  };
  useEffect(() => {
    void read();
    return () => {
      serial.current += 1;
      paging.current = false;
    };
    // Refetch when the authoritative work list changes, not on every render.
  }, [enabled, revision]);
  return {
    ...page,
    error,
    busy,
    refresh: () => read(),
    more: () => read(true),
  };
}

export function LocalTaskHistoryDetail({
  task,
  projectName,
}: {
  task: LocalHistoryItem;
  projectName?: string;
}) {
  const [document, setDocument] = useState<TaskDocument>();
  const [error, setError] = useState("");
  const [preview, setPreview] = useState<Preview>();
  const [previewError, setPreviewError] = useState("");
  const [busy, setBusy] = useState(false);
  const [previewBusy, setPreviewBusy] = useState(false);
  const serial = useRef(0);
  const previewSerial = useRef(0);
  const read = async () => {
    const ticket = ++serial.current;
    previewSerial.current += 1;
    setPreview(undefined);
    setPreviewError("");
    setPreviewBusy(false);
    setDocument(undefined);
    setBusy(true);
    try {
      const result = await invoke<TaskDocument>("local_task_history_document", {
        taskId: task.taskId,
        generation: task.generation,
      });
      if (
        result?.plan?.taskId !== task.taskId ||
        result?.plan?.generation !== task.generation ||
        result?.plan?.projectId !== task.projectId
      )
        throw new Error("历史任务身份不匹配，保留原记录待核实");
      if (ticket === serial.current) {
        setDocument(result);
        setError("");
      }
    } catch (error) {
      if (ticket === serial.current) {
        setDocument(undefined);
        setError(String(error));
      }
    } finally {
      if (ticket === serial.current) setBusy(false);
    }
  };
  useEffect(() => {
    void read();
    return () => {
      serial.current += 1;
      previewSerial.current += 1;
    };
  }, [task.taskId, task.generation]);
  const showArtifact = async (id: string) => {
    const ticket = ++previewSerial.current;
    setPreview(undefined);
    setPreviewError("");
    setPreviewBusy(true);
    try {
      const value = await invoke<Preview>("preview_history_artifact", {
        taskId: task.taskId,
        generation: task.generation,
        artifactId: id,
      });
      const artifact = document?.artifacts.find((item) => item.id === id);
      if (value.id !== id || !artifact || value.sha256 !== artifact.sha256)
        throw new Error("文件版本与历史记录不一致");
      if (ticket === previewSerial.current) setPreview(value);
    } catch (error) {
      if (ticket === previewSerial.current) setPreviewError(String(error));
    } finally {
      if (ticket === previewSerial.current) setPreviewBusy(false);
    }
  };
  return (
    <div className="workbench workbench-detail local-history-detail">
      <div className="delivery-detail-content">
        <div className="delivery-inspector-scroll">
          <h1 className="local-history-title">
            {document?.plan.goal ?? task.title}
          </h1>
          <p className="local-history-notice">
            已结束占用 · 历史记录。是否验收通过，请核对下方执行结果与产物。
          </p>
          {error && <p role="alert">{error}</p>}
          {busy && <p role="status">正在读取历史记录…</p>}
          {document && (
            <>
              <section className="task-description" aria-label="任务描述">
                <p className="task-summary">{document.plan.scope}</p>
              </section>
              <section className="task-section" aria-label="历史任务工作项">
                <h3>工作项</h3>
                <ul className="local-run-list">
                  {document.plan.steps.map((step) => (
                    <li key={step.id}>
                      <DeliveryIcon name="local" />
                      <span>{step.title}</span>
                      <small>{step.assignee}</small>
                    </li>
                  ))}
                </ul>
              </section>
              <section className="task-section" aria-label="历史任务动态">
                <h3>动态</h3>
                <p className="local-saved-event">
                  <DeliveryIcon name="local" />
                  任务计划已保存
                </p>
                {document.events.map((event) => (
                  <article className="local-activity-event" key={event.id}>
                    <div>
                      <DeliveryIcon name="agent" />
                      <strong>
                        {document.plan.steps.find(
                          (step) => step.id === event.stepId,
                        )?.assignee ?? event.stepId}
                      </strong>
                      <span>{attemptLabels[event.state]}</span>
                    </div>
                    <p className="task-summary">{event.summary}</p>
                    <details className="task-details">
                      <summary>执行记录详情</summary>
                      <small>尝试 {event.attemptId}</small>
                    </details>
                  </article>
                ))}
              </section>
              <section className="task-section" aria-label="历史交付文件">
                <h3>交付文件</h3>
                {!document.artifacts.length && (
                  <p className="delivery-property-empty">没有已登记的产物</p>
                )}
                <ul className="task-artifacts">
                  {document.artifacts.map((artifact) => (
                    <li key={artifact.id}>
                      <div className="artifact-topline">
                        <strong>
                          {artifact.label} · v{artifact.version}
                        </strong>
                        <button
                          type="button"
                          className="ghost-button"
                          disabled={busy || previewBusy}
                          onClick={() => void showArtifact(artifact.id)}
                        >
                          查看内容
                        </button>
                      </div>
                      <p className="task-path">{artifact.relativePath}</p>
                    </li>
                  ))}
                </ul>
                {previewError && <p role="alert">{previewError}</p>}
                {previewBusy && <p role="status">正在核对文件版本…</p>}
                {preview && (
                  <section
                    className="artifact-preview"
                    aria-label="历史文件内容"
                  >
                    <pre>{preview.content}</pre>
                  </section>
                )}
              </section>
            </>
          )}
        </div>
      </div>
      <aside
        className="delivery-detail-properties"
        aria-label="本地历史任务属性"
      >
        <section className="delivery-property-section">
          <h3>属性</h3>
          <dl className="delivery-property-list">
            <div>
              <dt>状态</dt>
              <dd>已结束占用</dd>
            </div>
            <div>
              <dt>负责人</dt>
              <dd>{task.owner}</dd>
            </div>
            <div>
              <dt>项目</dt>
              <dd>{projectName ?? task.projectId}</dd>
            </div>
            <div>
              <dt>来源</dt>
              <dd>本地任务计划</dd>
            </div>
          </dl>
        </section>
        <section className="delivery-property-section">
          <h3>执行记录</h3>
          <ul className="local-run-list">
            {latestAttempts(document?.events ?? []).map((event) => (
              <li key={event.attemptId}>
                <DeliveryIcon name="agent" />
                <span>
                  {document?.plan.steps.find((step) => step.id === event.stepId)
                    ?.title ?? event.stepId}
                </span>
                <small>{attemptLabels[event.state]}</small>
              </li>
            ))}
          </ul>
          {!document?.events.length && (
            <p className="delivery-property-empty">
              {error ? "执行记录未读到" : "暂无执行记录"}
            </p>
          )}
        </section>
        <button
          type="button"
          className="delivery-text-button"
          disabled={busy}
          onClick={() => void read()}
        >
          {busy ? "正在读取…" : "重新读取历史记录"}
        </button>
      </aside>
    </div>
  );
}
