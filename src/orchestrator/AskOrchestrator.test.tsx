// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AskOrchestrator from "./AskOrchestrator";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

type PlanRequest = {
  input: string;
  runs: { runId: string; status: string; title: string }[];
  projects: { id: string; name: string }[];
};

function planFor(request: PlanRequest) {
  if (request.input.includes("立即")) {
    return {
      intent: "INTERJECT_RUN",
      summary: "立即中断 Run run-live 当前回合并在下一回合改用新指令",
      question: null,
      dispatch: null,
      interject: {
        runId: request.runs[0]?.runId ?? "run-live",
        instruction: request.input.split("：")[1] ?? request.input,
        mode: "INTERRUPT_AND_STEER",
      },
      requiresConfirmation: true,
      candidates: [],
    };
  }
  return {
    intent: "DISPATCH_TASK",
    summary: "在项目「AgentTerm」创建任务并派发 Coder",
    question: null,
    dispatch: { projectId: "project-1", title: "修复登录页" },
    interject: null,
    requiresConfirmation: false,
    candidates: [],
  };
}

let interjectCalls = 0;

beforeEach(() => {
  interjectCalls = 0;
  mocks.invoke.mockReset();
  mocks.invoke.mockImplementation(
    async (command: string, payload?: { request?: PlanRequest }) => {
      if (command === "bot_comms_list") {
        return {
          revision: 1,
          runs: [
            { id: "run-live", status: "RUNNING" },
            { id: "run-done", status: "COMPLETED" },
            { id: "run-paused", status: "PAUSED" },
          ],
        };
      }
      if (command === "orchestrator_plan") return planFor(payload!.request!);
      if (command === "workflow_interject") {
        interjectCalls += 1;
        if (interjectCalls === 1) throw new Error("transient");
        return { interjected: true };
      }
      throw new Error(`unexpected command ${command}`);
    },
  );
});

afterEach(() => cleanup());

describe("AskOrchestrator", () => {
  it("shows only RUNNING runs as active and sends only them to the planner", async () => {
    const user = userEvent.setup();
    render(
      <AskOrchestrator
        projects={[{ id: "project-1", name: "AgentTerm" }]}
        onClose={() => {}}
      />,
    );
    expect(await screen.findByText("活跃 Run：run-live")).toBeTruthy();
    expect(screen.queryByText(/run-done/)).toBeNull();
    expect(screen.queryByText(/run-paused/)).toBeNull();

    await user.type(
      screen.getByLabelText("Orchestrator 自然语言指令"),
      "派发：修复登录页",
    );
    await user.click(screen.getByRole("button", { name: "解析意图" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "orchestrator_plan",
        expect.anything(),
      ),
    );
    const planCall = mocks.invoke.mock.calls.find(
      ([command]) => command === "orchestrator_plan",
    )!;
    expect(planCall[1].request.runs).toEqual([
      { runId: "run-live", status: "RUNNING", title: "" },
    ]);
  });

  it("guards Ctrl+Enter against IME composition", async () => {
    const user = userEvent.setup();
    render(<AskOrchestrator projects={[]} onClose={() => {}} />);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("bot_comms_list", {
        query: { limit: 1 },
      }),
    );
    const input = screen.getByLabelText("Orchestrator 自然语言指令");
    await user.type(input, "派发：修复登录页");

    fireEvent.keyDown(input, {
      key: "Enter",
      ctrlKey: true,
      isComposing: true,
    });
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "orchestrator_plan",
      expect.anything(),
    );
    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true, keyCode: 229 });
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "orchestrator_plan",
      expect.anything(),
    );

    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "orchestrator_plan",
        expect.anything(),
      ),
    );
  });

  it("requires the high-risk checkbox, reuses the idempotency key on retry, and rotates after success", async () => {
    const user = userEvent.setup();
    render(
      <AskOrchestrator
        projects={[{ id: "project-1", name: "AgentTerm" }]}
        onClose={() => {}}
      />,
    );
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("bot_comms_list", {
        query: { limit: 1 },
      }),
    );
    const input = screen.getByLabelText("Orchestrator 自然语言指令");
    await user.type(input, "立即转向 run-live：先修测试");
    await user.click(screen.getByRole("button", { name: "解析意图" }));

    const execute = (await screen.findByRole("button", {
      name: "确认中断并转向",
    })) as HTMLButtonElement;
    expect(execute.disabled).toBe(true);
    expect(execute.className).not.toContain("primary-button");
    await user.click(execute);
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "workflow_interject",
      expect.anything(),
    );

    await user.click(screen.getByRole("checkbox"));
    expect(execute.disabled).toBe(false);
    await user.click(execute);
    expect((await screen.findByRole("alert")).textContent).toContain(
      "transient",
    );
    await waitFor(() => expect(interjectCalls).toBe(1));

    await user.click(execute);
    await waitFor(() => expect(interjectCalls).toBe(2));
    const keys = mocks.invoke.mock.calls
      .filter(([command]) => command === "workflow_interject")
      .map(([, payload]) => payload.request.idempotencyKey as string);
    expect(keys[0]).toMatch(/^orchestrator:run-live:/);
    expect(keys[1]).toBe(keys[0]);

    await screen.findByText("已中断当前 Worker 并发送转向指令");
    await user.click(execute);
    await waitFor(() => expect(interjectCalls).toBe(3));
    const afterSuccess = mocks.invoke.mock.calls
      .filter(([command]) => command === "workflow_interject")
      .map(([, payload]) => payload.request.idempotencyKey as string);
    expect(afterSuccess[2]).not.toBe(keys[0]);
  });

  it("opens the board for the created todo task after confirmation", async () => {
    const user = userEvent.setup();
    const onOpenBoard = vi.fn();
    mocks.invoke.mockImplementation(
      async (
        command: string,
        payload?: {
          request?: PlanRequest;
          task?: { id: string; title: string };
        },
      ) => {
        if (command === "bot_comms_list") return { revision: 1, runs: [] };
        if (command === "orchestrator_plan") return planFor(payload!.request!);
        if (command === "board_create_task") {
          return {
            tasks: [{ id: payload!.task!.id, title: payload!.task!.title }],
          };
        }
        throw new Error(`unexpected command ${command}`);
      },
    );
    render(
      <AskOrchestrator
        projects={[{ id: "project-1", name: "AgentTerm" }]}
        onClose={() => {}}
        onOpenBoard={onOpenBoard}
      />,
    );
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("bot_comms_list", {
        query: { limit: 1 },
      }),
    );
    await user.type(
      screen.getByLabelText("Orchestrator 自然语言指令"),
      "派发：修复登录页",
    );
    await user.click(screen.getByRole("button", { name: "解析意图" }));
    const confirm = await screen.findByRole("button", {
      name: "确认写入看板",
    });
    expect(
      screen.queryByRole("button", { name: "前往 Board 挂载 Worktree" }),
    ).toBeNull();
    await user.click(confirm);
    const go = await screen.findByRole("button", {
      name: "前往 Board 挂载 Worktree",
    });
    const createCall = mocks.invoke.mock.calls.find(
      ([command]) => command === "board_create_task",
    )!;
    await user.click(go);
    expect(onOpenBoard).toHaveBeenCalledTimes(1);
    expect(onOpenBoard).toHaveBeenCalledWith(createCall[1].task.id);
  });
});
