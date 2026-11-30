import { useState } from "react";
import { displayPath } from "./projects/displayPath";
import type { Project } from "./projects/types";

type Agent = "claude" | "codex" | "dsh";
type Agents = Record<"planner" | "frontend" | "backend" | "reviewer", Agent>;

export interface DeliverySettings {
  version: string;
  previewOnly: boolean;
  sourceProject: string;
  sourceExecutor: string;
  githubRepo: string;
  projectDir: string;
  baseRef: string;
  writableRoots: string[];
  onlyTaskIds: string[];
  agents: Agents;
  configuredChecks: boolean;
}

interface SetupRequest {
  version: string | null;
  previewOnly: boolean;
  sourceProject: string;
  sourceExecutor: string;
  githubRepo: string;
  onlyTaskIds: string[];
  projectId: string | null;
  baseRef: string;
  writableRoots: string[];
  agents: Agents;
  unitScript: string | null;
  integrationScript: string | null;
}

const agentNames: Record<Agent, string> = {
  claude: "Claude Code",
  codex: "Codex",
  dsh: "DSH",
};
const roles: { id: keyof Agents; label: string }[] = [
  { id: "planner", label: "方案" },
  { id: "frontend", label: "前端" },
  { id: "backend", label: "后端" },
  { id: "reviewer", label: "复核" },
];

function lines(value: string): string[] {
  return value
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

export default function DeliverySetup({
  projects,
  settings,
  busy,
  onSave,
}: {
  projects: Project[];
  settings: DeliverySettings | null;
  busy: boolean;
  onSave: (request: SetupRequest) => void;
}) {
  const [sourceProject, setSourceProject] = useState(
    settings?.sourceProject ?? "",
  );
  const [sourceExecutor, setSourceExecutor] = useState(
    settings?.sourceExecutor ?? "",
  );
  const [repo, setRepo] = useState(settings?.githubRepo ?? "");
  const [scope, setScope] = useState(settings?.onlyTaskIds.join("\n") ?? "");
  const [previewOnly, setPreviewOnly] = useState(settings?.previewOnly ?? true);
  const [projectId, setProjectId] = useState(
    projects.find(
      (project) =>
        displayPath(project.path) === displayPath(settings?.projectDir ?? ""),
    )?.id ?? "",
  );
  const [baseRef, setBaseRef] = useState(
    settings?.baseRef || "refs/remotes/origin/HEAD",
  );
  const [roots, setRoots] = useState(settings?.writableRoots.join("\n") ?? "");
  const [agents, setAgents] = useState<Agents>(
    settings?.agents ?? {
      planner: "claude",
      frontend: "dsh",
      backend: "codex",
      reviewer: "claude",
    },
  );
  const [unitScript, setUnitScript] = useState("");
  const [integrationScript, setIntegrationScript] = useState("");
  const locked = !settings;
  return (
    <form
      className="delivery-setup"
      onSubmit={(event) => {
        event.preventDefault();
        onSave({
          version: settings?.version ?? null,
          previewOnly,
          sourceProject: sourceProject.trim(),
          sourceExecutor: sourceExecutor.trim(),
          githubRepo: repo.trim(),
          onlyTaskIds: [...new Set(lines(scope))],
          projectId: projectId || null,
          baseRef: baseRef.trim(),
          writableRoots: lines(roots),
          agents,
          unitScript: previewOnly ? null : unitScript.trim() || null,
          integrationScript: previewOnly
            ? null
            : integrationScript.trim() || null,
        });
      }}
    >
      <fieldset disabled={busy}>
        <legend>接单来源</legend>
        <label>
          Teambition 项目 ID
          <input
            value={sourceProject}
            onChange={(event) => setSourceProject(event.target.value)}
            required
            maxLength={24}
          />
        </label>
        <label>
          当前登录用户姓名
          <input
            value={sourceExecutor}
            onChange={(event) => setSourceExecutor(event.target.value)}
            required
            maxLength={40}
          />
        </label>
        <label>
          GitHub 仓库
          <input
            placeholder="owner/repo"
            value={repo}
            onChange={(event) => setRepo(event.target.value)}
            required
            maxLength={129}
          />
        </label>
        <label>
          限定子任务 ID，每行一个
          <textarea
            rows={2}
            placeholder="留空接收本人全部未完成子任务"
            value={scope}
            onChange={(event) => setScope(event.target.value)}
          />
        </label>
        {locked ? (
          <p>保存后先扫描并显示符合条件的任务。</p>
        ) : (
          <label>
            接单方式
            <select
              value={previewOnly ? "preview" : "automatic"}
              onChange={(event) =>
                setPreviewOnly(event.target.value === "preview")
              }
            >
              <option value="preview">只读预览</option>
              <option value="automatic">自动登记 Issue 并派工</option>
            </select>
          </label>
        )}
        {!previewOnly && (
          <>
            <label>
              本机项目
              <select
                required
                value={projectId}
                onChange={(event) => setProjectId(event.target.value)}
              >
                <option value="">选择已添加的 Git 仓库</option>
                {projects.map((project) => (
                  <option value={project.id} key={project.id}>
                    {project.name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Git 基线 ref
              <input
                value={baseRef}
                onChange={(event) => setBaseRef(event.target.value)}
                required
              />
            </label>
            <label>
              可改目录或文件，每行一个
              <textarea
                rows={2}
                value={roots}
                required
                onChange={(event) => setRoots(event.target.value)}
              />
            </label>
            <div className="delivery-agent-fields">
              {roles.map(({ id, label }) => (
                <label key={id}>
                  {label} Agent
                  <select
                    value={agents[id]}
                    onChange={(event) =>
                      setAgents({
                        ...agents,
                        [id]: event.target.value as Agent,
                      })
                    }
                  >
                    {Object.entries(agentNames).map(([agent, name]) => (
                      <option value={agent} key={agent}>
                        {name}
                      </option>
                    ))}
                  </select>
                </label>
              ))}
            </div>
            <label>
              自动化测试脚本
              <input
                value={unitScript}
                required={!settings?.configuredChecks}
                placeholder={
                  settings?.configuredChecks
                    ? "留空沿用已保存的命令"
                    : "scripts/test_unit.py"
                }
                onChange={(event) => setUnitScript(event.target.value)}
              />
            </label>
            <label>
              集成测试脚本
              <input
                value={integrationScript}
                required={!settings?.configuredChecks}
                placeholder={
                  settings?.configuredChecks
                    ? "留空沿用已保存的命令"
                    : "scripts/test_integration.py"
                }
                onChange={(event) => setIntegrationScript(event.target.value)}
              />
            </label>
            <p>填写 Git 基线中已有的 Python 测试脚本相对路径。</p>
          </>
        )}
        <button className="primary-button" type="submit">
          {previewOnly ? "保存并预览" : "确认启用自动接单"}
        </button>
      </fieldset>
    </form>
  );
}
