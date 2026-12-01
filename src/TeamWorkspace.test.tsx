// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import TeamWorkspace from "./TeamWorkspace";

afterEach(cleanup);

const tools = [
  {
    id: "claude",
    name: "Claude Code",
    state: { kind: "installed" as const, path: "claude.exe", version: "2.1" },
  },
  { id: "codex", name: "Codex", state: { kind: "missing" as const } },
];

it("shows real local tool and session states in the team workspace", () => {
  render(
    <TeamWorkspace
      tools={tools}
      projects={[{ id: "p1", name: "AgentTerm", path: "E:\\AgentTerm" }]}
      sessions={[
        {
          info: {
            id: "s1",
            toolId: "claude",
            toolName: "Claude Code",
            projectPath: "E:\\AgentTerm",
          },
          label: "Claude Code · AgentTerm",
          titleSource: "default",
          running: true,
          statusUnknown: false,
          exitReason: null,
          closeError: null,
        },
      ]}
      loading={false}
      error={null}
    />,
  );
  expect(screen.getByRole("heading", { name: "团队" })).toBeTruthy();
  expect(
    screen.getByRole("row", { name: /Claude Code/ }).textContent,
  ).toContain("运行中");
  expect(screen.getByRole("row", { name: /Codex/ }).textContent).toContain(
    "未安装",
  );
  expect(screen.getByText(/本机单用户工作区/)).toBeTruthy();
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
  expect(screen.getByRole("alert").textContent).toContain("工具状态读取失败");
  expect(screen.getByText("当前为本机单用户工作区")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /邀请|新建/ })).toBeNull();
});
