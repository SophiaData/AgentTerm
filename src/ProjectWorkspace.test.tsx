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
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import ProjectWorkspace, { type ProjectContextDraft } from "./ProjectWorkspace";
import type { Project } from "./projects/types";

const invoke = vi.hoisted(() =>
  vi.fn<
    (
      command: string,
      args?: {
        projectId?: string;
        expectedRegistrationId?: string;
        confirmed?: boolean;
        expectedVersion?: string;
        draft?: ProjectContextDraft;
      },
    ) => Promise<unknown>
  >(),
);
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
beforeEach(() => invoke.mockReset());
afterEach(cleanup);

const a = { id: "E:/sample/alpha", name: "项目甲", path: "E:/sample/alpha" };
const b = { id: "E:/sample/beta", name: "项目乙", path: "E:/sample/beta" };
const projects = [a, b];
const first = "a".repeat(64);
const second = "b".repeat(64);
const third = "c".repeat(64);
const blank: ProjectContextDraft = {
  description: "",
  executionContext: "",
  resources: [],
  members: [],
};
const snapshot = (
  project: Project,
  version = first,
  draft: Partial<ProjectContextDraft> = {},
) => ({
  project,
  registrationId: (project.id === a.id ? "d" : "e").repeat(64),
  version,
  ...blank,
  ...draft,
});
const btn = (name: string) =>
  screen.getByRole<HTMLButtonElement>("button", { name });
const click = (name: string) => fireEvent.click(btn(name));
const chooseTab = (name: string) =>
  fireEvent.click(screen.getByRole("tab", { name }));
const ready = async () => {
  await screen.findByRole("button", { name: "编辑资料" });
  await waitFor(() => expect(btn("编辑资料").disabled).toBe(false));
};
const fill = (label: string, value: string) =>
  fireEvent.change(screen.getByLabelText(label), { target: { value } });
const calls = (cmd: string) =>
  invoke.mock.calls.filter(([name]) => name === cmd);
function deferred() {
  let resolve!: (value: unknown) => void;
  const promise = new Promise<unknown>((ok) => {
    resolve = ok;
  });
  return { promise, resolve };
}

it("项目目录按真实登记显示名称与本地目录，同名行按各自 ID 打开", async () => {
  const sameName = {
    ...b,
    name: a.name,
    path: "E:/sample/long-project-directory/subdirectory",
    id: "E:/sample/long-project-directory/subdirectory",
  };
  const select = vi.fn();
  invoke.mockResolvedValue(snapshot(sameName));
  render(
    <ProjectWorkspace projects={[a, sameName]} onSelectProject={select} />,
  );
  const table = within(screen.getByRole("table", { name: "项目目录" }));
  expect(
    table.getAllByRole("columnheader").map((heading) => heading.textContent),
  ).toEqual(["名称", "本地目录"]);
  const rows = table.getAllByRole("row");
  expect(rows).toHaveLength(3);
  const secondRow = within(rows[2]);
  expect(secondRow.getByRole("cell", { name: sameName.path }).title).toBe(
    sameName.path,
  );
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.click(secondRow.getByRole("button", { name: a.name }));
  await ready();
  expect(select).toHaveBeenCalledWith(sameName.id);
  expect(invoke).toHaveBeenCalledWith("get_project_context", {
    projectId: sameName.id,
  });
});

it("详情页签支持键盘切换，属性显示实际目录和本机登记的负责人", async () => {
  invoke.mockResolvedValue(
    snapshot(a, first, {
      description: "登记说明",
      resources: [{ kind: "localDirectory", name: "设计资料", path: "docs" }],
      members: [
        { name: "登记甲", role: "lead" },
        { name: "登记乙", role: "reviewer" },
      ],
    }),
  );
  render(<ProjectWorkspace projects={projects} projectId={a.id} />);
  await ready();
  const props = within(screen.getByRole("complementary", { name: "项目属性" }));
  expect(props.getByText(a.path)).toBeTruthy();
  expect(props.getByText("登记甲")).toBeTruthy();
  expect(props.queryByText("登记乙")).toBeNull();
  const tabs = within(screen.getByRole("tablist", { name: "项目资料分区" }));
  const overview = tabs.getByRole("tab", { name: "概览", selected: true });
  fireEvent.keyDown(overview, { key: "ArrowRight" });
  const resourceTab = tabs.getByRole("tab", { name: "资源", selected: true });
  expect(document.activeElement).toBe(resourceTab);
  const panel = screen.getByRole("tabpanel", { name: "资源" });
  expect(resourceTab.getAttribute("aria-controls")).toBe(panel.id);
  expect(within(panel).getByText("设计资料")).toBeTruthy();
  fireEvent.keyDown(resourceTab, { key: "End" });
  expect(
    within(screen.getByRole("tabpanel", { name: "本机成员" })).getByText(
      "登记乙",
    ),
  ).toBeTruthy();
  expect(calls("save_project_context")).toHaveLength(0);
});

