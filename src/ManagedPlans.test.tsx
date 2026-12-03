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
import ManagedPlans from "./ManagedPlans";
import type { ManagedClaim, PlanInput, PlanView } from "./managedPlan";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const first = { id: "project-a", name: "数据项目", path: "E:/data" };
const second = { id: "project-b", name: "另一个项目", path: "E:/other" };
const input: PlanInput = {
  requestId: "request-one",
  title: "样本整理",
  goal: "形成汇总",
  scope: "离线样本",
  criteria: { C1: "核对合计" },
  items: [
    {
      id: "work",
      role: "执行",
      goal: "汇总数据",
      dependsOn: [],
      writePaths: [],
      outputs: ["summary.md"],
      criterionIds: ["C1"],
    },
  ],
  acceptance: {
    revision: 1,
    checks: [
      {
        id: "check",
        criterionIds: ["C1"],
        assertion: "合计应一致",
        script: { path: "check.py", sha256: "a".repeat(64) },
        dependencies: [],
        fixtures: [],
        timeoutSeconds: 30,
      },
    ],
  },
};

function snapshot(data = input, revision = 1, latest = revision): PlanView {
  return {
    spec: {
      input: data,
      projectId: first.id,
      taskId: "managed-test",
      planDigest: `digest-${revision}`,
    },
    planRevision: revision,
    latestRevision: latest,
    state: revision === latest ? "saved" : "superseded",
    acceptanceStatus: "notRun",
    contractFilesCurrent: true,
    events: [],
  };
}

function mount(projects = [first]) {
  render(
    <ManagedPlans
      projects={projects}
      loading={false}
      onAddProject={vi.fn()}
      onBack={vi.fn()}
    />,
  );
}

const button = (name: string) =>
  screen.getByRole<HTMLButtonElement>("button", { name });
const fill = (name: RegExp, value: string) =>
  fireEvent.change(screen.getByRole("textbox", { name }), {
    target: { value },
  });

function catalog(data = input) {
  return {
    entries: [{ requestId: data.requestId, title: data.title }],
    unavailable: 0,
  };
}

async function open() {
  fireEvent.click(await screen.findByRole("button", { name: input.title }));
  return screen.findByRole("article", { name: "任务方案详情" });
}

afterEach(() => {
  cleanup();
  invoke.mockReset();
});

it("creates a project task through the form and reads only the requested script hash", async () => {
  invoke.mockImplementation(async (command: string, args) => {
    if (command === "read_managed_task_claim") return null;
    if (command === "list_managed_task_specs")
      return { entries: [], unavailable: 0 };
    if (command === "read_managed_task_file_digests")
      return { "check.py": "a".repeat(64) };
    if (command === "save_managed_task_spec") return snapshot(args.input);
    throw new Error(command);
  });
  mount();
  await screen.findByText("此项目还没有任务方案。");
  fireEvent.click(button("新建任务方案"));
  for (const [label, value] of [
    [/^任务标题$/, input.title],
    [/^任务目标$/, input.goal],
    [/^任务范围$/, input.scope],
    [/^通过条件$/, input.criteria.C1],
    [/^工作项目标$/, input.items[0].goal],
    [/^产物相对路径/, "summary.md"],
    [/^脚本相对路径/, "check.py"],
    [/^脚本断言$/, "合计应一致"],
  ] as const)
    fill(label, value);
  fireEvent.click(button("保存任务方案"));
  const detail = await screen.findByRole("article", { name: "任务方案详情" });
  expect(within(detail).getByText("脚本验收尚未执行")).toBeDefined();
  expect(invoke).toHaveBeenCalledWith("read_managed_task_file_digests", {
    projectId: first.id,
    paths: ["check.py"],
  });
  expect(invoke).toHaveBeenCalledWith("save_managed_task_spec", {
    projectId: first.id,
    input: { ...input, requestId: expect.stringMatching(/^[0-9a-f-]{36}$/) },
  });
});

