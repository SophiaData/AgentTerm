import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import DeliveryIcon from "./DeliveryIcon";
import "./SavedWorkViews.css";

export interface SavedWorkViewScope {
  sourceProject: string;
  sourceExecutor: string;
  githubRepo: string;
}

const filters = {
  all: "全部",
  attention: "待处理",
  active: "进行中",
  queued: "待接单",
  ended: "已结束",
};
const displays = {
  list: "列表",
  board: "看板",
  table: "表格",
  swimlane: "泳道",
};

export interface SavedWorkViewSnapshot {
  filter: keyof typeof filters;
  projectFilter: string | null;
  query: string;
  display: keyof typeof displays;
}

export interface SavedWorkViewsProps {
  scope: SavedWorkViewScope | null;
  current: SavedWorkViewSnapshot;
  onApply: (snapshot: SavedWorkViewSnapshot, name: string) => void;
  catalogOpen?: boolean;
  onOpenCatalog?: () => void;
  onCloseCatalog?: () => void;
  catalogHost?: HTMLElement | null;
}

interface SavedView {
  id: string;
  name: string;
  revision: number;
  pinned: boolean;
  archived: boolean;
  snapshot: SavedWorkViewSnapshot;
}

interface Catalog {
  scope: SavedWorkViewScope | null;
  revision: number;
  views: SavedView[];
}

type Change =
  | { kind: "create"; name: string; snapshot: SavedWorkViewSnapshot }
  | { kind: "rename"; name: string }
  | { kind: "update"; snapshot: SavedWorkViewSnapshot }
  | { kind: "pin"; pinned: boolean }
  | { kind: "archive" }
  | { kind: "restore" };

interface Intent {
  id: string;
  expectedRevision: number | null;
  change: Change;
}

