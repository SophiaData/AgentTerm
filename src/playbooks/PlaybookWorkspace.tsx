import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ChangeEvent,
} from "react";
import type { Project } from "../projects/types";
import type {
  Playbook,
  PlaybookExpansion,
  PlaybookParameterDefinition,
  PlaybookVersion,
  ScheduleSpec,
  ScheduledTask,
  ScheduledTaskPlaybook,
} from "../schedule/types";

type Props = {
  projects: Project[];
  onClose?: () => void;
  onNotice?: (message: string) => void;
};

type ParameterEditor = {
  name: string;
  label: string;
  description: string;
  maxLength: string;
};

type PlaybookEditorState = {
  name: string;
  description: string;
  template: string;
  parameters: ParameterEditor[];
};

type ScheduleFormState = {
  name: string;
  projectId: string;
  toolId: string;
  model: string;
  timeoutMinutes: string;
  scheduleKind: ScheduleSpec["kind"];
  minutes: string;
  dailyTime: string;
  cronExpression: string;
};

const EMPTY_EDITOR: PlaybookEditorState = {
  name: "",
  description: "",
  template: "",
  parameters: [],
};

const EMPTY_SCHEDULE_FORM: ScheduleFormState = {
  name: "",
  projectId: "",
  toolId: "codex",
  model: "",
  timeoutMinutes: "20",
  scheduleKind: "interval",
  minutes: "60",
  dailyTime: "09:00",
  cronExpression: "0 9 * * *",
};

function errorText(cause: unknown) {
  return cause instanceof Error ? cause.message : String(cause);
}

function shortDigest(value: string) {
  return value ? value.slice(0, 12) : "未知";
}

function emptyParameters(version: PlaybookVersion | undefined) {
  return Object.fromEntries(
    (version?.parameters ?? []).map((parameter) => [parameter.name, ""]),
  );
}

function latestVersion(playbook: Playbook | undefined) {
  return playbook?.versions[playbook.versions.length - 1];
}

function versionFor(playbook: Playbook | undefined, version: number) {
  return (
    playbook?.versions.find((stored) => stored.version === version) ??
    latestVersion(playbook)
  );
}

function scheduleFromForm(form: ScheduleFormState): ScheduleSpec {
  if (form.scheduleKind === "interval") {
    const minutes = Number(form.minutes.trim());
    if (!/^\d+$/.test(form.minutes.trim()) || minutes < 1 || minutes > 10080) {
      throw new Error("运行间隔需为 1 到 10080 分钟的整数");
    }
    return { kind: "interval", minutes };
  }
  if (form.scheduleKind === "daily") {
    if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(form.dailyTime)) {
      throw new Error("请选择有效的每日执行时间");
    }
    const [hour, minute] = form.dailyTime.split(":").map(Number);
    return { kind: "daily", hour, minute };
  }
  if (form.scheduleKind === "cron") {
    if (!form.cronExpression.trim()) {
      throw new Error("请填写 Cron 表达式");
    }
    return { kind: "cron", expression: form.cronExpression.trim() };
  }
  throw new Error("通用定时任务只支持固定间隔、每日或 Cron");
}

function PlaybookParameterSource({
  binding,
  prompt,
}: {
  binding: ScheduledTaskPlaybook;
  prompt?: string;
}) {
  return (
    <div className="playbook-provenance">
      <strong>
        {`Playbook ${binding.playbookId} · v${binding.version} · r${binding.revision}`}
      </strong>
      <p>
        参数摘要 {shortDigest(binding.parametersSha256)} · 模板摘要{" "}
        {shortDigest(binding.templateSha256)} · 指令摘要{" "}
        {shortDigest(binding.promptSha256)}
      </p>
      <details>
        <summary>查看实际参数与展开指令</summary>
        <pre>{JSON.stringify(binding.parameters, null, 2)}</pre>
        {prompt ? <pre>{prompt}</pre> : null}
      </details>
    </div>
  );
}

function RunSource({
  source,
}: {
  source: NonNullable<ScheduledTask["runs"][number]["playbook"]>;
}) {
  return <PlaybookParameterSource binding={source} prompt={source.prompt} />;
}

