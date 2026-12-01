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
import {
  DiscussionComposer,
  useDeliveryDiscussion,
  type DiscussionView,
} from "./DeliveryDiscussion";
import {
  DeliveryActivity,
  DeliveryRunDialog,
  type DeliveryAttempt,
} from "./DeliveryActivity";

const { invoke, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
const run: DeliveryAttempt = {
  step: "review",
  number: 1,
  runner: "Claude Code",
  timestamp: "2026-12-01T01:00:00Z",
  outcome: "passed",
  summary: "接口复核结果",
  acceptance: [],
  exitCode: 0,
  commit: null,
  outputDigest: null,
};
const empty = (id = "A"): DiscussionView => ({
  context: `source:${id}`,
  messages: [],
  inputs: [],
});
function Harness({
  id = "A",
  scope = "source",
  runs = [],
}: {
  id?: string;
  scope?: string;
  runs?: DeliveryAttempt[];
}) {
  const discussion = useDeliveryDiscussion(id, scope, true);
  return (
    <>
      <DeliveryActivity
        attempts={runs}
        onOpen={() => {}}
        messages={discussion.thread?.view?.messages}
        onReply={discussion.reply}
        replyTo={discussion.thread?.draft.replyTo}
        composer={<DiscussionComposer discussion={discussion} enabled />}
      />
      {!discussion.thread?.draft.replyTo && (
        <DiscussionComposer discussion={discussion} enabled />
      )}
    </>
  );
}
afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.useRealTimers();
  vi.resetAllMocks();
});

it("restores unsent text and unconfirmed sends after renderer restart", async () => {
  let first = true;
  let saved = empty();
  invoke.mockImplementation(async (command, args) => {
    if (command === "delivery_discussion") return saved;
    if (first) {
      first = false;
      throw new Error("发送未确认");
    }
    saved = {
      ...saved,
      messages: [{ ...args.request, at: "2026-12-01T02:00:00Z" }],
    };
    return saved;
  });
  let mounted = render(<Harness />);
  await ready();
  enter("跨重启草稿");
  mounted.unmount();
  mounted = render(<Harness />);
  await ready();
  expect(input().value).toBe("跨重启草稿");
  submit();
  expect(await screen.findByText(/发送未确认/)).toBeTruthy();
  const original = invoke.mock.calls.find(
    ([command]) => command === "post_delivery_message",
  )![1];
  mounted.unmount();
  render(<Harness />);
  await ready();
  expect(input().value).toBe("跨重启草稿");
  expect(input().readOnly).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "重试发送留言" }));
  await waitFor(() => expect(input().value).toBe(""));
  const calls = invoke.mock.calls.filter(
    ([command]) => command === "post_delivery_message",
  );
  expect(calls[1][1]).toEqual(original);
  expect(
    JSON.parse(localStorage.getItem("agentterm.delivery-discussion-drafts.v1")!)
      .drafts,
  ).toEqual({});
});

it("reconciles a persisted lost receipt on restart without sending again", async () => {
  let saved = empty();
  invoke.mockImplementation(async (command, args) => {
    if (command === "delivery_discussion") return saved;
    saved = {
      ...saved,
      messages: [{ ...args.request, at: "2026-12-01T02:00:00Z" }],
    };
    throw new Error("回执丢失");
  });
  const mounted = render(<Harness />);
  await ready();
  enter("已落盘但回执丢失");
  submit();
  expect(await screen.findByText(/尚未确认保存/)).toBeTruthy();
  mounted.unmount();
  render(<Harness />);
  await ready();
  expect(screen.getByText("已落盘但回执丢失")).toBeTruthy();
  expect(input().value).toBe("");
  expect(
    invoke.mock.calls.filter(
      ([command]) => command === "post_delivery_message",
    ),
  ).toHaveLength(1);
});

it("does not send without a durable request when draft storage is full or corrupt", async () => {
  invoke.mockResolvedValue(empty());
  render(<Harness />);
  await ready();
  const write = vi
    .spyOn(Storage.prototype, "setItem")
    .mockImplementation(() => {
      throw new Error("配额已满");
    });
  enter("仍在界面里的草稿");
  submit();
  expect(await screen.findByText(/配额已满/)).toBeTruthy();
  expect(
    invoke.mock.calls.filter(
      ([command]) => command === "post_delivery_message",
    ),
  ).toHaveLength(0);
  write.mockRestore();
  localStorage.setItem("agentterm.delivery-discussion-drafts.v1", "{corrupt");
  submit();
  expect(localStorage.getItem("agentterm.delivery-discussion-drafts.v1")).toBe(
    "{corrupt",
  );
  expect(input().value).toBe("仍在界面里的草稿");
  expect(
    invoke.mock.calls.filter(
      ([command]) => command === "post_delivery_message",
    ),
  ).toHaveLength(0);
});

