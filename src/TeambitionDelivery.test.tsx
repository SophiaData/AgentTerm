// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import TeambitionDelivery from "./TeambitionDelivery";

const {
  invoke,
  listen,
  discussionRead,
  inboxRead,
  inboxUpdate,
  savedViewsRead,
} = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  discussionRead: vi.fn(),
  inboxRead: vi.fn(),
  inboxUpdate: vi.fn(),
  savedViewsRead: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args: Record<string, unknown>) => {
    if (command === "list_saved_work_views")
      return Promise.resolve(
        savedViewsRead(args) ?? { scope: args.scope, revision: 0, views: [] },
      );
    if (command === "work_inbox_view")
      return Promise.resolve(
        inboxRead(args) ?? {
          scope: args.scope,
          revision: 0,
          notices: [],
          sourceError: null,
        },
      );
    if (command === "work_inbox_update")
      return Promise.resolve(inboxUpdate(args));
    if (command === "delivery_discussion")
      return (
        discussionRead(args) ??
        Promise.resolve({
          context: `discussion:${args.id}`,
          messages: [],
          inputs: [],
        })
      );
    return invoke(command, args);
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

// jsdom has no top layer. Browser checks cover the native modal, focus trap and Escape.
HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
};

const id = "012345678901234567890123";
const sha = "a".repeat(40);
const planVersion = "b".repeat(64);
const scope = "d".repeat(64);

function inboxWith(targetId: string, title: string, read = false) {
  return {
    scope,
    revision: read ? 2 : 1,
    sourceError: null,
    notices: [
      {
        id: "a".repeat(64),
        targetId,
        title,
        message: "待核实",
        read,
        revision: read ? 2 : 1,
        archived: false,
        current: true,
        snoozedUntilMs: null,
        createdAtMs: 50,
        updatedAtMs: 50,
      },
    ],
  };
}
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
        projectContext: {
          version: "d".repeat(64),
          description: "",
          executionContext: "",
          resources: [],
          members: [],
        },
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
    workspaceScope: scope,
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
  localStorage.clear();
  vi.resetAllMocks();
});