it("revises with the version shown, retains the frozen contract, and opens history as read-only", async () => {
  const updated = { ...input, title: "新标题" };
  invoke.mockImplementation(async (command: string, args) => {
    if (command === "read_managed_task_claim") return null;
    if (command === "list_managed_task_specs") return catalog();
    if (command === "read_managed_task_spec")
      return args.revision === 1
        ? { ...snapshot(input, 1, 2), contractFilesCurrent: false }
        : snapshot();
    if (command === "revise_managed_task_spec") return snapshot(updated, 2);
    throw new Error(command);
  });
  mount();
  await open();
  fireEvent.click(button("编辑方案"));
  fill(/^任务标题$/, updated.title);
  fireEvent.click(button("保存方案修订"));
  expect(
    await screen.findByRole("heading", { name: updated.title }),
  ).toBeDefined();
  expect(invoke).toHaveBeenCalledWith("revise_managed_task_spec", {
    projectId: first.id,
    input: updated,
    expected: { taskId: "managed-test", revision: 1, planDigest: "digest-1" },
  });
  expect(
    invoke.mock.calls.some(
      ([name]) => name === "read_managed_task_file_digests",
    ),
  ).toBe(false);
  fireEvent.change(screen.getByRole("combobox", { name: "方案版本" }), {
    target: { value: "1" },
  });
  expect(await screen.findByText("历史版本")).toBeDefined();
  expect(
    screen.getByText("项目中的验收文件已与此历史版本的记录不同。"),
  ).toBeDefined();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByRole("button", { name: "确认方案" })).toBeNull();
  expect(screen.queryByRole("button", { name: "编辑方案" })).toBeNull();
});

it("leaves a canceled confirmation pending, then shows the host approval and its later invalidation", async () => {
  const saved = snapshot();
  const approved: PlanView = {
    ...saved,
    state: "approved",
    claimCheck: {
      status: "available",
      binding: {
        plan: { taskId: "managed-test", revision: 1, planDigest: "digest-1" },
        projectRegistrationId: "registered-a",
        contractRevision: 1,
        contractDigest: "b".repeat(64),
        observedLedgerRevision: 0,
        observedGeneration: 0,
        initialItemIds: ["work"],
      },
    },
  };
  let decisions = 0;
  let reads = 0;
  invoke.mockImplementation(async (command: string) => {
    if (command === "read_managed_task_claim") return null;
    if (command === "list_managed_task_specs") return catalog();
    if (command === "read_managed_task_spec")
      return ++reads === 1
        ? saved
        : { ...approved, state: "approvalStale", contractFilesCurrent: false };
    if (command === "confirm_managed_task_plan")
      return ++decisions === 1 ? null : approved;
    throw new Error(command);
  });
  mount();
  await open();
  fireEvent.click(button("确认方案"));
  expect(await screen.findByText("已取消方案确认")).toBeDefined();
  expect(screen.getByText("待批准")).toBeDefined();
  expect(screen.queryByRole("status", { name: "领取前核对" })).toBeNull();
  fireEvent.click(button("确认方案"));
  expect(await screen.findByText("方案已批准")).toBeDefined();
  expect(screen.getByText("核对时本机执行位置空闲。")).toBeDefined();
  expect(screen.getByText("无前置依赖的工作项：work")).toBeDefined();
  expect(screen.getByText("脚本验收尚未执行")).toBeDefined();
  expect(invoke).toHaveBeenLastCalledWith("confirm_managed_task_plan", {
    projectId: first.id,
    requestId: input.requestId,
    expected: { taskId: "managed-test", revision: 1, planDigest: "digest-1" },
  });
  fireEvent.click(button("重新读取当前方案"));
  expect(await screen.findByText("方案批准已失效")).toBeDefined();
  expect(screen.queryByRole("status", { name: "领取前核对" })).toBeNull();
  expect(screen.getByRole("alert")).toHaveProperty(
    "textContent",
    "验收文件与当前方案记录不同。请核对文件，或在编辑中重新读取文件摘要并保存修订。",
  );
  expect(screen.queryByRole("button", { name: "确认方案" })).toBeNull();
});

it("refreshes occupancy and distinguishes an occupied slot from a failed check", async () => {
  let reads = 0;
  invoke.mockImplementation(async (command: string) => {
    if (command === "read_managed_task_claim") return null;
    if (command === "list_managed_task_specs") return catalog();
    if (command === "read_managed_task_spec") {
      const approved: PlanView = { ...snapshot(), state: "approved" };
      approved.claimCheck =
        ++reads === 1
          ? { status: "occupied" }
          : { status: "unavailable", reason: "账本记录损坏" };
      return approved;
    }
    throw new Error(command);
  });
  mount();
  await open();
  expect(screen.getByText("已有主任务占用执行位置。")).toBeDefined();
  fireEvent.click(button("重新读取当前方案"));
  expect(
    await screen.findByText("暂时无法核对执行位置。账本记录损坏"),
  ).toBeDefined();
  expect(screen.queryByText("已有主任务占用执行位置。")).toBeNull();
});

