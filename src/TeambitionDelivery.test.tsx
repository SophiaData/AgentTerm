// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import TeambitionDelivery from "./TeambitionDelivery";

const { invoke, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

const id = "012345678901234567890123";
const sha = "a".repeat(40);
const planVersion = "b".repeat(64);
const settings = {
  version: "c".repeat(64),
  previewOnly: false,
  sourceProject: id,
  sourceExecutor: "联测用户",
  githubRepo: "example/fixture",
  projectDir: "E:\\fixture",
  onlyTaskIds: [],
  baseRef: "refs/remotes/origin/main",
  writableRoots: ["src"],
  agents: {
    planner: "claude",
    frontend: "dsh",
    backend: "codex",
    reviewer: "claude",
  },
  configuredChecks: true,
};

function view(stage: string, hold: string | null = null) {
  const active = {
    id,
    planVersion,
    observedOnly: false,
    task: {
      source: {
        title: "联测 A",
        note: "合成工单",
        url: "https://www.teambition.com/",
      },
      eligible: true,
      registration: {
        state: "linked",
        issue: { number: 7, closed: true, url: "https://github.com/" },
      },
      flow: {
        stage,
        revision: 9,
        head: sha,
        projectId: "fixture",
        item: null,
        hold,
        disposition: null,
        plan: {
          interfaceContract: "UTF-8",
          items: [],
          acceptance: ["进行验收"],
        },
        attempts: [],
      },
    },
  };
  return {
    supported: true,
    enabled: true,
    settings,
    configPath: "E:\\fixture\\delivery-config.json",
    configError: null,
    scanError: null,
    scanning: false,
    paused: false,
    lastScanSlot: 498_000,
    lastScanAt: null,
    error: null,
    ledgerError: null,
    occupancy: {
      managed: true,
      phase: "reserved",
      title: null,
      recoveryRequired: false,
    },
    active,
    entries: [
      {
        id: "second",
        planVersion: null,
        task: {
          ...active.task,
          source: { ...active.task.source, title: "联测 B" },
          flow: null,
        },
      },
    ],
  };
}

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("shows the queued task and sends only the displayed plan version for confirmation", async () => {
  listen.mockResolvedValue(() => {});
  invoke.mockImplementation((command) =>
    command === "delivery_view"
      ? Promise.resolve(view("planApproval"))
      : Promise.reject("本次人工操作已取消"),
  );
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  const queued = await screen.findByRole("button", { name: /联测 B.*排队/ });
  expect(screen.getByRole("region", { name: "联测 A" })).toBeTruthy();
  expect(screen.queryByRole("region", { name: "联测 B" })).toBeNull();
  fireEvent.click(queued);
  expect(queued.getAttribute("aria-current")).toBe("true");
  expect(screen.queryByRole("button", { name: "确认这版方案" })).toBeNull();
  expect(screen.getByText(/「联测 A」正在占用本机执行位/)).toBeTruthy();
  expect(
    invoke.mock.calls.every(([command]) => command === "delivery_view"),
  ).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "返回队列" }));
  expect(screen.queryByRole("region", { name: "联测 B" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "查看当前任务" }));
  expect(screen.queryByText("批准这个提交上线")).toBeNull();
  const confirm = screen.getByRole("button", { name: "确认这版方案" });
  fireEvent.click(confirm);
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("delivery_action", {
      request: {
        id,
        revision: 9,
        target: planVersion,
        action: "confirmPlan",
        detail: "",
      },
    }),
  );
  expect((await screen.findByRole("alert")).textContent).toContain(
    "本次人工操作已取消",
  );
  expect(
    within(screen.getByRole("region", { name: "联测 A" })).getByText(
      "等待确认开工方案",
    ),
  ).toBeTruthy();
});

it("requests approval for the exact tested SHA and hides approvals on hold", async () => {
  listen.mockResolvedValue(() => {});
  let current = view("releaseApproval");
  invoke.mockImplementation((command) => {
    if (command === "delivery_view") return Promise.resolve(current);
    if (command === "reveal_delivery_worktree") return Promise.resolve();
    current = view("releaseApproval", "旧执行待核实");
    return Promise.resolve(current);
  });
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "查看当前任务" }));
  fireEvent.click(await screen.findByRole("button", { name: "打开交付目录" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("reveal_delivery_worktree", {
      id,
      commit: sha,
    }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "批准这个提交上线" }),
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("delivery_action", {
      request: {
        id,
        revision: 9,
        target: sha,
        action: "approveRelease",
        detail: "",
      },
    }),
  );
  expect(await screen.findByText("旧执行待核实")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "批准这个提交上线" })).toBeNull();
});

it("configures a new source from the normal screen in preview mode", async () => {
  listen.mockResolvedValue(() => {});
  const base = {
    ...view("plan"),
    enabled: false,
    settings: null,
    active: null,
    occupancy: null,
    entries: [],
    lastScanSlot: null,
  };
  invoke.mockImplementation((command) =>
    command === "delivery_view" ? Promise.resolve(base) : Promise.resolve(),
  );
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  expect(screen.queryByLabelText("Teambition 项目 ID")).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: "配置接单" }));
  fireEvent.change(await screen.findByLabelText("Teambition 项目 ID"), {
    target: { value: id },
  });
  fireEvent.change(screen.getByLabelText("当前登录用户姓名"), {
    target: { value: "联测用户" },
  });
  fireEvent.change(screen.getByLabelText("GitHub 仓库"), {
    target: { value: "example/fixture" },
  });
  expect(screen.queryByLabelText("本机项目")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "保存并预览" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("setup_delivery", {
      request: expect.objectContaining({
        sourceProject: id,
        sourceExecutor: "联测用户",
        githubRepo: "example/fixture",
        previewOnly: true,
        version: null,
        unitScript: null,
        integrationScript: null,
      }),
    }),
  );
});