it("opens the views directory in the main pane and applies its verified project and display", async () => {
  listen.mockResolvedValue(() => {});
  invoke.mockResolvedValue(view("planApproval"));
  const original = {
    id: "view-a129284e-9ca6-4a22-a368-30b9e8226991",
    name: "排队交付",
    revision: 1,
    pinned: false,
    archived: false,
    snapshot: {
      filter: "queued",
      projectFilter: "fixture",
      query: "联测",
      display: "table",
    },
  };
  const removed = {
    ...original,
    id: "view-5f8f6f4b-6386-43e8-ac95-02df45770007",
    name: "原项目",
    snapshot: { ...original.snapshot, projectFilter: "removed-project" },
  };
  savedViewsRead.mockImplementation(({ scope: binding }) => ({
    scope: binding,
    revision: 2,
    views: [original, removed],
  }));
  render(
    <TeambitionDelivery
      projects={[{ id: "fixture", name: "数据仓库", path: "E:\\fixture" }]}
      onChooseProject={() => {}}
    />,
  );
  const trigger = await screen.findByRole("button", { name: "全部视图" });
  fireEvent.click(trigger);
  let directory = await screen.findByRole("region", { name: "全部视图" });
  expect(directory.closest(".delivery-main")).toBeTruthy();
  expect(document.activeElement).toBe(
    within(directory).getByRole("heading", { name: "全部视图" }),
  );
  expect(screen.queryByRole("region", { name: "接单队列" })).toBeNull();
  const open = await within(directory).findByRole("button", {
    name: "排队交付",
  });
  await waitFor(() => expect((open as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(open);
  expect(
    await screen.findByRole("heading", { name: "排队交付", level: 1 }),
  ).toBeTruthy();
  const table = within(screen.getByRole("table", { name: "任务表格" }));
  expect(
    table.getByRole("button", { name: /联测 B/ }).getAttribute("data-task-id"),
  ).toBe("second");
  expect(table.queryByRole("button", { name: /联测 A/ })).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("searchbox"));

  fireEvent.click(trigger);
  directory = await screen.findByRole("region", { name: "全部视图" });
  const missingProject = within(directory).getByRole("button", {
    name: "原项目",
  });
  await waitFor(() =>
    expect((missingProject as HTMLButtonElement).disabled).toBe(false),
  );
  fireEvent.click(missingProject);
  expect(
    await screen.findByRole("heading", { name: "原项目", level: 1 }),
  ).toBeTruthy();
  const queue = within(screen.getByRole("region", { name: "接单队列" }));
  expect(queue.getByText("没有符合当前条件的任务。")).toBeTruthy();
  expect(queue.queryByRole("button", { name: /联测/ })).toBeNull();
  expect(invoke.mock.calls.every(([name]) => name === "delivery_view")).toBe(
    true,
  );
});

it.each([false, true])(
  "returns from the views directory to a visible navigation control (compact = %s)",
  async (compact) => {
    listen.mockResolvedValue(() => {});
    invoke.mockResolvedValue(view("planApproval"));
    render(
      <TeambitionDelivery
        projects={[]}
        onChooseProject={() => {}}
        compactNavigation={compact}
      />,
    );
    const work = await screen.findByRole("button", { name: "工作" });
    if (compact) fireEvent.click(work);
    const opener = screen.getByRole("button", { name: "全部视图" });
    fireEvent.click(opener);
    const directory = await screen.findByRole("region", { name: "全部视图" });
    if (compact)
      fireEvent.click(
        within(directory).getByRole("button", { name: "返回工作列表" }),
      );
    else
      fireEvent.keyDown(within(directory).getByRole("heading"), {
        key: "Escape",
      });
    expect(screen.getByRole("region", { name: "接单队列" })).toBeTruthy();
    expect(document.activeElement).toBe(compact ? work : opener);
  },
);

it("opens a scanned child from its parent and creates another child with a separate draft", async () => {
  const base = view("planApproval");
  const child = { ...base.entries[0], id: "e".repeat(24) };
  const current = {
    ...base,
    entries: [child],
    parentIds: { [child.id]: id },
    submissions: { context: "fixture", entries: [] },
  };
  const rootDraft = JSON.stringify({
    input: {
      id: "d".repeat(32),
      title: "全局待核对登记",
      note: "",
      parentId: "f".repeat(24),
      typeId: "2".repeat(24),
    },
    typeName: "任务",
    sent: true,
  });
  localStorage.setItem("agentterm-task-create:fixture", rootDraft);
  invoke.mockImplementation(async (command) => {
    if (command === "delivery_view") return current;
    if (command === "task_creation_options")
      return {
        types: [{ id: "2".repeat(24), name: "任务", required: [] }],
        parents: [],
        nextPageToken: null,
      };
    throw Error(command);
  });
  listen.mockResolvedValue(() => {});
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: /联测 A · #7/ }));
  const related = within(await screen.findByRole("region", { name: "子任务" }));
  fireEvent.click(related.getByRole("button", { name: /联测 B/ }));
  expect(await screen.findByRole("heading", { name: "联测 B" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "父任务 · 联测 A" }));
  fireEvent.click(screen.getByRole("button", { name: "添加子任务" }));
  const dialog = within(
    await screen.findByRole("dialog", { name: "添加子任务" }),
  );
  const parent = dialog.getByRole("button", {
    name: "选择父任务",
  }) as HTMLButtonElement;
  expect(parent.disabled).toBe(true);
  expect(parent.textContent).toContain("联测 A");
  fireEvent.change(dialog.getByRole("textbox", { name: "任务标题" }), {
    target: { value: "校验金额" },
  });
  expect(
    JSON.parse(
      localStorage.getItem("agentterm-task-create:fixture:child:" + id)!,
    ).input.parentId,
  ).toBe(id);
  expect(localStorage.getItem("agentterm-task-create:fixture")).toBe(rootDraft);
  expect(
    invoke.mock.calls.some(([cmd]) => cmd === "submit_delivery_task"),
  ).toBe(false);
});

it("keeps new submissions in the work list while occupied and follows the one registered task", async () => {
  const source = view("planApproval");
  const originalOccupancy = JSON.stringify(source.occupancy);
  const current = {
    ...source,
    settings: { ...source.settings, onlyTaskIds: [id] },
    submissions: {
      context: "fixture",
      entries: [] as import("./TaskSubmission").Submission[],
    },
  };
  invoke.mockImplementation(async (command, args) => {
    if (command === "delivery_view") return structuredClone(current);
    if (command === "task_creation_options")
      return {
        types: [{ id: "2".repeat(24), name: "任务", required: [] }],
        parents: [{ id: "1".repeat(24), title: "父需求" }],
        nextPageToken: null,
      };
    if (command === "submit_delivery_task") {
      const entry = {
        input: args.input,
        status: "pending" as const,
        createdAt: "2026-12-01T00:00:00Z",
        updatedAt: "2026-12-01T00:00:00Z",
        attempts: 0,
        taskId: null,
        error: null,
      };
      current.submissions.entries.push(entry);
      return entry;
    }
    throw Error(command);
  });
  listen.mockResolvedValue(() => {});
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "新建任务" }));
  await screen.findByRole("option", { name: "任务" });
  fireEvent.change(screen.getByRole("textbox", { name: "任务标题" }), {
    target: { value: "新增排队需求" },
  });
  fireEvent.click(screen.getByRole("button", { name: "选择父任务" }));
  fireEvent.click(screen.getByRole("option", { name: "父需求" }));
  fireEvent.change(screen.getByRole("combobox", { name: "任务类型" }), {
    target: { value: "2".repeat(24) },
  });
  fireEvent.click(screen.getByRole("button", { name: "创建任务" }));
  await screen.findByRole("region", { name: "任务登记详情" });
  expect(JSON.stringify(current.occupancy)).toBe(originalOccupancy);
  fireEvent.click(screen.getByRole("button", { name: "返回队列" }));
  const row = await screen.findByRole("button", {
    name: "新增排队需求 · 等待登记",
  });
  fireEvent.click(row);
  const entry = current.submissions.entries[0];
  entry.status = "registered";
  entry.taskId = "3".repeat(24);
  entry.attempts = 3;
  fireEvent(window, new Event("focus"));
  const intake = within(
    await screen.findByRole("region", { name: "接单进度" }),
  );
  expect(intake.getByRole("heading", { name: "未纳入接单范围" })).toBeTruthy();
  expect(intake.getByText(entry.taskId)).toBeTruthy();
  fireEvent.click(intake.getByRole("button", { name: "查看接单设置" }));
  const setup = within(await screen.findByRole("region", { name: "接单设置" }));
  expect(setup.getByLabelText<HTMLTextAreaElement>(/限定子任务 ID/).value).toBe(
    id,
  );
  fireEvent.click(setup.getByRole("button", { name: "返回" }));
  expect(await screen.findByRole("region", { name: "接单进度" })).toBeTruthy();
  expect(
    invoke.mock.calls.some(
      ([cmd]) => cmd === "setup_delivery" || cmd === "set_delivery_enabled",
    ),
  ).toBe(false);
  // A fresh settings read includes this ID; its third-attempt success should queue normally.
  current.settings.onlyTaskIds = [id, entry.taskId];
  fireEvent(window, new Event("focus"));
  await screen.findByRole("heading", { name: "已登记，等待扫描" });
  fireEvent.click(screen.getByRole("button", { name: "返回队列" }));
  const views = within(screen.getByRole("navigation", { name: "任务视图" }));
  fireEvent.click(views.getByRole("button", { name: /待接单/ }));
  fireEvent.click(
    await screen.findByRole("button", {
      name: /新增排队需求 · 已登记，等待扫描/,
    }),
  );
  current.entries.push({
    ...current.entries[0],
    id: entry.taskId,
    task: {
      ...current.entries[0].task,
      source: { ...current.entries[0].task.source, title: entry.input.title },
    },
  });
  fireEvent(window, new Event("focus"));
  await screen.findByRole("region", { name: "新增排队需求" });
  expect(screen.queryByRole("region", { name: "任务登记详情" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "返回队列" }));
  expect(
    screen.getAllByRole("button", { name: /新增排队需求 ·/ }),
  ).toHaveLength(1);
  expect(JSON.stringify(current.occupancy)).toBe(originalOccupancy);
  expect(
    invoke.mock.calls.some(([cmd]) =>
      /approval|action|reserve|claim/.test(cmd),
    ),
  ).toBe(false);
});

