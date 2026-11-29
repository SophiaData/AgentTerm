import { useEffect, useRef, useState } from "react";
import type { Project } from "./projects/types";

async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  const { invoke: call } = await import("@tauri-apps/api/core");
  return call<T>(command, args);
}

type Action =
  | "confirmPlan"
  | "approveRelease"
  | "recordPublication"
  | "recheck"
  | "retryExited"
  | "republishPlan"
  | "abandon";

type Stage = keyof typeof stages;

const stages = {
  plan: "正在制定方案",
  planApproval: "等待确认开工方案",
  build: "开发与自验",
  unit: "自动化测试",
  review: "独立对接复核",
  integration: "集成测试",
  report: "正在回写 Issue",
  releaseApproval: "等待人工上线审批",
  approved: "已批准，等待手动发布",
  released: "已记录手动发布",
  abandoned: "已结束",
};

const outcomes: Record<string, string> = {
  running: "运行中",
  processing: "正在核实产物",
  passed: "通过",
  failed: "失败",
  interrupted: "已停止",
  uncertain: "待核实",
};

interface Entry {
  id: string;
  planVersion: string | null;
  task: {
    source: { title: string; note: string; url: string };
    eligible: boolean;
    registration: {
      state: "pending" | "posting" | "ambiguous" | "linked";
      issue?: { number: number; closed: boolean; url: string };
    };
    flow: {
      stage: Stage;
      revision: number;
      head: string;
      projectId: string;
      item: string | null;
      hold: string | null;
      disposition: string | null;
      plan: {
        interfaceContract: string;
        items: {
          id: string;
          role: string;
          instruction: string;
          paths: string[];
          acceptance: string[];
        }[];
        acceptance: string[];
      } | null;
      attempts: {
        step: string;
        number: number;
        runner: string;
        outcome: string;
        summary: string;
        acceptance: string[];
        exitCode: number | null;
        commit: string | null;
        outputDigest: string | null;
      }[];
    } | null;
  };
}

interface View {
  supported: boolean;
  enabled: boolean;
  configPath: string;
  paused: boolean;
  lastScanSlot: number | null;
  error: string | null;
  active: Entry | null;
  entries: Entry[];
}

function Links({
  entry,
  onError,
}: {
  entry: Entry;
  onError: (message: string) => void;
}) {
  const { issue } = entry.task.registration;
  return (
    <div className="delivery-links">
      <button
        type="button"
        className="ghost-button"
        onClick={() =>
          void invoke("open_delivery_link", {
            id: entry.id,
            issue: false,
          }).catch((error: unknown) => onError(String(error)))
        }
      >
        钉钉原单
      </button>
      {issue && (
        <button
          type="button"
          className="ghost-button"
          onClick={() =>
            void invoke("open_delivery_link", {
              id: entry.id,
              issue: true,
            }).catch((error: unknown) => onError(String(error)))
          }
        >
          Issue #{issue.number}
          {issue.closed ? "（已关闭）" : ""}
        </button>
      )}
      {entry.task.flow &&
        ["releaseApproval", "approved", "released"].includes(
          entry.task.flow.stage,
        ) && (
          <button
            className="ghost-button"
            type="button"
            onClick={() => {
              const commit = entry.task.flow?.head;
              if (commit)
                void invoke("reveal_delivery_worktree", {
                  id: entry.id,
                  commit,
                }).catch((error: unknown) => onError(String(error)));
            }}
          >
            打开交付目录
          </button>
        )}
    </div>
  );
}

