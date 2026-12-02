import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import DeliveryIcon from "./DeliveryIcon";
import { displayPath } from "./projects/displayPath";
import type { Project } from "./projects/types";
import "./ProjectWorkspace.css";

export type ProjectResource =
  | { kind: "localDirectory"; name: string; path: string }
  | { kind: "githubRepo"; name: string; repo: string; ref: string | null };
const roleLabels = {
  lead: "负责人",
  contributor: "协作成员",
  reviewer: "审阅人",
};
export interface ProjectContextDraft {
  description: string;
  executionContext: string;
  resources: ProjectResource[];
  members: { name: string; role: keyof typeof roleLabels }[];
}
interface ProjectContext extends ProjectContextDraft {
  project: Project;
  registrationId: string;
  version: string;
}
export interface ProjectWorkspaceProps {
  projects: Project[];
  loading?: boolean;
  busy?: boolean;
  error?: string | null;
  visible?: boolean;
  projectId?: string | null;
  onSelectProject?: (id: string | null) => void;
  onOpenWork?: (id: string) => void;
  onAddProject?: () => void | Promise<void>;
  onRefreshProjects?: () => void | Promise<void>;
  canRemoveProject?: (id: string) => boolean;
}

const fields = {
  description: "项目说明",
  executionContext: "执行上下文",
  resources: "资源",
  members: "本机成员",
};
type Field = keyof typeof fields;
const fieldNames = Object.keys(fields) as Field[];
function object(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}
function projectShape(value: unknown): value is Project {
  return (
    object(value) &&
    typeof value.id === "string" &&
    !!value.id &&
    typeof value.name === "string" &&
    !!value.name &&
    typeof value.path === "string" &&
    !!value.path
  );
}
function sameProject(value: unknown, project: Project) {
  return (
    projectShape(value) &&
    value.id === project.id &&
    value.path === project.path &&
    value.name === project.name
  );
}
function validResource(value: unknown): value is ProjectResource {
  return (
    object(value) &&
    typeof value.name === "string" &&
    ((value.kind === "localDirectory" && typeof value.path === "string") ||
      (value.kind === "githubRepo" &&
        typeof value.repo === "string" &&
        (typeof value.ref === "string" || value.ref === null)))
  );
}
function readContext(value: unknown, project: Project): ProjectContext {
  if (
    !object(value) ||
    !sameProject(value.project, project) ||
    typeof value.registrationId !== "string" ||
    !/^[a-f0-9]{64}$/.test(value.registrationId) ||
    typeof value.version !== "string" ||
    !/^[a-f0-9]{64}$/.test(value.version) ||
    typeof value.description !== "string" ||
    typeof value.executionContext !== "string" ||
    !Array.isArray(value.resources) ||
    !value.resources.every(validResource) ||
    !Array.isArray(value.members) ||
    !value.members.every(
      (m) =>
        object(m) &&
        typeof m.name === "string" &&
        typeof m.role === "string" &&
        Object.hasOwn(roleLabels, m.role),
    )
  ) {
    throw Error("未收到该项目可核对的资料，请重新读取。");
  }
  return {
    project,
    registrationId: value.registrationId,
    version: value.version,
    description: value.description,
    executionContext: value.executionContext,
    resources: value.resources,
    members: value.members,
  };
}
function payload(record: ProjectContextDraft): ProjectContextDraft {
  return {
    description: record.description,
    executionContext: record.executionContext,
    resources: record.resources,
    members: record.members,
  };
}
function textError(error: unknown) {
  return error instanceof Error
    ? error.message
    : typeof error === "string"
      ? error
      : "无法核对本机记录，请重新读取。";
}
function fieldValue(data: ProjectContextDraft, field: Field): string {
  switch (field) {
    case "description":
      return data.description;
    case "executionContext":
      return data.executionContext;
    case "resources":
      return JSON.stringify(
        data.resources.map((r) =>
          r.kind === "localDirectory"
            ? [r.kind, r.name, r.path]
            : [r.kind, r.name, r.repo, r.ref],
        ),
      );
    case "members":
      return JSON.stringify(data.members.map((m) => [m.name, m.role]));
  }
}
function changed(a: ProjectContextDraft, b: ProjectContextDraft) {
  return fieldNames.filter((key) => fieldValue(a, key) !== fieldValue(b, key));
}
function mergeDraft(
  base: ProjectContextDraft,
  local: ProjectContextDraft,
  remote: ProjectContextDraft,
): ProjectContextDraft {
  const edited = changed(base, local);
  return {
    description: edited.includes("description")
      ? local.description
      : remote.description,
    executionContext: edited.includes("executionContext")
      ? local.executionContext
      : remote.executionContext,
    resources: edited.includes("resources")
      ? local.resources
      : remote.resources,
    members: edited.includes("members") ? local.members : remote.members,
  };
}
interface Editor {
  base: ProjectContext;
  draft: ProjectContextDraft;
  sent?: boolean;
}
function ContextFields({
  value,
  change,
  disabled,
}: {
  value: ProjectContextDraft;
  change: (next: ProjectContextDraft) => void;
  disabled: boolean;
}) {
  function resource(index: number, r: ProjectResource) {
    change({
      ...value,
      resources: value.resources.map((entry, i) => (i === index ? r : entry)),
    });
  }
  return (
    <fieldset disabled={disabled} className="project-workspace__editor">
      <legend>编辑项目资料</legend>
      <label>
        项目说明
        <textarea
          rows={3}
          value={value.description}
          onChange={(e) => change({ ...value, description: e.target.value })}
        />
      </label>
      <label>
        执行上下文
        <textarea
          rows={5}
          value={value.executionContext}
          onChange={(e) =>
            change({ ...value, executionContext: e.target.value })
          }
        />
      </label>
      <section aria-label="编辑资源">
        <h4>资源</h4>
        {value.resources.map((r, i) => (
          <fieldset className="project-workspace__item" key={i}>
            <legend>
              {r.kind === "localDirectory" ? "项目内目录" : "GitHub 仓库"}{" "}
              {i + 1}
            </legend>
            <label>
              资源名称
              <input
                value={r.name}
                onChange={(e) => resource(i, { ...r, name: e.target.value })}
              />
            </label>
            {r.kind === "localDirectory" ? (
              <label>
                项目内相对路径
                <input
                  value={r.path}
                  onChange={(e) => resource(i, { ...r, path: e.target.value })}
                />
              </label>
            ) : (
              <>
                <label>
                  仓库（owner/repo）
                  <input
                    value={r.repo}
                    onChange={(e) =>
                      resource(i, { ...r, repo: e.target.value })
                    }
                  />
                </label>
                <label>
                  Git 引用（可选）
                  <input
                    value={r.ref ?? ""}
                    onChange={(e) =>
                      resource(i, { ...r, ref: e.target.value || null })
                    }
                  />
                </label>
              </>
            )}
            <button
              type="button"
              aria-label={"移除资源 " + (r.name || i + 1)}
              onClick={() =>
                change({
                  ...value,
                  resources: value.resources.filter((_, n) => n !== i),
                })
              }
            >
              移除
            </button>
          </fieldset>
        ))}
        <div className="project-workspace__actions">
          <button
            type="button"
            onClick={() =>
              change({
                ...value,
                resources: [
                  ...value.resources,
                  { kind: "localDirectory", name: "", path: "" },
                ],
              })
            }
          >
            添加目录资源
          </button>
          <button
            type="button"
            onClick={() =>
              change({
                ...value,
                resources: [
                  ...value.resources,
                  { kind: "githubRepo", name: "", repo: "", ref: null },
                ],
              })
            }
          >
            添加仓库引用
          </button>
        </div>
      </section>
      <section aria-label="编辑本机成员">
        <h4>本机成员与分工</h4>
        {value.members.map((m, i) => (
          <fieldset key={i} className="project-workspace__item">
            <legend>本机成员 {i + 1}</legend>
            <label>
              成员姓名
              <input
                value={m.name}
                onChange={(e) =>
                  change({
                    ...value,
                    members: value.members.map((x, n) =>
                      n === i ? { ...x, name: e.target.value } : x,
                    ),
                  })
                }
              />
            </label>
            <label>
              本机角色
              <select
                value={m.role}
                onChange={(e) =>
                  change({
                    ...value,
                    members: value.members.map((x, n) =>
                      n === i
                        ? {
                            ...x,
                            role: e.target.value as keyof typeof roleLabels,
                          }
                        : x,
                    ),
                  })
                }
              >
                {Object.entries(roleLabels).map(([role, name]) => (
                  <option key={role} value={role}>
                    {name}
                  </option>
                ))}
              </select>
            </label>
            <button
              type="button"
              aria-label={"移除成员 " + (m.name || i + 1)}
              onClick={() =>
                change({
                  ...value,
                  members: value.members.filter((_, n) => n !== i),
                })
              }
            >
              移除
            </button>
          </fieldset>
        ))}
        <button
          type="button"
          onClick={() =>
            change({
              ...value,
              members: [...value.members, { name: "", role: "contributor" }],
            })
          }
        >
          登记本机成员
        </button>
      </section>
    </fieldset>
  );
}