it("keeps a local occupied task in the same list, inbox and project view with its original identity", async () => {
  const fixture = view("planApproval");
  const current = {
    ...fixture,
    active: null,
    occupancy: {
      taskId: "local-order",
      generation: 12,
      projectId: "local-project",
      owner: "本人",
      managed: false,
      phase: "reserved",
      recoveryRequired: true,
      title: "定位昨日有效单",
    },
  };
  inboxRead.mockReturnValue(
    inboxWith("local:12:local-order", "定位昨日有效单"),
  );
  invoke.mockImplementation(async (command) =>
    command === "local_task_history"
      ? { items: [], before: null, unreadable: 0 }
      : current,
  );
  listen.mockResolvedValue(() => {});
  const renderLocal = vi.fn((identity) => <p>本地详情 {identity?.taskId}</p>);
  render(
    <TeambitionDelivery
      projects={[{ id: "local-project", name: "本地仓库", path: "E:/local" }]}
      onChooseProject={() => {}}
      renderLocalTask={renderLocal}
    />,
  );
  const row = await screen.findByRole("button", {
    name: "定位昨日有效单 · 待核实",
  });
  expect(row.getAttribute("data-task-id")).toBe("local:12:local-order");
  const inbox = within(screen.getByRole("region", { name: "工作通知收件箱" }));
  expect(
    await inbox.findByRole("button", { name: /打开任务 定位昨日有效单/ }),
  ).toBeTruthy();
  fireEvent.click(
    within(screen.getByRole("navigation", { name: "项目视图" })).getByRole(
      "button",
      { name: /本地仓库/ },
    ),
  );
  expect(screen.queryByRole("button", { name: /联测 B ·/ })).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: "定位昨日有效单 · 待核实" }),
  );
  expect(screen.getByRole("complementary", { name: "工作导航" })).toBeTruthy();
  expect(renderLocal.mock.calls.at(-1)?.[0]).toEqual(
    expect.objectContaining({ taskId: "local-order", generation: 12 }),
  );
  expect(discussionRead).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "返回队列" }));
  expect(screen.getByRole("heading", { name: "本地仓库" })).toBeTruthy();
  expect(document.activeElement?.getAttribute("data-task-id")).toBe(
    "local:12:local-order",
  );
  expect(
    invoke.mock.calls.every(([command]) =>
      ["delivery_view", "local_task_history"].includes(command),
    ),
  ).toBe(true);
});

it("keeps an opened local detail bound to its generation after occupancy changes", async () => {
  const fixture = view("planApproval");
  let current = {
    ...fixture,
    active: null,
    occupancy: {
      taskId: "local-order",
      generation: 12,
      projectId: "fixture",
      owner: "本人",
      managed: false,
      phase: "reserved",
      recoveryRequired: true,
      title: "定位昨日有效单",
    },
  };
  let notify: (() => void) | undefined;
  let notifyInbox: (() => void) | undefined;
  inboxRead.mockImplementation(() =>
    inboxWith(
      `local:${current.occupancy.generation}:local-order`,
      current.occupancy.title,
    ),
  );
  listen.mockImplementation((name, callback) => {
    if (name === "teambition-delivery-changed") notify = callback;
    if (name === "work-inbox-changed") notifyInbox = callback;
    return Promise.resolve(() => {});
  });
  invoke.mockImplementation(async (command) =>
    command === "local_task_history"
      ? { items: [], before: null, unreadable: 0 }
      : current,
  );
  const renderLocal = vi.fn((identity) => <p>绑定 {identity?.generation}</p>);
  render(
    <TeambitionDelivery
      projects={[]}
      onChooseProject={() => {}}
      renderLocalTask={renderLocal}
    />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "定位昨日有效单 · 待核实" }),
  );
  current = {
    ...current,
    occupancy: { ...current.occupancy, generation: 13, title: "后来的任务" },
  };
  notify?.();
  notifyInbox?.();
  await waitFor(() =>
    expect(
      screen.getByRole("button", { name: /打开任务 后来的任务/ }),
    ).toBeTruthy(),
  );
  expect(renderLocal.mock.calls.at(-1)?.[0]?.generation).toBe(12);
  fireEvent.click(screen.getByRole("button", { name: "返回队列" }));
  expect(
    screen.getByRole("button", { name: "后来的任务 · 待核实" }),
  ).toBeTruthy();
});