it("refuses a restored request belonging to another task", async () => {
  const draft = {
    id: "a".repeat(32),
    body: "旧任务请求",
    replyTo: null,
    label: "",
  };
  localStorage.setItem(
    "agentterm.delivery-discussion-drafts.v1",
    JSON.stringify({
      schema: 1,
      drafts: {
        "source:A": {
          draft,
          pending: { ...draft, taskId: "B", context: "source:B" },
        },
      },
    }),
  );
  invoke.mockResolvedValue(empty());
  render(<Harness />);
  await ready();
  fireEvent.click(screen.getByRole("button", { name: "重试发送留言" }));
  expect(await screen.findByText(/当前任务来源不一致/)).toBeTruthy();
  expect(input().value).toBe("旧任务请求");
  expect(
    invoke.mock.calls.filter(
      ([command]) => command === "post_delivery_message",
    ),
  ).toHaveLength(0);
});
const input = () =>
  screen.getByRole("textbox", { name: "留言内容" }) as HTMLTextAreaElement;
async function ready() {
  await waitFor(() => expect(input().disabled).toBe(false));
}
const enter = (body: string) =>
  fireEvent.change(input(), { target: { value: body } });
const submit = () =>
  fireEvent.submit(screen.getByRole("form", { name: "任务留言" }));

it("retains a failed send and retries the identical request after a lost receipt without duplicating the message", async () => {
  let saved = empty();
  let first = true;
  invoke.mockImplementation(async (command, args) => {
    if (command === "delivery_discussion") return saved;
    const request = args.request;
    if (!saved.messages.some((item) => item.id === request.id))
      saved = {
        ...saved,
        messages: [
          ...saved.messages,
          { ...request, at: "2026-12-01T02:00:00Z" },
        ],
      };
    if (first) {
      first = false;
      throw new Error("回执丢失");
    }
    return saved;
  });
  render(<Harness />);
  await ready();
  enter("保留原始中文留言");
  submit();
  submit();
  expect(await screen.findByText(/尚未确认保存/)).toBeTruthy();
  expect(input().value).toBe("保留原始中文留言");
  expect(input().readOnly).toBe(true);
  expect(
    invoke.mock.calls.filter(
      ([command]) => command === "post_delivery_message",
    ),
  ).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "重试发送留言" }));
  await waitFor(() => expect(input().value).toBe(""));
  const calls = invoke.mock.calls.filter(
    ([command]) => command === "post_delivery_message",
  );
  expect(calls[1][1]).toEqual(calls[0][1]);
  expect(screen.getAllByText("保留原始中文留言")).toHaveLength(1);
  expect(saved.messages).toHaveLength(1);
  expect(screen.getByRole("status").textContent).toBe("已保存到本机任务");
});

it("isolates late receipts and unsent drafts by task and source", async () => {
  let resolvePost!: (value: DiscussionView) => void;
  let posted: Record<string, string>;
  invoke.mockImplementation(async (command, args) => {
    if (command === "delivery_discussion") return empty(args.id);
    posted = args.request;
    return new Promise<DiscussionView>((resolve) => {
      resolvePost = resolve;
    });
  });
  const rendered = render(<Harness />);
  await ready();
  enter("A 的留言");
  submit();
  await waitFor(() => expect(resolvePost).toBeTypeOf("function"));
  rendered.rerender(<Harness id="B" />);
  await ready();
  enter("B 的草稿");
  await act(async () =>
    resolvePost({
      ...empty(),
      messages: [
        {
          id: posted.id,
          body: posted.body,
          at: "2026-12-01T02:00:00Z",
          replyTo: null,
        },
      ],
    }),
  );
  expect(input().value).toBe("B 的草稿");
  expect(screen.queryByText("A 的留言")).toBeNull();
  rendered.rerender(<Harness />);
  await ready();
  expect(screen.getByText("A 的留言")).toBeTruthy();
  expect(input().value).toBe("");
  rendered.rerender(<Harness id="B" />);
  await ready();
  expect(input().value).toBe("B 的草稿");
  rendered.rerender(<Harness id="B" scope="other-source" />);
  await ready();
  expect(input().value).toBe("");
});

it("keeps the selected run reply inside that run and does not send during IME composition", async () => {
  let saved = empty();
  invoke.mockImplementation(async (command, args) => {
    if (command === "delivery_discussion") return saved;
    saved = {
      ...saved,
      messages: [{ ...args.request, at: "2026-12-01T02:00:00Z" }],
    };
    return saved;
  });
  render(<Harness runs={[run]} />);
  await ready();
  fireEvent.click(screen.getByRole("button", { name: "回复…" }));
  expect(document.activeElement).toBe(input());
  expect(input().closest(".delivery-message")?.textContent).toContain(
    "接口复核结果",
  );
  enter("请核对边界条件");
  fireEvent.keyDown(input(), {
    key: "Enter",
    ctrlKey: true,
    isComposing: true,
  });
  expect(
    invoke.mock.calls.filter(
      ([command]) => command === "post_delivery_message",
    ),
  ).toHaveLength(0);
  fireEvent.keyDown(input(), { key: "Enter", ctrlKey: true });
  await waitFor(() => expect(input().value).toBe(""));
  const sent = invoke.mock.calls.find(
    ([command]) => command === "post_delivery_message",
  )![1].request;
  expect(sent.replyTo).toEqual({ kind: "run", step: "review", number: 1 });
  const card = screen.getByText("接口复核结果").closest(".delivery-message")!;
  expect(within(card as HTMLElement).getByText("请核对边界条件")).toBeTruthy();
});

