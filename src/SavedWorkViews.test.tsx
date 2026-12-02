// @vitest-environment jsdom
import { useState } from "react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import SavedWorkViews, {
  type SavedWorkViewScope,
  type SavedWorkViewSnapshot,
} from "./SavedWorkViews";

type Binding = SavedWorkViewScope | null;
interface Args {
  scope: Binding;
  id?: string;
  expectedRevision?: number | null;
  change?: {
    kind: string;
    name?: string;
    snapshot?: SavedWorkViewSnapshot;
    pinned?: boolean;
  };
}
const invoke = vi.hoisted(() =>
  vi.fn<(command: string, args: Args) => Promise<unknown>>(),
);
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
beforeEach(() => invoke.mockReset());
afterEach(cleanup);

const identity = {
  sourceProject: "a".repeat(24),
  sourceExecutor: "样例甲",
  githubRepo: "demo/work",
};
const other = { ...identity, sourceExecutor: "样例乙" };
const snapshot: SavedWorkViewSnapshot = {
  filter: "attention",
  projectFilter: "p/demo",
  query: " 两个  词 ",
  display: "board",
};
const revised: SavedWorkViewSnapshot = {
  filter: "ended",
  projectFilter: null,
  query: "",
  display: "swimlane",
};
const view = {
  id: "view-a1100000-0000-4000-8000-000000000001",
  name: "待处理工作",
  revision: 1,
  snapshot,
  pinned: false,
  archived: false,
};
const listCommand = "list_saved_work_views";
const writeCommand = "mutate_saved_work_view";
const catalog = (scope: Binding, views: (typeof view)[] = []) => ({
  scope,
  views,
  revision: views.reduce((sum, entry) => sum + entry.revision, 0),
});
const button = (name: string | RegExp) =>
  screen.getByRole<HTMLButtonElement>("button", { name });
const click = (name: string | RegExp) => fireEvent.click(button(name));
const nameInput = () =>
  screen.getByRole<HTMLInputElement>("textbox", { name: "视图名称" });
const typeName = (name: string) =>
  fireEvent.change(nameInput(), { target: { value: name } });
const writes = () =>
  invoke.mock.calls
    .filter(([command]) => command === writeCommand)
    .map(([, args]) => args);
function deferred() {
  let resolve!: (payload: unknown) => void;
  const promise = new Promise<unknown>((accept) => {
    resolve = accept;
  });
  return { promise, resolve };
}

it("另存冻结四项筛选；重挂载从桥读回，选择时返回快照与名称", async () => {
  let stored: (typeof view)[] = [];
  invoke.mockImplementation(async (command, args) => {
    if (command === writeCommand) {
      expect(args.change?.kind).toBe("create");
      stored = [
        {
          ...view,
          id: args.id!,
          name: args.change!.name!,
          snapshot: args.change!.snapshot!,
        },
      ];
    }
    return catalog(identity, stored);
  });
  const apply = vi.fn();
  const settings = {
    ...identity,
    previewOnly: true,
    baseRef: "refs/heads/main",
  };
  const first = render(
    <SavedWorkViews current={snapshot} scope={settings} onApply={apply} />,
  );
  await screen.findByText("暂无可用视图。");
  expect(screen.queryByRole("button", { name: "返回工作列表" })).toBeNull();
  click("新建视图");
  typeName("排队检查");
  first.rerender(
    <SavedWorkViews current={revised} scope={settings} onApply={apply} />,
  );
  click("保存更改");
  await screen.findByRole("button", { name: "排队检查" });
  expect(writes()).toEqual([
    {
      scope: identity,
      expectedRevision: null,
      id: stored[0].id,
      change: {
        kind: "create",
        name: "排队检查",
        snapshot,
      },
    },
  ]);
  first.unmount();
  render(<SavedWorkViews current={revised} scope={settings} onApply={apply} />);
  fireEvent.click(await screen.findByRole("button", { name: "排队检查" }));
  await waitFor(() => expect(apply).toHaveBeenCalledWith(snapshot, "排队检查"));
  expect(
    invoke.mock.calls
      .filter(([cmd]) => cmd === listCommand)
      .every(
        ([, args]) =>
          JSON.stringify(args) === JSON.stringify({ scope: identity }),
      ),
  ).toBe(true);
});