it("keeps a restored reply and its error visible when the original discussion cannot be read", async () => {
  const draft = {
    id: "d".repeat(32),
    body: "仍要保留的回复",
    replyTo: { kind: "message", id: "e".repeat(32) },
    label: "本机用户的留言",
  };
  const key = `${JSON.stringify([settings.sourceProject, settings.sourceExecutor, settings.githubRepo])}:${id}`;
  localStorage.setItem(
    "agentterm.delivery-discussion-drafts.v1",
    JSON.stringify({ schema: 1, drafts: { [key]: { draft, pending: null } } }),
  );
  discussionRead.mockRejectedValue(new Error("原讨论不可读"));
  invoke.mockResolvedValue(view("planApproval"));
  listen.mockResolvedValue(() => {});
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "查看当前任务" }));
  expect(await screen.findByText(/原讨论不可读/)).toBeTruthy();
  expect(
    (screen.getByRole("textbox", { name: "留言内容" }) as HTMLTextAreaElement)
      .value,
  ).toBe("仍要保留的回复");
  expect(screen.getByRole("button", { name: "重新读取讨论" })).toBeTruthy();
});

it("opens the exact run from an activity, searches saved evidence and returns without closing the task", async () => {
  const base = view("releaseApproval");
  const first = {
    step: "unit",
    runner: "Python",
    number: 1,
    outcome: "failed",
    timestamp: "2026-12-01T01:00:00Z",
    summary: "接口字段校验失败",
    acceptance: ["缺少 order_id"],
    exitCode: 17,
    commit: "1".repeat(40),
    outputDigest: "2".repeat(64),
  };
  const second = {
    ...first,
    step: "review",
    runner: "Claude Code",
    outcome: "passed",
    summary: "独立复核通过",
    exitCode: 0,
    commit: sha,
  };
  let current = {
    ...base,
    active: {
      ...base.active,
      task: {
        ...base.active.task,
        flow: { ...base.active.task.flow, attempts: [first, second] },
      },
    },
  };
  let notify: (() => void) | undefined;
  listen.mockImplementation((event, handler: () => void) => {
    if (event === "teambition-delivery-changed") notify = handler;
    return Promise.resolve(() => {});
  });
  invoke.mockImplementation(() => Promise.resolve(current));
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "查看当前任务" }));
  const trigger = screen.getByRole("button", {
    name: "打开自动化测试第 1 轮记录",
  });
  trigger.focus();
  fireEvent.click(trigger);
  const dialog = screen.getByRole("dialog", { name: "执行记录" });
  const log = within(dialog);
  const result = within(log.getByRole("region", { name: "本次执行详情" }));
  expect(result.getByText("接口字段校验失败")).toBeTruthy();
  fireEvent.click(result.getByText("技术凭证"));
  expect(result.getByText("退出码 17")).toBeTruthy();
  expect(result.getByText(first.commit)).toBeTruthy();
  expect(result.queryByText(sha)).toBeNull();
  current = {
    ...current,
    active: {
      ...current.active,
      task: {
        ...current.active.task,
        flow: {
          ...current.active.task.flow,
          attempts: [
            first,
            second,
            { ...second, step: "integration", summary: "集成通过" },
          ],
        },
      },
    },
  };
  notify?.();
  await waitFor(() => expect(log.getByText("3 / 3 次运行")).toBeTruthy());
  expect(result.getByText("接口字段校验失败")).toBeTruthy();
  fireEvent.change(log.getByRole("searchbox", { name: "搜索执行记录" }), {
    target: { value: "独立复核" },
  });
  expect(log.getByText("1 / 3 次运行")).toBeTruthy();
  expect(result.getByText("独立复核通过")).toBeTruthy();
  expect(result.queryByText(first.commit)).toBeNull();
  fireEvent.change(log.getByRole("searchbox", { name: "搜索执行记录" }), {
    target: { value: "不存在的回执" },
  });
  expect(result.getByText("没有匹配的执行记录。")).toBeTruthy();
  fireEvent(dialog, new Event("cancel", { bubbles: true, cancelable: true }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("region", { name: "联测 A" })).toBeTruthy();
  expect(document.activeElement).toBe(trigger);
  expect(
    invoke.mock.calls.every(([command]) => command === "delivery_view"),
  ).toBe(true);
});

it("routes the inbox to the pending approval and can hide properties without hiding the decision", async () => {
  listen.mockResolvedValue(() => {});
  invoke.mockResolvedValue(view("planApproval"));
  inboxRead.mockReturnValue(inboxWith(id, "联测 A"));
  inboxUpdate.mockReturnValue(inboxWith(id, "联测 A", true));
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  const inbox = within(
    await screen.findByRole("region", { name: "工作通知收件箱" }),
  );
  expect(inbox.queryByRole("button", { name: /联测 B/ })).toBeNull();
  fireEvent.click(
    await inbox.findByRole("button", { name: /打开任务 联测 A/ }),
  );
  const detail = within(await screen.findByRole("region", { name: "联测 A" }));
  expect(inboxUpdate).toHaveBeenCalledExactlyOnceWith({
    scope,
    request: expect.objectContaining({ id: "a".repeat(64), action: "read" }),
  });
  expect(
    invoke.mock.calls.some(([command]) => command === "delivery_action"),
  ).toBe(false);
  expect(detail.getByText("UTF-8")).toBeTruthy();
  expect(detail.getByText("合成工单")).toBeTruthy();
  fireEvent.click(detail.getByRole("button", { name: "切换任务属性" }));
  expect(
    detail.queryByRole("complementary", { name: "任务属性和执行日志" }),
  ).toBeNull();
  expect(detail.getByRole("button", { name: "确认这版方案" })).toBeTruthy();
  fireEvent.click(detail.getByRole("button", { name: "切换任务属性" }));
  expect(
    detail.getByRole("complementary", { name: "任务属性和执行日志" }),
  ).toBeTruthy();
});

it("lets an operator return a legacy plan missing the project snapshot", async () => {
  const current = view("planApproval");
  const active = current.active;
  invoke.mockResolvedValue({
    ...current,
    active: {
      ...active,
      task: {
        ...active.task,
        flow: { ...active.task.flow, projectContext: undefined },
      },
    },
  });
  listen.mockResolvedValue(() => {});
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "查看当前任务" }));
  const detail = within(await screen.findByRole("region", { name: "联测 A" }));
  expect(detail.queryByRole("button", { name: "确认这版方案" })).toBeNull();
  expect(detail.getByText(/这版方案缺少项目资料快照/)).toBeTruthy();
  fireEvent.click(detail.getByRole("button", { name: "退回方案" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("delivery_action", {
      request: expect.objectContaining({
        id,
        target: planVersion,
        revision: 9,
        action: "republishPlan",
      }),
    }),
  );
});

