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
import {
  TaskCreateDialog,
  SubmissionDetail,
  submissionStatus,
  type Submission,
  type SubmissionInput,
} from "./TaskSubmission";
const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
};
const parent = "1".repeat(24),
  type = "2".repeat(24),
  task = "3".repeat(24);
const settings = {
  version: "c".repeat(64),
  sourceProject: parent,
  sourceExecutor: "本人",
  githubRepo: "fixture/repo",
  projectDir: "E:/fixture",
  onlyTaskIds: [parent],
  baseRef: "refs/heads/main",
  writableRoots: ["src"],
  previewOnly: false,
  configuredChecks: true,
  agents: {
    planner: "claude",
    frontend: "dsh",
    backend: "codex",
    reviewer: "claude",
  },
} as const;
const props = () => ({
  context: "fixture",
  existing: [] as Submission[],
  settings: { ...settings, onlyTaskIds: [parent], writableRoots: ["src"] },
  paused: false,
  onClose: vi.fn(),
  onCreated: vi.fn(),
  onLocalPlan: vi.fn(),
});
const options = {
  types: [{ id: type, name: "任务", required: [] }],
  parents: [{ id: parent, title: "父需求" }],
  nextPageToken: null,
};
function saved(input: SubmissionInput): Submission {
  return {
    input,
    status: "pending",
    createdAt: "2026-12-01T08:00:00+08:00",
    updatedAt: "2026-12-01T08:00:00+08:00",
    attempts: 0,
    taskId: null,
    error: null,
  };
}
async function fill() {
  await screen.findByRole("option", { name: "任务" });
  fireEvent.change(screen.getByRole("textbox", { name: "任务标题" }), {
    target: { value: "合成需求" },
  });
  fireEvent.change(screen.getByRole("textbox", { name: "任务说明" }), {
    target: { value: "只在既定范围内处理" },
  });
  fireEvent.click(screen.getByRole("button", { name: "选择父任务" }));
  fireEvent.change(screen.getByRole("textbox", { name: "搜索父任务" }), {
    target: {
      value: `https://www.teambition.com/project/${parent}/tasks/scrum/task/${parent}`,
    },
  });
  fireEvent.click(screen.getByRole("option", { name: "使用此原单链接" }));
  fireEvent.change(screen.getByRole("combobox", { name: "任务类型" }), {
    target: { value: type },
  });
}
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.resetAllMocks();
  localStorage.clear();
  vi.useRealTimers();
});
it("registers a request without invoking occupancy or approval commands and prevents repeated clicks", async () => {
  let resolve!: (value: Submission) => void;
  invoke.mockImplementation((cmd) =>
    cmd === "task_creation_options"
      ? Promise.resolve(options)
      : new Promise((r) => {
          resolve = r;
        }),
  );
  const callbacks = props();
  render(<TaskCreateDialog {...callbacks} />);
  await fill();
  fireEvent.click(screen.getByRole("button", { name: "创建任务" }));
  fireEvent.click(screen.getByRole("button", { name: "保存中…" }));
  await waitFor(() =>
    expect(
      invoke.mock.calls.filter(([cmd]) => cmd === "submit_delivery_task"),
    ).toHaveLength(1),
  );
  const input = invoke.mock.calls.find(
    ([cmd]) => cmd === "submit_delivery_task",
  )![1].input;
  expect(input.parentId).toBe(parent);
  expect(input.parentTitle).toBe("父需求");
  expect(input.note).toBe("只在既定范围内处理");
  expect(
    JSON.parse(localStorage.getItem("agentterm-task-create:fixture")!).sent,
  ).toBe(true);
  expect(
    screen.getByText("等待回执").closest("li")?.getAttribute("aria-current"),
  ).toBe("step");
  expect(callbacks.onCreated).not.toHaveBeenCalled();
  await act(async () => resolve(saved(input)));
  expect(callbacks.onCreated).toHaveBeenCalledWith(saved(input));
  expect(callbacks.onClose).toHaveBeenCalledOnce();
  expect(localStorage.getItem("agentterm-task-create:fixture")).toBeNull();
  expect(
    invoke.mock.calls.every(([cmd]) =>
      ["task_creation_options", "submit_delivery_task"].includes(cmd),
    ),
  ).toBe(true);
});
it("reuses the original request after a lost receipt and across remount", async () => {
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "task_creation_options") return options;
    if (
      invoke.mock.calls.filter(([name]) => name === "submit_delivery_task")
        .length === 1
    )
      throw Error("回执丢失");
    return saved(args.input);
  });
  const first = render(<TaskCreateDialog {...props()} />);
  await fill();
  fireEvent.click(screen.getByRole("button", { name: "创建任务" }));
  await screen.findByText("Error: 回执丢失");
  const original = invoke.mock.calls.find(
    ([cmd]) => cmd === "submit_delivery_task",
  )![1];
  first.unmount();
  const callbacks = props();
  render(<TaskCreateDialog {...callbacks} />);
  expect(
    (screen.getByRole("textbox", { name: "任务标题" }) as HTMLInputElement)
      .disabled,
  ).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "核对并重试原请求" }));
  await waitFor(() => expect(callbacks.onCreated).toHaveBeenCalledOnce());
  expect(
    invoke.mock.calls
      .filter(([cmd]) => cmd === "submit_delivery_task")
      .map(([, arg]) => arg),
  ).toEqual([original, original]);
});
it("adopts an already persisted receipt and refuses a mismatched identity", async () => {
  const input = {
    id: "a".repeat(32),
    title: "合成需求",
    note: "说明",
    parentId: parent,
    typeId: type,
  };
  localStorage.setItem(
    "agentterm-task-create:fixture",
    JSON.stringify({ input, sent: true, typeName: "任务" }),
  );
  invoke.mockResolvedValue(options);
  const callbacks = props();
  callbacks.existing = [saved(input)];
  render(<TaskCreateDialog {...callbacks} />);
  fireEvent.click(screen.getByRole("button", { name: "核对并重试原请求" }));
  expect(callbacks.onCreated).toHaveBeenCalledWith(saved(input));
  expect(
    invoke.mock.calls.some(([cmd]) => cmd === "submit_delivery_task"),
  ).toBe(false);
  cleanup();
  localStorage.setItem(
    "agentterm-task-create:fixture",
    JSON.stringify({ input, sent: true, typeName: "任务" }),
  );
  const changed = props();
  changed.existing = [saved({ ...input, title: "另一个标题" })];
  render(<TaskCreateDialog {...changed} />);
  fireEvent.click(screen.getByRole("button", { name: "核对并重试原请求" }));
  await screen.findByText(/已保存的请求与草稿内容不一致/);
  expect(changed.onCreated).not.toHaveBeenCalled();
});
it("keeps a timed-out request for reconciliation and ignores its late result after closing", async () => {
  let resolve!: (value: Submission) => void;
  invoke.mockImplementation((cmd) =>
    cmd === "task_creation_options"
      ? Promise.resolve(options)
      : new Promise((r) => {
          resolve = r;
        }),
  );
  const callbacks = props();
  const first = render(<TaskCreateDialog {...callbacks} />);
  await fill();
  vi.useFakeTimers();
  fireEvent.click(screen.getByRole("button", { name: "创建任务" }));
  await act(async () => {});
  const input = invoke.mock.calls.find(
    ([cmd]) => cmd === "submit_delivery_task",
  )![1].input;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10001);
  });
  expect(screen.getByText(/等待回执超时/)).toBeTruthy();
  first.unmount();
  await act(async () => resolve(saved(input)));
  expect(callbacks.onCreated).not.toHaveBeenCalled();
  expect(
    JSON.parse(localStorage.getItem("agentterm-task-create:fixture")!).input,
  ).toEqual(input);
});
it("preserves drafts on option failure, skips night reads, and blocks corrupt storage", async () => {
  invoke.mockRejectedValue(Error("离线"));
  const first = render(<TaskCreateDialog {...props()} />);
  fireEvent.change(screen.getByRole("textbox", { name: "任务标题" }), {
    target: { value: "保留草稿" },
  });
  await screen.findByText("Error: 离线");
  first.unmount();
  invoke.mockClear();
  const second = render(<TaskCreateDialog {...props()} paused />);
  expect(invoke).not.toHaveBeenCalled();
  expect(
    (screen.getByRole("textbox", { name: "任务标题" }) as HTMLInputElement)
      .value,
  ).toBe("保留草稿");
  second.unmount();
  localStorage.setItem("agentterm-task-create:fixture", "{broken");
  render(<TaskCreateDialog {...props()} paused />);
  expect(screen.getByText(/暂存记录无法读取/)).toBeTruthy();
  expect(localStorage.getItem("agentterm-task-create:fixture")).toBe("{broken");
});
it("does not submit when storage fails or required description is missing", async () => {
  invoke.mockResolvedValue({
    ...options,
    types: [{ id: type, name: "任务", required: ["note"] }],
  });
  render(<TaskCreateDialog {...props()} />);
  await fill();
  fireEvent.change(screen.getByRole("textbox", { name: "任务说明" }), {
    target: { value: "" },
  });
  expect(
    screen
      .getByText("填写标题与说明")
      .closest("li")
      ?.getAttribute("aria-current"),
  ).toBe("step");
  fireEvent.click(screen.getByRole("button", { name: "创建任务" }));
  await screen.findByText("此任务类型必须填写说明。");
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw Error("quota");
  });
  fireEvent.change(screen.getByRole("textbox", { name: "任务说明" }), {
    target: { value: "说明" },
  });
  fireEvent.click(screen.getByRole("button", { name: "创建任务" }));
  expect(screen.getByText(/无法保存本机草稿/)).toBeTruthy();
  expect(
    invoke.mock.calls.some(([cmd]) => cmd === "submit_delivery_task"),
  ).toBe(false);
});
it("shows excluded submissions honestly and retries only the original registration", async () => {
  const entry = saved({
    id: "a".repeat(32),
    title: "合成需求",
    note: "说明",
    parentId: parent,
    typeId: type,
  });
  expect(
    submissionStatus(
      { ...entry, status: "registered", taskId: task },
      props().settings,
      false,
      true,
    ),
  ).toBe("未纳入接单范围");
  invoke.mockResolvedValue(undefined);
  const changed = vi.fn();
  render(
    <SubmissionDetail
      entry={{ ...entry, status: "uncertain", attempts: 3, error: "未知回执" }}
      context="fixture"
      settings={props().settings}
      paused={false}
      enabled
      onBack={() => {}}
      onChanged={changed}
      onOpenSettings={vi.fn()}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "重新核对登记" }));
  await waitFor(() => expect(changed).toHaveBeenCalledOnce());
  expect(invoke).toHaveBeenCalledExactlyOnceWith("retry_task_submission", {
    context: "fixture",
    id: entry.input.id,
  });
  invoke.mockClear();
  fireEvent.click(screen.getByRole("button", { name: "打开父任务" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledExactlyOnceWith("open_task_submission", {
      context: "fixture",
      id: entry.input.id,
      parent: true,
    }),
  );
});
it("shows a readable three-step navigator that advances with real form state", async () => {
  invoke.mockResolvedValue(options);
  render(<TaskCreateDialog {...props()} />);
  await screen.findByRole("option", { name: "任务" });
  const steps = () =>
    Array.from(
      document.querySelectorAll<HTMLLIElement>(".task-create-steps li"),
    );
  expect(steps()).toHaveLength(3);
  // Nothing filled yet => first step current, others upcoming.
  expect(steps()[0].getAttribute("data-state")).toBe("current");
  await fill();
  // Title + parent + type filled => third step (create/receipt) current.
  expect(steps()[0].getAttribute("data-state")).toBe("done");
  expect(steps()[2].getAttribute("data-state")).toBe("current");
});
it("marks the receipt stage while a saved request awaits reconciliation", () => {
  const input = {
    id: "a".repeat(32),
    title: "合成需求",
    note: "说明",
    parentId: parent,
    typeId: type,
  };
  localStorage.setItem(
    "agentterm-task-create:fixture",
    JSON.stringify({ input, sent: true, typeName: "任务" }),
  );
  invoke.mockResolvedValue(options);
  render(<TaskCreateDialog {...props()} />);
  expect(
    document.querySelector(".task-create-steps")?.getAttribute("data-stage"),
  ).toBe("receipt");
  expect(
    screen.getByText("待核对").closest("li")?.getAttribute("data-state"),
  ).toBe("current");
  expect(
    screen.getByText("登记回执待核对。再次提交会沿用原请求。"),
  ).toBeTruthy();
});
it("shows detail stages honestly for registered and suspended submissions", () => {
  const entry = saved({
    id: "a".repeat(32),
    title: "合成需求",
    note: "说明",
    parentId: parent,
    typeId: type,
  });
  render(
    <SubmissionDetail
      entry={{ ...entry, status: "registered", taskId: task }}
      context="fixture"
      settings={props().settings}
      paused={false}
      enabled
      onBack={() => {}}
      onChanged={() => {}}
      onOpenSettings={vi.fn()}
    />,
  );
  const registeredStages = Array.from(
    document.querySelectorAll<HTMLLIElement>(".task-submission-stages li"),
  ).map((li) => li.getAttribute("data-state"));
  expect(registeredStages).toEqual(["done", "done"]);
  expect(
    Array.from(
      document.querySelectorAll(
        ".task-submission-stages .task-create-step-label",
      ),
    ).some((node) => node.textContent === "已登记到 Teambition"),
  ).toBe(true);
  cleanup();
  render(
    <SubmissionDetail
      entry={{ ...entry, status: "uncertain", attempts: 3 }}
      context="fixture"
      settings={props().settings}
      paused={false}
      enabled
      onBack={() => {}}
      onChanged={() => {}}
      onOpenSettings={vi.fn()}
    />,
  );
  const suspendedStages = Array.from(
    document.querySelectorAll<HTMLLIElement>(".task-submission-stages li"),
  ).map((li) => li.getAttribute("data-state"));
  expect(suspendedStages).toEqual(["done", "blocked"]);
  expect(
    Array.from(
      document.querySelectorAll(
        ".task-submission-stages .task-create-step-label",
      ),
    ).some((node) => node.textContent === "登记已挂起"),
  ).toBe(true);
});

