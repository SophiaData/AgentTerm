// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import WorkInbox from "./WorkInbox";

const { invoke, listen } = vi.hoisted(() => ({
  invoke:
    vi.fn<
      (command: string, args: Record<string, unknown>) => Promise<unknown>
    >(),
  listen: vi.fn<(event: string, callback: () => void) => Promise<() => void>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
const view = "work_inbox_view";
const update = "work_inbox_update";
const scope = "a".repeat(64);
const otherScope = "b".repeat(64);
const now = Date.UTC(2026, 11, 1, 10);
const first = {
  id: "c".repeat(64),
  targetId: "submission:request",
  revision: 1,
  title: "提交月报",
  message: "等待确认",
  createdAtMs: now,
  updatedAtMs: now,
  read: false,
  archived: false,
  snoozedUntilMs: null as number | null,
  current: true,
};
type Row = typeof first;
function response(
  notices: Row[] = [first],
  revision = 1,
  key = scope,
  sourceError: string | null = null,
) {
  return { scope: key, revision, notices, sourceError };
}
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((ok) => {
    resolve = ok;
  });
  return { promise, resolve };
}
function more() {
  return screen.getByRole("button", { name: "提交月报的更多操作" });
}
function toolsMenu() {
  fireEvent.click(screen.getByRole("button", { name: "收件箱工具" }));
}
function opens() {
  return screen.getByRole("button", { name: /^打开任务/ });
}
let changed: () => void;
let stop: () => void;
beforeEach(() => {
  changed = () => {};
  stop = vi.fn();
  invoke.mockReset();
  listen.mockReset().mockImplementation(async (event, notify) => {
    expect(event).toBe("work-inbox-changed");
    changed = notify;
    return stop;
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it("在一个工具栏切换三个视图，初显五条，展开和收起保留排序", async () => {
  const items = Array.from({ length: 7 }, (_, i) => ({
    ...first,
    id: String(i + 1).repeat(64),
    title: "任务 " + (i + 1),
  }));
  invoke.mockResolvedValue(response(items));
  render(<WorkInbox scope={scope} onOpenTask={vi.fn()} />);
  await screen.findByText("任务 1");
  expect(
    within(screen.getByRole("group", { name: "通知范围" }))
      .getAllByRole("button")
      .map((b) => b.textContent),
  ).toEqual(["收件箱", "稍后", "归档"]);
  expect(screen.getAllByRole("listitem")).toHaveLength(5);
  expect(screen.queryByText("标为已读")).toBeNull();
  const expand = screen.getByRole("button", { name: "展开其余 2 条" });
  fireEvent.click(expand);
  expect(screen.getAllByRole("listitem")).toHaveLength(7);
  expect(
    screen.getByText("任务 7").closest("button")?.querySelector("time")
      ?.dateTime,
  ).toBe(new Date(now).toISOString());
  fireEvent.click(screen.getByRole("button", { name: "收起通知" }));
  expect(screen.queryByText("任务 6")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "稍后" }));
  expect(screen.getByText("暂无延后通知")).toBeTruthy();
});

it("更多菜单支持方向键、首尾、Escape 和 Tab，关闭时焦点能返回或前进", async () => {
  const user = userEvent.setup();
  invoke.mockResolvedValue(response());
  const parentEscape = vi.fn();
  render(
    <div
      onKeyDown={(event) => {
        if (event.key === "Escape") parentEscape();
      }}
    >
      <WorkInbox scope={scope} onOpenTask={vi.fn()} />
      <button>下一控件</button>
    </div>,
  );
  await screen.findByText(first.title);
  more().focus();
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement?.textContent).toBe("标为已读");
  await user.keyboard("{End}");
  expect(document.activeElement?.textContent).toBe("归档");
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement?.textContent).toBe("标为已读");
  await user.keyboard("{Home}{ArrowUp}");
  expect(document.activeElement?.textContent).toBe("归档");
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(more());
  expect(parentEscape).not.toHaveBeenCalled();
  await user.keyboard("{Enter}{Tab}");
  expect(screen.queryByRole("menu")).toBeNull();
  expect(document.activeElement?.textContent).toBe("下一控件");
});

it("未读和已读任务均按当前来源与行版本核对回执，以正式任务 ID 定位", async () => {
  const receipt = deferred<ReturnType<typeof response>>();
  const onOpen = vi.fn();
  invoke.mockImplementation(async (command) =>
    command === view ? response() : receipt.promise,
  );
  render(<WorkInbox scope={scope} onOpenTask={onOpen} />);
  await screen.findByText(first.title);
  fireEvent.click(opens());
  fireEvent.click(opens());
  expect(invoke).toHaveBeenCalledWith(update, {
    scope,
    request: { id: first.id, action: "read", expectedRevision: 1 },
  });
  expect(invoke.mock.calls.filter(([name]) => name === update)).toHaveLength(1);
  expect(onOpen).not.toHaveBeenCalled();
  const canonical = { ...first, revision: 2, read: true, targetId: "tb-child" };
  await act(async () => receipt.resolve(response([canonical], 2)));
  expect(onOpen).toHaveBeenCalledWith("tb-child");
  fireEvent.click(opens());
  await act(async () => {});
  expect(invoke).toHaveBeenCalledWith(update, {
    scope,
    request: { id: first.id, action: "read", expectedRevision: 2 },
  });
  expect(onOpen).toHaveBeenCalledTimes(2);
});

it("按回执进行已读、未读、延后、提前移回、归档和恢复", async () => {
  vi.spyOn(Date, "now").mockReturnValue(now);
  let row = { ...first };
  const requests: Record<string, unknown>[] = [];
  invoke.mockImplementation(async (command, args) => {
    if (command === update) {
      const req = args.request as {
        id: string;
        action: string;
        expectedRevision: number;
        untilMs?: number;
      };
      expect(req.expectedRevision).toBe(row.revision);
      requests.push(req);
      row = { ...row, revision: row.revision + 1 };
      switch (req.action) {
        case "read":
          row.read = true;
          break;
        case "unread":
          row.read = false;
          break;
        case "snooze":
          row.snoozedUntilMs = req.untilMs!;
          break;
        case "unsnooze":
          row.snoozedUntilMs = null;
          break;
        case "archive":
          row.archived = true;
          row.snoozedUntilMs = null;
          break;
        case "restore":
          row.archived = false;
          break;
      }
    }
    return response([row], row.revision);
  });
  render(<WorkInbox scope={scope} onOpenTask={vi.fn()} />);
  await screen.findByText(first.title);
  const choose = async (label: string) => {
    fireEvent.click(more());
    const item = screen.getByRole("menuitem", { name: label });
    await act(async () => fireEvent.click(item));
  };
  await choose("标为已读");
  expect(opens().getAttribute("aria-label")).toContain("已读");
  toolsMenu();
  fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "只看未读" }));
  expect(screen.getByText("没有匹配的未读通知")).toBeTruthy();
  toolsMenu();
  fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "只看未读" }));
  await choose("标为未读");
  await choose("延后 1 小时");
  expect(screen.getByText("暂无工作通知")).toBeTruthy();
  expect(requests.at(-1)?.untilMs).toBe(now + 3_600_000);
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "收件箱" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "稍后" }));
  expect(opens()).toBeTruthy();
  await choose("提前移回");
  fireEvent.click(screen.getByRole("button", { name: "收件箱" }));
  await choose("延后 24 小时");
  expect(requests.at(-1)?.untilMs).toBe(now + 86_400_000);
  fireEvent.click(screen.getByRole("button", { name: "稍后" }));
  await choose("归档");
  fireEvent.click(screen.getByRole("button", { name: "归档" }));
  await choose("恢复");
  fireEvent.click(screen.getByRole("button", { name: "收件箱" }));
  expect(opens().getAttribute("aria-label")).toContain("未读");
});