it("keeps the narrow task and its draft when opening properties or work navigation", async () => {
  let narrow = true;
  const media = new EventTarget();
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: narrow && query === "(max-width: 767px)",
    addEventListener: media.addEventListener.bind(media),
    removeEventListener: media.removeEventListener.bind(media),
  }));
  try {
    listen.mockResolvedValue(() => {});
    invoke.mockResolvedValue(view("planApproval"));
    inboxRead.mockReturnValue(inboxWith(id, "联测 A"));
    inboxUpdate.mockReturnValue(inboxWith(id, "联测 A", true));
    render(
      <TeambitionDelivery
        compactNavigation
        appNavigation
        projects={[]}
        onChooseProject={() => {}}
      />,
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "查看当前任务" }),
    );
    const task = within(await screen.findByRole("region", { name: "联测 A" }));
    const draft = await task.findByRole<HTMLTextAreaElement>("textbox", {
      name: "留言内容",
    });
    fireEvent.change(draft, { target: { value: "这条留言还没发送" } });
    const toggle = task.getByRole("button", { name: "切换任务属性" });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(
      screen.queryByRole("dialog", { name: "任务属性和执行日志" }),
    ).toBeNull();
    toggle.focus();
    fireEvent.click(toggle);
    const sheet = screen.getByRole("dialog", { name: "任务属性和执行日志" });
    expect(document.activeElement).toBe(
      within(sheet).getByRole("button", { name: "关闭任务属性" }),
    );
    fireEvent(sheet, new Event("cancel", { bubbles: true, cancelable: true }));
    expect(document.activeElement).toBe(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    const opener = task.getByRole("button", { name: "展开工作导航" });
    fireEvent.click(opener);
    const sidebar = within(
      screen.getByRole("complementary", { name: "工作导航" }),
    );
    fireEvent.keyDown(sidebar.getByRole("button", { name: "关闭工作导航" }), {
      key: "Escape",
    });
    expect(document.activeElement).toBe(opener);
    fireEvent.click(opener);
    fireEvent.click(
      await screen.findByRole("button", { name: /^打开任务 联测 A，/ }),
    );
    await waitFor(() =>
      expect(document.activeElement).toBe(
        task.getByRole("heading", { name: "联测 A" }),
      ),
    );
    opener.focus();
    act(() => {
      narrow = false;
      media.dispatchEvent(new Event("change"));
    });
    expect(document.activeElement).toBe(
      task.getByRole("button", { name: "返回队列" }),
    );
    act(() => {
      narrow = true;
      media.dispatchEvent(new Event("change"));
    });
    expect(document.activeElement).toBe(opener);
    expect(task.getByRole("textbox", { name: "留言内容" })).toBe(draft);
    expect(draft.value).toBe("这条留言还没发送");
    fireEvent.click(task.getByLabelText("更多任务操作"));
    fireEvent.click(task.getByRole("button", { name: "返回队列" }));
    expect(screen.queryByRole("region", { name: "联测 A" })).toBeNull();
    expect(
      invoke.mock.calls.some(([command]) => command === "delivery_action"),
    ).toBe(false);
  } finally {
    vi.unstubAllGlobals();
  }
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
  expect(screen.queryByRole("region", { name: "联测 A" })).toBeNull();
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
    within(screen.getByRole("region", { name: "联测 A" })).getByRole(
      "heading",
      { name: "等待确认开工方案" },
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

it("shows the local blocker, preserves the night window and supports scanning and lookup", async () => {
  listen.mockResolvedValue(() => {});
  const base = view("plan");
  let paused = true;
  invoke.mockImplementation((command) => {
    if (command === "delivery_view")
      return Promise.resolve({
        ...base,
        active: null,
        paused,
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
  const queued = await screen.findByRole("button", { name: /联测 B.*排队/ });
  fireEvent.click(queued);
  const detail = within(screen.getByRole("region", { name: "联测 B" }));
  expect(detail.queryByText("正在制定方案")).toBeNull();
  expect(detail.getByRole("heading", { name: "等待本机执行位" })).toBeTruthy();
  expect(detail.getByText(/「已有手动任务」重启后待核实/)).toBeTruthy();
  expect(detail.getByText(/08:00 起恢复派发/)).toBeTruthy();
  const scan = screen.getByRole<HTMLButtonElement>("button", {
    name: "立即扫描",
  });
  expect(scan.disabled).toBe(true);
  expect(detail.getByText("合成工单")).toBeTruthy();
  expect(
    invoke.mock.calls.every(([command]) => command === "delivery_view"),
  ).toBe(true);
  fireEvent.click(detail.getByRole("button", { name: "去核实本地任务" }));
  expect(openManual).toHaveBeenCalledOnce();
  fireEvent.click(detail.getByRole("button", { name: "返回队列" }));
  expect(screen.queryByRole("region", { name: "联测 B" })).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: /联测 B.*排队/ }),
  );
  paused = false;
  fireEvent(window, new Event("focus"));
  const listScan = screen.getByRole<HTMLButtonElement>("button", {
    name: "立即扫描",
  });
  await waitFor(() => expect(listScan.disabled).toBe(false));
  fireEvent.click(listScan);
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("scan_delivery_now", undefined),
  );
  fireEvent.click(screen.getByRole("button", { name: "查单" }));
  const input = screen.getByLabelText("Teambition 链接或任务 ID");
  await waitFor(() => expect((input as HTMLInputElement).disabled).toBe(false));
  fireEvent.change(input, { target: { value: id } });
  fireEvent.click(screen.getByRole("button", { name: "查找任务" }));
  expect(await screen.findByText("这是父任务")).toBeTruthy();
  expect(screen.queryByRole("region", { name: "接单队列" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "返回" }));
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
  const notify = listen.mock.calls.find(
    ([name]) => name === "teambition-delivery-changed",
  )![1] as () => void;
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
  const history = within(await screen.findByRole("region", { name: "已结束" }));
  fireEvent.click(history.getByRole("button", { name: /已交付的任务/ }));
  const detail = within(screen.getByRole("region", { name: "已交付的任务" }));
  expect(detail.getByText("已核对发布单")).toBeTruthy();
  const properties = within(
    detail.getByRole("complementary", { name: "任务属性和执行日志" }),
  );
  expect(properties.getByText("集成测试")).toBeTruthy();
  fireEvent.click(properties.getByRole("button", { name: "查看全部执行记录" }));
  const log = within(screen.getByRole("dialog", { name: "执行记录" }));
  expect(log.getByText("校验通过")).toBeTruthy();
  fireEvent.click(log.getByText("技术凭证"));
  expect(log.getByText("退出码 0")).toBeTruthy();
  expect(log.getByText(sha)).toBeTruthy();
  fireEvent.click(log.getByRole("button", { name: "关闭执行记录" }));
  expect(detail.getByText("校验通过")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "批准这个提交上线" })).toBeNull();
});