it("从登记列表打开详情，返回保留滚动和原按钮焦点，列表错误不展示旧行", async () => {
  const refresh = vi.fn();
  const openWork = vi.fn();
  invoke.mockResolvedValue(snapshot(a, first, { description: "甲的说明" }));
  const ui = render(
    <ProjectWorkspace
      projects={projects}
      onRefreshProjects={refresh}
      onOpenWork={openWork}
    />,
  );
  const row = btn(a.name);
  const list = row.closest(".project-workspace__list")!;
  list.scrollTop = 46;
  click(a.name);
  expect(await screen.findByText("甲的说明")).toBeTruthy();
  expect(invoke.mock.calls[0]).toEqual([
    "get_project_context",
    { projectId: a.id },
  ]);
  click("查看项目工作");
  await waitFor(() => expect(openWork).toHaveBeenCalledWith(a.id));
  click("返回项目列表");
  expect(document.activeElement).toBe(row);
  expect(list.scrollTop).toBe(46);
  ui.rerender(
    <ProjectWorkspace
      projects={projects}
      error="项目列表不可读"
      onRefreshProjects={refresh}
    />,
  );
  expect(screen.queryByRole("button", { name: a.name })).toBeNull();
  click("刷新项目列表");
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(calls("remove_project")).toHaveLength(0);
});

it("登记说明、上下文、目录与仓库资源以及本机分工，保存并从桥重读", async () => {
  let data = snapshot(a);
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "save_project_context") data = snapshot(a, second, args?.draft);
    return data;
  });
  const ui = render(<ProjectWorkspace projects={projects} projectId={a.id} />);
  await ready();
  chooseTab("本机成员");
  expect(screen.getByText("尚未登记成员。")).toBeTruthy();
  click("编辑资料");
  fill("项目说明", "构建说明");
  fill("执行上下文", "先核对发行分支\n再检查文档");
  click("添加目录资源");
  const folder = within(screen.getByRole("group", { name: "项目内目录 1" }));
  fireEvent.change(folder.getByLabelText("资源名称"), {
    target: { value: "设计文档" },
  });
  fill("项目内相对路径", "docs");
  click("添加仓库引用");
  const repo = within(screen.getByRole("group", { name: "GitHub 仓库 2" }));
  fireEvent.change(repo.getByLabelText("资源名称"), {
    target: { value: "源码" },
  });
  fill("仓库（owner/repo）", "demo/project");
  fill("Git 引用（可选）", "refs/heads/main");
  click("登记本机成员");
  fill("成员姓名", "甲成员");
  fill("本机角色", "reviewer");
  expect(calls("save_project_context")).toHaveLength(0);
  click("保存项目资料");
  await ready();
  expect(calls("save_project_context")[0][1]).toEqual({
    projectId: a.id,
    expectedVersion: first,
    draft: {
      description: "构建说明",
      executionContext: "先核对发行分支\n再检查文档",
      resources: [
        { kind: "localDirectory", name: "设计文档", path: "docs" },
        {
          kind: "githubRepo",
          name: "源码",
          repo: "demo/project",
          ref: "refs/heads/main",
        },
      ],
      members: [{ name: "甲成员", role: "reviewer" }],
    },
  });
  ui.unmount();
  render(<ProjectWorkspace projects={projects} projectId={a.id} />);
  await ready();
  expect(screen.getByText("构建说明")).toBeTruthy();
  chooseTab("资源");
  expect(screen.getByText("设计文档")).toBeTruthy();
  expect(screen.getByText(/demo\/project @ refs\/heads\/main/)).toBeTruthy();
  chooseTab("本机成员");
  expect(screen.getByText("甲成员")).toBeTruthy();
  expect(screen.getByText("审阅人")).toBeTruthy();
});

it("版本冲突保留草稿，显式合并后保留其他窗口独立修改的字段", async () => {
  invoke
    .mockResolvedValueOnce(snapshot(a))
    .mockRejectedValueOnce("项目资料版本已变化")
    .mockResolvedValueOnce(
      snapshot(a, second, {
        description: "对方说明",
        executionContext: "对方上下文",
      }),
    )
    .mockResolvedValueOnce(
      snapshot(a, third, {
        description: "我的说明",
        executionContext: "对方上下文",
      }),
    );
  render(<ProjectWorkspace projects={projects} projectId={a.id} />);
  await ready();
  click("编辑资料");
  fill("项目说明", "我的说明");
  click("保存项目资料");
  await screen.findByRole("alert");
  expect((screen.getByLabelText("项目说明") as HTMLTextAreaElement).value).toBe(
    "我的说明",
  );
  expect(btn("保存项目资料").disabled).toBe(true);
  click("重新读取");
  expect(await screen.findByText("对方说明")).toBeTruthy();
  expect(btn("保存项目资料").disabled).toBe(true);
  click("以最新版本合并我的更改");
  expect(
    (screen.getByLabelText("执行上下文") as HTMLTextAreaElement).value,
  ).toBe("对方上下文");
  click("保存项目资料");
  await ready();
  expect(
    calls("save_project_context").map(([, args]) => args?.expectedVersion),
  ).toEqual([first, second]);
});