it("只有新版快照能唤醒到期通知，隐藏时退订，返回重新核对", async () => {
  vi.useFakeTimers();
  vi.setSystemTime(now);
  let row = {
    ...first,
    read: true,
    snoozedUntilMs: (now + 5_000) as number | null,
  };
  const refreshed = { ...row, revision: 2, read: false, snoozedUntilMs: null };
  invoke.mockImplementation(async () => response([row], row.revision));
  const props = { scope, onOpenTask: vi.fn() };
  const ui = render(<WorkInbox {...props} />);
  await act(async () => {});
  fireEvent.click(screen.getByRole("button", { name: "稍后" }));
  expect(opens()).toBeTruthy();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(4_999);
  });
  expect(opens().getAttribute("aria-label")).toContain("已读");
  row = refreshed;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(30);
  });
  expect(screen.getByText("暂无延后通知")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "收件箱" }));
  expect(opens().getAttribute("aria-label")).toContain("未读");
  ui.rerender(<WorkInbox {...props} visible={false} />);
  expect(stop).toHaveBeenCalledTimes(1);
  invoke.mockClear();
  await act(async () => {
    changed();
    window.dispatchEvent(new Event("focus"));
    await vi.advanceTimersByTimeAsync(70_000);
  });
  expect(invoke).not.toHaveBeenCalled();
  ui.rerender(<WorkInbox {...props} />);
  await act(async () => {});
  expect(invoke).toHaveBeenCalledWith(view, { scope });
});