it("blocks repeated confirmation after a stale response and increments a refreshed contract only once", async () => {
  let reads = 0;
  invoke.mockImplementation(async (command: string, args) => {
    if (command === "read_managed_task_claim") return null;
    if (command === "list_managed_task_specs") return catalog();
    if (command === "read_managed_task_spec") return snapshot(input, ++reads);
    if (command === "confirm_managed_task_plan")
      throw "方案已变化，请重新读取当前版本";
    if (command === "read_managed_task_file_digests")
      return { "check.py": "b".repeat(64) };
    if (command === "revise_managed_task_spec") return snapshot(args.input, 3);
    throw new Error(command);
  });
  mount();
  await open();
  fireEvent.click(button("确认方案"));
  expect(await screen.findByRole("alert")).toHaveProperty(
    "textContent",
    "方案已变化，请重新读取当前版本",
  );
  expect(button("确认方案").disabled).toBe(true);
  fireEvent.click(button("重新读取当前方案"));
  await waitFor(() => expect(button("编辑方案").disabled).toBe(false));
  fireEvent.click(button("编辑方案"));
  fireEvent.click(
    screen.getByRole("checkbox", { name: "重新读取验收文件摘要" }),
  );
  fireEvent.click(button("保存方案修订"));
  expect(await screen.findByText("验收契约 · 版本 2")).toBeDefined();
  expect(invoke).toHaveBeenLastCalledWith("revise_managed_task_spec", {
    projectId: first.id,
    expected: { taskId: "managed-test", revision: 2, planDigest: "digest-2" },
    input: {
      ...input,
      acceptance: {
        revision: 2,
        checks: [
          {
            ...input.acceptance.checks[0],
            script: { path: "check.py", sha256: "b".repeat(64) },
          },
        ],
      },
    },
  });
});

it("ignores a list response that arrives after switching to a different project", async () => {
  let oldList: (value: ReturnType<typeof catalog>) => void = () => {};
  invoke.mockImplementation(async (command: string, args) =>
    command === "read_managed_task_claim"
      ? null
      : args.projectId === first.id
        ? new Promise((resolve) => {
            oldList = resolve;
          })
        : catalog({ ...input, title: "第二个项目的方案" }),
  );
  mount([first, second]);
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("list_managed_task_specs", {
      projectId: first.id,
    }),
  );
  fireEvent.change(screen.getByRole("combobox", { name: "项目" }), {
    target: { value: second.id },
  });
  expect(
    await screen.findByRole("button", { name: "第二个项目的方案" }),
  ).toBeDefined();
  await act(async () => oldList(catalog()));
  expect(screen.queryByRole("button", { name: input.title })).toBeNull();
});

it("claims the observed version and releases only the returned ticket", async () => {
  const plan = { taskId: "managed-test", revision: 1, planDigest: "digest-1" };
  const claim: ManagedClaim = {
    ticket: { taskId: plan.taskId, generation: 1, ledgerRevision: 1 },
    projectId: first.id,
    requestId: input.requestId,
    planRevision: 1,
    reserved: true,
    recoveryRequired: false,
  };
  let active = false;
  let ledgerRevision = 0;
  invoke.mockImplementation(async (command: string) => {
    if (command === "read_managed_task_claim") return active ? claim : null;
    if (command === "list_managed_task_specs") return catalog();
    if (command === "claim_managed_task") {
      active = true;
      return claim;
    }
    if (command === "cancel_managed_task_claim") {
      active = false;
      ledgerRevision = 2;
      return null;
    }
    if (command === "read_managed_task_spec") {
      const result: PlanView = { ...snapshot(), state: "approved" };
      result.claimCheck = active
        ? { status: "occupied" }
        : {
            status: "available",
            binding: {
              plan,
              projectRegistrationId: "registered-a",
              contractRevision: 1,
              contractDigest: "b".repeat(64),
              observedLedgerRevision: ledgerRevision,
              observedGeneration: ledgerRevision ? 1 : 0,
              initialItemIds: ["work"],
            },
          };
      return result;
    }
    throw new Error(command);
  });
  mount();
  await open();
  fireEvent.click(button("领取任务"));
  expect(await screen.findByText("任务方案已领取 · 版本 1")).toBeDefined();
  expect(invoke).toHaveBeenCalledWith("claim_managed_task", {
    projectId: first.id,
    request: {
      requestId: input.requestId,
      expected: plan,
      observedLedgerRevision: 0,
      observedGeneration: 0,
    },
  });
  expect(button("编辑方案").disabled).toBe(true);
  fireEvent.click(button("取消领取"));
  expect(await screen.findByRole("button", { name: "领取任务" })).toBeDefined();
  expect(invoke).toHaveBeenCalledWith("cancel_managed_task_claim", {
    ticket: claim.ticket,
  });
});