it("opens the first queued task with a route to the exact local blocker and still supports scanning and lookup", async () => {
  listen.mockResolvedValue(() => {});
  const base = view("plan");
  invoke.mockImplementation((command) => {
    if (command === "delivery_view")
      return Promise.resolve({
        ...base,
        active: null,
        entries: [
          {
            ...base.entries[0],
            task: { ...base.entries[0].task, flow: base.active.task.flow },
          },
        ],
        occupancy: {
          managed: false,
          phase: "reserved",
          title: "已有手动任务",
          recoveryRequired: true,
        },
      });
    if (command === "lookup_delivery_task")
      return Promise.resolve({ id, title: "原单", reason: "这是父任务" });
    return Promise.resolve();
  });
  const openManual = vi.fn();
  render(
    <TeambitionDelivery
      projects={[]}
      onChooseProject={() => {}}
      onOpenManual={openManual}
    />,
  );
  const detail = within(await screen.findByRole("region", { name: "联测 B" }));
  expect(screen.getByRole("button", { name: /联测 B.*排队/ })).toBeTruthy();
  expect(detail.queryByText("正在制定方案")).toBeNull();
  expect(detail.getByRole("heading", { name: "等待本机执行位" })).toBeTruthy();
  expect(detail.getByText(/「已有手动任务」重启后待核实/)).toBeTruthy();
  expect(detail.getByText("合成工单")).toBeTruthy();
  expect(
    invoke.mock.calls.every(([command]) => command === "delivery_view"),
  ).toBe(true);
  fireEvent.click(detail.getByRole("button", { name: "去核实本地任务" }));
  expect(openManual).toHaveBeenCalledOnce();
  fireEvent.click(detail.getByRole("button", { name: "返回队列" }));
  expect(screen.queryByRole("region", { name: "联测 B" })).toBeNull();
  expect(document.activeElement?.textContent).toBe("接单队列");
  fireEvent.click(screen.getByRole("button", { name: "立即扫描" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("scan_delivery_now", undefined),
  );
  fireEvent.click(screen.getByRole("button", { name: "查单" }));
  const input = screen.getByLabelText("Teambition 链接或任务 ID");
  await waitFor(() => expect((input as HTMLInputElement).disabled).toBe(false));
  fireEvent.change(input, { target: { value: id } });
  fireEvent.click(screen.getByRole("button", { name: "查找任务" }));
  expect(await screen.findByText("这是父任务")).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "接单队列" })).getByText(
      "联测 B",
    ),
  ).toBeTruthy();
});

it("keeps a failed scan and the saved queue visible until a newer scan succeeds", async () => {
  const failure = "teambition-cli 返回失败，退出码 1";
  let current = {
    ...view("plan"),
    lastScanAt: "2026-11-30T08:15:00Z",
    scanError: "",
  };
  listen.mockResolvedValue(() => {});
  invoke.mockImplementation((command) => {
    if (command === "delivery_view") return Promise.resolve(current);
    current = { ...current, scanError: failure };
    return Promise.reject(failure);
  });
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "立即扫描" }));
  expect(await screen.findByText(failure)).toBeTruthy();
  expect(screen.getByRole("button", { name: /联测 B.*排队/ })).toBeTruthy();
  current = { ...current, scanError: "", lastScanAt: "2026-11-30T08:17:00Z" };
  const notify = listen.mock.calls[0]![1] as () => void;
  notify();
  await waitFor(() => expect(screen.queryByText(failure)).toBeNull());
  expect(screen.getByRole("button", { name: /联测 B.*排队/ })).toBeTruthy();
});

it("opens a historical task with its run evidence and without active-task actions", async () => {
  const base = view("releaseApproval");
  const archived = {
    ...base.active,
    id: "history",
    task: {
      ...base.active.task,
      source: { ...base.active.task.source, title: "已交付的任务" },
      flow: {
        ...base.active.task.flow,
        stage: "released",
        disposition: "已核对发布单",
        attempts: [
          {
            step: "integration",
            runner: "Python",
            outcome: "passed",
            number: 1,
            timestamp: "2026-11-30T08:15:00Z",
            summary: "校验通过",
            acceptance: [],
            commit: sha,
            exitCode: 0,
            outputDigest: null,
          },
        ],
      },
    },
  };
  listen.mockResolvedValue(() => {});
  invoke.mockResolvedValue({ ...base, entries: [...base.entries, archived] });
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  const archiveSummary = await screen.findByText("已结束", {
    selector: "summary",
  });
  fireEvent.click(archiveSummary);
  expect(archiveSummary.parentElement?.hasAttribute("open")).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: /已交付的任务/ }));
  expect(screen.getByText("已核对发布单")).toBeTruthy();
  expect(screen.getByText("校验通过")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "批准这个提交上线" })).toBeNull();
});
