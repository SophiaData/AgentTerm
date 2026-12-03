// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import ManagedPlans from "./ManagedPlans";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

const CLAIM = {
  ticket: { taskId: "managed-task", generation: 4, ledgerRevision: 7 },
  projectId: "missing",
  requestId: "old",
  planRevision: 1,
  reserved: false,
  recoveryRequired: true,
};

const RECOVERED_CLAIM = {
  ...CLAIM,
  ticket: { ...CLAIM.ticket, ledgerRevision: 8 },
  recoveryRequired: false,
};

const PLAN_RUN = {
  taskId: "managed-task",
  generation: 4,
  planRevision: 1,
  round: 1,
  status: "blocked",
  attempts: [],
  candidateCommit: null,
  candidateDigest: null,
  acceptance: null,
  diagnostic: null,
};

const RECOVERY_STATUS = {
  assessment: {
    items: [
      {
        itemId: "A",
        dispatchId: "dispatch-a",
        observation: "exited",
        terminalExit: true,
      },
    ],
    allTerminal: true,
  },
  recoverable: true,
  reason: null,
};

const callsFor = (command: string) =>
  invokeMock.mock.calls.filter(([name]) => name === command);

const installInvokes = (inspect: () => unknown = () => RECOVERY_STATUS) => {
  let recovered = false;

  invokeMock.mockImplementation(async (command: string) => {
    switch (command) {
      case "read_managed_task_claim":
        return recovered ? RECOVERED_CLAIM : CLAIM;
      case "read_managed_plan_run":
        return PLAN_RUN;
      case "inspect_managed_plan_recovery":
        return inspect();
      case "recover_managed_plan_run":
        recovered = true;
        return RECOVERED_CLAIM;
      default:
        throw new Error(`Unexpected invoke: ${command}`);
    }
  });
};

const renderPlans = () =>
  render(
    <ManagedPlans
      projects={[]}
      loading={false}
      onBack={vi.fn()}
      onAddProject={vi.fn()}
    />,
  );

const findProjectCreate = () =>
  screen
    .getAllByRole("button")
    .find((button) =>
      /新建项目|添加项目|创建项目/.test(button.textContent ?? ""),
    );

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

it("inspects first, then recovers the original task", async () => {
  installInvokes();
  renderPlans();

  const inspect = await screen.findByText("重新核对执行进程");
  expect(callsFor("recover_managed_plan_run")).toHaveLength(0);
  fireEvent.click(inspect);

  const recover = await screen.findByText("接回原任务");
  expect(callsFor("inspect_managed_plan_recovery")).toEqual([
    ["inspect_managed_plan_recovery", { ticket: CLAIM.ticket }],
  ]);
  expect(callsFor("recover_managed_plan_run")).toHaveLength(0);

  fireEvent.click(recover);

  await waitFor(() => {
    expect(callsFor("recover_managed_plan_run")).toEqual([
      ["recover_managed_plan_run", { ticket: CLAIM.ticket }],
    ]);
  });
  await waitFor(() => {
    expect(screen.queryByText("接回原任务")).toBeNull();
  });

  const status = await screen.findByText(/任务已进入运行流程/);
  expect(status.textContent).toContain("版本 1");
  expect(findProjectCreate()).toBeTruthy();
});

it("shows the inspect error and never offers recovery", async () => {
  installInvokes(() => Promise.reject(new Error("进程仍在运行")));
  renderPlans();

  fireEvent.click(await screen.findByText("重新核对执行进程"));

  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("进程仍在运行");
  expect(screen.queryByText("接回原任务")).toBeNull();
  expect(callsFor("recover_managed_plan_run")).toHaveLength(0);
});

it("ignores a deferred inspect result after unmount", async () => {
  let resolveInspect!: (value: typeof RECOVERY_STATUS) => void;
  installInvokes(
    () =>
      new Promise((resolve) => {
        resolveInspect = resolve;
      }),
  );
  renderPlans();

  fireEvent.click(await screen.findByText("重新核对执行进程"));
  await waitFor(() => {
    expect(callsFor("inspect_managed_plan_recovery")).toHaveLength(1);
  });

  cleanup();
  await act(async () => {
    resolveInspect(RECOVERY_STATUS);
    await Promise.resolve();
  });

  expect(callsFor("recover_managed_plan_run")).toHaveLength(0);
});