it("侧栏只给固定项、全部视图和新建；主区独占目录与管理，侧栏新建进入同一编辑器", async () => {
  const second = {
    ...view,
    id: "view-b1100000-0000-4000-8000-000000000002",
    name: "未固定",
  };
  invoke.mockResolvedValue(
    catalog(identity, [{ ...view, pinned: true }, second]),
  );
  const applied = vi.fn();
  function Host() {
    const [open, setOpen] = useState(false);
    const [host, setHost] = useState<HTMLElement | null>(null);
    return (
      <>
        <aside>
          <SavedWorkViews
            current={revised}
            scope={identity}
            catalogHost={host}
            catalogOpen={open}
            onOpenCatalog={() => setOpen(true)}
            onCloseCatalog={() => setOpen(false)}
            onApply={(state, name) => {
              applied(state, name);
              setOpen(false);
            }}
          />
        </aside>
        <main ref={setHost} />
      </>
    );
  }
  render(<Host />);
  const nav = within(screen.getByRole("navigation", { name: "视图快捷入口" }));
  const main = within(screen.getByRole("main"));
  await nav.findByRole("button", { name: view.name });
  expect(
    nav.getAllByRole("button").map((node) => node.textContent),
  ).toHaveLength(3);
  expect(nav.queryByRole("button", { name: second.name })).toBeNull();
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(main.queryByRole("heading")).toBeNull();
  const opener = nav.getByRole<HTMLButtonElement>("button", {
    name: "全部视图",
  });
  expect(opener.getAttribute("aria-label")).toBe("全部视图");
  fireEvent.click(opener);
  const heading = await main.findByRole<HTMLHeadingElement>("heading", {
    name: "全部视图",
  });
  expect(heading.getAttribute("tabindex")).toBe("-1");
  heading.focus();
  expect(document.activeElement).toBe(heading);
  expect(nav.queryByRole("heading")).toBeNull();
  const manage = await main.findByRole<HTMLButtonElement>("button", {
    name: "管理 未固定",
  });
  await waitFor(() => expect(manage.disabled).toBe(false));
  fireEvent.click(manage);
  expect(main.getByRole("button", { name: "重命名" })).toBeTruthy();
  expect(nav.queryByRole("button", { name: "重命名" })).toBeNull();
  fireEvent.click(main.getByRole("button", { name: second.name }));
  await waitFor(() =>
    expect(applied).toHaveBeenCalledWith(snapshot, second.name),
  );
  expect(main.queryByRole("heading")).toBeNull();
  fireEvent.click(opener);
  const back = await main.findByRole("button", { name: "返回工作列表" });
  fireEvent.click(back);
  expect(main.queryByRole("heading")).toBeNull();
  expect(applied).toHaveBeenCalledTimes(1);
  await waitFor(() =>
    expect(
      nav.getByRole<HTMLButtonElement>("button", { name: "新建视图" }).disabled,
    ).toBe(false),
  );
  opener.focus();
  expect(document.activeElement).toBe(opener);
  fireEvent.click(nav.getByRole("button", { name: "新建视图" }));
  expect(await main.findByRole("textbox", { name: "视图名称" })).toBeTruthy();
  expect(nav.queryByRole("textbox")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it("覆盖、重命名、固定、取消固定、归档和恢复分别绑定目标 ID 与版本", async () => {
  let saved = { ...view };
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === writeCommand) {
      expect(args.expectedRevision).toBe(saved.revision);
      expect(args.id).toBe(view.id);
      const change = args.change!;
      switch (change.kind) {
        case "update":
          saved = { ...saved, snapshot: change.snapshot! };
          break;
        case "rename":
          saved = { ...saved, name: change.name! };
          break;
        case "pin":
          saved = { ...saved, pinned: change.pinned! };
          break;
        case "archive":
          saved = { ...saved, archived: true, pinned: false };
          break;
        case "restore":
          saved = { ...saved, archived: false };
          break;
        default:
          throw Error("意外写入");
      }
      saved = { ...saved, revision: saved.revision + 1 };
    }
    return catalog(identity, [saved]);
  });
  render(
    <SavedWorkViews current={revised} scope={identity} onApply={vi.fn()} />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "管理 待处理工作" }),
  );
  click("编辑筛选");
  click("使用当前工作页筛选");
  click("保存更改");
  await waitFor(() =>
    expect(screen.queryByRole("group", { name: "视图筛选" })).toBeNull(),
  );
  await waitFor(() => expect(button("重命名").disabled).toBe(false));
  click("重命名");
  typeName("结束项");
  click("保存更改");
  await screen.findByRole("button", { name: "结束项" });
  click("固定");
  await screen.findByRole("button", { name: "取消固定" });
  click("取消固定");
  await screen.findByRole("button", { name: "固定" });
  click("归档");
  fireEvent.click(await screen.findByRole("button", { name: /已归档/ }));
  expect(screen.queryByRole("button", { name: "结束项" })).toBeNull();
  click("恢复 结束项");
  expect(await screen.findByRole("button", { name: "结束项" })).toBeTruthy();
  expect(
    writes().map((request) => [request.change?.kind, request.expectedRevision]),
  ).toEqual([
    ["update", 1],
    ["rename", 2],
    ["pin", 3],
    ["pin", 4],
    ["archive", 5],
    ["restore", 6],
  ]);
  expect(saved.snapshot).toEqual(revised);
});