it("combines status and Issue search and restores the same filtered list after task navigation", async () => {
  const base = view("planApproval");
  const queued = {
    ...base.entries[0],
    task: {
      ...base.entries[0].task,
      registration: { state: "linked", issue: { number: 88, closed: false } },
    },
  };
  listen.mockResolvedValue(() => {});
  invoke.mockResolvedValue({ ...base, entries: [queued] });
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  const list = within(await screen.findByRole("region", { name: "接单队列" }));
  const toolbar = within(screen.getByRole("group", { name: "任务工具栏" }));
  const filter = toolbar.getByRole("combobox", { name: "筛选任务状态" });
  const input = toolbar.getByRole("searchbox", { name: "搜索已同步任务" });
  const pending = list.getByRole("region", { name: "待接单" });
  expect(
    within(pending).getByRole("button", { name: /联测 B.*#88.*排队/ }),
  ).toBeTruthy();
  fireEvent.change(input, { target: { value: "b #88" } });
  expect(list.queryByRole("button", { name: /联测 A/ })).toBeNull();
  fireEvent.click(list.getByRole("button", { name: /联测 B/ }));
  const detail = screen.getByRole("region", { name: "联测 B" });
  expect(screen.queryByRole("region", { name: "接单队列" })).toBeNull();
  expect(
    within(detail).getByRole("region", { name: "原任务说明" }),
  ).toBeTruthy();
  expect(within(detail).getByRole("region", { name: "任务动态" })).toBeTruthy();
  expect(
    within(detail).queryByRole("navigation", { name: "任务详情视图" }),
  ).toBeNull();

  fireEvent.keyDown(within(detail).getByRole("heading", { name: "联测 B" }), {
    key: "Escape",
  });
  expect(screen.queryByRole("region", { name: "联测 B" })).toBeNull();
  expect(document.activeElement).toBe(
    list.getByRole("button", { name: /联测 B/ }),
  );
  expect((input as HTMLInputElement).value).toBe("b #88");
  expect(list.queryByRole("button", { name: /联测 A/ })).toBeNull();
  fireEvent.change(filter, { target: { value: "attention" } });
  expect(list.getByText("没有符合当前条件的任务。")).toBeTruthy();
  fireEvent.click(list.getByRole("button", { name: "清除筛选" }));
  expect((input as HTMLInputElement).value).toBe("");
  expect((filter as HTMLSelectElement).value).toBe("all");
  expect(list.getAllByRole("button", { name: /联测/ })).toHaveLength(2);
  expect(
    invoke.mock.calls.every(([command]) => command === "delivery_view"),
  ).toBe(true);
});

it("keeps the selected task and evidence view when the same task changes group on refresh", async () => {
  const base = view("planApproval");
  let current = base;
  let notify: (() => void) | undefined;
  listen.mockImplementation((event, handler: () => void) => {
    if (event === "teambition-delivery-changed") notify = handler;
    return Promise.resolve(() => {});
  });
  invoke.mockImplementation(() => Promise.resolve(current));
  const onOpenManual = vi.fn();
  const { rerender } = render(
    <TeambitionDelivery
      projects={[]}
      onChooseProject={() => {}}
      onOpenManual={onOpenManual}
    />,
  );
  const list = within(await screen.findByRole("region", { name: "接单队列" }));
  const firstRow = list.getByRole("button", { name: /联测 A/ });
  const secondRow = list.getByRole("button", { name: /联测 B/ });
  firstRow.focus();
  fireEvent.keyDown(firstRow, { key: "ArrowDown" });
  expect(document.activeElement).toBe(secondRow);
  fireEvent.click(firstRow);
  const detail = within(screen.getByRole("region", { name: "联测 A" }));
  fireEvent.click(detail.getByRole("button", { name: "查看执行记录" }));
  expect(
    within(screen.getByRole("dialog", { name: "执行记录" })).getByText(
      "暂无执行记录。",
    ),
  ).toBeTruthy();
  current = {
    ...base,
    active: {
      ...base.active,
      task: {
        ...base.active.task,
        flow: { ...base.active.task.flow, stage: "build", revision: 10 },
      },
    },
  };
  notify?.();
  await waitFor(() =>
    expect(detail.queryByRole("button", { name: "确认这版方案" })).toBeNull(),
  );
  expect(detail.getByRole("region", { name: "任务动态" })).toBeTruthy();
  expect(detail.queryByRole("button", { name: "确认这版方案" })).toBeNull();
  expect(screen.getByRole("dialog", { name: "执行记录" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "关闭执行记录" }));
  fireEvent.click(screen.getByLabelText("更多任务操作"));
  fireEvent.click(screen.getByRole("button", { name: "查单" }));
  fireEvent.click(screen.getByRole("button", { name: "返回" }));
  expect(document.activeElement).toBe(
    detail.getByRole("heading", { name: "联测 A" }),
  );
  expect(detail.getByRole("region", { name: "任务动态" })).toBeTruthy();
  fireEvent.click(detail.getByRole("button", { name: "查看执行记录" }));
  rerender(
    <TeambitionDelivery
      projects={[]}
      onChooseProject={() => {}}
      visible={false}
    />,
  );
  expect(screen.queryByRole("dialog", { name: "执行记录" })).toBeNull();
  rerender(
    <TeambitionDelivery projects={[]} onChooseProject={() => {}} visible />,
  );
  expect(screen.getByRole("dialog", { name: "执行记录" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "关闭执行记录" }));
  expect(detail.getByRole("region", { name: "任务动态" })).toBeTruthy();
  fireEvent.click(detail.getByRole("button", { name: "返回队列" }));
  const refreshed = within(
    list.getByRole("region", { name: "进行中" }),
  ).getByRole("button", { name: /联测 A/ });
  expect(document.activeElement).toBe(refreshed);
  expect(list.queryByRole("region", { name: "待处理" })).toBeNull();
});

it("keeps the open task and evidence after a new task comes first", async () => {
  const base = view("planApproval");
  let current: Omit<typeof base, "active"> & {
    active: typeof base.active | null;
  } = {
    ...base,
    active: null,
  };
  let notify: (() => void) | undefined;
  listen.mockImplementation((event, handler: () => void) => {
    if (event === "teambition-delivery-changed") notify = handler;
    return Promise.resolve(() => {});
  });
  invoke.mockImplementation(() => Promise.resolve(current));
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: /联测 B.*排队/ }));
  const detail = within(screen.getByRole("region", { name: "联测 B" }));
  fireEvent.click(detail.getByRole("button", { name: "查看执行记录" }));
  expect(
    within(screen.getByRole("dialog", { name: "执行记录" })).getByText(
      "暂无执行记录。",
    ),
  ).toBeTruthy();
  current = base;
  notify?.();
  await waitFor(() =>
    expect(detail.getByText(/「联测 A」正在占用本机执行位/)).toBeTruthy(),
  );
  expect(detail.getByRole("heading", { name: "联测 B" })).toBeTruthy();
  expect(
    within(screen.getByRole("dialog", { name: "执行记录" })).getByText(
      "联测 B",
    ),
  ).toBeTruthy();
  expect(detail.getByRole("region", { name: "任务动态" })).toBeTruthy();
  expect(detail.queryByRole("button", { name: "确认这版方案" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "关闭执行记录" }));
  fireEvent.click(detail.getByRole("button", { name: "返回队列" }));
  expect(screen.getByRole("button", { name: /联测 A.*开工方案/ })).toBeTruthy();
});