it("回执丢失后以只读查询核对，已写入的草稿不会重复提交", async () => {
  invoke
    .mockResolvedValueOnce(snapshot(a))
    .mockResolvedValueOnce(null)
    .mockResolvedValueOnce(snapshot(a, second, { executionContext: "已写入" }));
  render(<ProjectWorkspace projects={projects} projectId={a.id} />);
  await ready();
  click("编辑资料");
  fill("执行上下文", "已写入");
  click("保存项目资料");
  expect((await screen.findByRole("alert")).textContent).toContain("核对");
  expect(btn("保存项目资料").disabled).toBe(true);
  click("重新读取");
  await ready();
  expect(screen.getByText("已写入")).toBeTruthy();
  expect(calls("save_project_context")).toHaveLength(1);
});

it("切换项目时隔离旧回执与草稿，回到原项目才恢复自己的输入", async () => {
  const pending = deferred();
  invoke
    .mockResolvedValueOnce(snapshot(a))
    .mockReturnValueOnce(pending.promise)
    .mockResolvedValueOnce(snapshot(b, second, { description: "乙的资料" }))
    .mockResolvedValueOnce(snapshot(a));
  const ui = render(<ProjectWorkspace projects={projects} projectId={a.id} />);
  await ready();
  click("编辑资料");
  fill("执行上下文", "仅甲的草稿");
  click("保存项目资料");
  ui.rerender(<ProjectWorkspace projects={projects} projectId={b.id} />);
  expect(await screen.findByText("乙的资料")).toBeTruthy();
  await act(async () =>
    pending.resolve(snapshot(a, third, { description: "迟到内容" })),
  );
  expect(screen.queryByText("迟到内容")).toBeNull();
  expect(screen.queryByDisplayValue("仅甲的草稿")).toBeNull();
  ui.rerender(<ProjectWorkspace projects={projects} projectId={a.id} />);
  expect(await screen.findByDisplayValue("仅甲的草稿")).toBeTruthy();
  expect(calls("save_project_context")).toHaveLength(1);
});

it("同一目录重新登记后，旧登记的草稿不会进入新项目", async () => {
  const next = { ...snapshot(a, second), registrationId: "f".repeat(64) };
  invoke
    .mockResolvedValueOnce(snapshot(a))
    .mockResolvedValueOnce(snapshot(b))
    .mockResolvedValueOnce(next);
  const ui = render(<ProjectWorkspace projects={projects} projectId={a.id} />);
  await ready();
  click("编辑资料");
  fill("执行上下文", "旧成员的上下文");
  ui.rerender(<ProjectWorkspace projects={projects} projectId={b.id} />);
  await ready();
  ui.rerender(<ProjectWorkspace projects={projects} projectId={a.id} />);
  await ready();
  expect(screen.queryByDisplayValue("旧成员的上下文")).toBeNull();
  click("编辑资料");
  expect(
    (screen.getByLabelText("执行上下文") as HTMLTextAreaElement).value,
  ).toBe("");
  expect(calls("save_project_context")).toHaveLength(0);
});

it("隐藏时忽略待返回的工作跳转，重新进入核对当前项目", async () => {
  const pending = deferred();
  const go = vi.fn();
  invoke
    .mockResolvedValueOnce(snapshot(a))
    .mockReturnValueOnce(pending.promise)
    .mockResolvedValueOnce(snapshot(a));
  const ui = render(
    <ProjectWorkspace
      projects={projects}
      projectId={a.id}
      visible={false}
      onOpenWork={go}
    />,
  );
  expect(invoke).not.toHaveBeenCalled();
  ui.rerender(
    <ProjectWorkspace projects={projects} projectId={a.id} onOpenWork={go} />,
  );
  await ready();
  click("查看项目工作");
  ui.rerender(
    <ProjectWorkspace
      projects={projects}
      projectId={a.id}
      visible={false}
      onOpenWork={go}
    />,
  );
  await act(async () => pending.resolve(snapshot(a)));
  expect(go).not.toHaveBeenCalled();
  ui.rerender(
    <ProjectWorkspace projects={projects} projectId={a.id} onOpenWork={go} />,
  );
  await ready();
  expect(calls("get_project_context")).toHaveLength(3);
});