it("目录内可直接修改四项快照，覆盖原 ID；项目列表来自当前工作页和同作用域视图", async () => {
  const work = { ...revised, projectFilter: "另一项目" };
  const edited: SavedWorkViewSnapshot = {
    filter: "queued",
    projectFilter: "另一项目",
    query: " 精确 空格 ",
    display: "table",
  };
  invoke
    .mockResolvedValueOnce(catalog(identity, [view]))
    .mockResolvedValueOnce(
      catalog(identity, [{ ...view, snapshot: edited, revision: 2 }]),
    );
  render(<SavedWorkViews current={work} scope={identity} onApply={vi.fn()} />);
  fireEvent.click(
    await screen.findByRole("button", { name: "管理 待处理工作" }),
  );
  click("编辑筛选");
  const editor = within(screen.getByRole("group", { name: "视图筛选" }));
  fireEvent.change(editor.getByLabelText("任务状态"), {
    target: { value: "queued" },
  });
  fireEvent.change(editor.getByLabelText("项目"), {
    target: { value: "另一项目" },
  });
  fireEvent.change(editor.getByLabelText("关键词"), {
    target: { value: edited.query },
  });
  fireEvent.change(editor.getByLabelText("显示方式"), {
    target: { value: "table" },
  });
  expect(writes()).toHaveLength(0);
  click("保存更改");
  await waitFor(() =>
    expect(screen.queryByRole("group", { name: "视图筛选" })).toBeNull(),
  );
  expect(writes()).toEqual([
    {
      scope: identity,
      id: view.id,
      expectedRevision: 1,
      change: { kind: "update", snapshot: edited },
    },
  ]);
});

it("局部回执遇到错版本或无关字段被改时保留草稿，未确认写入", async () => {
  invoke
    .mockResolvedValueOnce(catalog(identity, [view]))
    .mockResolvedValueOnce(
      catalog(identity, [
        { ...view, pinned: true, snapshot: revised, revision: 2 },
      ]),
    );
  render(
    <SavedWorkViews current={snapshot} scope={identity} onApply={vi.fn()} />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "管理 待处理工作" }),
  );
  click("固定");
  expect((await screen.findByRole("alert")).textContent).toContain(
    "回执与草稿不符",
  );
  expect(button("保存更改").disabled).toBe(true);
  expect(writes()).toHaveLength(1);
  invoke.mockResolvedValueOnce(catalog(identity, [view]));
  click("重新读取");
  await waitFor(() => expect(button("保存更改").disabled).toBe(false));
  invoke.mockResolvedValueOnce(catalog(identity, [{ ...view, pinned: true }]));
  click("保存更改");
  expect((await screen.findByRole("alert")).textContent).toContain(
    "回执与草稿不符",
  );
  expect(writes()).toHaveLength(2);
});