it("can release a retained reservation even when its project is no longer registered", async () => {
  const ticket = { taskId: "retained", generation: 4, ledgerRevision: 11 };
  invoke.mockImplementation(async (command: string) => {
    if (command === "read_managed_task_claim")
      return {
        ticket,
        projectId: "removed-project",
        requestId: "original",
        planRevision: 1,
        reserved: true,
        recoveryRequired: true,
      } satisfies ManagedClaim;
    if (command === "cancel_managed_task_claim") return null;
    throw new Error(command);
  });
  mount([]);
  fireEvent.click(await screen.findByRole("button", { name: "取消领取" }));
  await waitFor(() => expect(screen.queryByText(/上次领取待核实/)).toBeNull());
  expect(invoke).toHaveBeenCalledWith("cancel_managed_task_claim", { ticket });
});

it("shows script failure, repairs the affected item and requires delivery confirmation", async () => {
  const approved = { ...snapshot(), state: "approved" as const };
  const plan = {
    taskId: approved.spec.taskId,
    revision: 1,
    planDigest: approved.spec.planDigest,
  };
  const initial: ManagedClaim = {
    ticket: { taskId: plan.taskId, generation: 1, ledgerRevision: 1 },
    projectId: first.id,
    requestId: input.requestId,
    planRevision: 1,
    reserved: true,
    recoveryRequired: false,
  };
  let claim: ManagedClaim | null = initial;
  let passed = false;
  let accepted = false;
  const pipeline = () => ({
    taskId: plan.taskId,
    generation: 1,
    planRevision: 1,
    round: passed ? 2 : 1,
    status: passed ? "passed" : "failed",
    attempts: [],
    candidateCommit: "c".repeat(40),
    acceptance: {
      status: passed ? "passed" : "failed",
      checks: [
        {
          checkId: "check",
          assertions: [
            {
              criterionId: "C1",
              status: passed ? "passed" : "failed",
              observed: passed ? 25 : 24,
              expected: 25,
            },
          ],
        },
      ],
    },
  });
  invoke.mockImplementation(async (command: string, args) => {
    if (command === "list_managed_task_specs") return catalog();
    if (command === "read_managed_task_claim") return claim;
    if (command === "read_managed_task_spec")
      return { ...approved, approval: { plan } };
    if (command === "read_managed_plan_run") return pipeline();
    if (command === "run_managed_plan") {
      passed = args.retryItem === "work";
      claim = {
        ...initial,
        reserved: false,
        ticket: { ...initial.ticket, ledgerRevision: passed ? 5 : 3 },
      };
      return pipeline();
    }
    if (command === "accept_managed_plan_delivery") {
      if (accepted) {
        claim = null;
        return true;
      }
      accepted = true;
      return false;
    }
    throw new Error(command);
  });
  mount();
  await open();
  fireEvent.click(await screen.findByRole("button", { name: "运行任务" }));
  expect(await screen.findByText("脚本验收未通过")).toBeDefined();
  expect(screen.queryByRole("button", { name: "接收交付" })).toBeNull();
  fireEvent.click(
    await screen.findByRole("button", { name: "重做 work 及其下游" }),
  );
  expect(await screen.findByText("脚本验收已通过")).toBeDefined();
  expect(invoke).toHaveBeenCalledWith("run_managed_plan", {
    ticket: { ...initial.ticket, ledgerRevision: 3 },
    retryItem: "work",
  });
  fireEvent.click(await screen.findByRole("button", { name: "接收交付" }));
  await waitFor(() =>
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: "接收交付" })
        .disabled,
    ).toBe(false),
  );
  expect(screen.queryByText("已接收本次交付")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "接收交付" }));
  expect(await screen.findByText("已接收本次交付")).toBeDefined();
});