it("移除须明确确认并读回列表，回执不明时只核对一次原记录", async () => {
  const refresh = vi.fn();
  invoke
    .mockResolvedValueOnce(snapshot(a))
    .mockResolvedValueOnce(snapshot(a))
    .mockRejectedValueOnce("回执丢失")
    .mockResolvedValueOnce([b]);
  render(<ProjectWorkspace projects={projects} onRefreshProjects={refresh} />);
  click(a.name);
  await ready();
  click("移除项目记录");
  click("取消移除");
  expect(calls("remove_project_registration")).toHaveLength(0);
  click("移除项目记录");
  click("确认移除");
  await screen.findByRole("alert");
  expect(calls("remove_project_registration")).toEqual([
    [
      "remove_project_registration",
      {
        projectId: a.id,
        expectedRegistrationId: snapshot(a).registrationId,
        expectedVersion: first,
        confirmed: true,
      },
    ],
  ]);
  click("核对项目列表");
  await screen.findByRole("heading", { name: "全部项目" });
  expect(screen.queryByRole("button", { name: a.name })).toBeNull();
  expect(btn(b.name)).toBeTruthy();
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(calls("remove_project_registration")).toHaveLength(1);
  expect(calls("remove_project")).toHaveLength(0);
});

it("正常移除经登记和资料版本校验，后续刷新能显示重新登记的同名目录", async () => {
  invoke
    .mockResolvedValueOnce(snapshot(a))
    .mockResolvedValueOnce(snapshot(a))
    .mockResolvedValueOnce(a)
    .mockResolvedValueOnce([b]);
  const ui = render(<ProjectWorkspace projects={projects} />);
  click(a.name);
  await ready();
  click("移除项目记录");
  click("确认移除");
  await screen.findByRole("heading", { name: "全部项目" });
  expect(screen.queryByRole("button", { name: a.name })).toBeNull();
  expect(invoke.mock.calls.map(([command]) => command)).toEqual([
    "get_project_context",
    "get_project_context",
    "remove_project_registration",
    "list_projects",
  ]);
  ui.rerender(<ProjectWorkspace projects={[a, b]} />);
  expect(btn(a.name)).toBeTruthy();
});

it("最后核对后登记已替换，原子移除冲突仍保留新的登记", async () => {
  invoke
    .mockResolvedValueOnce(snapshot(a))
    .mockResolvedValueOnce(snapshot(a))
    .mockRejectedValueOnce("项目资料版本已变化")
    .mockResolvedValueOnce(projects)
    .mockResolvedValueOnce({
      ...snapshot(a, second, { description: "新登记" }),
      registrationId: "f".repeat(64),
    });
  render(<ProjectWorkspace projects={projects} projectId={a.id} />);
  await ready();
  click("移除项目记录");
  click("确认移除");
  await screen.findByRole("alert");
  click("核对项目列表");
  await screen.findByText(/项目仍在列表中/);
  click("重新读取");
  expect(await screen.findByText("新登记")).toBeTruthy();
  expect(calls("remove_project_registration")).toHaveLength(1);
  expect(calls("remove_project")).toHaveLength(0);
});

it("重新核对期间项目改版或禁用移除时不会发送移除命令", async () => {
  invoke
    .mockResolvedValueOnce(snapshot(a))
    .mockResolvedValueOnce(snapshot(a, second, { description: "新资料" }));
  const ui = render(
    <ProjectWorkspace
      projects={projects}
      projectId={a.id}
      canRemoveProject={() => false}
    />,
  );
  await ready();
  expect(btn("移除项目记录").disabled).toBe(true);
  ui.rerender(
    <ProjectWorkspace
      projects={projects}
      projectId={a.id}
      canRemoveProject={() => true}
    />,
  );
  click("移除项目记录");
  click("确认移除");
  expect((await screen.findByRole("alert")).textContent).toContain("已变化");
  expect(calls("remove_project_registration")).toHaveLength(0);
});

it("原生回执项目身份不符时不显示数据、不交给工作页", async () => {
  invoke.mockResolvedValueOnce(
    snapshot(b, second, { description: "乙的私有资料" }),
  );
  const go = vi.fn();
  render(
    <ProjectWorkspace projects={projects} projectId={a.id} onOpenWork={go} />,
  );
  expect((await screen.findByRole("alert")).textContent).toContain("该项目");
  expect(screen.queryByText("乙的私有资料")).toBeNull();
  expect(btn("查看项目工作").disabled).toBe(true);
  expect(go).not.toHaveBeenCalled();
});