it("写入回执无法核对时保留草稿，先重读；未写入才能使用相同 ID 重试", async () => {
  invoke
    .mockResolvedValueOnce(catalog(identity))
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce(catalog(identity));
  render(
    <SavedWorkViews current={snapshot} scope={identity} onApply={vi.fn()} />,
  );
  await screen.findByText("暂无可用视图。");
  click("新建视图");
  typeName("草稿");
  click("保存更改");
  await screen.findByRole("alert");
  expect(nameInput().value).toBe("草稿");
  expect(button("保存更改").disabled).toBe(true);
  expect(writes()).toHaveLength(1);
  click("重新读取");
  await waitFor(() => expect(button("保存更改").disabled).toBe(false));
  const id = writes()[0].id!;
  typeName("保留后的名称");
  invoke.mockResolvedValueOnce(
    catalog(identity, [{ ...view, id, name: "保留后的名称" }]),
  );
  click("保存更改");
  expect(
    await screen.findByRole("button", { name: "保留后的名称" }),
  ).toBeTruthy();
  expect(writes()[1].id).toBe(id);
});

it("创建已写入但回执遗失，按相同 ID 读回；在途的新输入保留为重命名草稿", async () => {
  const pending = deferred();
  invoke
    .mockResolvedValueOnce(catalog(identity))
    .mockReturnValueOnce(pending.promise);
  render(
    <SavedWorkViews current={snapshot} scope={identity} onApply={vi.fn()} />,
  );
  await screen.findByText("暂无可用视图。");
  click("新建视图");
  typeName("发送时");
  click("保存更改");
  typeName("继续编辑");
  await act(async () => pending.resolve({ success: true }));
  expect(nameInput().value).toBe("继续编辑");
  const confirmed = { ...view, id: writes()[0].id!, name: "发送时" };
  invoke.mockResolvedValueOnce(catalog(identity, [confirmed]));
  click("重新读取");
  await screen.findByRole("button", { name: "发送时" });
  expect(nameInput().value).toBe("继续编辑");
  expect(writes()).toHaveLength(1);
  invoke.mockResolvedValueOnce(
    catalog(identity, [{ ...confirmed, name: "继续编辑", revision: 2 }]),
  );
  click("保存更改");
  await screen.findByRole("button", { name: "继续编辑" });
  expect(writes()[1]).toMatchObject({
    id: confirmed.id,
    expectedRevision: 1,
    change: { kind: "rename", name: "继续编辑" },
  });
});

it("冲突重读显示版本及现值，经显式核对才按新版本保存原草稿", async () => {
  const newer = { ...view, revision: 2, name: "另一窗口", snapshot: revised };
  invoke
    .mockResolvedValueOnce(catalog(identity, [view]))
    .mockRejectedValueOnce("视图版本冲突，请重新读取")
    .mockResolvedValueOnce(catalog(identity, [newer]))
    .mockResolvedValueOnce(
      catalog(identity, [{ ...newer, revision: 3, name: "我的编辑" }]),
    );
  render(
    <SavedWorkViews current={snapshot} scope={identity} onApply={vi.fn()} />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "管理 待处理工作" }),
  );
  click("重命名");
  typeName("我的编辑");
  click("保存更改");
  await screen.findByRole("alert");
  click("重新读取");
  expect(await screen.findByText(/编辑版本 1，当前版本 2/)).toBeTruthy();
  expect(nameInput().value).toBe("我的编辑");
  expect(button("保存更改").disabled).toBe(true);
  expect(writes()).toHaveLength(1);
  click("按当前版本编辑");
  click("保存更改");
  await screen.findByRole("button", { name: "我的编辑" });
  expect(writes().map((req) => req.expectedRevision)).toEqual([1, 2]);
});

it("切换实名作用域后隔离在途写入、旧视图与输入", async () => {
  const pending = deferred();
  invoke
    .mockResolvedValueOnce(catalog(identity, [view]))
    .mockReturnValueOnce(pending.promise)
    .mockResolvedValueOnce(catalog(other));
  const apply = vi.fn();
  const tree = render(
    <SavedWorkViews current={snapshot} scope={identity} onApply={apply} />,
  );
  await screen.findByRole("button", { name: view.name });
  click("新建视图");
  typeName("甲的输入");
  click("保存更改");
  tree.rerender(
    <SavedWorkViews current={snapshot} scope={other} onApply={apply} />,
  );
  await screen.findByText("暂无可用视图。");
  await act(async () => pending.resolve(catalog(identity, [view])));
  expect(screen.queryByDisplayValue("甲的输入")).toBeNull();
  expect(screen.queryByRole("button", { name: view.name })).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(apply).not.toHaveBeenCalled();
  expect(invoke.mock.lastCall).toEqual([listCommand, { scope: other }]);
});