it("filters by real project membership and keeps actions reachable through the work navigation", async () => {
  const base = view("planApproval");
  listen.mockResolvedValue(() => {});
  invoke.mockResolvedValue({
    ...base,
    entries: [
      ...base.entries,
      {
        ...base.active,
        id: "historical",
        task: {
          ...base.active.task,
          source: { title: "历史交付", note: "" },
          flow: {
            ...base.active.task.flow,
            stage: "released",
            projectId: "history",
          },
        },
      },
    ],
  });
  const openManual = vi.fn();
  const openSessions = vi.fn();
  const openSchedule = vi.fn();
  render(
    <TeambitionDelivery
      projects={[
        { id: "fixture", name: "数据仓库", path: "E:\\fixture" },
        { id: "history", name: "历史项目", path: "E:\\history" },
      ]}
      onChooseProject={() => {}}
      onOpenManual={openManual}
      onReturnToSessions={openSessions}
      onOpenSchedule={openSchedule}
    />,
  );

  const rail = within(
    await screen.findByRole("complementary", { name: "应用导航" }),
  );
  const workNavigation = within(
    screen.getByRole("complementary", { name: "工作导航" }),
  );
  const list = within(screen.getByRole("region", { name: "接单队列" }));
  expect(screen.queryByRole("region", { name: "联测 A" })).toBeNull();
  const views = within(
    workNavigation.getByRole("navigation", { name: "任务视图" }),
  );
  const pending = views.getByRole("button", { name: /待接单/ });
  fireEvent.click(pending);
  expect(pending.getAttribute("aria-current")).toBe("page");
  expect(list.queryByRole("button", { name: /联测 A/ })).toBeNull();
  expect(list.getByRole("button", { name: /联测 B/ })).toBeTruthy();

  const projectsList = within(
    workNavigation.getByRole("navigation", { name: "项目视图" }),
  );
  const project = projectsList.getByRole("button", { name: /数据仓库.*2/ });
  fireEvent.click(project);
  expect(project.getAttribute("aria-current")).toBe("page");
  expect(
    screen.getByRole("heading", { name: "数据仓库", level: 1 }),
  ).toBeTruthy();
  expect(list.getByRole("button", { name: /联测 A/ })).toBeTruthy();
  expect(list.getByRole("button", { name: /联测 B/ })).toBeTruthy();
  expect(list.queryByRole("button", { name: /历史交付/ })).toBeNull();

  fireEvent.click(rail.getByRole("button", { name: "搜索任务" }));
  expect(document.activeElement).toBe(screen.getByRole("searchbox"));
  for (const [name, callback] of [
    ["本地任务", openManual],
    ["返回会话", openSessions],
    ["定时任务", openSchedule],
  ] as const) {
    fireEvent.click(rail.getByRole("button", { name }));
    expect(callback).toHaveBeenCalledOnce();
  }
  const settingsButton = rail.getByRole("button", { name: "接单设置" });
  fireEvent.click(settingsButton);
  fireEvent.click(screen.getByRole("button", { name: "返回" }));
  expect(document.activeElement).toBe(settingsButton);
});