function details(value: ProjectContextDraft, field: Field) {
  if (field === "description" || field === "executionContext")
    return value[field] || "未填写";
  if (field === "members")
    return (
      value.members
        .map((m) => m.name + " · " + roleLabels[m.role])
        .join("\n") || "尚未登记成员"
    );
  return (
    value.resources
      .map(
        (r) =>
          r.name +
          " · " +
          (r.kind === "localDirectory"
            ? r.path
            : r.repo + (r.ref ? " @ " + r.ref : "")),
      )
      .join("\n") || "尚未登记资源"
  );
}

interface DetailProps {
  project: Project;
  visible: boolean;
  editors: Map<string, Editor>;
  removable: boolean;
  onBack: () => void;
  onOpenWork?: (id: string) => void;
  onRemoved: (remaining: Project[]) => void;
}

const projectTabs = [
  ["overview", "概览"],
  ["resources", "资源"],
  ["members", "本机成员"],
] as const;

function ProjectDetail({
  project,
  visible,
  editors,
  removable,
  onBack,
  onOpenWork,
  onRemoved,
}: DetailProps) {
  const sectionId = useId();
  const [record, setRecord] = useState<ProjectContext | null>(null);
  const [editor, setEditor] = useState<Editor | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [needsRead, setNeedsRead] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [uncertainRemoval, setUncertainRemoval] = useState(false);
  const [tab, setTab] = useState<"overview" | "resources" | "members">(
    "overview",
  );
  const sequence = useRef(0);
  const pending = useRef(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const actions = useRef({ visible, removable, onOpenWork, onRemoved });
  useLayoutEffect(() => {
    actions.current = { visible, removable, onOpenWork, onRemoved };
  }, [visible, removable, onOpenWork, onRemoved]);
  useLayoutEffect(() => {
    if (visible) heading.current?.focus({ preventScroll: true });
    else {
      setRecord(null);
      setEditor(null);
      setConfirming(false);
    }
    return () => {
      sequence.current++;
      pending.current = false;
    };
  }, [visible]);

  const retain = useCallback(
    (next: Editor | null) => {
      if (next) editors.set(project.id, next);
      else editors.delete(project.id);
      setEditor(next);
    },
    [editors, project.id],
  );
  const lookup = useCallback(
    async () =>
      readContext(
        await invoke("get_project_context", { projectId: project.id }),
        project,
      ),
    [project.id, project.name, project.path],
  ); // Identity stays stable when the parent polls its list.

  const run = useCallback(
    async (operation: (active: () => boolean) => Promise<void>) => {
      if (pending.current || !actions.current.visible) return;
      const token = ++sequence.current;
      const active = () =>
        token === sequence.current && actions.current.visible;
      pending.current = true;
      setBusy(true);
      setError("");
      try {
        await operation(active);
      } catch (reason) {
        if (active()) {
          setError(textError(reason));
          setNeedsRead(true);
        }
      } finally {
        if (active()) {
          pending.current = false;
          setBusy(false);
        }
      }
    },
    [],
  );

  const refresh = useCallback(
    () =>
      run(async (active) => {
        let found: ProjectContext;
        try {
          found = await lookup();
        } catch (error) {
          if (active()) {
            setRecord(null);
            setEditor(null);
          }
          throw error;
        }
        if (!active()) return;
        const draft = editors.get(project.id);
        setRecord(found);
        setNeedsRead(false);
        if (!draft || draft.base.registrationId !== found.registrationId)
          retain(null);
        else if (
          draft.sent &&
          found.version !== draft.base.version &&
          !changed(draft.draft, found).length
        )
          retain(null);
        else retain({ ...draft, sent: false });
      }),
    [editors, lookup, project.id, retain, run],
  );
  useEffect(() => {
    if (visible) void refresh();
  }, [visible, refresh]);

  function save() {
    if (
      !editor ||
      !record ||
      needsRead ||
      editor.base.version !== record.version ||
      pending.current
    )
      return;
    const submitted = { ...editor, sent: true };
    retain(submitted);
    void run(async (active) => {
      const result = readContext(
        await invoke("save_project_context", {
          projectId: project.id,
          expectedVersion: submitted.base.version,
          draft: submitted.draft,
        }),
        project,
      );
      if (!active()) return;
      if (
        result.registrationId !== submitted.base.registrationId ||
        result.version === submitted.base.version ||
        changed(result, submitted.draft).length
      ) {
        throw Error("保存回执与本次更改不符，请重新读取。");
      }
      setRecord(result);
      setNeedsRead(false);
      retain(null);
    });
  }
  function openWork() {
    void run(async (active) => {
      const found = await lookup();
      if (!active()) return;
      setRecord(found);
      if (record?.registrationId !== found.registrationId) {
        retain(null);
        throw Error("该目录已重新登记，请核对新项目后再打开工作页。");
      }
      actions.current.onOpenWork?.(found.project.id);
    });
  }
  async function verifyRemoval(active: () => boolean) {
    const list: unknown = await invoke("list_projects");
    if (!active()) return;
    if (!Array.isArray(list) || !list.every(projectShape))
      throw Error("未收到可核对的项目列表。");
    if (list.some((p) => p.id === project.id)) {
      setUncertainRemoval(false);
      setConfirming(false);
      throw Error("项目仍在列表中，请重新读取后核对。");
    }
    editors.delete(project.id);
    actions.current.onRemoved(list);
  }
  function remove() {
    if (!confirming || !record || !actions.current.removable || needsRead)
      return;
    void run(async (active) => {
      const latest = await lookup();
      if (!active() || !actions.current.removable) return;
      if (
        latest.registrationId !== record.registrationId ||
        latest.version !== record.version
      ) {
        setConfirming(false);
        throw Error("项目登记或资料已变化，请重新核对后再移除。");
      }
      setUncertainRemoval(true);
      const receipt = await invoke("remove_project_registration", {
        projectId: project.id,
        expectedRegistrationId: record.registrationId,
        expectedVersion: record.version,
        confirmed: true,
      });
      if (!active()) return;
      if (!sameProject(receipt, project))
        throw Error("移除回执无法核对，请核对项目列表。");
      await verifyRemoval(active);
    });
  }

  const conflict =
    !!editor && !!record && record.version !== editor.base.version;
  const remoteChanges = editor && record ? changed(editor.base, record) : [];
  const different = editor ? changed(editor.base, editor.draft) : [];
  const unavailable = busy || needsRead || !record || uncertainRemoval;
  const leads = record?.members.filter((member) => member.role === "lead");
  return (
    <article
      className="project-workspace__detail project-workspace__detail--open"
      aria-label="项目详情"
    >
      <header className="project-workspace__detail-bar">
        <button
          type="button"
          className="project-workspace__back"
          aria-label="返回项目列表"
          title="返回项目列表"
          onClick={onBack}
        >
          <DeliveryIcon name="right" />
        </button>
        <div
          className="project-workspace__tabs"
          role="tablist"
          aria-label="项目资料分区"
        >
          {projectTabs.map(([id, label], index) => (
            <button
              key={id}
              id={sectionId + "-" + id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              aria-controls={record && !editor ? sectionId : undefined}
              tabIndex={tab === id ? 0 : -1}
              disabled={!record || !!editor}
              onClick={() => setTab(id)}
              onKeyDown={(event) => {
                const count = projectTabs.length;
                const indices: Record<string, number | undefined> = {
                  ArrowLeft: (index + count - 1) % count,
                  ArrowRight: (index + 1) % count,
                  Home: 0,
                  End: count - 1,
                };
                const next = indices[event.key];
                if (next === undefined) return;
                event.preventDefault();
                const target = projectTabs[next][0];
                setTab(target);
                document.getElementById(sectionId + "-" + target)?.focus();
              }}
            >
              {label}
            </button>
          ))}
        </div>
        <div className="project-workspace__tools">
          {onOpenWork && (
            <button
              type="button"
              aria-label="查看项目工作"
              title="查看项目工作"
              disabled={unavailable || !!editor || confirming}
              onClick={openWork}
            >
              <DeliveryIcon name="list" />
              <span>查看项目工作</span>
            </button>
          )}
          {record && !editor && (
            <button
              type="button"
              aria-label="编辑资料"
              title="编辑资料"
              disabled={unavailable || confirming}
              onClick={() => retain({ base: record, draft: payload(record) })}
            >
              <DeliveryIcon name="compose" />
              <span>编辑资料</span>
            </button>
          )}
        </div>
      </header>
      <div className="project-workspace__columns">
        <div className="project-workspace__reading">
          <header className="project-workspace__identity">
            <span className="project-workspace__project-icon">
              <DeliveryIcon name="folder" />
            </span>
            <h2 ref={heading} tabIndex={-1}>
              {project.name}
            </h2>
          </header>
          {error && (
            <div role="alert" className="project-workspace__error">
              {error}
              <button
                type="button"
                disabled={busy}
                onClick={() =>
                  uncertainRemoval ? void run(verifyRemoval) : void refresh()
                }
              >
                {uncertainRemoval ? "核对项目列表" : "重新读取"}
              </button>
            </div>
          )}
          {!record && !error && <p role="status">正在读取项目资料…</p>}
          {editor && (
            <>
              <ContextFields
                value={editor.draft}
                disabled={busy || needsRead}
                change={(draft) => retain({ ...editor, draft })}
              />
              {conflict && record && (
                <section
                  aria-label="项目资料冲突"
                  className="project-workspace__conflict"
                >
                  <strong>项目资料已变化</strong>
                  {remoteChanges.map((field) => (
                    <div key={field}>
                      <span>最新{fields[field]}</span>
                      <p>{details(record, field)}</p>
                    </div>
                  ))}
                  {!remoteChanges.length && <p>项目登记版本已变化。</p>}
                  <button
                    type="button"
                    disabled={busy || needsRead}
                    onClick={() =>
                      retain({
                        base: record,
                        draft: mergeDraft(editor.base, editor.draft, record),
                      })
                    }
                  >
                    以最新版本合并我的更改
                  </button>
                </section>
              )}
              <div className="project-workspace__actions">
                <button
                  type="button"
                  disabled={unavailable || !different.length || conflict}
                  onClick={save}
                >
                  保存项目资料
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => retain(null)}
                >
                  取消编辑
                </button>
              </div>
            </>
          )}

          {record && !editor && (
            <div
              id={sectionId}
              role="tabpanel"
              aria-labelledby={sectionId + "-" + tab}
              className="project-workspace__content"
            >
              {tab === "overview" ? (
                <>
                  <h3>项目说明</h3>
                  <p>{details(record, "description")}</p>
                  <h3>执行上下文</h3>
                  <p>{details(record, "executionContext")}</p>
                </>
              ) : tab === "resources" ? (
                <>
                  <h3>项目资源</h3>
                  {record.resources.length ? (
                    <ul>
                      {record.resources.map((r, i) => (
                        <li key={i}>
                          <strong>{r.name}</strong>
                          <span>
                            {r.kind === "localDirectory"
                              ? "项目内目录 · " + r.path
                              : "GitHub · " +
                                r.repo +
                                (r.ref ? " @ " + r.ref : "")}
                          </span>
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <p>尚未登记资源。</p>
                  )}
                </>
              ) : (
                <>
                  <h3>本机成员与分工</h3>
                  <p>在此设备登记，云端访问权限由对应平台管理。</p>
                  {record.members.length ? (
                    <ul>
                      {record.members.map((m) => (
                        <li key={m.name}>
                          <strong>{m.name}</strong>
                          <span>{roleLabels[m.role]}</span>
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <p>尚未登记成员。</p>
                  )}
                </>
              )}
            </div>
          )}
        </div>
        <aside className="project-workspace__properties" aria-label="项目属性">
          <h3>属性</h3>
          <dl>
            <dt>本地目录</dt>
            <dd>{displayPath(project.path)}</dd>
            {leads && (
              <>
                <dt>本机负责人</dt>
                <dd>
                  {leads.length
                    ? leads.map((member) => member.name).join("、")
                    : "尚未登记"}
                </dd>
              </>
            )}
          </dl>
          {record && !editor && (
            <>
              {!confirming ? (
                <button
                  type="button"
                  className="project-workspace__remove"
                  disabled={unavailable || !removable}
                  title={!removable ? "当前项目正在使用" : undefined}
                  onClick={() => setConfirming(true)}
                >
                  移除项目记录
                </button>
              ) : (
                <div
                  className="project-workspace__confirmation"
                  role="group"
                  aria-label="确认移除项目"
                >
                  <p>从本机项目列表移除“{project.name}”？目录和文件将保留。</p>
                  <div className="project-workspace__actions">
                    <button
                      type="button"
                      disabled={busy || uncertainRemoval}
                      onClick={() => setConfirming(false)}
                    >
                      取消移除
                    </button>
                    <button
                      type="button"
                      disabled={unavailable || !removable}
                      onClick={remove}
                    >
                      确认移除
                    </button>
                  </div>
                </div>
              )}
            </>
          )}
        </aside>
      </div>
    </article>
  );
}

export default function ProjectWorkspace({
  projects,
  loading = false,
  busy = false,
  error,
  visible = true,
  projectId,
  onSelectProject,
  onOpenWork,
  onAddProject,
  onRefreshProjects,
  canRemoveProject,
}: ProjectWorkspaceProps) {
  const [localId, setLocalId] = useState<string | null>(null);
  const [verifiedList, setVerifiedList] = useState<{
    source: Project[];
    remaining: Project[];
  } | null>(null);
  const [actionError, setActionError] = useState("");
  const [running, setRunning] = useState(false);
  const runningRef = useRef(false);
  const drafts = useRef(new Map<string, Editor>());
  const listRef = useRef<HTMLDivElement>(null);
  const listHeading = useRef<HTMLHeadingElement>(null);
  const returnFocus = useRef<string | null>(null);
  const id = projectId === undefined ? localId : projectId;
  const rows =
    verifiedList?.source === projects ? verifiedList.remaining : projects;
  const selected = rows.find((p) => p.id === id);

  useLayoutEffect(() => {
    if (id) {
      returnFocus.current = id;
      return;
    }
    if (!visible || !returnFocus.current) return;
    const button = Array.from(
      listRef.current?.querySelectorAll<HTMLButtonElement>(
        "[data-project-id]",
      ) ?? [],
    ).find((b) => b.dataset.projectId === returnFocus.current);
    (button ?? listHeading.current)?.focus({ preventScroll: true });
    returnFocus.current = null;
  }, [id, visible]);
  useEffect(() => {
    if (loading || error) return;
    for (const key of drafts.current.keys())
      if (!projects.some((p) => p.id === key)) drafts.current.delete(key);
  }, [projects, loading, error]);

  function select(next: string | null) {
    if (next) returnFocus.current = next;
    setLocalId(next);
    onSelectProject?.(next);
  }
  async function action(callback?: () => void | Promise<void>) {
    if (!callback || runningRef.current) return;
    runningRef.current = true;
    setRunning(true);
    setActionError("");
    try {
      await callback();
    } catch (reason) {
      setActionError(textError(reason));
    } finally {
      runningRef.current = false;
      setRunning(false);
    }
  }

  return (
    <section
      className="project-workspace"
      hidden={!visible}
      aria-label="项目工作区"
    >
      <div
        ref={listRef}
        className="project-workspace__list"
        hidden={id !== null}
      >
        <header className="project-workspace__list-bar">
          <h2 ref={listHeading} tabIndex={-1}>
            全部项目
          </h2>
          {onAddProject && (
            <button
              type="button"
              disabled={busy || running || loading}
              onClick={() => void action(onAddProject)}
            >
              <DeliveryIcon name="plus" />
              添加项目
            </button>
          )}
        </header>
        {!error && (
          <table
            className="project-workspace__table"
            aria-label="项目目录"
            aria-busy={loading}
          >
            <colgroup>
              <col className="project-workspace__name-col" />
              <col />
            </colgroup>
            <thead>
              <tr>
                <th scope="col">名称</th>
                <th scope="col">本地目录</th>
              </tr>
            </thead>
            <tbody>
              {loading || !rows.length ? (
                <tr>
                  <td colSpan={2}>
                    <p role="status">
                      {loading ? "正在读取项目列表…" : "尚未登记项目目录。"}
                    </p>
                  </td>
                </tr>
              ) : (
                rows.map((p) => (
                  <tr key={p.id}>
                    <td>
                      <button
                        type="button"
                        className="project-workspace__open"
                        data-project-id={p.id}
                        onClick={() => select(p.id)}
                        title={p.name}
                      >
                        <DeliveryIcon name="folder" />
                        <span>{p.name}</span>
                      </button>
                    </td>
                    <td title={displayPath(p.path)}>
                      <span className="project-workspace__directory">
                        {displayPath(p.path)}
                      </span>
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        )}
      </div>
      {(error || actionError) && (
        <div role="alert" className="project-workspace__error">
          {error || actionError}
          {onRefreshProjects && (
            <button
              type="button"
              disabled={running || loading}
              onClick={() => void action(onRefreshProjects)}
            >
              刷新项目列表
            </button>
          )}
        </div>
      )}
      {id !== null &&
        !error &&
        (selected ? (
          <ProjectDetail
            key={JSON.stringify([selected.id, selected.path])}
            project={selected}
            editors={drafts.current}
            visible={visible}
            removable={!busy && (canRemoveProject?.(selected.id) ?? true)}
            onBack={() => select(null)}
            onOpenWork={onOpenWork}
            onRemoved={(remaining) => {
              setVerifiedList({ source: projects, remaining });
              select(null);
              void action(onRefreshProjects);
            }}
          />
        ) : (
          <div className="project-workspace__detail">
            <button type="button" onClick={() => select(null)}>
              返回项目列表
            </button>
            <p role="status">
              {loading ? "正在读取项目列表…" : "项目已不在本机列表中。"}
            </p>
          </div>
        ))}
      {id !== null && error && (
        <button type="button" onClick={() => select(null)}>
          返回项目列表
        </button>
      )}
    </section>
  );
}