it.each([
  {
    enabled: false,
    paused: true,
    previewOnly: false,
    label: "接单已暂停",
    action: true,
  },
  {
    enabled: true,
    paused: false,
    previewOnly: true,
    label: "只读预览",
    action: true,
  },
  {
    enabled: true,
    paused: true,
    previewOnly: false,
    label: "夜间暂停，等待扫描",
    action: false,
  },
  {
    enabled: true,
    paused: false,
    previewOnly: false,
    label: "已登记，等待扫描",
    action: false,
  },
])(
  "explains $label after registration, including success on the final attempt",
  ({ enabled, paused, previewOnly, label, action }) => {
    const entry: Submission = {
      ...saved({
        id: "a".repeat(32),
        title: "合成需求",
        note: "",
        parentId: parent,
        typeId: type,
      }),
      status: "registered",
      taskId: task,
      attempts: 3,
    };
    const onOpenSettings = vi.fn();
    render(
      <SubmissionDetail
        entry={entry}
        context="fixture"
        settings={{ ...props().settings, onlyTaskIds: [], previewOnly }}
        paused={paused}
        enabled={enabled}
        onOpenSettings={onOpenSettings}
        onChanged={vi.fn()}
        onBack={vi.fn()}
      />,
    );
    expect(screen.getByRole("heading", { name: label })).toBeTruthy();
    const button = screen.queryByRole("button", { name: "查看接单设置" });
    expect(Boolean(button)).toBe(action);
    if (button) {
      fireEvent.click(button);
      expect(onOpenSettings).toHaveBeenCalledOnce();
    }
    expect(screen.queryByRole("button", { name: "重新核对登记" })).toBeNull();
    expect(invoke).not.toHaveBeenCalled();
  },
);