export default function PlaybookWorkspace({
  projects,
  onClose,
  onNotice,
}: Props) {
  const [playbooks, setPlaybooks] = useState<Playbook[]>([]);
  const [tasks, setTasks] = useState<ScheduledTask[]>([]);
  const [selectedId, setSelectedId] = useState("");
  const [selectedVersion, setSelectedVersion] = useState(1);
  const [parameters, setParameters] = useState<Record<string, string>>({});
  const [preview, setPreview] = useState<PlaybookExpansion | null>(null);
  const [mode, setMode] = useState<"create" | "edit" | null>(null);
  const [editor, setEditor] = useState<PlaybookEditorState>(EMPTY_EDITOR);
  const [scheduleForm, setScheduleForm] =
    useState<ScheduleFormState>(EMPTY_SCHEDULE_FORM);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const loadVersion = useRef(0);

  const load = useCallback(async (errorPrefix = "") => {
    const version = ++loadVersion.current;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const [storedPlaybooks, snapshot] = await Promise.all([
        invoke<Playbook[]>("playbook_list"),
        invoke<[ScheduledTask[], string | null]>("scheduled_tasks_snapshot"),
      ]);
      if (version !== loadVersion.current) return;
      setPlaybooks(storedPlaybooks);
      setTasks(snapshot[0]);
      setError(null);
    } catch (cause) {
      if (version === loadVersion.current) {
        setError(`${errorPrefix}${errorText(cause)}`);
      }
    } finally {
      if (version === loadVersion.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
    return () => {
      loadVersion.current += 1;
    };
  }, [load]);

  useEffect(() => {
    if (!playbooks.length) {
      if (selectedId) setSelectedId("");
      return;
    }
    const selected =
      playbooks.find((playbook) => playbook.id === selectedId) ?? playbooks[0];
    if (selected.id !== selectedId) setSelectedId(selected.id);
    if (
      !selected.versions.some((version) => version.version === selectedVersion)
    ) {
      const latest = latestVersion(selected);
      if (latest) {
        setSelectedVersion(latest.version);
        setParameters(emptyParameters(latest));
        setPreview(null);
      }
    }
  }, [playbooks, selectedId, selectedVersion]);

  useEffect(() => {
    if (
      scheduleForm.projectId &&
      projects.some((project) => project.id === scheduleForm.projectId)
    ) {
      return;
    }
    const nextProjectId = projects[0]?.id ?? "";
    setScheduleForm((current) =>
      current.projectId === nextProjectId
        ? current
        : { ...current, projectId: nextProjectId },
    );
  }, [projects, scheduleForm.projectId]);

  const selectedPlaybook = playbooks.find(
    (playbook) => playbook.id === selectedId,
  );
  const selectedStoredVersion = versionFor(selectedPlaybook, selectedVersion);
  const selectedTaskCount = tasks.filter((task) => task.playbook).length;
  const canPreview = Boolean(
    selectedPlaybook &&
    selectedStoredVersion &&
    selectedStoredVersion.parameters.every((parameter) =>
      parameters[parameter.name]?.trim(),
    ),
  );

  function choosePlaybook(id: string) {
    const playbook = playbooks.find((stored) => stored.id === id);
    const version = latestVersion(playbook);
    setSelectedId(id);
    if (version) {
      setSelectedVersion(version.version);
      setParameters(emptyParameters(version));
      setScheduleForm((current) => ({
        ...current,
        name: `${version.name} 定时任务`,
      }));
    }
    setPreview(null);
    setError(null);
    setFeedback(null);
  }

  function chooseVersion(version: number) {
    setSelectedVersion(version);
    const stored = versionFor(selectedPlaybook, version);
    setParameters(emptyParameters(stored));
    setPreview(null);
    setError(null);
    setFeedback(null);
  }

  function startCreate() {
    setMode("create");
    setEditor(EMPTY_EDITOR);
    setPreview(null);
    setError(null);
    setFeedback(null);
  }

  function startEdit() {
    if (!selectedStoredVersion) return;
    setMode("edit");
    setEditor({
      name: selectedStoredVersion.name,
      description: selectedStoredVersion.description,
      template: selectedStoredVersion.template,
      parameters: selectedStoredVersion.parameters.map((parameter) => ({
        name: parameter.name,
        label: parameter.label,
        description: parameter.description,
        maxLength: String(parameter.maxLength),
      })),
    });
    setPreview(null);
    setError(null);
    setFeedback(null);
  }

  function updateParameter(index: number, patch: Partial<ParameterEditor>) {
    setEditor((current) => ({
      ...current,
      parameters: current.parameters.map((parameter, itemIndex) =>
        itemIndex === index ? { ...parameter, ...patch } : parameter,
      ),
    }));
  }

  function addParameter() {
    setEditor((current) =>
      current.parameters.length >= 8
        ? current
        : {
            ...current,
            parameters: [
              ...current.parameters,
              { name: "", label: "", description: "", maxLength: "80" },
            ],
          },
    );
  }

  function removeParameter(index: number) {
    setEditor((current) => ({
      ...current,
      parameters: current.parameters.filter(
        (_, itemIndex) => itemIndex !== index,
      ),
    }));
  }

  async function savePlaybook() {
    if (busy) return;
    if (!editor.name.trim() || !editor.template.trim()) {
      setError("请填写 Playbook 名称和模板");
      return;
    }
    const parameterDefinitions: PlaybookParameterDefinition[] = [];
    for (const parameter of editor.parameters) {
      const maxLength = Number(parameter.maxLength);
      if (
        !parameter.name.trim() ||
        !Number.isInteger(maxLength) ||
        maxLength < 1 ||
        maxLength > 200
      ) {
        setError("每个参数都需填写名称，最大长度需为 1 到 200 的整数");
        return;
      }
      parameterDefinitions.push({
        name: parameter.name.trim(),
        label: parameter.label.trim() || parameter.name.trim(),
        description: parameter.description.trim(),
        kind: "text",
        maxLength,
      });
    }
    if (mode === "edit" && !selectedPlaybook) {
      setError("请选择要编辑的 Playbook");
      return;
    }
    const draft = {
      name: editor.name.trim(),
      description: editor.description.trim(),
      template: editor.template,
      parameters: parameterDefinitions,
    };
    setBusy(true);
    setError(null);
    setFeedback(null);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const saved =
        mode === "edit" && selectedPlaybook
          ? await invoke<Playbook>("playbook_update", {
              id: selectedPlaybook.id,
              expectedRevision: selectedPlaybook.revision,
              draft,
            })
          : await invoke<Playbook>("playbook_create", { draft });
      const latest = latestVersion(saved);
      setSelectedId(saved.id);
      if (latest) {
        setSelectedVersion(latest.version);
        setParameters(emptyParameters(latest));
        setScheduleForm((current) => ({
          ...current,
          name: `${latest.name} 定时任务`,
        }));
      }
      setPreview(null);
      setMode(null);
      await load("Playbook 已保存，但刷新列表失败：");
      if (onNotice) {
        onNotice(
          mode === "edit"
            ? "已追加为新的不可变 Playbook 版本"
            : "Playbook 已保存",
        );
      } else {
        setFeedback(
          mode === "edit"
            ? "已追加为新的不可变 Playbook 版本"
            : "Playbook 已保存",
        );
      }
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  }

  async function previewCurrent() {
    if (busy || !selectedPlaybook || !selectedStoredVersion) return;
    setBusy(true);
    setError(null);
    setFeedback(null);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const expansion = await invoke<PlaybookExpansion>("playbook_preview", {
        id: selectedPlaybook.id,
        version: selectedStoredVersion.version,
        revision: selectedStoredVersion.revision,
        parameters,
      });
      setPreview(expansion);
    } catch (cause) {
      setPreview(null);
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  }

  function updateSchedule(patch: Partial<ScheduleFormState>) {
    setScheduleForm((current) => ({ ...current, ...patch }));
  }

  async function createTask() {
    if (busy || !preview) return;
    const project = projects.find((item) => item.id === scheduleForm.projectId);
    if (!project) {
      setError("请选择已登记的项目");
      return;
    }
    if (!scheduleForm.name.trim()) {
      setError("请填写定时任务名称");
      return;
    }
    const timeoutMinutes = Number(scheduleForm.timeoutMinutes);
    if (
      !Number.isInteger(timeoutMinutes) ||
      timeoutMinutes < 1 ||
      timeoutMinutes > 180
    ) {
      setError("单次超时需为 1 到 180 分钟的整数");
      return;
    }
    let schedule: ScheduleSpec;
    try {
      schedule = scheduleFromForm(scheduleForm);
    } catch (cause) {
      setError(errorText(cause));
      return;
    }
    setBusy(true);
    setError(null);
    setFeedback(null);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("create_scheduled_task", {
        draft: {
          name: scheduleForm.name.trim(),
          projectPath: project.path,
          toolId: scheduleForm.toolId,
          model: scheduleForm.model.trim() || null,
          prompt: preview.prompt,
          playbook: {
            playbookId: preview.playbookId,
            version: preview.version,
            revision: preview.revision,
            parameters: preview.parameters,
          },
          schedule,
          timeoutMinutes,
          enabled: false,
          approvalPending: false,
          sourceSessionId: null,
        },
      });
      await load("定时任务已创建，但刷新列表失败：");
      if (onNotice) onNotice("Playbook 定时任务已创建，默认停用");
      else setFeedback("Playbook 定时任务已创建，默认停用");
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  }

  async function toggleTask(task: ScheduledTask) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("set_scheduled_task_enabled", {
        id: task.id,
        enabled: !task.enabled,
      });
      await load("任务状态已变更，但刷新列表失败：");
      setFeedback(task.enabled ? "定时任务已暂停" : "定时任务已启用");
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  }

  const inputChange =
    (key: keyof ScheduleFormState) =>
    (
      event: ChangeEvent<
        HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement
      >,
    ) =>
      updateSchedule({
        [key]: event.target.value,
      } as Partial<ScheduleFormState>);

  return (
    <section className="playbook-workspace" aria-label="Playbook 与定时任务">
      <div className="autopilot-card-heading">
        <div>
          <h2>Playbook 指令模板</h2>
          <span>精确版本绑定 · 有界文本参数 · 不改变工具权限</span>
        </div>
        <div className="playbook-heading-actions">
          <button
            type="button"
            className="at-subtle-button"
            disabled={busy}
            onClick={startCreate}
          >
            新建 Playbook
          </button>
          {onClose ? (
            <button
              type="button"
              className="at-subtle-button"
              aria-label="关闭 Playbook 工作台"
              onClick={onClose}
            >
              收起
            </button>
          ) : null}
        </div>
      </div>

      {error ? (
        <div className="at-inline-error" role="alert">
          {error}
        </div>
      ) : null}
      {feedback ? (
        <div className="at-inline-feedback" role="status">
          {feedback}
        </div>
      ) : null}
      {loading ? (
        <p className="playbook-muted">正在读取本地 Playbook…</p>
      ) : null}

      {mode ? (
        <section className="autopilot-card" aria-label="编辑 Playbook">
          <div className="autopilot-card-heading">
            <h2>
              {mode === "edit"
                ? `基于 v${selectedStoredVersion?.version ?? selectedVersion} 保存新版本`
                : "新建 Playbook"}
            </h2>
            <button
              type="button"
              className="at-subtle-button"
              disabled={busy}
              onClick={() => setMode(null)}
            >
              取消
            </button>
          </div>
          {mode === "edit" ? (
            <p className="autopilot-safety-note">
              旧版本保持不可变；保存后生成新的版本号与 revision。
            </p>
          ) : null}
          <label className="autopilot-field">
            <span>Playbook 名称</span>
            <input
              value={editor.name}
              onChange={(event) =>
                setEditor((current) => ({
                  ...current,
                  name: event.target.value,
                }))
              }
            />
          </label>
          <label className="autopilot-field">
            <span>说明（可选）</span>
            <input
              value={editor.description}
              onChange={(event) =>
                setEditor((current) => ({
                  ...current,
                  description: event.target.value,
                }))
              }
            />
          </label>
          <label className="autopilot-field">
            <span>模板文本（占位符写法：{"{{参数名}}"})</span>
            <textarea
              rows={6}
              value={editor.template}
              onChange={(event) =>
                setEditor((current) => ({
                  ...current,
                  template: event.target.value,
                }))
              }
              placeholder="例如：汇总 {{project}} 当前的发布状态"
            />
          </label>
          <div className="playbook-parameter-editor">
            <div className="playbook-parameter-heading">
              <strong>文本参数（最多 8 个）</strong>
              <button
                type="button"
                className="at-subtle-button"
                disabled={busy || editor.parameters.length >= 8}
                onClick={addParameter}
              >
                添加参数
              </button>
            </div>
            {editor.parameters.length ? null : (
              <p className="playbook-muted">当前模板不使用参数。</p>
            )}
            {editor.parameters.map((parameter, index) => (
              <div className="playbook-parameter-row" key={index}>
                <label className="autopilot-field">
                  <span>参数名</span>
                  <input
                    value={parameter.name}
                    placeholder="project"
                    onChange={(event) =>
                      updateParameter(index, {
                        name: event.target.value,
                      })
                    }
                  />
                </label>
                <label className="autopilot-field">
                  <span>显示名</span>
                  <input
                    value={parameter.label}
                    placeholder="项目"
                    onChange={(event) =>
                      updateParameter(index, {
                        label: event.target.value,
                      })
                    }
                  />
                </label>
                <label className="autopilot-field">
                  <span>参数说明（可选）</span>
                  <input
                    value={parameter.description}
                    placeholder="填写该参数的用途或示例"
                    onChange={(event) =>
                      updateParameter(index, {
                        description: event.target.value,
                      })
                    }
                  />
                </label>
                <label className="autopilot-field">
                  <span>最大长度（1–200）</span>
                  <input
                    type="number"
                    min={1}
                    max={200}
                    value={parameter.maxLength}
                    onChange={(event) =>
                      updateParameter(index, {
                        maxLength: event.target.value,
                      })
                    }
                  />
                </label>
                <span className="playbook-parameter-kind">文本</span>
                <button
                  type="button"
                  className="at-subtle-button"
                  disabled={busy}
                  onClick={() => removeParameter(index)}
                >
                  移除参数
                </button>
              </div>
            ))}
          </div>
          <p className="autopilot-safety-note">
            Playbook 不提供凭据字段，并拒绝文本中的明显凭据样式（如{" "}
            Bearer、password= 和常见令牌前缀）；这不等于能识别所有凭据。
          </p>
          <p className="autopilot-safety-note">
            Playbook 只保存本地模板与文本参数定义，不会执行脚本{" "}
            或自动授予工具、数据、网络和审批权限。
          </p>
          <button
            type="button"
            className="at-subtle-button"
            disabled={busy}
            onClick={() => void savePlaybook()}
          >
            {busy
              ? "保存中…"
              : mode === "edit"
                ? "保存为新版本"
                : "保存 Playbook"}
          </button>
        </section>
      ) : null}

      <div className="playbook-grid">
        <section className="autopilot-card" aria-label="Playbook 版本">
          <div className="autopilot-card-heading">
            <h2>选择精确版本</h2>
            <span>{playbooks.length} 个 Playbook</span>
          </div>
          {playbooks.length ? (
            <>
              <label className="autopilot-field">
                <span>Playbook</span>
                <select
                  value={selectedId}
                  onChange={(event) => choosePlaybook(event.target.value)}
                >
                  {playbooks.map((playbook) => {
                    const latest = latestVersion(playbook);
                    return (
                      <option key={playbook.id} value={playbook.id}>
                        {latest?.name ?? playbook.id} · {playbook.id}
                      </option>
                    );
                  })}
                </select>
              </label>
              <label className="autopilot-field">
                <span>版本</span>
                <select
                  value={selectedStoredVersion?.version ?? selectedVersion}
                  onChange={(event) =>
                    chooseVersion(Number(event.target.value))
                  }
                >
                  {[...(selectedPlaybook?.versions ?? [])]
                    .reverse()
                    .map((version) => (
                      <option key={version.version} value={version.version}>
                        v{version.version} · r{version.revision} ·{" "}
                        {version.name}
                      </option>
                    ))}
                </select>
              </label>
              {selectedStoredVersion ? (
                <div className="playbook-version-card">
                  <strong>{selectedStoredVersion.name}</strong>
                  {selectedStoredVersion.description ? (
                    <p>{selectedStoredVersion.description}</p>
                  ) : null}
                  <p>
                    {`ID ${selectedPlaybook?.id} · 版本 ${selectedStoredVersion.version} · revision ${selectedStoredVersion.revision}`}
                  </p>
                  <pre>{selectedStoredVersion.template}</pre>
                  <button
                    type="button"
                    className="at-subtle-button"
                    disabled={busy}
                    onClick={startEdit}
                  >
                    编辑并保存为新版本
                  </button>
                </div>
              ) : null}
            </>
          ) : loading ? null : (
            <p className="playbook-muted">
              还没有本地 Playbook，先新建一个可复用指令模板。
            </p>
          )}
        </section>

        <section className="autopilot-card" aria-label="Playbook 参数预览">
          <div className="autopilot-card-heading">
            <h2>填写参数并展开预览</h2>
            <span>后端权威校验</span>
          </div>
          {selectedStoredVersion ? (
            <>
              {selectedStoredVersion.parameters.map((parameter) => (
                <label className="autopilot-field" key={parameter.name}>
                  <span>
                    {parameter.label}（{parameter.name}，最多{" "}
                    {parameter.maxLength} 字符）
                  </span>
                  <input
                    value={parameters[parameter.name] ?? ""}
                    maxLength={parameter.maxLength}
                    onChange={(event) => {
                      const value = event.target.value;
                      setParameters((current) => ({
                        ...current,
                        [parameter.name]: value,
                      }));
                      setPreview(null);
                    }}
                  />
                </label>
              ))}
              {selectedStoredVersion.parameters.length ? null : (
                <p className="playbook-muted">此版本没有参数，可直接展开。</p>
              )}
              <button
                type="button"
                className="at-subtle-button"
                disabled={busy || !canPreview}
                onClick={() => void previewCurrent()}
              >
                {busy ? "展开中…" : "展开并预览"}
              </button>
              {preview ? (
                <div className="playbook-preview" aria-live="polite">
                  <div className="playbook-preview-meta">
                    <strong>
                      v{preview.version} · r{preview.revision}
                    </strong>
                    <span>
                      参数摘要 {shortDigest(preview.parametersSha256)}
                    </span>
                    <span>指令摘要 {shortDigest(preview.promptSha256)}</span>
                  </div>
                  <pre aria-label="展开后的指令预览">{preview.prompt}</pre>
                </div>
              ) : (
                <p className="playbook-muted">
                  展开只处理 {"{{参数名}}"}
                  字面量替换，不解析表达式，也不执行命令。
                </p>
              )}
            </>
          ) : (
            <p className="playbook-muted">请选择一个精确版本后填写参数。</p>
          )}
        </section>
      </div>

      <section className="autopilot-card" aria-label="从 Playbook 创建定时任务">
        <div className="autopilot-card-heading">
          <h2>从当前精确版本创建定时任务</h2>
          <span>保存 ID、版本、revision、参数与展开指令</span>
        </div>
        <div className="playbook-schedule-grid">
          <label className="autopilot-field">
            <span>任务名称</span>
            <input value={scheduleForm.name} onChange={inputChange("name")} />
          </label>
          <label className="autopilot-field">
            <span>项目</span>
            <select
              value={scheduleForm.projectId}
              onChange={inputChange("projectId")}
            >
              {projects.length ? null : <option value="">请先登记项目</option>}
              {projects.map((project) => (
                <option key={project.id} value={project.id}>
                  {project.name}
                </option>
              ))}
            </select>
          </label>
          <label className="autopilot-field">
            <span>CLI</span>
            <select
              value={scheduleForm.toolId}
              onChange={inputChange("toolId")}
            >
              <option value="codex">Codex</option>
              <option value="claude">Claude Code</option>
              <option value="agy">Agy</option>
            </select>
          </label>
          <label className="autopilot-field">
            <span>模型（可选）</span>
            <input
              value={scheduleForm.model}
              onChange={inputChange("model")}
              placeholder="留空使用 CLI 默认"
            />
          </label>
          <label className="autopilot-field">
            <span>触发方式</span>
            <select
              value={scheduleForm.scheduleKind}
              onChange={inputChange("scheduleKind")}
            >
              <option value="interval">固定间隔</option>
              <option value="daily">每日定时</option>
              <option value="cron">Cron</option>
            </select>
          </label>
          {scheduleForm.scheduleKind === "interval" ? (
            <label className="autopilot-field">
              <span>间隔（1–10080 分钟）</span>
              <input
                type="number"
                min={1}
                max={10080}
                value={scheduleForm.minutes}
                onChange={inputChange("minutes")}
              />
            </label>
          ) : null}
          {scheduleForm.scheduleKind === "daily" ? (
            <label className="autopilot-field">
              <span>每日时间</span>
              <input
                type="time"
                value={scheduleForm.dailyTime}
                onChange={inputChange("dailyTime")}
              />
            </label>
          ) : null}
          {scheduleForm.scheduleKind === "cron" ? (
            <label className="autopilot-field">
              <span>Cron 表达式</span>
              <input
                value={scheduleForm.cronExpression}
                onChange={inputChange("cronExpression")}
              />
            </label>
          ) : null}
          <label className="autopilot-field">
            <span>单次超时（1–180 分钟）</span>
            <input
              type="number"
              min={1}
              max={180}
              value={scheduleForm.timeoutMinutes}
              onChange={inputChange("timeoutMinutes")}
            />
          </label>
        </div>
        <p className="autopilot-safety-note">
          使用 Playbook 只生成指令文本，不会自动放行工具、数据、网络或审批。
          创建后默认停用，确认后再启用。
        </p>
        <button
          type="button"
          className="at-subtle-button"
          disabled={busy || !preview || !projects.length}
          onClick={() => void createTask()}
        >
          {busy ? "创建中…" : "创建 Playbook 定时任务"}
        </button>
      </section>

      <section className="autopilot-card" aria-label="Playbook 定时任务记录">
        <div className="autopilot-card-heading">
          <h2>任务与运行来源</h2>
          <span>{selectedTaskCount} 个 Playbook 绑定任务</span>
        </div>
        {tasks.filter((task) => task.playbook).length ? (
          <ul className="playbook-task-list">
            {tasks
              .filter((task) => task.playbook)
              .map((task) => (
                <li key={task.id}>
                  <div className="playbook-task-heading">
                    <div>
                      <strong>{task.name}</strong>
                      <span>
                        {task.approvalPending
                          ? "待确认"
                          : task.enabled
                            ? "启用"
                            : "停用"}{" "}
                        · {task.id}
                      </span>
                    </div>
                    <button
                      type="button"
                      className="at-subtle-button"
                      disabled={busy}
                      onClick={() => void toggleTask(task)}
                    >
                      {task.approvalPending
                        ? "确认启用"
                        : task.enabled
                          ? "暂停"
                          : "启用"}
                    </button>
                  </div>
                  {task.playbook ? (
                    <PlaybookParameterSource
                      binding={task.playbook}
                      prompt={task.prompt}
                    />
                  ) : null}
                  {task.runs.length ? (
                    <div className="playbook-run-list">
                      {task.runs.map((run, index) => (
                        <details key={`${task.id}-${run.startedAtMs}-${index}`}>
                          <summary>
                            {run.status} ·{" "}
                            {new Date(run.finishedAtMs).toLocaleString("zh-CN")}
                          </summary>
                          {run.playbook ? (
                            <RunSource source={run.playbook} />
                          ) : (
                            <p className="playbook-muted">
                              这次旧运行没有 Playbook 来源字段。
                            </p>
                          )}
                          <pre>{run.output || "无输出"}</pre>
                        </details>
                      ))}
                    </div>
                  ) : (
                    <p className="playbook-muted">尚无运行记录</p>
                  )}
                </li>
              ))}
          </ul>
        ) : (
          <p className="playbook-muted">
            还没有绑定 Playbook 的定时任务；展开当前版本后可创建。
          </p>
        )}
      </section>
    </section>
  );
}