it("turns a missing IPC receipt into a retryable send without losing its request id", async () => {
  invoke.mockImplementation(async (command) =>
    command === "delivery_discussion" ? empty() : new Promise(() => {}),
  );
  render(<Harness />);
  await ready();
  enter("等待回执的留言");
  vi.useFakeTimers();
  await act(async () => {
    submit();
    await vi.advanceTimersByTimeAsync(10_001);
  });
  expect(screen.getByText(/等待回执超时/)).toBeTruthy();
  const first = invoke.mock.calls.find(
    ([command]) => command === "post_delivery_message",
  )![1];
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "重试发送留言" }));
  });
  expect(
    invoke.mock.calls.filter(
      ([command]) => command === "post_delivery_message",
    )[1][1],
  ).toEqual(first);
  expect(input().value).toBe("等待回执的留言");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10_001);
  });
});

it("keeps drafts and disables submission when reading fails, and reloads the same discussion", async () => {
  let fail = false;
  invoke.mockImplementation(async () => {
    if (fail) throw new Error("文件需核实");
    return empty();
  });
  render(<Harness />);
  await ready();
  enter("未发送的补充");
  fail = true;
  fireEvent(window, new Event("focus"));
  expect(await screen.findByText(/文件需核实/)).toBeTruthy();
  expect(input().value).toBe("未发送的补充");
  expect(
    (screen.getByRole("button", { name: "发送留言" }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
  fail = false;
  fireEvent.click(screen.getByRole("button", { name: "重新读取讨论" }));
  await ready();
  expect(input().value).toBe("未发送的补充");
});

it("renders only the messages captured for the selected run", () => {
  HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  HTMLDialogElement.prototype.close = function () {
    this.open = false;
  };
  const discussion: DiscussionView = {
    ...empty(),
    messages: [
      {
        id: "first",
        body: "执行前的要求",
        at: "2026-12-01T00:00:00Z",
        replyTo: null,
      },
      {
        id: "later",
        body: "执行开始后的补充",
        at: "2026-12-01T02:00:00Z",
        replyTo: null,
      },
    ],
    inputs: [{ step: "review", number: 1, messageIds: ["first"] }],
  };
  render(
    <DeliveryRunDialog
      title="任务 A"
      attempts={[run]}
      selectedKey="review:1"
      onSelect={() => {}}
      onClose={() => {}}
      discussion={discussion}
    />,
  );
  const snapshot = within(
    screen.getByRole("region", { name: "执行前讨论快照" }),
  );
  expect(snapshot.getByText("执行前的要求")).toBeTruthy();
  expect(snapshot.queryByText("执行开始后的补充")).toBeNull();
});

it("does not replace a newer run snapshot with an older send receipt", async () => {
  let resolvePost!: (value: DiscussionView) => void;
  let saved = empty();
  let notify!: () => void;
  listen.mockImplementation((_event, handler) => {
    notify = handler;
    return Promise.resolve(() => {});
  });
  invoke.mockImplementation(async (command, args) => {
    if (command === "delivery_discussion") return saved;
    saved = {
      ...saved,
      messages: [{ ...args.request, at: "2026-12-01T02:00:00Z" }],
    };
    return new Promise<DiscussionView>((resolve) => {
      resolvePost = resolve;
    });
  });
  function Snapshots() {
    const discussion = useDeliveryDiscussion("A", "source", true);
    return (
      <>
        <DiscussionComposer discussion={discussion} enabled />
        <output aria-label="快照数量">
          {discussion.thread?.view?.inputs.length ?? 0}
        </output>
      </>
    );
  }
  render(<Snapshots />);
  await ready();
  enter("启动前留言");
  submit();
  await waitFor(() => expect(resolvePost).toBeTypeOf("function"));
  const oldReceipt = saved;
  saved = {
    ...saved,
    inputs: [{ step: "review", number: 1, messageIds: [saved.messages[0].id] }],
  };
  await act(async () => notify());
  await waitFor(() =>
    expect(screen.getByLabelText("快照数量").textContent).toBe("1"),
  );
  await act(async () => resolvePost(oldReceipt));
  expect(screen.getByLabelText("快照数量").textContent).toBe("1");
});