export default function TeambitionDelivery({
  projects,
  onChooseProject,
}: {
  projects: Project[];
  onChooseProject: (project: Project) => void;
}) {
  const [view, setView] = useState<View>();
  const [readError, setReadError] = useState("");
  const [actionError, setActionError] = useState("");
  const [busy, setBusy] = useState(false);
  const [detail, setDetail] = useState("");
  const requestId = useRef(0);
  const inFlight = useRef(false);
  const mounted = useRef(false);
  const refresh = async () => {
    const id = ++requestId.current;
    try {
      const next = await invoke<View>("delivery_view");
      if (!mounted.current || id !== requestId.current) return;
      setView(next);
      setReadError("");
    } catch (error) {
      if (mounted.current && id === requestId.current)
        setReadError(String(error));
    }
  };
  useEffect(() => {
    mounted.current = true;
    const unsub = import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen("teambition-delivery-changed", () => void refresh()),
      )
      .catch(() => undefined);
    window.addEventListener("focus", refresh);
    void refresh();
    return () => {
      window.removeEventListener("focus", refresh);
      mounted.current = false;
      void unsub.then((stop) => stop?.());
      requestId.current += 1;
    };
  }, []);

  const entry = view?.active;
  const flow = entry?.task.flow;
  const act = async (action: Action, target: string) => {
    if (!entry || !flow || inFlight.current || readError) return;
    inFlight.current = true;
    setBusy(true);
    setActionError("");
    try {
      await invoke("delivery_action", {
        request: {
          id: entry.id,
          revision: flow.revision,
          target,
          action,
          detail,
        },
      });
      setDetail("");
    } catch (error) {
      setActionError(String(error));
    } finally {
      await refresh();
      inFlight.current = false;
      setBusy(false);
    }
  };

  if (!view)
    return readError ? <p role="alert">读取接单状态失败。{readError}</p> : null;
  if (!view.supported) return null;
  const disabled = busy || !!readError || !view.enabled;
  const healthy =
    entry?.task.eligible && !!entry.task.registration.issue && !flow?.hold;
  const project = projects.find((item) => item.id === flow?.projectId);
  const queue = view.entries.filter(
    (item) => !["released", "abandoned"].includes(item.task.flow?.stage ?? ""),
  );
  const archive = view.entries.filter((item) =>
    ["released", "abandoned"].includes(item.task.flow?.stage ?? ""),
  );

  return (
    <section className="task-card delivery-card" aria-label="Teambition 接单">
      <div className="task-heading">
        <h2>Teambition 接单</h2>
        <button
          className="ghost-button"
          type="button"
          onClick={() => void refresh()}
        >
          刷新接单状态
        </button>
      </div>
      <p className="sync-status" role="status">
        {view.enabled
          ? view.paused
            ? "夜间暂停 · 北京时间 08:00 恢复"
            : view.lastScanSlot === null
              ? "等待首次接单核对"
              : `上次完成 ${new Date(view.lastScanSlot * 3_600_000).toLocaleString("zh-CN", { timeZone: "Asia/Shanghai", hour12: false })}（北京时间）`
          : "接单尚未启用"}
      </p>
      {!view.enabled && (
        <p>
          本机配置 <code>{view.configPath}</code>
        </p>
      )}
      {(readError || actionError || view.error) && (
        <div role="alert" className="feedback feedback-error">
          {readError || actionError || view.error}
        </div>
      )}
      {entry && flow && (
        <div className="delivery-entry">
          <div className="task-heading">
            <h3>{entry.task.source.title}</h3>
            <span className="occupancy">
              {flow.hold ? "已挂起" : stages[flow.stage]}
            </span>
          </div>
          <Links entry={entry} onError={setActionError} />
          {project && (
            <button
              className="ghost-button"
              type="button"
              onClick={() => onChooseProject(project)}
            >
              打开所属项目会话
            </button>
          )}
          {flow.hold && <p role="alert">{flow.hold}</p>}
          {!entry.task.eligible && (
            <p role="alert">原子任务已改派、完成或不在本次接单范围。</p>
          )}
          {entry.task.registration.state === "ambiguous" && (
            <p role="alert">Issue 登记待核实。</p>
          )}
          <p>
            提交 <code>{flow.head}</code>
          </p>
          <div className="delivery-links">
            {flow.stage === "planApproval" && healthy && entry.planVersion && (
              <>
                <button
                  type="button"
                  className="primary-button"
                  disabled={disabled}
                  onClick={() =>
                    void act("confirmPlan", entry.planVersion ?? "")
                  }
                >
                  确认这版方案
                </button>
                <button
                  type="button"
                  className="ghost-button"
                  disabled={disabled}
                  onClick={() =>
                    void act("republishPlan", entry.planVersion ?? "")
                  }
                >
                  退回方案
                </button>
              </>
            )}
            {flow.stage === "releaseApproval" && healthy && (
              <button
                type="button"
                className="primary-button"
                disabled={disabled}
                onClick={() => void act("approveRelease", flow.head)}
              >
                批准这个提交上线
              </button>
            )}
          </div>
          {flow.item && (
            <p>
              当前工作项 <code>{flow.item}</code>
            </p>
          )}
          {entry.task.source.note && (
            <details>
              <summary>原任务说明</summary>
              <p>{entry.task.source.note}</p>
            </details>
          )}
          {flow.plan && (
            <details open={flow.stage === "planApproval"}>
              <summary>方案与验收清单</summary>
              <p>
                版本 <code>{entry.planVersion}</code>
              </p>
              <p>{flow.plan.interfaceContract}</p>
              <ol>
                {flow.plan.items.map((item) => (
                  <li key={item.id}>
                    <strong>
                      {item.id} · {item.role === "frontend" ? "前端" : "后端"}
                    </strong>
                    <p>{item.instruction}</p>
                    <p>{item.paths.join("、")}</p>
                    <ul>
                      {item.acceptance.map((check, index) => (
                        <li key={index}>{check}</li>
                      ))}
                    </ul>
                  </li>
                ))}
              </ol>
              <ul>
                {flow.plan.acceptance.map((check, index) => (
                  <li key={index}>{check}</li>
                ))}
              </ul>
            </details>
          )}
          {flow.attempts.length > 0 && (
            <details open={flow.stage === "releaseApproval" || !!flow.hold}>
              <summary>执行与验收记录（{flow.attempts.length}）</summary>
              <ol>
                {[...flow.attempts].reverse().map((attempt) => (
                  <li key={`${attempt.step}-${attempt.number}`}>
                    <strong>
                      {attempt.step} · 第 {attempt.number} 轮 · {attempt.runner}{" "}
                      · {outcomes[attempt.outcome]}
                    </strong>
                    <p>{attempt.summary}</p>
                    {attempt.acceptance.length > 0 && (
                      <ul>
                        {attempt.acceptance.map((item, index) => (
                          <li key={index}>{item}</li>
                        ))}
                      </ul>
                    )}
                    {attempt.exitCode !== null && (
                      <p>退出码 {attempt.exitCode}</p>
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
                  </li>
                ))}
              </ol>
            </details>
          )}
          <div className="delivery-links">
            {flow.hold && (
              <button
                type="button"
                className="ghost-button"
                disabled={disabled}
                onClick={() => void act("recheck", flow.head)}
              >
                重新核实旧执行
              </button>
            )}
            {flow.hold && flow.attempts.at(-1)?.outcome === "uncertain" && (
              <button
                type="button"
                className="ghost-button"
                disabled={disabled}
                onClick={() => void act("retryExited", flow.head)}
              >
                核实退出后重试原步骤
              </button>
            )}
          </div>
          {(flow.stage === "approved" || flow.hold || !entry.task.eligible) && (
            <div className="delivery-entry">
              <label>
                {flow.stage === "approved" ? "手动发布记录" : "结束原因"}
                <input
                  value={detail}
                  maxLength={170}
                  onChange={(event) => setDetail(event.target.value)}
                />
              </label>
              {flow.stage === "approved" && !flow.hold && (
                <button
                  className="primary-button"
                  type="button"
                  disabled={disabled || !detail.trim()}
                  onClick={() => void act("recordPublication", flow.head)}
                >
                  记录已手动发布并释放
                </button>
              )}
              {(flow.hold || !entry.task.eligible) && (
                <button
                  className="ghost-button"
                  type="button"
                  disabled={disabled || !detail.trim()}
                  onClick={() => void act("abandon", flow.head)}
                >
                  结束任务并释放
                </button>
              )}
            </div>
          )}
        </div>
      )}
      <details open={queue.length > 0}>
        <summary>待接手（{queue.length}）</summary>
        <ul>
          {queue.map((item) => (
            <li key={item.id}>
              {item.task.source.title} ·{" "}
              {item.task.registration.state === "ambiguous"
                ? "Issue 待核实"
                : item.task.registration.state === "linked"
                  ? "排队"
                  : "等待登记"}
              <Links entry={item} onError={setActionError} />
            </li>
          ))}
        </ul>
      </details>
      {archive.length > 0 && (
        <details>
          <summary>已结束（{archive.length}）</summary>
          <ul>
            {archive.map((item) => (
              <li key={item.id}>
                {item.task.source.title} · {item.task.flow?.disposition}
                <Links entry={item} onError={setActionError} />
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}