it("坏账本显示重试，已有行读取失败时保留，部分来源失败也不显示空态", async () => {
  const error = "收件箱账本读取失败";
  invoke.mockRejectedValue(new Error(error));
  render(<WorkInbox scope={scope} onOpenTask={vi.fn()} />);
  await screen.findByRole("alert");
  expect(screen.queryByText("暂无工作通知")).toBeNull();
  invoke.mockResolvedValue(response());
  fireEvent.click(screen.getByRole("button", { name: "重新读取" }));
  await screen.findByText(first.title);
  invoke.mockRejectedValue(new Error(error));
  await act(async () => changed());
  expect(screen.getByRole("alert").textContent).toContain(error);
  expect(opens().getAttribute("aria-disabled")).toBe("true");
  invoke.mockResolvedValue(response([], 2, scope, "登记来源不可读"));
  await act(async () =>
    fireEvent.click(screen.getByRole("button", { name: "重新读取" })),
  );
  expect(screen.getByRole("alert").textContent).toContain("登记来源不可读");
  expect(screen.queryByText("暂无工作通知")).toBeNull();
});

it("外层来源可以在原位重试，核实前保留已有行并阻止跳转", async () => {
  const retry = vi.fn();
  const onOpen = vi.fn();
  invoke.mockResolvedValue(response());
  const ui = render(
    <WorkInbox
      scope={null}
      sourceError="接单配置不可读"
      onRetrySource={retry}
      onOpenTask={onOpen}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "重新读取来源" }));
  expect(retry).toHaveBeenCalledTimes(1);
  expect(invoke).not.toHaveBeenCalled();
  ui.rerender(
    <WorkInbox
      scope={scope}
      sourceError="上次快照不可读"
      onRetrySource={retry}
      onOpenTask={onOpen}
    />,
  );
  await screen.findByText(first.title);
  fireEvent.click(opens());
  expect(invoke.mock.calls.some(([name]) => name === update)).toBe(false);
  await act(async () =>
    fireEvent.click(screen.getByRole("button", { name: "重新读取" })),
  );
  expect(retry).toHaveBeenCalledTimes(2);
  ui.rerender(
    <WorkInbox scope={scope} onRetrySource={retry} onOpenTask={onOpen} />,
  );
  expect(opens().getAttribute("aria-disabled")).toBe("false");
});

