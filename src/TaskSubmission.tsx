import {
  useEffect,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
} from "react";
import DeliveryIcon from "./DeliveryIcon";
import type { DeliverySettings } from "./DeliverySetup";
import "./TaskSubmission.css";

export interface SubmissionInput {
  id: string;
  title: string;
  note: string;
  parentId: string;
  parentTitle?: string;
  typeId: string;
}
export interface Submission {
  input: SubmissionInput;
  status: "pending" | "sending" | "uncertain" | "registered";
  createdAt: string;
  updatedAt: string;
  attempts: number;
  taskId: string | null;
  error: string | null;
}
export interface SubmissionView {
  context: string;
  entries: Submission[];
}
interface Options {
  types: { id: string; name: string; required: string[] }[];
  parents: { id: string; title: string }[];
  nextPageToken: string | null;
}
interface Draft {
  input: SubmissionInput;
  sent: boolean;
  typeName: string;
}
export type SubmissionParent = { id: string; title: string };

async function invoke<T>(
  command: string,
  args: Record<string, unknown>,
): Promise<T> {
  const { invoke: call } = await import("@tauri-apps/api/core");
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      call<T>(command, args),
      new Promise<never>((_, reject) => {
        timer = setTimeout(
          () => reject(new Error("等待回执超时，原请求保留，请核对后重试")),
          10_000,
        );
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

const taskId = /^[a-f0-9]{24}$/;
function parentId(value: string) {
  const trimmed = value.trim();
  if (taskId.test(trimmed)) return trimmed;
  try {
    const url = new URL(trimmed);
    if (
      url.protocol !== "https:" ||
      !["www.teambition.com", "teambition.com"].includes(url.hostname)
    )
      return "";
    const match = /\/task\/([a-f0-9]{24})\/?$/.exec(url.pathname);
    return match?.[1] ?? "";
  } catch {
    return "";
  }
}
function blank(parent?: SubmissionParent): Draft {
  return {
    input: {
      id: crypto.randomUUID().replaceAll("-", ""),
      title: "",
      note: "",
      parentId: parent?.id ?? "",
      ...(parent ? { parentTitle: parent.title } : {}),
      typeId: "",
    },
    sent: false,
    typeName: "",
  };
}
function readDraft(
  key: string,
  parent?: SubmissionParent,
): { draft: Draft; error: string } {
  try {
    const raw = localStorage.getItem(key);
    if (raw === null) return { draft: blank(parent), error: "" };
    const parsed = JSON.parse(raw) as Draft;
    if (
      !parsed ||
      typeof parsed.sent !== "boolean" ||
      typeof parsed.typeName !== "string" ||
      !parsed.input ||
      (parent && parsed.input.parentId !== parent.id) ||
      (parsed.input.parentTitle !== undefined &&
        typeof parsed.input.parentTitle !== "string") ||
      !/^[a-f0-9]{32}$/.test(parsed.input.id) ||
      ![
        parsed.input.title,
        parsed.input.note,
        parsed.input.parentId,
        parsed.input.typeId,
      ].every((v) => typeof v === "string")
    )
      throw new Error("invalid");
    return { draft: parsed, error: "" };
  } catch {
    return {
      draft: blank(parent),
      error: "暂存记录无法读取，保留原记录。请核对登记列表后再新建。",
    };
  }
}
function sameInput(a: SubmissionInput, b: SubmissionInput) {
  return (
    a.id === b.id &&
    a.title === b.title &&
    a.note === b.note &&
    a.parentId === b.parentId &&
    (a.parentTitle ?? "") === (b.parentTitle ?? "") &&
    a.typeId === b.typeId
  );
}

export function registeredIntake(
  entry: Submission,
  settings: DeliverySettings | null,
  paused: boolean,
  enabled: boolean,
) {
  if (entry.status !== "registered") return null;
  if (!settings || !entry.taskId)
    return {
      label: "接单状态待核实",
      detail: "请重新读取接单设置和原单回执。",
      needsSettings: true,
    };
  if (
    settings.onlyTaskIds.length &&
    !settings.onlyTaskIds.includes(entry.taskId)
  )
    return {
      label: "未纳入接单范围",
      detail:
        "当前只接指定子任务。要派发这张单，请在接单设置的限定列表中加入它的子任务 ID。",
      needsSettings: true,
      taskId: entry.taskId,
    };
  if (!enabled)
    return {
      label: "接单已暂停",
      detail: "恢复接单后会在可扫描时段重新检查原单。",
      needsSettings: true,
    };
  if (settings.previewOnly)
    return {
      label: "只读预览",
      detail: "当前只展示扫描结果。需要派工时可在接单设置中启用自动接单。",
      needsSettings: true,
    };
  if (paused)
    return {
      label: "夜间暂停，等待扫描",
      detail: "北京时间 08:00 恢复扫描。",
      needsSettings: false,
    };
  return {
    label: "已登记，等待扫描",
    detail:
      "北京时间 08:00 至 22:00 每小时整点扫描。发现原单后会在这里显示 Issue 登记和接单进度。",
    needsSettings: false,
  };
}

export function submissionStatus(
  entry: Submission,
  settings: DeliverySettings | null,
  paused: boolean,
  enabled: boolean,
) {
  const intake = registeredIntake(entry, settings, paused, enabled);
  if (intake) return intake.label;
  if (entry.attempts >= 3) return "登记已挂起";
  if (entry.status === "uncertain" || entry.status === "sending")
    return "创建回执待核实";
  if (paused) return "夜间暂停，等待登记";
  if (!enabled) return "接单暂停，等待登记";
  return entry.error ? "登记重试中" : "等待登记";
}

export function TaskCreateDialog({
  parent,
  context,
  existing,
  settings,
  paused,
  onClose,
  onCreated,
  onLocalPlan,
}: {
  parent?: SubmissionParent;
  context: string;
  existing: Submission[];
  settings: DeliverySettings;
  paused: boolean;
  onClose: () => void;
  onCreated: (entry: Submission) => void;
  onLocalPlan: () => void;
}) {
  const storageKey = `agentterm-task-create:${context}${parent ? ":child:" + parent.id : ""}`;
  const [initial] = useState(() => readDraft(storageKey, parent));
  const [draft, setDraft] = useState(initial.draft);
  const [error, setError] = useState(initial.error);
  const [storageFailed, setStorageFailed] = useState(!!initial.error);
  const [options, setOptions] = useState<Options | null>(null);
  const [optionError, setOptionError] = useState("");
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [continuous, setContinuous] = useState(false);
  const [parentOpen, setParentOpen] = useState(false);
  const [parentQuery, setParentQuery] = useState("");
  const dialog = useRef<HTMLDialogElement>(null);
  const titleField = useRef<HTMLInputElement>(null);
  const parentTrigger = useRef<HTMLButtonElement>(null);
  const alive = useRef(false);
  const sending = useRef(false);
  const optionsRequest = useRef(0);
  const callbacks = useRef({ onCreated, onClose });
  callbacks.current = { onCreated, onClose };

  useEffect(() => {
    alive.current = true;
    const previous = document.activeElement;
    dialog.current?.showModal();
    return () => {
      alive.current = false;
      optionsRequest.current += 1;
      dialog.current?.close();
      if (previous instanceof HTMLElement && previous.isConnected)
        previous.focus();
    };
  }, []);

  async function loadOptions(cursor: string | null = null) {
    const serial = ++optionsRequest.current;
    setLoading(true);
    setOptionError("");
    try {
      const next = await invoke<Options>("task_creation_options", {
        context,
        cursor,
      });
      if (!alive.current || serial !== optionsRequest.current) return;
      if (
        !Array.isArray(next.types) ||
        !Array.isArray(next.parents) ||
        next.types.some(
          (type) =>
            !taskId.test(type.id) ||
            typeof type.name !== "string" ||
            !Array.isArray(type.required),
        ) ||
        next.parents.some(
          (parent) =>
            !taskId.test(parent.id) || typeof parent.title !== "string",
        ) ||
        (next.nextPageToken !== null && typeof next.nextPageToken !== "string")
      )
        throw new Error("父任务或类型回执无效");
      setOptions((previous) => ({
        ...next,
        parents:
          cursor && previous
            ? [
                ...new Map(
                  [...previous.parents, ...next.parents].map((parent) => [
                    parent.id,
                    parent,
                  ]),
                ).values(),
              ]
            : next.parents,
      }));
    } catch (reason) {
      if (alive.current && serial === optionsRequest.current)
        setOptionError(String(reason));
    } finally {
      if (alive.current && serial === optionsRequest.current) setLoading(false);
    }
  }
  useEffect(() => {
    if (!paused) void loadOptions();
  }, [context, paused]);

  function persist(next: Draft) {
    try {
      localStorage.setItem(storageKey, JSON.stringify(next));
      setStorageFailed(false);
      return true;
    } catch {
      setError("无法保存本机草稿，请核对存储空间；本次未发送。");
      setStorageFailed(true);
      return false;
    }
  }
  function edit(
    field: keyof SubmissionInput,
    value: string,
    typeName = draft.typeName,
  ) {
    if (draft.sent) return;
    const next = {
      ...draft,
      input: {
        ...draft.input,
        [field]: value,
        ...(field === "parentId"
          ? {
              parentTitle:
                options?.parents.find((parent) => parent.id === value)?.title ??
                "",
            }
          : {}),
      },
      typeName,
    };
    setDraft(next);
    setError("");
    persist(next);
  }
  function finish(entry: Submission) {
    try {
      localStorage.removeItem(storageKey);
    } catch {
      setError("登记已保存，但草稿清理失败。再次打开会核对同一请求。");
    }
    callbacks.current.onCreated(entry);
    if (continuous) {
      setDraft(blank(parent));
      setParentOpen(false);
      setParentQuery("");
      setError("");
      requestAnimationFrame(() => titleField.current?.focus());
    } else callbacks.current.onClose();
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (sending.current || initial.error || storageFailed) return;
    const input = draft.sent
      ? draft.input
      : {
          ...draft.input,
          title: draft.input.title.trim(),
          parentId: parentId(draft.input.parentId),
        };
    const chosen = options?.types.find((type) => type.id === input.typeId);
    if (
      new TextEncoder().encode(input.title).length > 1024 ||
      new TextEncoder().encode(input.note).length > 16000
    ) {
      setError("标题或说明过长，请缩短后再创建。");
      return;
    }
    if (
      !input.title ||
      !taskId.test(input.parentId) ||
      !taskId.test(input.typeId)
    ) {
      setError("请填写标题，并选择父任务和任务类型。");
      return;
    }
    if (
      !draft.sent &&
      chosen?.required.includes("note") &&
      !input.note.trim()
    ) {
      setError("此任务类型必须填写说明。");
      return;
    }
    if (
      !draft.sent &&
      chosen?.required.some(
        (field) => !["content", "executor", "note"].includes(field),
      )
    ) {
      setError("此任务类型有额外必填字段，请在 Teambition 完成登记。");
      return;
    }
    const prior = existing.find((entry) => entry.input.id === input.id);
    if (prior) {
      if (!sameInput(prior.input, input)) {
        setError("已保存的请求与草稿内容不一致，请核实登记列表。");
        return;
      }
      finish(prior);
      return;
    }
    const next = { ...draft, input, sent: true };
    if (!persist(next)) return;
    setDraft(next);
    sending.current = true;
    setBusy(true);
    setError("");
    try {
      const result = await invoke<Submission>("submit_delivery_task", {
        context,
        input,
      });
      if (!alive.current) return;
      if (!result?.input || !sameInput(result.input, input))
        throw new Error("登记回执与原请求不一致，请重新核对");
      finish(result);
    } catch (reason) {
      if (alive.current) setError(String(reason));
    } finally {
      sending.current = false;
      if (alive.current) setBusy(false);
    }
  }
  const chosenParent = options?.parents.find(
    (parent) => parent.id === draft.input.parentId,
  );
  const noteRequired = options?.types
    .find((type) => type.id === draft.input.typeId)
    ?.required.includes("note");
  const locked = draft.sent || !!initial.error;
  function closePicker() {
    setParentOpen(false);
    setParentQuery("");
    parentTrigger.current?.focus();
  }
  const parentMatches =
    options?.parents.filter(
      (parent) =>
        parent.title.toLowerCase().includes(parentQuery.trim().toLowerCase()) ||
        parent.id.includes(parentQuery.trim()),
    ) ?? [];
  const hasBasics =
    !!draft.input.title.trim() && (!noteRequired || !!draft.input.note.trim());
  const hasTarget =
    taskId.test(parentId(draft.input.parentId)) &&
    taskId.test(draft.input.typeId);
  const stageIndex = draft.sent ? 2 : !hasBasics ? 0 : !hasTarget ? 1 : 2;
  const stage = draft.sent
    ? "receipt"
    : error || storageFailed || initial.error
      ? "blocked"
      : (["fill", "target", "review"] as const)[stageIndex];
  const steps = ["填写标题与说明", "选择父任务与类型", "创建或核对回执"];
  return (
    <dialog
      ref={dialog}
      className="task-create-dialog"
      data-expanded={expanded || undefined}
      aria-labelledby="task-create-title"
      onCancel={(event) => {
        event.preventDefault();
        if (parentOpen) closePicker();
        else onClose();
      }}
    >
      <form onSubmit={submit}>
        <header className="task-create-header">
          <span className="task-create-origin">
            <DeliveryIcon name="inbox" /> Teambition
          </span>
          <DeliveryIcon name="right" />
          <span id="task-create-title">
            {parent ? "添加子任务" : "新建任务"}
          </span>
          <button
            type="button"
            className="delivery-icon-button"
            aria-label={expanded ? "收起创建窗口" : "展开创建窗口"}
            onClick={() => setExpanded(!expanded)}
          >
            <DeliveryIcon name="expand" />
          </button>
          <button
            type="button"
            className="delivery-icon-button"
            aria-label="关闭新建任务"
            onClick={onClose}
          >
            <DeliveryIcon name="close" />
          </button>
        </header>
        <div className="task-create-editor">
          <input
            ref={titleField}
            autoFocus
            aria-label="任务标题"
            aria-required="true"
            placeholder="任务标题"
            value={draft.input.title}
            maxLength={1024}
            disabled={locked}
            onChange={(event) => edit("title", event.target.value)}
          />
          <textarea
            aria-label="任务说明"
            aria-required={!!noteRequired}
            placeholder={noteRequired ? "添加描述（必填）…" : "添加描述…"}
            rows={expanded ? 8 : 3}
            maxLength={16000}
            value={draft.input.note}
            disabled={locked}
            onChange={(event) => edit("note", event.target.value)}
          />
          <div
            className="task-create-fields"
            role="group"
            aria-label="任务属性"
          >
            <button
              ref={parentTrigger}
              type="button"
              className="task-create-parent"
              aria-label="选择父任务"
              aria-expanded={parentOpen}
              aria-controls={
                parentOpen ? "task-create-parent-picker" : undefined
              }
              disabled={locked || !!parent}
              title={
                chosenParent?.title ||
                draft.input.parentTitle ||
                draft.input.parentId ||
                "选择父任务"
              }
              onClick={() => (parentOpen ? closePicker() : setParentOpen(true))}
            >
              <DeliveryIcon name="folder" />
              <span>
                {chosenParent?.title ||
                  draft.input.parentTitle ||
                  draft.input.parentId ||
                  "选择父任务"}
              </span>
              {!parent && <DeliveryIcon name="next" />}
            </button>
            <label>
              <DeliveryIcon name="local" />
              <select
                aria-label="任务类型"
                aria-required="true"
                value={draft.input.typeId}
                disabled={locked}
                onChange={(event) =>
                  edit(
                    "typeId",
                    event.target.value,
                    options?.types.find(
                      (type) => type.id === event.target.value,
                    )?.name ?? "",
                  )
                }
              >
                <option value="">任务类型</option>
                {draft.input.typeId &&
                  !options?.types.some(
                    (type) => type.id === draft.input.typeId,
                  ) && (
                    <option value={draft.input.typeId}>
                      {draft.typeName || "原任务类型"}
                    </option>
                  )}
                {options?.types.map((type) => (
                  <option key={type.id} value={type.id}>
                    {type.name}
                  </option>
                ))}
              </select>
            </label>
            <span
              className="task-create-person"
              title={`负责人 · ${settings.sourceExecutor}`}
            >
              <DeliveryIcon name="agent" />
              <span>{settings.sourceExecutor}</span>
            </span>
            {!locked && (
              <button
                type="button"
                className="delivery-icon-button task-create-refresh"
                aria-label="刷新父任务和类型"
                title="刷新父任务和类型"
                disabled={loading || paused}
                onClick={() => void loadOptions()}
              >
                <DeliveryIcon name="sync" />
              </button>
            )}
          </div>
          <ol
            className="task-create-steps"
            data-stage={stage}
            aria-label="收单步骤"
          >
            {steps.map((label, index) => {
              const state =
                index < stageIndex
                  ? "done"
                  : index === stageIndex
                    ? stage === "blocked"
                      ? "blocked"
                      : "current"
                    : "upcoming";
              return (
                <li
                  key={label}
                  data-state={state}
                  aria-current={index === stageIndex ? "step" : undefined}
                >
                  <span className="task-create-step-dot" aria-hidden="true">
                    {index + 1}
                  </span>
                  <span className="task-create-step-label">{label}</span>
                  <span className="task-create-step-state">
                    {state === "done"
                      ? "已完成"
                      : state === "current"
                        ? stage === "receipt"
                          ? busy
                            ? "等待回执"
                            : "待核对"
                          : "进行中"
                        : state === "blocked"
                          ? "需修正"
                          : "待完成"}
                  </span>
                </li>
              );
            })}
          </ol>
          {parentOpen && (
            <div
              id="task-create-parent-picker"
              className="task-create-parent-picker"
              role="group"
              aria-label="父任务选择"
            >
              <input
                autoFocus
                aria-label="搜索父任务"
                placeholder="搜索任务标题或粘贴原单链接"
                value={parentQuery}
                onChange={(event) => setParentQuery(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") event.preventDefault();
                }}
              />
              <div role="listbox" aria-label="父任务列表">
                {parentId(parentQuery) && (
                  <button
                    type="button"
                    role="option"
                    aria-selected={
                      draft.input.parentId === parentId(parentQuery)
                    }
                    onClick={() => {
                      edit("parentId", parentId(parentQuery));
                      closePicker();
                    }}
                  >
                    使用此原单链接
                  </button>
                )}
                {parentMatches.map((parent) => (
                  <button
                    type="button"
                    role="option"
                    aria-selected={draft.input.parentId === parent.id}
                    key={parent.id}
                    onClick={() => {
                      edit("parentId", parent.id);
                      closePicker();
                    }}
                  >
                    {parent.title}
                  </button>
                ))}
                {parentMatches.length === 0 && !parentId(parentQuery) && (
                  <p>
                    {loading ? "正在读取…" : "暂无匹配任务，可粘贴原单链接。"}
                  </p>
                )}
              </div>
              <div className="task-create-picker-actions">
                {options?.nextPageToken && (
                  <button
                    type="button"
                    className="delivery-text-button"
                    disabled={loading || paused}
                    onClick={() => void loadOptions(options.nextPageToken)}
                  >
                    加载更多父任务
                  </button>
                )}
                <button
                  type="button"
                  className="delivery-text-button"
                  onClick={closePicker}
                >
                  收起
                </button>
              </div>
            </div>
          )}
          {loading && !locked && (
            <p role="status" className="task-create-notice">
              正在读取父任务和类型…
            </p>
          )}
          {draft.sent && !busy && (
            <p role="status" className="task-create-receipt">
              <DeliveryIcon name="schedule" />
              登记回执待核对。再次提交会沿用原请求。
            </p>
          )}
          {paused && (
            <p className="task-create-notice">
              夜间暂停外部操作，已填写的请求可先保存在本机。
            </p>
          )}
          {settings.onlyTaskIds.length > 0 && (
            <p className="task-create-notice">
              仅指定任务可接单。新任务登记后，需加入接单名单。
            </p>
          )}
          {optionError && (
            <p role="alert" className="task-create-error">
              <strong>读取任务属性失败</strong>
              <span>{optionError}</span>
            </p>
          )}
          {error && (
            <p role="alert" className="task-create-error">
              {error}
            </p>
          )}
        </div>
        <footer className="task-create-footer">
          <button
            type="button"
            className="delivery-text-button"
            disabled={busy}
            onClick={onLocalPlan}
          >
            <DeliveryIcon name="local" /> 本地手动计划
          </button>
          <label>
            <input
              type="checkbox"
              disabled={busy}
              checked={continuous}
              onChange={(event) => setContinuous(event.target.checked)}
            />
            继续创建
          </label>
          <button
            type="submit"
            className="task-create-submit"
            disabled={busy || storageFailed || !draft.input.title.trim()}
          >
            {busy ? "保存中…" : draft.sent ? "核对并重试原请求" : "创建任务"}
          </button>
        </footer>
      </form>
    </dialog>
  );
}

export function SubmissionDetail({
  propertyDivider,
  entry,
  context,
  settings,
  paused,
  enabled,
  onBack,
  onChanged,
  onOpenSettings,
}: {
  propertyDivider?: ReactNode;
  entry: Submission;
  context: string;
  settings: DeliverySettings | null;
  paused: boolean;
  enabled: boolean;
  onBack: () => void;
  onChanged: () => void;
  onOpenSettings: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const alive = useRef(true);
  const inFlight = useRef(false);
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    alive.current = true;
    heading.current?.focus({ preventScroll: true });
    return () => {
      alive.current = false;
    };
  }, []);
  async function action(command: string, parent = false) {
    if (inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setError("");
    try {
      await invoke(command, {
        context,
        id: entry.input.id,
        ...(command === "open_task_submission" ? { parent } : {}),
      });
      onChanged();
    } catch (reason) {
      if (alive.current) setError(String(reason));
    } finally {
      inFlight.current = false;
      if (alive.current) setBusy(false);
    }
  }
  const status = submissionStatus(entry, settings, paused, enabled);
  const suspended = entry.status !== "registered" && entry.attempts >= 3;
  const awaitingReceipt = ["sending", "uncertain"].includes(entry.status);
  // 只读展示：登记进度的可读阶段，与实际 status 一致；不绕过审批/占用/轮次。
  const registered = entry.status === "registered";
  const intake = registeredIntake(entry, settings, paused, enabled);
  const detailStages = [
    { label: "已保存在本机", state: "done" as const },
    registered
      ? { label: "已登记到 Teambition", state: "done" as const }
      : suspended
        ? { label: "登记已挂起", state: "blocked" as const }
        : awaitingReceipt
          ? { label: "等待登记回执", state: "current" as const }
          : { label: "等待扫描登记", state: "current" as const },
  ];
  function timestamp(value: string) {
    return new Date(value).toLocaleString("zh-CN", {
      timeZone: "Asia/Shanghai",
    });
  }
  return (
    <section
      className="delivery-inspector task-submission-detail"
      data-page
      aria-label="任务登记详情"
    >
      <div className="delivery-inspector-bar">
        <button
          className="delivery-toolbar-button delivery-back"
          aria-label="返回队列"
          onClick={onBack}
        >
          <DeliveryIcon name="right" />
          <span>全部任务</span>
        </button>
        <span className="delivery-inspector-reference">
          {entry.input.title}
        </span>
      </div>
      <div className="task-submission-layout">
        {propertyDivider}
        <main className="task-submission-body">
          <h1 ref={heading} tabIndex={-1}>
            {entry.input.title}
          </h1>
          <p className="task-submission-description">
            {entry.input.note || "暂无说明"}
          </p>
          <ol
            className="task-create-steps task-submission-stages"
            aria-label="登记进度"
          >
            {detailStages.map((item, index) => (
              <li key={item.label} data-state={item.state}>
                <span className="task-create-step-dot" aria-hidden="true">
                  {index + 1}
                </span>
                <span className="task-create-step-label">{item.label}</span>
                <span className="task-create-step-state">
                  {item.state === "done"
                    ? "已完成"
                    : item.state === "current"
                      ? "进行中"
                      : item.state === "blocked"
                        ? "需人工核对"
                        : "待完成"}
                </span>
              </li>
            ))}
          </ol>
          {intake && (
            <div
              className="delivery-next-step"
              aria-label="接单进度"
              role="region"
              data-tone={intake.needsSettings ? "waiting" : undefined}
            >
              <div className="delivery-next-copy">
                <h3>{intake.label}</h3>
                <p>{intake.detail}</p>
                {intake.taskId && (
                  <p>
                    子任务 ID <code>{intake.taskId}</code>
                  </p>
                )}
              </div>
              {intake.needsSettings && (
                <button
                  className="ghost-button"
                  type="button"
                  onClick={onOpenSettings}
                >
                  查看接单设置
                </button>
              )}
            </div>
          )}
          {(awaitingReceipt || suspended) && (
            <p className="task-create-receipt" role="status">
              <DeliveryIcon name="schedule" />
              {suspended
                ? "自动登记已达三次上限，需人工核对原请求的登记结果。"
                : "正在等待原请求的登记回执，请勿重复创建。"}
            </p>
          )}
          <section>
            <h2>登记动态</h2>
            <ol className="task-submission-events">
              <li>
                <DeliveryIcon name="inbox" />
                <span>已保存在本机登记队列</span>
                <time dateTime={entry.createdAt}>
                  {timestamp(entry.createdAt)}
                </time>
              </li>
              {(entry.attempts > 0 || entry.status !== "pending") && (
                <li>
                  <DeliveryIcon
                    name={entry.status === "registered" ? "check" : "sync"}
                  />
                  <span>
                    {entry.status === "registered"
                      ? "已登记到 Teambition"
                      : `已尝试登记 ${entry.attempts} 次`}
                  </span>
                  <time dateTime={entry.updatedAt}>
                    {timestamp(entry.updatedAt)}
                  </time>
                </li>
              )}
            </ol>
            {entry.error && (
              <p role="alert" className="task-create-error">
                {entry.error}
              </p>
            )}
            {suspended && (
              <button
                className="delivery-text-button"
                disabled={busy}
                onClick={() => void action("retry_task_submission")}
              >
                重新核对登记
              </button>
            )}
            {error && (
              <p role="alert" className="task-create-error">
                {error}
              </p>
            )}
          </section>
        </main>
        <aside
          className="task-submission-properties"
          id="submission-properties"
        >
          <h2>属性</h2>
          <dl>
            <dt>状态</dt>
            <dd>{status}</dd>
            <dt>负责人</dt>
            <dd>{settings?.sourceExecutor || "暂未读取"}</dd>
            <dt>来源</dt>
            <dd>Teambition</dd>
            <dt>父任务</dt>
            <dd>
              <button
                className="delivery-text-button"
                disabled={busy}
                aria-label="打开父任务"
                onClick={() => void action("open_task_submission", true)}
              >
                {entry.input.parentTitle || "查看 Teambition 父任务"}
              </button>
            </dd>
          </dl>
          {entry.taskId && (
            <button
              className="delivery-text-button"
              disabled={busy}
              onClick={() => void action("open_task_submission")}
            >
              打开 Teambition 原单
            </button>
          )}
          <hr />
          <h2>执行记录</h2>
          <p>尚未进入 Agent 执行。</p>
        </aside>
      </div>
    </section>
  );
}
