// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import PlaybookWorkspace from "./PlaybookWorkspace";
import type {
  Playbook,
  PlaybookExpansion,
  PlaybookVersion,
  ScheduledTask,
} from "../schedule/types";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({ invoke }));

afterEach(() => {
  cleanup();
  invoke.mockReset();
});

const project = {
  id: "project-1",
  name: "AgentTerm",
  path: "E:\\AgentTerm",
};

function version(
  value: number,
  revision: number,
  name: string,
  template: string,
): PlaybookVersion {
  return {
    version: value,
    revision,
    name,
    description: "测试版本",
    template,
    parameters: [
      {
        name: "project",
        label: "项目",
        description: "旧参数说明",
        kind: "text",
        maxLength: 64,
      },
    ],
    createdAtMs: 1_700_000_000_000 + value,
  };
}

function expansionFor(book: Playbook): PlaybookExpansion {
  const latest = book.versions[book.versions.length - 1];
  return {
    playbookId: book.id,
    version: latest.version,
    revision: latest.revision,
    parameters: { project: "数据仓库" },
    parametersSha256: "a".repeat(64),
    templateSha256: "b".repeat(64),
    prompt: "汇总 数据仓库 的发布状态",
    promptSha256: "c".repeat(64),
  };
}

describe("PlaybookWorkspace", () => {
  it("saves a Playbook, previews parameters and creates an exact-version task", async () => {
    const stored: Playbook[] = [];
    const tasks: ScheduledTask[] = [];
    let createdBook: Playbook | undefined;
    invoke.mockImplementation(
      async (command: string, args?: Record<string, unknown>) => {
        if (command === "playbook_list") return stored;
        if (command === "scheduled_tasks_snapshot") return [tasks, null];
        if (command === "playbook_create") {
          createdBook = {
            id: "pb-test-1",
            revision: 1,
            versions: [
              version(1, 1, "每日汇总", "汇总 {{project}} 的发布状态"),
            ],
          };
          stored.push(createdBook);
          return createdBook;
        }
        if (command === "playbook_preview") {
          return expansionFor(createdBook!);
        }
        if (command === "create_scheduled_task") {
          const draft = (args as { draft: Record<string, unknown> }).draft;
          const task: ScheduledTask = {
            id: "task-pb-1",
            name: "每日汇总 定时任务",
            projectPath: project.path,
            toolId: "codex",
            model: null,
            prompt: "汇总 数据仓库 的发布状态",
            playbook: {
              playbookId: "pb-test-1",
              version: 1,
              revision: 1,
              parameters: { project: "数据仓库" },
              parametersSha256: "a".repeat(64),
              templateSha256: "b".repeat(64),
              promptSha256: "c".repeat(64),
            },
            schedule: { kind: "interval", minutes: 60 },
            timeoutMinutes: 20,
            enabled: false,
            approvalPending: false,
            nextRunAtMs: 1_700_000_060_000,
            runs: [],
            sourceSessionId: null,
          };
          expect(draft.prompt).toBe("汇总 数据仓库 的发布状态");
          tasks.push(task);
          return task;
        }
        if (command === "set_scheduled_task_enabled") {
          const id = (args as { id: string }).id;
          const enabled = (args as { enabled: boolean }).enabled;
          const task = tasks.find((item) => item.id === id);
          if (task) task.enabled = enabled;
          return task;
        }
        throw new Error(`unexpected command: ${command}`);
      },
    );
    const user = userEvent.setup();
    render(<PlaybookWorkspace projects={[project]} />);

    expect(
      await screen.findByText(
        "还没有本地 Playbook，先新建一个可复用指令模板。",
      ),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "新建 Playbook" }));
    await user.type(screen.getByLabelText("Playbook 名称"), "每日汇总");
    fireEvent.change(screen.getByLabelText(/模板文本/), {
      target: { value: "汇总 {{project}} 的发布状态" },
    });
    await user.click(screen.getByRole("button", { name: "添加参数" }));
    await user.type(screen.getByLabelText("参数名"), "project");
    await user.type(screen.getByLabelText("显示名"), "项目");
    fireEvent.change(screen.getByLabelText(/最大长度/), {
      target: { value: "64" },
    });
    await user.click(screen.getByRole("button", { name: "保存 Playbook" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("playbook_create", {
        draft: {
          name: "每日汇总",
          description: "",
          template: "汇总 {{project}} 的发布状态",
          parameters: [
            {
              name: "project",
              label: "项目",
              description: "",
              kind: "text",
              maxLength: 64,
            },
          ],
        },
      }),
    );

    const parameterInput =
      await screen.findByLabelText(/项目（project，最多 64 字符）/);
    await user.type(parameterInput, "数据仓库");
    await user.click(screen.getByRole("button", { name: "展开并预览" }));
    expect((await screen.findByLabelText("展开后的指令预览")).textContent).toBe(
      "汇总 数据仓库 的发布状态",
    );
    expect(invoke).toHaveBeenCalledWith("playbook_preview", {
      id: "pb-test-1",
      version: 1,
      revision: 1,
      parameters: { project: "数据仓库" },
    });

    await user.click(
      screen.getByRole("button", { name: "创建 Playbook 定时任务" }),
    );
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "create_scheduled_task",
        expect.objectContaining({
          draft: expect.objectContaining({
            name: "每日汇总 定时任务",
            projectPath: project.path,
            prompt: "汇总 数据仓库 的发布状态",
            enabled: false,
            approvalPending: false,
            sourceSessionId: null,
            playbook: {
              playbookId: "pb-test-1",
              version: 1,
              revision: 1,
              parameters: { project: "数据仓库" },
            },
          }),
        }),
      ),
    );
    expect(
      await screen.findByText(/Playbook pb-test-1 · v1 · r1/),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "启用" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("set_scheduled_task_enabled", {
        id: "task-pb-1",
        enabled: true,
      }),
    );
  });

  it("waits for loaded version options before editing an older exact version", async () => {
    let stored: Playbook[] = [
      {
        id: "pb-ui-1",
        revision: 2,
        versions: [
          version(1, 1, "旧版", "旧模板 {{project}}"),
          version(2, 2, "新版", "新模板 {{project}}"),
        ],
      },
    ];
    invoke.mockImplementation(async (command: string) => {
      if (command === "playbook_list") return stored;
      if (command === "scheduled_tasks_snapshot") return [[], null];
      if (command === "playbook_update") {
        const updated = {
          ...stored[0],
          revision: 3,
          versions: [
            ...stored[0].versions,
            version(3, 3, "第三版", "第三版模板 {{project}}"),
          ],
        };
        stored = [updated];
        return updated;
      }
      throw new Error(`unexpected command: ${command}`);
    });
    const user = userEvent.setup();
    render(<PlaybookWorkspace projects={[project]} />);

    const versionSelect = await screen.findByLabelText("版本");
    const olderVersionOption = await within(versionSelect).findByRole(
      "option",
      { name: /v1 · r1 · 旧版/ },
    );
    expect((versionSelect as HTMLSelectElement).disabled).toBe(false);
    expect((olderVersionOption as HTMLOptionElement).disabled).toBe(false);
    await user.selectOptions(versionSelect, olderVersionOption);
    await user.click(
      screen.getByRole("button", { name: "编辑并保存为新版本" }),
    );
    expect(
      (screen.getByLabelText("参数说明（可选）") as HTMLInputElement).value,
    ).toBe("旧参数说明");
    fireEvent.change(screen.getByLabelText(/模板文本/), {
      target: { value: "第三版模板 {{project}}" },
    });
    await user.click(screen.getByRole("button", { name: "保存为新版本" }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("playbook_update", {
        id: "pb-ui-1",
        expectedRevision: 2,
        draft: {
          name: "旧版",
          description: "测试版本",
          template: "第三版模板 {{project}}",
          parameters: [
            {
              name: "project",
              label: "项目",
              description: "旧参数说明",
              kind: "text",
              maxLength: 64,
            },
          ],
        },
      }),
    );
    expect(await screen.findByText(/v3 · r3 · 第三版/)).toBeTruthy();
  });

  it("renders task and run provenance read-only", async () => {
    const book: Playbook = {
      id: "pb-trace",
      revision: 5,
      versions: [version(2, 5, "来源检查", "任务 {{project}}")],
    };
    const binding = {
      playbookId: "pb-trace",
      version: 2,
      revision: 5,
      parameters: { project: "数据仓库" },
      parametersSha256: "a".repeat(64),
      templateSha256: "b".repeat(64),
      promptSha256: "c".repeat(64),
    };
    const tracedTask: ScheduledTask = {
      id: "task-trace",
      name: "来源任务",
      projectPath: project.path,
      toolId: "codex",
      model: null,
      prompt: "任务展开指令",
      playbook: binding,
      intervalMinutes: 60,
      schedule: { kind: "interval", minutes: 60 },
      timeoutMinutes: 20,
      enabled: false,
      approvalPending: false,
      nextRunAtMs: 1_700_000_000_000,
      runs: [
        {
          startedAtMs: 10,
          finishedAtMs: 20,
          status: "成功",
          exitCode: 0,
          output: "ok",
          playbook: {
            ...binding,
            prompt: "运行展开指令",
          },
        },
      ],
    };
    invoke.mockImplementation(async (command: string) => {
      if (command === "playbook_list") return [book];
      if (command === "scheduled_tasks_snapshot") {
        return [[tracedTask], null];
      }
      throw new Error(`unexpected command: ${command}`);
    });

    render(<PlaybookWorkspace projects={[project]} />);

    expect(
      (await screen.findAllByText(/Playbook pb-trace · v2 · r5/)).length,
    ).toBeGreaterThanOrEqual(2);
    expect(
      screen.getAllByText(/参数摘要 aaaaaaaaaaaa/).length,
    ).toBeGreaterThanOrEqual(2);
    expect(screen.getByText("任务展开指令")).toBeTruthy();
    expect(screen.getByText("运行展开指令")).toBeTruthy();
  });
});