it("错误作用域回执或原生配置异常不会展示缓存和触发 local 回退", async () => {
  invoke
    .mockResolvedValueOnce(catalog(other, [view]))
    .mockRejectedValueOnce("接单身份无法核对。");
  const apply = vi.fn();
  const tree = render(
    <SavedWorkViews current={snapshot} scope={identity} onApply={apply} />,
  );
  expect((await screen.findByRole("alert")).textContent).toContain("接单身份");
  expect(screen.queryByRole("button", { name: view.name })).toBeNull();
  expect(writes()).toHaveLength(0);
  click("重新读取");
  await screen.findByText("接单身份无法核对。");
  expect(invoke.mock.calls.map(([, args]) => args.scope)).toEqual([
    identity,
    identity,
  ]);
  tree.rerender(
    <SavedWorkViews
      current={snapshot}
      scope={{ ...identity, sourceExecutor: "" }}
      onApply={apply}
    />,
  );
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("alert").textContent).toContain("不完整");
  invoke.mockResolvedValueOnce(catalog(null));
  tree.rerender(
    <SavedWorkViews current={snapshot} scope={null} onApply={apply} />,
  );
  await screen.findByText("暂无可用视图。");
  expect(invoke.mock.lastCall).toEqual([listCommand, { scope: null }]);
});

it("离开目录后忽略旧的应用回调，主区宿主尚未就绪时不会把目录渲染在侧栏", async () => {
  const pending = deferred();
  invoke
    .mockResolvedValueOnce(catalog(identity, [view]))
    .mockReturnValueOnce(pending.promise);
  const apply = vi.fn();
  const page = render(<main aria-label="挂载点" />);
  const host = within(page.container).getByRole("main");
  const tree = render(
    <SavedWorkViews
      current={snapshot}
      scope={identity}
      catalogHost={null}
      catalogOpen
      onOpenCatalog={vi.fn()}
      onApply={apply}
    />,
  );
  await waitFor(() => expect(button("新建视图").disabled).toBe(false));
  expect(screen.queryByRole("heading", { name: "全部视图" })).toBeNull();
  tree.rerender(
    <SavedWorkViews
      current={snapshot}
      scope={identity}
      catalogHost={host}
      catalogOpen
      onApply={apply}
    />,
  );
  fireEvent.click(within(host).getByRole("button", { name: view.name }));
  tree.rerender(
    <SavedWorkViews
      current={snapshot}
      scope={identity}
      catalogHost={host}
      catalogOpen={false}
      onApply={apply}
    />,
  );
  await act(async () => pending.resolve(catalog(identity, [view])));
  expect(apply).not.toHaveBeenCalled();
  expect(writes()).toHaveLength(0);
  expect(host.childElementCount).toBe(0);
});

it("点击视图后筛选已有新输入，或原视图随后归档，迟到读取不会覆盖工作页", async () => {
  const pending = deferred();
  invoke
    .mockResolvedValueOnce(catalog(identity, [view]))
    .mockReturnValueOnce(pending.promise)
    .mockResolvedValueOnce(
      catalog(identity, [{ ...view, archived: true, revision: 2 }]),
    );
  const apply = vi.fn();
  const tree = render(
    <SavedWorkViews current={snapshot} scope={identity} onApply={apply} />,
  );
  fireEvent.click(await screen.findByRole("button", { name: view.name }));
  tree.rerender(
    <SavedWorkViews current={revised} scope={identity} onApply={apply} />,
  );
  await act(async () => pending.resolve(catalog(identity, [view])));
  expect((await screen.findByRole("status")).textContent).toContain(
    "筛选已变化",
  );
  click(view.name);
  await screen.findByText("视图已不可用。");
  expect(apply).not.toHaveBeenCalled();
  expect(writes()).toHaveLength(0);
});
