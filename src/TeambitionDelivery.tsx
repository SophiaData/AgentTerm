import { useEffect, useRef, useState } from "react";
import type { Project } from "./projects/types";
import { phaseLabels } from "./workbenchState";
import DeliverySetup, { type DeliverySettings } from "./DeliverySetup";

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
  observedOnly: boolean;
  task: {
    source: { title: string; note: string; url: string };
    eligible: boolean;
    registrationError?: string;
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
  settings: DeliverySettings | null;
  configError: string | null;
  scanError: string | null;
  scanning: boolean;
  paused: boolean;
  lastScanSlot: number | null;
  lastScanAt: string | null;
  error: string | null;
  ledgerError: string | null;
  occupancy: {
    managed: boolean;
    phase: string;
    title: string | null;
    recoveryRequired: boolean;
  } | null;
  active: Entry | null;
  entries: Entry[];
}

type Lookup = { id: string; title: string | null; reason: string };

const beijingTime = new Intl.DateTimeFormat("zh-CN", {
  timeZone: "Asia/Shanghai",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hourCycle: "h23",
});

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
  onOpenManual,
}: {
  projects: Project[];
  onChooseProject: (project: Project) => void;
  onOpenManual?: () => void;
}) {
  const [view, setView] = useState<View>();
  const [readError, setReadError] = useState("");
  const [actionError, setActionError] = useState("");
  const [busy, setBusy] = useState(false);
  const [detail, setDetail] = useState("");
  const [editing, setEditing] = useState(false);
  const [lookupInput, setLookupInput] = useState("");
  const [lookup, setLookup] = useState<Lookup>();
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
  const run = async (work: () => Promise<void>) => {
    if (inFlight.current || readError) return;
    inFlight.current = true;
    setBusy(true);
    setActionError("");
    try {
      await work();
    } catch (error) {
      setActionError(String(error));
    } finally {
      await refresh();
      inFlight.current = false;
      setBusy(false);
    }
  };
  const act = (action: Action, target: string) => {
    if (!entry || !flow) return;
    return run(async () => {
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
    });
  };

  if (!view)
    return readError ? (
      <section className="task-card delivery-card">
        <p role="alert">读取接单状态失败。{readError}</p>
        <button
          type="button"
          className="ghost-button"
          onClick={() => void refresh()}
        >
          重新读取接单状态
        </button>
      </section>
    ) : (
      <p className="sync-status" role="status">
        正在读取接单状态…
      </p>
    );
  if (!view.supported)
    return <p className="sync-status">Teambition 接单在 Windows 可用。</p>;
  const { settings, occupancy } = view;
  const controlsBusy = busy || !!readError;
  const disabled =
    controlsBusy ||
    !view.enabled ||
    !!settings?.previewOnly ||
    !!view.ledgerError;
  const healthy =
    entry?.task.eligible && !!entry.task.registration.issue && !flow?.hold;
  const project = projects.find((item) => item.id === flow?.projectId);
  const queue = view.entries.filter(
    (item) => !["released", "abandoned"].includes(item.task.flow?.stage ?? ""),
  );
  const archive = view.entries.filter((item) =>
    ["released", "abandoned"].includes(item.task.flow?.stage ?? ""),
  );
  const found =
    lookup &&
    (entry?.id === lookup.id
      ? entry
      : view.entries.find((item) => item.id === lookup.id));
  const lastRun = flow?.attempts.at(-1);
  const scanTime =
    view.lastScanAt ??
    (view.lastScanSlot === null ? null : view.lastScanSlot * 3_600_000);
  const status = view.configError
    ? "接单配置需修复"
    : !settings
      ? "尚未配置接单来源"
      : !view.enabled
        ? "扫描已暂停"
        : view.paused
          ? "夜间暂停，08:00 恢复"
          : view.scanning
            ? "正在扫描 Teambition"
            : view.scanError
              ? "扫描失败"
              : settings.previewOnly
                ? "只读预览"
                : "自动接单已启用";
  const queueStatus = (item: Entry) => {
    if (!item.task.eligible) return "来源已变更，待核实";
    if (item.task.registration.state === "ambiguous") return "Issue 待核实";
    if (settings?.previewOnly) return "已发现，等待启用自动接单";
    if (item.observedOnly) return "已发现，等待核对 Issue";
    if (item.task.registration.state === "linked") return "排队";
    return item.task.registration.state === "posting"
      ? "正在登记或核实 Issue"
      : "等待登记 Issue";
  };

  return (
    <section className="task-card delivery-card" aria-label="Teambition 接单">
      <div className="delivery-heading">
        <h2>Teambition 接单</h2>
        <strong className="delivery-status" role="status">
          {status}
        </strong>
      </div>
      {settings && (
        <dl className="delivery-overview">
          <div>
            <dt>接单人</dt>
            <dd>{settings.sourceExecutor}</dd>
          </div>
          <div>
            <dt>GitHub 仓库</dt>
            <dd>{settings.githubRepo}</dd>
          </div>
          <div>
            <dt>范围</dt>
            <dd>
              {settings.onlyTaskIds.length
                ? `指定 ${settings.onlyTaskIds.length} 张子任务`
                : "本人未完成子任务"}
            </dd>
          </div>
          <div>
            <dt>上次读取</dt>
            <dd>
              {scanTime === null
                ? "尚未扫描"
                : `${beijingTime.format(new Date(scanTime))}（北京）`}
            </dd>
          </div>
        </dl>
      )}
      <div className="delivery-links">
        {settings && view.enabled && (
          <button
            type="button"
            className="primary-button"
            disabled={controlsBusy || view.paused || view.scanning}
            onClick={() => void run(() => invoke<void>("scan_delivery_now"))}
          >
            {view.scanning ? "扫描中…" : "立即扫描"}
          </button>
        )}
        {settings && (
          <button
            type="button"
            className="ghost-button"
            disabled={controlsBusy || view.scanning}
            onClick={() =>
              void run(() =>
                invoke<void>("set_delivery_enabled", {
                  version: settings.version,
                  enabled: !view.enabled,
                }),
              )
            }
          >
            {view.enabled ? "暂停接单" : "恢复接单"}
          </button>
        )}
        {!view.configError && settings && (
          <button
            type="button"
            className="ghost-button"
            disabled={controlsBusy || view.scanning}
            aria-expanded={editing}
            onClick={() => setEditing((previous) => !previous)}
          >
            接单设置
          </button>
        )}
        <button
          className="ghost-button"
          type="button"
          onClick={() => {
            setActionError("");
            void refresh();
          }}
        >
          刷新接单状态
        </button>
      </div>
      {!view.configError && (editing || !settings) && (
        <DeliverySetup
          key={settings?.version ?? "first-setup"}
          projects={projects}
          settings={settings}
          busy={controlsBusy || view.scanning}
          onSave={(request) =>
            void run(async () => {
              await invoke("setup_delivery", { request });
              setLookup(undefined);
              setEditing(false);
            })
          }
        />
      )}
      {view.configError && (
        <p>
          本机配置 <code>{view.configPath}</code>
        </p>
      )}
      {[
        readError,
        actionError,
        view.configError,
        view.scanError,
        view.error,
        view.ledgerError,
      ]
        .filter(
          (reason, index, reasons) =>
            reason && reasons.indexOf(reason) === index,
        )
        .map((reason) => (
          <p key={reason} role="alert" className="feedback feedback-error">
            {reason}
          </p>
        ))}
      {settings && (
        <form
          className="delivery-lookup"
          onSubmit={(event) => {
            event.preventDefault();
            void run(async () => {
              setLookup(undefined);
              const search = await invoke<Lookup>("lookup_delivery_task", {
                input: lookupInput,
              });
              setLookup(search);
            });
          }}
        >
          <label>
            Teambition 链接或任务 ID
            <input
              value={lookupInput}
              onChange={(event) => {
                setLookupInput(event.target.value);
                setLookup(undefined);
              }}
              maxLength={512}
              disabled={busy}
            />
          </label>
          <button
            type="submit"
            className="ghost-button"
            disabled={
              controlsBusy ||
              view.paused ||
              view.scanning ||
              !lookupInput.trim()
            }
          >
            查找任务
          </button>
        </form>
      )}
      {lookup && (
        <p className="delivery-search-result" role="status">
          {lookup.title && <strong>{lookup.title} · </strong>}
          {found
            ? found.id === entry?.id
              ? `${flow?.hold ? "已挂起" : flow ? stages[flow.stage] : "正在接手"}`
              : queueStatus(found)
            : lookup.reason}
        </p>
      )}
      <div className="delivery-occupancy">
        <h3>当前执行位置</h3>
        {!occupancy ? (
          <p>{view.ledgerError ? "占用状态待核实" : "空闲"}</p>
        ) : !occupancy.managed ? (
          <>
            <p>
              <strong>{occupancy.title ?? "本地手动任务"}</strong>
            </p>
            <p>
              {occupancy.recoveryRequired
                ? "重启后待核实"
                : (phaseLabels[occupancy.phase] ?? occupancy.phase)}
              。接单队列等待此任务释放。
            </p>
            {onOpenManual && (
              <button
                type="button"
                className="ghost-button"
                onClick={onOpenManual}
              >
                查看本地任务
              </button>
            )}
          </>
        ) : (
          !entry && <p>正在读取已接手的任务，保留原占用。</p>
        )}
      </div>
      {entry && flow && (
        <div className="delivery-entry">
          <div className="task-heading">
            <h3>{entry.task.source.title}</h3>
            <span className="occupancy">
              {flow.hold ? "已挂起" : stages[flow.stage]}
            </span>
          </div>
          <Links entry={entry} onError={setActionError} />
          {!flow.hold &&
            (lastRun?.outcome === "running" ||
              lastRun?.outcome === "processing" ||
              (flow.stage === "plan" && settings)) && (
              <p>
                {lastRun &&
                (lastRun.outcome === "running" ||
                  lastRun.outcome === "processing")
                  ? `${lastRun.runner} · 第 ${lastRun.number} 轮`
                  : flow.stage === "plan" && settings
                    ? `方案由 ${settings.agents.planner === "claude" ? "Claude Code" : settings.agents.planner === "codex" ? "Codex" : "DSH"} 制定`
                    : null}
              </p>
            )}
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
      <section className="delivery-queue" aria-label="接单队列">
        <h3>接单队列（{queue.length}）</h3>
        {queue.length === 0 && (
          <p>
            {scanTime === null
              ? "扫描后会显示符合条件的子任务。"
              : "当前没有待接手的子任务。"}
          </p>
        )}
        {queue.length > 0 && (
          <ul>
            {queue.map((item) => (
              <li key={item.id}>
                <strong>
                  {item.task.source.title} · {queueStatus(item)}
                </strong>
                {item.task.registrationError && (
                  <p className="delivery-row-error">
                    {item.task.registrationError}
                  </p>
                )}
                {item.task.registration.state === "ambiguous" && (
                  <p className="delivery-row-error">
                    核对 GitHub 关联后点「立即扫描」。
                  </p>
                )}
                <Links entry={item} onError={setActionError} />
              </li>
            ))}
          </ul>
        )}
      </section>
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
