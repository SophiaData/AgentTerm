import { useEffect, useRef, useState } from "react";
import AcpRichText from "./acp/AcpRichText";
import DeliveryIcon from "./DeliveryIcon";

export interface DeliveryAttempt {
  step: string;
  number: number;
  runner: string;
  outcome: string;
  timestamp: string;
  summary: string;
  acceptance: string[];
  exitCode: number | null;
  commit: string | null;
  outputDigest: string | null;
}

const outcomes: Record<string, string> = {
  running: "运行中",
  processing: "正在核实产物",
  passed: "通过",
  failed: "失败",
  interrupted: "已停止",
  uncertain: "待核实",
};
const steps: Record<string, string> = {
  plan: "制定方案",
  unit: "自动化测试",
  review: "对接复核",
  integration: "集成测试",
};
const dateTime = new Intl.DateTimeFormat("zh-CN", {
  timeZone: "Asia/Shanghai",
  month: "numeric",
  day: "numeric",
  hour: "2-digit",
  minute: "2-digit",
});

export const attemptKey = (attempt: DeliveryAttempt) =>
  `${attempt.step}:${attempt.number}`;

export const attemptTitle = (attempt: DeliveryAttempt) =>
  steps[attempt.step] ??
  (attempt.step.startsWith("build-")
    ? `开发与自验 · ${attempt.step.slice(6)}`
    : attempt.step);

function AttemptTime({ timestamp }: { timestamp: string }) {
  if (!timestamp || !Number.isFinite(Date.parse(timestamp))) return null;
  return (
    <time dateTime={timestamp} title="北京时间">
      {dateTime.format(new Date(timestamp))}
    </time>
  );
}

export function DeliveryActivity({
  attempts,
  onOpen,
}: {
  attempts: DeliveryAttempt[];
  onOpen: (key: string) => void;
}) {
  return attempts.map((attempt) => (
    <article className="delivery-activity-item" key={attemptKey(attempt)}>
      {attempt.summary && (
        <div className="delivery-message">
          <header className="delivery-message-header">
            <span className="delivery-avatar" aria-hidden="true">
              <DeliveryIcon name="agent" />
            </span>
            <strong>{attempt.runner}</strong>
            <AttemptTime timestamp={attempt.timestamp} />
            <button
              type="button"
              className="delivery-icon-button delivery-message-log"
              aria-label={`打开${attemptTitle(attempt)}第 ${attempt.number} 轮记录`}
              title="打开执行记录"
              onClick={() => onOpen(attemptKey(attempt))}
            >
              <DeliveryIcon name="expand" />
            </button>
          </header>
          <div className="delivery-message-body">
            <AcpRichText text={attempt.summary} />
          </div>
        </div>
      )}
      <button
        type="button"
        className="delivery-activity-event"
        onClick={() => onOpen(attemptKey(attempt))}
      >
        <span className="delivery-event-mark" data-outcome={attempt.outcome}>
          <DeliveryIcon
            name={attempt.outcome === "passed" ? "check" : "schedule"}
          />
        </span>
        <span>
          {attempt.runner} · {attemptTitle(attempt)} ·
          {outcomes[attempt.outcome] ?? attempt.outcome} · 第 {attempt.number}{" "}
          轮
        </span>
        <AttemptTime timestamp={attempt.timestamp} />
      </button>
    </article>
  ));
}

export function DeliveryRunDialog({
  title,
  attempts,
  selectedKey,
  onSelect,
  onClose,
}: {
  title: string;
  attempts: DeliveryAttempt[];
  selectedKey: string | null;
  onSelect: (key: string) => void;
  onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [query, setQuery] = useState("");
  useEffect(() => {
    const node = dialog.current;
    const previous = document.activeElement;
    node?.showModal();
    return () => {
      node?.close();
      if (previous instanceof HTMLElement && previous.isConnected)
        previous.focus({ preventScroll: true });
    };
  }, []);
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const matching = attempts.filter((attempt) => {
    const text = [
      attemptTitle(attempt),
      attempt.runner,
      attempt.summary,
      outcomes[attempt.outcome] ?? attempt.outcome,
      ...attempt.acceptance,
      attempt.commit,
    ]
      .join(" ")
      .toLowerCase();
    return terms.every((term) => text.includes(term));
  });
  const attempt =
    matching.find((item) => attemptKey(item) === selectedKey) ??
    matching.at(-1);
  return (
    <dialog
      ref={dialog}
      className="delivery-run-dialog"
      aria-labelledby="delivery-run-title"
      onCancel={(event) => {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }}
      onKeyDown={(event) => event.stopPropagation()}
    >
      <header className="delivery-run-header">
        <h2 id="delivery-run-title">执行记录</h2>
        <span title={title}>{title}</span>
        <button
          type="button"
          className="delivery-icon-button"
          aria-label="关闭执行记录"
          onClick={onClose}
        >
          <DeliveryIcon name="close" />
        </button>
      </header>
      <div className="delivery-run-search">
        <DeliveryIcon name="search" />
        <input
          type="search"
          aria-label="搜索执行记录"
          placeholder="搜索执行者、结果或提交…"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
        <span>
          {matching.length} / {attempts.length} 次运行
        </span>
      </div>
      <div className="delivery-run-layout">
        <nav className="delivery-run-list" aria-label="任务运行记录">
          {[...matching].reverse().map((item) => (
            <button
              type="button"
              key={attemptKey(item)}
              aria-current={item === attempt ? "true" : undefined}
              onClick={() => onSelect(attemptKey(item))}
            >
              <strong>
                {attemptTitle(item)} · 第 {item.number} 轮
              </strong>
              <span>
                {item.runner} · {outcomes[item.outcome] ?? item.outcome}
              </span>
              <AttemptTime timestamp={item.timestamp} />
            </button>
          ))}
        </nav>
        <section className="delivery-run-body" aria-label="本次执行详情">
          {attempt ? (
            <>
              <div
                className="delivery-run-result"
                data-outcome={attempt.outcome}
              >
                {outcomes[attempt.outcome] ?? attempt.outcome}
              </div>
              <h3>{attemptTitle(attempt)}</h3>
              <p className="delivery-run-meta">
                {attempt.runner} · 第 {attempt.number} 轮 ·{" "}
                <AttemptTime timestamp={attempt.timestamp} />
              </p>
              {attempt.summary ? (
                <AcpRichText text={attempt.summary} />
              ) : (
                <p className="delivery-property-empty">
                  这次运行还没有结果摘要。
                </p>
              )}
              {attempt.acceptance.length > 0 && (
                <section aria-label="本次验收记录">
                  <h4>验收记录</h4>
                  <ul>
                    {attempt.acceptance.map((item, index) => (
                      <li key={index}>{item}</li>
                    ))}
                  </ul>
                </section>
              )}
              <details
                className="delivery-run-evidence"
                key={attemptKey(attempt)}
              >
                <summary>技术凭证</summary>
                {attempt.exitCode !== null && <p>退出码 {attempt.exitCode}</p>}
                {attempt.commit && (
                  <p>
                    提交 <code>{attempt.commit}</code>
                  </p>
                )}
                {attempt.outputDigest && (
                  <p>
                    输出摘要 <code>{attempt.outputDigest}</code>
                  </p>
                )}
                {attempt.exitCode === null &&
                  !attempt.commit &&
                  !attempt.outputDigest && <p>尚无已保存的凭证。</p>}
              </details>
            </>
          ) : (
            <p className="delivery-empty">
              {attempts.length ? "没有匹配的执行记录。" : "暂无执行记录。"}
            </p>
          )}
        </section>
      </div>
    </dialog>
  );
}