it("switches list and board, navigates matching tasks and restores row focus", async () => {
  listen.mockResolvedValue(() => {});
  invoke.mockResolvedValue(view("planApproval"));
  render(
    <TeambitionDelivery
      projects={[]}
      onChooseProject={() => {}}
      compactNavigation
    />,
  );
  const queue = within(await screen.findByRole("region", { name: "接单队列" }));
  const work = screen.getByRole("button", { name: "工作" });
  expect(work.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(work);
  const workNavigation = within(
    screen.getByRole("complementary", { name: "工作导航" }),
  );
  fireEvent.click(workNavigation.getByRole("button", { name: /全部任务/ }));
  expect(work.getAttribute("aria-expanded")).toBe("false");
  expect(document.activeElement).toBe(work);

  fireEvent.click(queue.getByRole("button", { name: "收起待处理" }));
  expect(queue.queryByRole("button", { name: /联测 A/ })).toBeNull();
  const row = queue.getByRole("button", { name: /联测 B/ });
  fireEvent.click(row);
  const panel = screen.getByRole("region", { name: "联测 B" });
  expect(
    (
      within(panel).getByRole("button", {
        name: "上一项任务",
      }) as HTMLButtonElement
    ).disabled,
  ).toBe(true);
  fireEvent.click(within(panel).getByRole("button", { name: "返回队列" }));
  expect(document.activeElement).toBe(row);
  fireEvent.click(screen.getByRole("button", { name: "状态看板" }));
  expect(
    screen.getByRole("button", { name: "状态看板", pressed: true }),
  ).toBeTruthy();
  expect(queue.getByRole("button", { name: /联测 A/ })).toBeTruthy();
  const boardRow = queue.getByRole("button", { name: /联测 B/ });
  fireEvent.click(boardRow);
  const boardPanel = screen.getByRole("region", { name: "联测 B" });
  const menuTrigger = within(boardPanel).getByLabelText("更多任务操作");
  const menu = menuTrigger.closest("details")!;
  menu.open = true;
  fireEvent.pointerDown(
    within(boardPanel).getByRole("heading", { name: "联测 B" }),
  );
  expect(menu.open).toBe(false);
  menu.open = true;
  fireEvent.keyDown(menuTrigger, { key: "Escape" });
  expect(menu.open).toBe(false);
  expect(screen.getByRole("region", { name: "联测 B" })).toBe(boardPanel);
  expect(document.activeElement).toBe(menuTrigger);
  menu.open = true;
  const previous = within(boardPanel).getByRole("button", {
    name: "上一项任务",
  });
  previous.focus();
  fireEvent.click(previous);
  expect(menu.open).toBe(false);
  expect(screen.getByRole("region", { name: "联测 A" })).toBe(boardPanel);
  expect(document.activeElement).toBe(
    within(boardPanel).getByRole("heading", { name: "联测 A" }),
  );
  fireEvent.keyDown(
    within(boardPanel).getByRole("heading", { name: "联测 A" }),
    {
      key: "k",
    },
  );
  expect(screen.getByRole("region", { name: "联测 A" })).toBe(boardPanel);
  fireEvent.keyDown(
    within(boardPanel).getByRole("heading", { name: "联测 A" }),
    {
      key: "j",
    },
  );
  expect(screen.getByRole("region", { name: "联测 B" })).toBe(boardPanel);
  expect(within(boardPanel).getByText("2 / 2")).toBeTruthy();
  fireEvent.keyDown(
    within(boardPanel).getByRole("heading", { name: "联测 B" }),
    {
      key: "k",
    },
  );
  expect(screen.getByRole("region", { name: "联测 A" })).toBe(boardPanel);
  fireEvent.click(
    within(boardPanel).getByRole("button", { name: "下一项任务" }),
  );
  fireEvent.keyDown(
    within(boardPanel).getByRole("heading", { name: "联测 B" }),
    {
      key: "Escape",
    },
  );
  expect(screen.queryByRole("region", { name: "联测 B" })).toBeNull();
  expect(document.activeElement).toBe(boardRow);
});

it("keeps the same filtered identity across the table, project swimlanes and task detail", async () => {
  listen.mockResolvedValue(() => {});
  invoke.mockResolvedValue(view("planApproval"));
  const page = render(
    <TeambitionDelivery projects={[]} onChooseProject={() => {}} />,
  );
  const queue = within(await screen.findByRole("region", { name: "接单队列" }));
  fireEvent.change(screen.getByRole("searchbox"), {
    target: { value: "联测 B" },
  });
  fireEvent.click(screen.getByRole("button", { name: "任务表格" }));
  const table = within(queue.getByRole("table", { name: "任务表格" }));
  expect(
    table.getByRole("button", { name: /联测 B/ }).getAttribute("data-task-id"),
  ).toBe("second");
  expect(table.queryByRole("button", { name: /联测 A/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "任务泳道" }));
  const matrix = within(queue.getByRole("table", { name: "项目任务泳道" }));
  expect(matrix.getByRole("columnheader", { name: "待接单" })).toBeTruthy();
  const row = matrix.getByRole("button", { name: /联测 B/ });
  fireEvent.click(row);
  expect(screen.getByRole("region", { name: "联测 B" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "返回队列" }));
  expect(document.activeElement?.getAttribute("data-task-id")).toBe("second");
  page.unmount();
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  expect(
    (await screen.findByRole("button", { name: "任务泳道" })).getAttribute(
      "aria-pressed",
    ),
  ).toBe("true");
});