function object(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function sameScope(value: unknown, scope: SavedWorkViewScope | null) {
  if (scope === null) return value === null;
  return (
    object(value) &&
    value.sourceProject === scope.sourceProject &&
    value.sourceExecutor === scope.sourceExecutor &&
    value.githubRepo === scope.githubRepo
  );
}

function validSnapshot(value: unknown): value is SavedWorkViewSnapshot {
  return (
    object(value) &&
    typeof value.filter === "string" &&
    Object.hasOwn(filters, value.filter) &&
    (value.projectFilter === null ||
      (typeof value.projectFilter === "string" &&
        !!value.projectFilter.trim())) &&
    typeof value.query === "string" &&
    typeof value.display === "string" &&
    Object.hasOwn(displays, value.display)
  );
}

function sameSnapshot(
  left: SavedWorkViewSnapshot,
  right: SavedWorkViewSnapshot,
) {
  return (
    left.filter === right.filter &&
    left.projectFilter === right.projectFilter &&
    left.query === right.query &&
    left.display === right.display
  );
}

function readReceipt(
  value: unknown,
  scope: SavedWorkViewScope | null,
  minimum: number,
): Catalog {
  if (object(value) && "scope" in value && !sameScope(value.scope, scope)) {
    throw new Error("接单身份已切换，请刷新工作页。");
  }
  if (
    object(value) &&
    sameScope(value.scope, scope) &&
    typeof value.revision === "number" &&
    Number.isSafeInteger(value.revision) &&
    value.revision >= minimum &&
    Array.isArray(value.views)
  ) {
    const ids = new Set<string>();
    let total = 0;
    const views = value.views.every((view: unknown): view is SavedView => {
      if (
        !object(view) ||
        typeof view.id !== "string" ||
        !/^view-[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i.test(view.id) ||
        ids.has(view.id) ||
        typeof view.name !== "string" ||
        !view.name.trim() ||
        typeof view.revision !== "number" ||
        !Number.isSafeInteger(view.revision) ||
        view.revision <= 0 ||
        typeof view.pinned !== "boolean" ||
        typeof view.archived !== "boolean" ||
        (view.archived && view.pinned) ||
        !validSnapshot(view.snapshot)
      )
        return false;
      ids.add(view.id);
      total += view.revision;
      return true;
    });
    if (views && total === value.revision)
      return { scope, revision: value.revision, views: value.views };
  }
  throw new Error("未收到可核对的视图记录，请重新读取。");
}

function sameView(left: SavedView, right: SavedView) {
  return (
    left.id === right.id &&
    left.revision === right.revision &&
    left.name === right.name &&
    left.pinned === right.pinned &&
    left.archived === right.archived &&
    sameSnapshot(left.snapshot, right.snapshot)
  );
}

// Compare the entire postcondition before consuming a draft, including unchanged fields.
function expectedView(intent: Intent, previous?: SavedView): SavedView | null {
  const change = intent.change;
  if (change.kind === "create")
    return {
      id: intent.id,
      revision: 1,
      name: change.name.trim(),
      pinned: false,
      archived: false,
      snapshot: change.snapshot,
    };
  if (!previous || previous.revision !== intent.expectedRevision) return null;
  const next = { ...previous };
  switch (change.kind) {
    case "archive":
      next.archived = true;
      next.pinned = false;
      break;
    case "restore":
      next.archived = false;
      break;
    case "rename":
      next.name = change.name.trim();
      break;
    case "pin":
      next.pinned = change.pinned;
      break;
    case "update":
      next.snapshot = change.snapshot;
      break;
  }
  if (!sameView(previous, next)) next.revision++;
  return next;
}

function snapshotLabel(snapshot: SavedWorkViewSnapshot) {
  return [
    filters[snapshot.filter],
    snapshot.projectFilter ?? "全部项目",
    snapshot.query && "关键词「" + snapshot.query + "」",
    displays[snapshot.display],
  ]
    .filter(Boolean)
    .join(" · ");
}

function SnapshotEditor({
  snapshot,
  current,
  projects,
  disabled,
  change,
}: {
  snapshot: SavedWorkViewSnapshot;
  current: SavedWorkViewSnapshot;
  projects: string[];
  disabled: boolean;
  change: (snapshot: SavedWorkViewSnapshot) => void;
}) {
  return (
    <fieldset className="saved-work-views__fields" disabled={disabled}>
      <legend>视图筛选</legend>
      <label>
        任务状态
        <select
          value={snapshot.filter}
          onChange={(event) =>
            change({
              ...snapshot,
              filter: event.target.value as SavedWorkViewSnapshot["filter"],
            })
          }
        >
          {Object.entries(filters).map(([id, label]) => (
            <option key={id} value={id}>
              {label}
            </option>
          ))}
        </select>
      </label>
      <label>
        项目
        <select
          value={snapshot.projectFilter ?? ""}
          onChange={(event) =>
            change({ ...snapshot, projectFilter: event.target.value || null })
          }
        >
          <option value="">全部项目</option>
          {projects.map((id) => (
            <option key={id} value={id}>
              {id}
            </option>
          ))}
        </select>
      </label>
      <label>
        关键词
        <input
          value={snapshot.query}
          onChange={(event) =>
            change({ ...snapshot, query: event.target.value })
          }
        />
      </label>
      <label>
        显示方式
        <select
          value={snapshot.display}
          onChange={(event) =>
            change({
              ...snapshot,
              display: event.target.value as SavedWorkViewSnapshot["display"],
            })
          }
        >
          {Object.entries(displays).map(([id, label]) => (
            <option key={id} value={id}>
              {label}
            </option>
          ))}
        </select>
      </label>
      {!sameSnapshot(current, snapshot) && (
        <button type="button" onClick={() => change({ ...current })}>
          使用当前工作页筛选
        </button>
      )}
    </fieldset>
  );
}

// The keyed child has no access to a previous identity's catalog, callbacks or drafts.
export default function SavedWorkViews({
  scope,
  ...props
}: SavedWorkViewsProps) {
  if (
    scope !== null &&
    (!scope?.sourceProject?.trim() ||
      !scope.sourceExecutor?.trim() ||
      !scope.githubRepo?.trim())
  ) {
    return (
      <p className="saved-work-views" role="alert">
        接单身份不完整，请刷新工作页。
      </p>
    );
  }
  const binding =
    scope === null
      ? null
      : {
          sourceProject: scope.sourceProject,
          sourceExecutor: scope.sourceExecutor,
          githubRepo: scope.githubRepo,
        };
  return (
    <ScopedViews key={JSON.stringify(binding)} scope={binding} {...props} />
  );
}

function ScopedViews({
  scope: initialScope,
  current,
  onApply,
  catalogOpen = true,
  onOpenCatalog,
  onCloseCatalog,
  catalogHost,
}: SavedWorkViewsProps) {
  const [scope] = useState(initialScope);
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const [actionsId, setActionsId] = useState<string | null>(null);
  const [showArchived, setShowArchived] = useState(false);
  const [identityError, setIdentityError] = useState(false);
  const [draft, setDraft] = useState<Intent | null>(null);
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const headingId = useId();
  const route = useRef(0);
  const pending = useRef(false);
  const sequence = useRef(0);
  const revision = useRef(0);
  const lastWrite = useRef<{ intent: Intent; expected: SavedView } | null>(
    null,
  );
  const live = useRef({ current, onApply });

  useLayoutEffect(() => {
    live.current = { current, onApply };
  }, [current, onApply]);
  useLayoutEffect(
    () => () => {
      sequence.current++;
      pending.current = false;
    },
    [],
  );

  useLayoutEffect(() => {
    route.current++;
  }, [catalogOpen, catalogHost]);
  const draftTarget = catalog?.views.find((view) => view.id === draft?.id);
  const changedRevision =
    !!draft &&
    !!catalog &&
    (draftTarget?.revision ?? null) !== draft.expectedRevision;
  const blocked = busy || !catalog || !!draft;

  async function request(
    read: () => Promise<unknown>,
    adopt: (result: Catalog) => void,
  ) {
    if (pending.current) return;
    const ticket = ++sequence.current;
    pending.current = true;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const response = await read();
      if (sequence.current !== ticket) return;
      const result = readReceipt(response, scope, revision.current);
      adopt(result);
      revision.current = result.revision;
      setCatalog(result);
      setIdentityError(false);
    } catch (reason) {
      if (sequence.current !== ticket) return;
      const message =
        reason instanceof Error
          ? reason.message
          : typeof reason === "string"
            ? reason
            : "读取或写入视图失败。";
      setError(message);
      if (message.includes("接单身份") || message.includes("接单配置"))
        setIdentityError(true);
      setCatalog(null);
    } finally {
      if (sequence.current === ticket) {
        pending.current = false;
        setBusy(false);
      }
    }
  }

  function list() {
    return invoke<unknown>("list_saved_work_views", { scope });
  }

  function confirm(sent: Intent, view: SavedView) {
    lastWrite.current = null;
    if (sent.change.kind === "archive") setActionsId(null);
    setDraft((editing) => {
      // Typing can continue during a native write or reconciliation read.
      if (
        editing?.id === view.id &&
        "name" in editing.change &&
        "name" in sent.change &&
        editing.change.name !== sent.change.name &&
        editing.change.name.trim() !== view.name
      ) {
        return {
          id: view.id,
          expectedRevision: view.revision,
          change: { kind: "rename", name: editing.change.name },
        };
      }
      return null;
    });
  }

  function refresh() {
    return request(list, (result) => {
      const sent = lastWrite.current;
      const view = result.views.find((entry) => entry.id === sent?.expected.id);
      if (sent && view && sameView(sent.expected, view)) {
        confirm(sent.intent, view);
        setNotice("已读回保存的视图。");
      } else if (sent) {
        lastWrite.current = null;
        setNotice("已重新读取，可以核对草稿。");
      }
      setActionsId((id) =>
        result.views.some((entry) => entry.id === id && !entry.archived)
          ? id
          : null,
      );
    });
  }

  useEffect(() => {
    void refresh();
  }, [scope]);

  function submit(intent: Intent) {
    if (!catalog || pending.current) return;
    const expected = expectedView(
      intent,
      catalog.views.find((view) => view.id === intent.id),
    );
    if (!expected) return;
    setDraft(intent);
    lastWrite.current = { intent, expected };
    void request(
      () => invoke<unknown>("mutate_saved_work_view", { scope, ...intent }),
      (result) => {
        const view = result.views.find((entry) => entry.id === intent.id);
        if (!view || !sameView(expected, view))
          throw new Error("写入回执与草稿不符，请重新读取。");
        confirm(intent, view);
      },
    );
  }

  function apply(view: SavedView, trigger: HTMLElement) {
    const before = current;
    const startedAt = route.current;
    void request(list, (result) => {
      if (
        route.current !== startedAt ||
        !trigger.isConnected ||
        trigger.closest("[hidden], [inert], [aria-hidden='true']")
      )
        return;
      const found = result.views.find((entry) => entry.id === view.id);
      if (!found || found.archived) {
        setActionsId(null);
        setNotice("视图已不可用。");
      } else if (!sameView(found, view)) {
        setNotice("视图已更新，请核对后重新应用。");
      } else if (!sameSnapshot(before, live.current.current)) {
        setNotice("当前筛选已变化，请重新选择视图。");
      } else {
        live.current.onApply({ ...found.snapshot }, found.name);
      }
    });
  }

  function beginCreate(snapshot: SavedWorkViewSnapshot, name = "") {
    lastWrite.current = null;
    setNotice("");
    setDraft({
      id: "view-" + crypto.randomUUID(),
      expectedRevision: null,
      change: { kind: "create", snapshot: { ...snapshot }, name },
    });
  }

  function edit(view: SavedView, change: Change) {
    const intent = { id: view.id, expectedRevision: view.revision, change };
    if (change.kind === "rename" || change.kind === "update") {
      lastWrite.current = null;
      setNotice("");
      setDraft(intent);
    } else submit(intent);
  }

  const active = catalog?.views.filter((view) => !view.archived) ?? [];
  const archived = catalog?.views.filter((view) => view.archived) ?? [];
  const editableName =
    draft && "name" in draft.change ? draft.change.name : null;
  const availableTarget =
    !draftTarget?.archived ||
    draft?.change.kind === "restore" ||
    draft?.change.kind === "archive";
  const canSubmit =
    !busy &&
    !!catalog &&
    !changedRevision &&
    availableTarget &&
    (editableName === null ||
      (!!editableName.trim() && Array.from(editableName.trim()).length <= 80));

  const projectIds = new Set([
    current.projectFilter,
    ...(catalog?.views.map((view) => view.snapshot.projectFilter) ?? []),
  ]);
  if (draft && "snapshot" in draft.change)
    projectIds.add(draft.change.snapshot.projectFilter);
  const actionLabels = {
    create: "新建视图",
    update: "编辑筛选",
    rename: "重命名",
    archive: "归档",
    restore: "恢复",
    pin: "固定",
  };
  const draftAction =
    draft?.change.kind === "pin" && !draft.change.pinned
      ? "取消固定"
      : draft
        ? actionLabels[draft.change.kind]
        : "";
  const integrated = catalogHost !== undefined || !!onOpenCatalog;
  const showCatalog = catalogOpen && (!integrated || !!catalogHost);

  function newFromSidebar() {
    beginCreate(current);
    onOpenCatalog?.();
  }

  function openCatalog() {
    onOpenCatalog?.();
    if (!pending.current && !draft) void refresh();
  }

  const feedback = (
    <>
      {error && (
        <div className="saved-work-views__error" role="alert">
          <span>{error}</span>
          <button type="button" disabled={busy} onClick={() => void refresh()}>
            重新读取
          </button>
        </div>
      )}
      {notice && <p role="status">{notice}</p>}
    </>
  );

  const directory = (
    <section
      className="saved-work-views saved-work-views__catalog"
      aria-labelledby={headingId}
    >
      <header className="saved-work-views__header">
        <div className="saved-work-views__title">
          {onCloseCatalog && (
            <button
              type="button"
              className="saved-work-views__back"
              aria-label="返回工作列表"
              title="返回工作列表"
              onClick={onCloseCatalog}
            >
              <DeliveryIcon name="right" />
            </button>
          )}
          <h2 id={headingId} tabIndex={-1}>
            全部视图
          </h2>
        </div>
        <button
          type="button"
          className="saved-work-views__new"
          disabled={blocked}
          onClick={() => beginCreate(current)}
        >
          <DeliveryIcon name="plus" />
          新建视图
        </button>
      </header>
      {feedback}
      {draft && !identityError && (
        <div className="saved-work-views__editor">
          <strong>
            {draftAction}
            {draft.change.kind !== "create" && draftTarget
              ? " · " + draftTarget.name
              : ""}
          </strong>
          {editableName !== null && (
            <label>
              视图名称
              <input
                autoFocus
                value={editableName}
                onChange={(event) => {
                  const name = event.target.value;
                  setDraft((editing) =>
                    editing && "name" in editing.change
                      ? { ...editing, change: { ...editing.change, name } }
                      : editing,
                  );
                }}
                onKeyDown={(event) => {
                  if (
                    event.key === "Enter" &&
                    !event.nativeEvent.isComposing &&
                    canSubmit
                  ) {
                    event.preventDefault();
                    submit(draft);
                  }
                }}
              />
            </label>
          )}
          {"snapshot" in draft.change && (
            <SnapshotEditor
              snapshot={draft.change.snapshot}
              current={current}
              projects={[...projectIds].filter(
                (id): id is string => id !== null,
              )}
              disabled={busy || !catalog}
              change={(snapshot) =>
                setDraft((editing) =>
                  editing && "snapshot" in editing.change
                    ? { ...editing, change: { ...editing.change, snapshot } }
                    : editing,
                )
              }
            />
          )}
          {changedRevision && (
            <div className="saved-work-views__conflict" role="status">
              <span>
                编辑版本 {draft.expectedRevision ?? "无"}，当前版本{" "}
                {draftTarget?.revision ?? "无"}。
              </span>
              {draftTarget && (
                <span>
                  {draftTarget.name} · {snapshotLabel(draftTarget.snapshot)}
                  {draftTarget.archived
                    ? " · 已归档"
                    : draftTarget.pinned
                      ? " · 已固定"
                      : ""}
                </span>
              )}
              {draft.change.kind === "create" ? (
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    if (draft.change.kind === "create")
                      beginCreate(draft.change.snapshot, draft.change.name);
                  }}
                >
                  另存为新视图
                </button>
              ) : (
                draftTarget &&
                availableTarget && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => {
                      lastWrite.current = null;
                      setDraft({
                        ...draft,
                        expectedRevision: draftTarget.revision,
                      });
                    }}
                  >
                    按当前版本编辑
                  </button>
                )
              )}
            </div>
          )}
          <div className="saved-work-views__actions">
            <button
              type="button"
              disabled={!canSubmit}
              onClick={() => submit(draft)}
            >
              {busy ? "核对中…" : "保存更改"}
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                lastWrite.current = null;
                setDraft(null);
                setNotice("");
              }}
            >
              取消
            </button>
          </div>
        </div>
      )}
      {!catalog && busy && <p role="status">正在读取视图…</p>}
      {catalog && !active.length && !draft && <p>暂无可用视图。</p>}
      {!!active.length && (
        <ul className="saved-work-views__list">
          {active.map((view) => (
            <li key={view.id}>
              <div className="saved-work-views__row">
                <button
                  type="button"
                  className="saved-work-views__open"
                  disabled={blocked}
                  aria-label={view.name}
                  onClick={(event) => apply(view, event.currentTarget)}
                >
                  <DeliveryIcon name={view.snapshot.display} />
                  <span>
                    <strong>{view.name}</strong>
                    <small>{snapshotLabel(view.snapshot)}</small>
                  </span>
                </button>
                {view.pinned && (
                  <span className="saved-work-views__pinned">已固定</span>
                )}
                <button
                  type="button"
                  className="saved-work-views__icon"
                  disabled={blocked}
                  aria-label={"管理 " + view.name}
                  aria-expanded={actionsId === view.id}
                  onClick={() =>
                    setActionsId(actionsId === view.id ? null : view.id)
                  }
                >
                  <DeliveryIcon name="more" />
                </button>
              </div>
              {actionsId === view.id && (
                <div className="saved-work-views__actions">
                  <button
                    type="button"
                    disabled={blocked}
                    onClick={() =>
                      edit(view, {
                        kind: "update",
                        snapshot: { ...view.snapshot },
                      })
                    }
                  >
                    编辑筛选
                  </button>
                  <button
                    type="button"
                    disabled={blocked}
                    onClick={() =>
                      edit(view, { kind: "rename", name: view.name })
                    }
                  >
                    重命名
                  </button>
                  <button
                    type="button"
                    disabled={blocked}
                    onClick={() =>
                      edit(view, { kind: "pin", pinned: !view.pinned })
                    }
                  >
                    {view.pinned ? "取消固定" : "固定"}
                  </button>
                  <button
                    type="button"
                    disabled={blocked}
                    onClick={() => edit(view, { kind: "archive" })}
                  >
                    归档
                  </button>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
      {!!archived.length && (
        <section className="saved-work-views__archive">
          <button
            type="button"
            aria-expanded={showArchived}
            onClick={() => setShowArchived(!showArchived)}
          >
            <DeliveryIcon name={showArchived ? "previous" : "next"} />
            已归档（{archived.length}）
          </button>
          {showArchived && (
            <ul className="saved-work-views__list">
              {archived.map((view) => (
                <li key={view.id} className="saved-work-views__row">
                  <span>{view.name}</span>
                  <button
                    type="button"
                    disabled={blocked}
                    aria-label={"恢复 " + view.name}
                    onClick={() => edit(view, { kind: "restore" })}
                  >
                    恢复
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
    </section>
  );

  return (
    <>
      {integrated && (
        <nav
          className="saved-work-views saved-work-views__nav"
          aria-label="视图快捷入口"
        >
          <div className="saved-work-views__nav-heading">
            <button
              type="button"
              aria-label="全部视图"
              onClick={openCatalog}
              aria-current={catalogOpen ? "page" : undefined}
            >
              <DeliveryIcon name="table" />
              <span>全部视图</span>
            </button>
            <button
              type="button"
              className="saved-work-views__icon"
              disabled={blocked}
              title="新建视图"
              aria-label="新建视图"
              onClick={newFromSidebar}
            >
              <DeliveryIcon name="plus" />
            </button>
          </div>
          {active
            .filter((view) => view.pinned)
            .map((view) => (
              <button
                type="button"
                key={view.id}
                disabled={blocked}
                onClick={(event) => apply(view, event.currentTarget)}
              >
                <DeliveryIcon name={view.snapshot.display} />
                <span>{view.name}</span>
              </button>
            ))}
          {!showCatalog && (error || notice) && (
            <span role="status">{error || notice}</span>
          )}
        </nav>
      )}
      {showCatalog &&
        (catalogHost ? createPortal(directory, catalogHost) : directory)}
    </>
  );
}
