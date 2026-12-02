// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import TeamWorkspace from "./TeamWorkspace";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async () => ({ revision: 0, squads: [] })),
}));
afterEach(cleanup);

const tools = [
  {
    id: "claude",
    name: "Claude Code",
    state: { kind: "installed" as const, path: "claude.exe", version: "2.1" },
  },
  { id: "codex", name: "Codex", state: { kind: "missing" as const } },
];

const projects = [{ id: "p1", name: "AgentTerm", path: "E:\\AgentTerm" }];

const runningSession = {
  info: {
    id: "s1",
    toolId: "claude",
    toolName: "Claude Code",
    projectPath: "E:\\AgentTerm",
  },
  label: "Claude Code · AgentTerm",
  titleSource: "default" as const,
  running: true,
  statusUnknown: false,
  exitReason: null,
  closeError: null,
};

it("shows real local tool and session states in the team workspace", () => {
  render(
    <TeamWorkspace
      tools={tools}
      projects={projects}
      sessions={[runningSession]}
      loading={false}
      error={null}
    />,
  );
  expect(screen.getByRole("heading", { name: "团队" })).toBeTruthy();
  const claudeItem = screen.getByRole("button", {
    name: /Claude Code/,
  }).textContent;
  expect(claudeItem).toContain("运行中");
  const codexItem = screen.getByRole("button", { name: /Codex/ }).textContent;
  expect(codexItem).toContain("未安装");
  expect(screen.queryByText("运行次数")).toBeNull();
});

it("does not claim a cloud team when local data is unavailable", () => {
  render(
    <TeamWorkspace
      tools={[]}
      projects={[]}
      sessions={[]}
      loading={false}
      error={"无法读取工具状态"}
    />,
  );
  expect(screen.getByRole("alert").textContent).toContain("无法读取工具状态");
  expect(screen.queryByRole("button", { name: /邀请|新建/ })).toBeNull();
});

it("reads the squad list independently of local projects and sessions", async () => {
  render(
    <TeamWorkspace
      tools={tools}
      projects={projects}
      sessions={[runningSession]}
      loading={false}
      error={null}
    />,
  );
  const viewGroup = screen.getByRole("group", { name: "工作区视图" });

  // Default: agents view lists tools.
  expect(screen.getByRole("list", { name: "智能体列表" })).toBeTruthy();

  fireEvent.click(within(viewGroup).getByRole("button", { name: "运行时" }));
  expect(screen.getByRole("list", { name: "本机会话列表" })).toBeTruthy();
  expect(
    screen.getByRole("button", { name: /Claude Code · AgentTerm/ }),
  ).toBeTruthy();

  fireEvent.click(within(viewGroup).getByRole("button", { name: "小队" }));
  expect(await screen.findByText("暂无小队")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /AgentTerm/ })).toBeNull();
});

it("filters the agent list by search query", () => {
  render(
    <TeamWorkspace
      tools={tools}
      projects={projects}
      sessions={[runningSession]}
      loading={false}
      error={null}
    />,
  );
  const search = screen.getByRole("searchbox");
  fireEvent.change(search, { target: { value: "codex" } });
  expect(screen.queryByRole("button", { name: /Claude Code/ })).toBeNull();
  expect(screen.getByRole("button", { name: /Codex/ })).toBeTruthy();

  fireEvent.change(search, { target: { value: "zzz" } });
  expect(screen.getByText(/没有匹配的智能体/)).toBeTruthy();
});

it("can configure a squad from detected tools when the project catalog fails", async () => {
  render(
    <TeamWorkspace
      tools={tools}
      projects={[]}
      sessions={[]}
      loading={false}
      error="项目列表不可用"
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "小队" }));
  await screen.findByText("暂无小队");
  fireEvent.click(screen.getByRole("button", { name: "新建小队" }));
  expect(
    screen.getByRole<HTMLInputElement>("checkbox", { name: "Claude Code" })
      .disabled,
  ).toBe(false);
  expect(screen.queryByText(/工具目录读取失败/)).toBeNull();
});

it("shows per-agent detail when a row is selected, distinguishing idle vs running", () => {
  render(
    <TeamWorkspace
      tools={tools}
      projects={projects}
      sessions={[runningSession]}
      loading={false}
      error={null}
    />,
  );
  // Codex is installed=false, must never surface as running/available.
  fireEvent.click(screen.getByRole("button", { name: /Codex/ }));
  const detail = screen.getByRole("complementary", { name: "详情" });
  expect(detail.textContent).toContain("Codex");
  expect(detail.textContent).toContain("未安装");
  expect(detail.textContent).not.toContain("运行中");

  // The launcher supplies current sessions, including terminals that have exited.
  fireEvent.click(screen.getByRole("button", { name: /Claude Code/ }));
  expect(
    screen.getByRole("complementary", { name: "详情" }).textContent,
  ).toContain("运行中");
  expect(screen.getByText("当前会话数").nextElementSibling?.textContent).toBe(
    "1",
  );
  expect(screen.queryByText("运行次数")).toBeNull();
});

it("counts ended and unknown sessions separately from running sessions", () => {
  const ended = {
    ...runningSession,
    running: false,
    info: { ...runningSession.info, id: "ended" },
    label: "已关闭的终端",
    exitReason: "退出码 0",
  };
  const unknown = {
    ...ended,
    info: { ...ended.info, id: "unknown" },
    label: "未知终端",
    statusUnknown: true,
  };
  render(
    <TeamWorkspace
      tools={tools}
      projects={projects}
      sessions={[runningSession, ended, unknown]}
      loading={false}
      error={null}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "运行时" }));
  const summary = within(screen.getByRole("group", { name: "会话状态统计" }));
  for (const text of ["运行中 1", "已结束 1", "状态未知 1"])
    expect(summary.getByText(text)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /已关闭的终端/ }));
  expect(
    screen.getByRole("complementary", { name: "详情" }).textContent,
  ).toContain("退出码 0");
  expect(screen.queryByText(/排队/)).toBeNull();
});

it("reports unknown-status sessions as 状态未知 rather than running", () => {
  const unknownSession = {
    ...runningSession,
    info: { ...runningSession.info, id: "s2" },
    running: false,
    statusUnknown: true,
  };
  render(
    <TeamWorkspace
      tools={tools}
      projects={projects}
      sessions={[unknownSession]}
      loading={false}
      error={null}
    />,
  );
  const claudeItem = screen.getByRole("button", {
    name: /Claude Code/,
  }).textContent;
  expect(claudeItem).toContain("状态未知");
  expect(claudeItem).not.toContain("运行中");
});
