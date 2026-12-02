import { useEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import AcpRichText from "./acp/AcpRichText";
import DeliveryIcon from "./DeliveryIcon";
import {
  DiscussionMessageCard,
  type DiscussionMessage,
  type DiscussionView,
  type ReplyTo,
} from "./DeliveryDiscussion";

export interface DeliveryAttempt {
  step: string;
  number: number;
  runner: string;
  outcome: string;
  timestamp: string;
  base?: string;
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

export function AttemptTime({ timestamp }: { timestamp: string }) {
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
  messages = [],
  onReply,
  replyTo,
  composer,
}: {
  attempts: DeliveryAttempt[];
  onOpen: (key: string) => void;
  messages?: DiscussionMessage[];
  onReply?: (target: ReplyTo, label: string) => void;
  replyTo?: ReplyTo | null;
  composer?: ReactNode;
}) {
  const entries = [
    ...attempts.map((attempt) => ({
      key: `run:${attemptKey(attempt)}`,
      time: attempt.timestamp,
      attempt,
      message: null,
    })),
    ...messages
      .filter((message) => !message.replyTo)
      .map((message) => ({
        key: `message:${message.id}`,
        time: message.at,
        attempt: null,
        message,
      })),
  ].sort((a, b) => Date.parse(a.time) - Date.parse(b.time));
  return entries.map((entry) => {
    if (entry.message) {
      const message = entry.message;
      const replying = replyTo?.kind === "message" && replyTo.id === message.id;
      return (
        <DiscussionMessageCard
          key={entry.key}
          message={message}
          onReply={
            !replying && onReply
              ? () =>
                  onReply({ kind: "message", id: message.id }, "本机用户的留言")
              : undefined
          }
        >
          {messages
            .filter(
              (reply) =>
                reply.replyTo?.kind === "message" &&
                reply.replyTo.id === message.id,
            )
            .map((reply) => (
              <DiscussionMessageCard key={reply.id} message={reply} />
            ))}
          {replying && composer}
        </DiscussionMessageCard>
      );
    }
    const attempt = entry.attempt!;
    const replying =
      replyTo?.kind === "run" &&
      replyTo.step === attempt.step &&
      replyTo.number === attempt.number;
    const replies = messages.filter(
      (message) =>
        message.replyTo?.kind === "run" &&
        message.replyTo.step === attempt.step &&
        message.replyTo.number === attempt.number,
    );
    return (
      <article className="delivery-activity-item" key={attemptKey(attempt)}>
        {(attempt.summary || replies.length > 0 || onReply) && (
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
            {replies.map((message) => (
              <DiscussionMessageCard key={message.id} message={message} />
            ))}
            {replying
              ? composer
              : onReply && (
                  <button
                    type="button"
                    className="delivery-reply"
                    onClick={() =>
                      onReply(
                        {
                          kind: "run",
                          step: attempt.step,
                          number: attempt.number,
                        },
                        `${attempt.runner} · ${attemptTitle(attempt)}第 ${attempt.number} 轮`,
                      )
                    }
                  >
                    回复…
                  </button>
                )}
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
    );
  });
}

const toolNames = {
  command: "命令执行",
  mcp: "MCP 工具",
  fileChange: "文件变更",
  webSearch: "网页搜索",
  collaboration: "协作工具",
};
const phases = {
  started: "开始",
  updated: "更新",
  completed: "完成",
  failed: "失败",
};
const artifactNames = {
  plan: "方案版本",
  patch: "补丁清单",
  commit: "提交",
  review: "复核记录",
  testReceipt: "测试回执",
};
const failures = {
  start: "启动失败",
  input: "输入失败",
  timeout: "执行超时",
  outputLimit: "输出超过上限",
  outputRead: "输出读取失败",
  nonZero: "非零退出",
  descendants: "子进程未结束",
  stopUnconfirmed: "停止待核实",
  stopRequested: "已按请求停止",
  stopRequestUnconfirmed: "停止请求待核实",
  stopRequestUnrecorded: "停止回执缺失",
  startIdentityUnrecorded: "启动身份未确认",
};
type TraceEvent =
  | { kind: "started"; pid: number }
  | { kind: "tool"; tool: keyof typeof toolNames; phase: keyof typeof phases }
  | {
      kind: "exit";
      code: number | null;
      elapsedMs: number | null;
      outputDigest: string;
    }
  | { kind: "processError"; reason: keyof typeof failures }
  | {
      kind: "artifact";
      artifact: keyof typeof artifactNames;
      digest: string;
      count: number | null;
    };
type TraceRequest = {
  scope: string;
  taskId: string;
  step: string;
  number: number;
  timestamp: string;
  base: string;
};
type Trace = {
  schema: number;
  identity: { request: TraceRequest; generation: number; contract: string };
  planVersion: string | null;
  tools: "awaitingOutput" | "observed" | "partial" | "unavailable";
  omittedTools: number;
  events: { sequence: number; at: string | null; event: TraceEvent }[];
};
type TraceView = { request: TraceRequest; trace: Trace | null };
const fullHash = /^[0-9a-f]{64}$/;
const sha = /^[0-9a-f]{40}$/;
const natural = (n: unknown): n is number =>
  typeof n === "number" && Number.isSafeInteger(n) && n >= 0;
const matchesRequest = (a: TraceRequest | undefined, b: TraceRequest) =>
  !!a &&
  a.scope === b.scope &&
  a.taskId === b.taskId &&
  a.step === b.step &&
  a.number === b.number &&
  a.base === b.base &&
  a.timestamp === b.timestamp;
function validEvent(event: TraceEvent): boolean {
  switch (event.kind) {
    case "started":
      return natural(event.pid) && event.pid > 0;
    case "tool":
      return (
        Object.hasOwn(toolNames, event.tool) &&
        Object.hasOwn(phases, event.phase)
      );
    case "exit":
      return (
        (event.code === null || Number.isSafeInteger(event.code)) &&
        (event.elapsedMs === null || natural(event.elapsedMs)) &&
        typeof event.outputDigest === "string" &&
        fullHash.test(event.outputDigest)
      );
    case "processError":
      return Object.hasOwn(failures, event.reason);
    case "artifact":
      return (
        Object.hasOwn(artifactNames, event.artifact) &&
        typeof event.digest === "string" &&
        (event.artifact === "commit" ? sha : fullHash).test(event.digest) &&
        (event.count === null || natural(event.count))
      );
    default:
      return false;
  }
}
function readTrace(
  view: TraceView,
  request: TraceRequest,
  receipt: Pick<DeliveryAttempt, "exitCode" | "outputDigest" | "commit">,
) {
  if (!matchesRequest(view?.request, request))
    throw new Error("轨迹回执属于另一轮执行");
  const t = view.trace;
  if (t === null) return null;
  if (
    !t ||
    t.schema !== 1 ||
    !matchesRequest(t.identity?.request, request) ||
    !natural(t.identity?.generation) ||
    !fullHash.test(t.identity.contract) ||
    (t.planVersion !== null && !fullHash.test(t.planVersion)) ||
    !natural(t.omittedTools) ||
    !["awaitingOutput", "observed", "partial", "unavailable"].includes(
      t.tools,
    ) ||
    !Array.isArray(t.events) ||
    t.events.some(
      (r, i) =>
        !r ||
        r.sequence !== i + 1 ||
        !r.event ||
        !validEvent(r.event) ||
        (r.event.kind === "tool"
          ? r.at !== null
          : typeof r.at !== "string" || !Number.isFinite(Date.parse(r.at))),
    )
  ) {
    throw new Error("执行轨迹版本或事件记录损坏");
  }
  for (const { event } of t.events) {
    if (
      (event.kind === "exit" &&
        ((receipt.exitCode != null &&
          (receipt.exitCode === -1 ? null : receipt.exitCode) !== event.code) ||
          (receipt.outputDigest &&
            receipt.outputDigest !== event.outputDigest))) ||
      (event.kind === "artifact" &&
        event.artifact === "commit" &&
        receipt.commit &&
        receipt.commit !== event.digest)
    ) {
      throw new Error("轨迹与本轮已保存的退出或提交回执不一致");
    }
  }
  return t;
}
function eventText(event: TraceEvent): string {
  switch (event.kind) {
    case "started":
      return "进程已创建 · PID " + event.pid;
    case "tool":
      return toolNames[event.tool] + " · " + phases[event.phase];
    case "exit":
      return (
        "进程退出 · " +
        (event.code === null ? "退出码未知" : "退出码 " + event.code)
      );
    case "processError":
      return "进程回执 · " + failures[event.reason];
    case "artifact":
      return (
        artifactNames[event.artifact] +
        (event.count === null ? "" : " · " + event.count + " 项")
      );
  }
}
const traceClock = new Intl.DateTimeFormat("zh-CN", {
  timeZone: "Asia/Shanghai",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
});

function RunTimeline({
  attempt,
  context,
}: {
  attempt: DeliveryAttempt;
  context?: { scope: string; taskId: string };
}) {
  const { scope, taskId } = context ?? {};
  const {
    step,
    number,
    timestamp,
    base,
    outcome,
    exitCode,
    commit,
    outputDigest,
  } = attempt;
  const [trace, setTrace] = useState<Trace | null | undefined>(undefined);
  const lastGood = useRef<Trace | null>(null);
  const [error, setError] = useState("");
  const [query, setQuery] = useState("");
  const [retry, setRetry] = useState(0);
  const available = !!scope && !!taskId && !!base;
  useEffect(() => {
    if (!scope || !taskId || !base) return;
    let visible = true;
    let timer: number | undefined;
    const request = { scope, taskId, step, number, timestamp, base };
    const load = async () => {
      try {
        const data = readTrace(
          await invoke<TraceView>("delivery_run_trace", { request }),
          request,
          { exitCode, outputDigest, commit },
        );
        if (visible) {
          if (
            lastGood.current &&
            (!data ||
              data.events.length < lastGood.current.events.length ||
              data.identity.generation !==
                lastGood.current.identity.generation ||
              data.identity.contract !== lastGood.current.identity.contract ||
              data.planVersion !== lastGood.current.planVersion ||
              lastGood.current.events.some(
                (row, i) =>
                  JSON.stringify(row) !== JSON.stringify(data.events[i]),
              ))
          ) {
            throw new Error("轨迹文件缺失、变化或回退，已保留上次读取的事件");
          }
          lastGood.current = data;
          setTrace(data);
          setError("");
        }
      } catch (reason) {
        if (visible)
          setError(reason instanceof Error ? reason.message : String(reason));
      }
      if (visible && (outcome === "running" || outcome === "processing"))
        timer = window.setTimeout(() => void load(), 3000);
    };
    void load();
    return () => {
      visible = false;
      window.clearTimeout(timer);
    };
  }, [
    scope,
    taskId,
    base,
    step,
    number,
    timestamp,
    outcome,
    exitCode,
    commit,
    outputDigest,
    retry,
  ]);
  const elapsed = trace?.events
    .map((r) => r.event)
    .find((e) => e.kind === "exit")?.elapsedMs;
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const rows =
    trace?.events.filter(({ event }) => {
      const detail =
        event.kind === "exit"
          ? event.outputDigest
          : event.kind === "artifact"
            ? event.digest
            : "";
      const text = (eventText(event) + " " + detail).toLowerCase();
      return terms.every((term) => text.includes(term));
    }) ?? [];
  const toolsSeen = trace?.events.some((r) => r.event.kind === "tool");
  return (
    <section className="delivery-trace" aria-label="本轮执行轨迹">
      <header>
        <h4>执行轨迹</h4>
        {available && (
          <button type="button" onClick={() => setRetry((n) => n + 1)}>
            刷新轨迹
          </button>
        )}
      </header>
      <dl className="delivery-trace-metrics">
        <div>
          <dt>进程耗时</dt>
          <dd>{elapsed == null ? "未知" : elapsed + " ms"}</dd>
        </div>
        <div>
          <dt>费用</dt>
          <dd>未知</dd>
        </div>
      </dl>
      {error && <p role="alert">{error}</p>}
      {!error && (!available || trace === null) && (
        <p>本轮缺少已保存的执行轨迹。</p>
      )}
      {!error && available && trace === undefined && (
        <p role="status">正在读取轨迹…</p>
      )}
      {trace && (
        <>
          {trace.events.length > 0 && (
            <label className="delivery-trace-search">
              <DeliveryIcon name="search" />
              <input
                type="search"
                aria-label="搜索本轮轨迹"
                placeholder="搜索工具、产物或错误…"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </label>
          )}
          {!trace.events.some((r) => r.event.kind === "started") && (
            <p>缺少进程创建回执。</p>
          )}
          {!trace.events.some((r) => r.event.kind === "exit") && (
            <p>尚无进程退出时间回执。</p>
          )}
          {trace.tools === "partial" && (
            <p>
              工具事件不完整。
              {trace.omittedTools > 0 &&
                "另有 " + trace.omittedTools + " 条超出保存上限。"}
            </p>
          )}
          {trace.tools === "unavailable" && <p>此执行方式未取得工具事件。</p>}
          {trace.tools === "awaitingOutput" && (
            <p>
              {outcome === "running" || outcome === "processing"
                ? "等待 CLI 输出回执。"
                : "缺少本轮 CLI 工具事件回执。"}
            </p>
          )}
          {trace.tools === "observed" && !toolsSeen && (
            <p>CLI 回执中没有工具事件。</p>
          )}
          {terms.length > 0 && !rows.length && <p>没有匹配的轨迹事件。</p>}
          <ol aria-label="轨迹事件">
            {rows.map(({ sequence, at, event }) => (
              <li key={sequence}>
                <span>{eventText(event)}</span>
                {at && (
                  <time dateTime={at} title={at}>
                    {traceClock.format(new Date(at))}
                  </time>
                )}
                {event.kind === "artifact" && <code>{event.digest}</code>}
                {event.kind === "exit" && <code>{event.outputDigest}</code>}
              </li>
            ))}
          </ol>
        </>
      )}
    </section>
  );
}

export function DeliveryRunDialog({
  title,
  attempts,
  selectedKey,
  onSelect,
  onClose,
  discussion,
  traceContext,
}: {
  title: string;
  attempts: DeliveryAttempt[];
  selectedKey: string | null;
  onSelect: (key: string) => void;
  onClose: () => void;
  discussion?: DiscussionView;
  traceContext?: { scope: string; taskId: string };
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
  const input = discussion?.inputs.find(
    (item) => item.step === attempt?.step && item.number === attempt?.number,
  );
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
              <RunTimeline
                key={JSON.stringify([
                  traceContext?.scope,
                  traceContext?.taskId,
                  attempt.step,
                  attempt.number,
                  attempt.timestamp,
                  attempt.base,
                ])}
                attempt={attempt}
                context={traceContext}
              />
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
              {input && (
                <section aria-label="执行前讨论快照">
                  <h4>执行前讨论快照</h4>
                  <p className="delivery-property-empty">
                    这些留言已纳入本轮启动前保存的输入；不表示 Agent 已阅读。
                  </p>
                  {discussion?.messages
                    .filter((message) => input.messageIds.includes(message.id))
                    .map((message) => (
                      <DiscussionMessageCard
                        key={message.id}
                        message={message}
                      />
                    ))}
                </section>
              )}
              <details
                className="delivery-run-evidence"
                key={attemptKey(attempt)}
              >
                <summary>技术凭证</summary>
                {attempt.exitCode !== null && (
                  <p>
                    退出码 {attempt.exitCode === -1 ? "未知" : attempt.exitCode}
                  </p>
                )}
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