it("标题同行的相对时间随分钟更新，保留绝对时间供核对", async () => {
  vi.useFakeTimers();
  vi.setSystemTime(now + 61_000);
  invoke.mockResolvedValue(response());
  render(<WorkInbox scope={scope} onOpenTask={vi.fn()} />);
  await act(async () => {});
  const time = opens().querySelector("time")!;
  expect(time.textContent).toMatch(/1.*分钟前/);
  expect(time.title).toBeTruthy();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(60_000);
  });
  expect(time.textContent).toMatch(/2.*分钟前/);
});

it("拒绝损坏的时间、重复身份和串来源回执", async () => {
  invoke.mockResolvedValue({
    ...response(),
    notices: [{ ...first, updatedAtMs: null }],
  });
  render(<WorkInbox scope={scope} onOpenTask={vi.fn()} />);
  await screen.findByRole("alert");
  expect(screen.getByRole("alert").textContent).toContain("记录损坏");
  invoke.mockResolvedValue(response([first, first]));
  await act(async () => changed());
  expect(screen.queryByRole("listitem")).toBeNull();
  invoke.mockResolvedValue(response([], 2, otherScope));
  await act(async () => changed());
  expect(screen.getByRole("alert").textContent).toContain("当前来源");
});

it("冲突只回读且保留最新状态，错误动作回执不能触发任务跳转", async () => {
  const onOpen = vi.fn();
  let current = response();
  let missed = false;
  invoke.mockImplementation(async (command) => {
    if (command === view) return current;
    if (missed) return response([{ ...first, revision: 3, read: false }], 3);
    current = response([{ ...first, revision: 2, message: "方案已更新" }], 2);
    throw new Error("通知已变化，请重新读取后再操作");
  });
  render(<WorkInbox scope={scope} onOpenTask={onOpen} />);
  await screen.findByText(first.title);
  await act(async () => fireEvent.click(opens()));
  expect(screen.getByRole("alert").textContent).toContain("通知已变化");
  expect(opens().getAttribute("aria-label")).toContain("方案已更新");
  expect(invoke.mock.calls.filter(([name]) => name === update)).toHaveLength(1);
  missed = true;
  await act(async () => fireEvent.click(opens()));
  expect(screen.getByRole("alert").textContent).toContain("无法核实");
  expect(onOpen).not.toHaveBeenCalled();
});

it("来源切换时丢弃前一来源的在途更新和迟到读取，无法核实来源时停止请求", async () => {
  const mutation = deferred<ReturnType<typeof response>>();
  const slow = deferred<ReturnType<typeof response>>();
  const onOpen = vi.fn();
  let lateRead = false;
  invoke.mockImplementation(async (command, args) => {
    if (command === update) return mutation.promise;
    if (args.scope === otherScope)
      return response([{ ...first, title: "另一个来源" }], 1, otherScope);
    return lateRead ? slow.promise : response();
  });
  const ui = render(<WorkInbox scope={scope} onOpenTask={onOpen} />);
  await screen.findByText(first.title);
  lateRead = true;
  await act(async () => changed());
  fireEvent.click(opens());
  ui.rerender(<WorkInbox scope={otherScope} onOpenTask={onOpen} />);
  await screen.findByText("另一个来源");
  await act(async () => {
    slow.resolve(response());
    mutation.resolve(response([{ ...first, revision: 2, read: true }], 2));
  });
  expect(screen.queryByText(first.title)).toBeNull();
  expect(onOpen).not.toHaveBeenCalled();
  ui.rerender(
    <WorkInbox scope={null} sourceError="来源未核实" onOpenTask={onOpen} />,
  );
  invoke.mockClear();
  await act(async () => changed());
  expect(screen.getByRole("alert").textContent).toBe("来源未核实");
  expect(invoke).not.toHaveBeenCalled();
});
