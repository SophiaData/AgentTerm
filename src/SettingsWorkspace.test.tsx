// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import SettingsWorkspace from "./SettingsWorkspace";
import { THEMES } from "./theme";

afterEach(cleanup);

const props = () => ({
  themeId: "dark" as const,
  themes: THEMES,
  onThemeChange: vi.fn(),
  projects: [{ id: "p1", name: "AgentTerm", path: "E:\\AgentTerm" }],
  projectLoading: false,
  projectError: null,
  onAddProject: vi.fn(),
  tools: [
    {
      id: "claude",
      name: "Claude Code",
      state: { kind: "installed" as const, path: "claude.exe", version: "2.1" },
    },
  ],
  toolsLoading: false,
  toolsError: null,
  onRefreshTools: vi.fn(),
  onOpenSchedule: vi.fn(),
  onOpenDelivery: vi.fn(),
  onOpenTeam: vi.fn(),
  onCheckUpdate: vi.fn(),
  checkingUpdate: false,
  updateMessage: null,
});

it("switches settings groups and operates existing local capabilities", () => {
  const current = props();
  render(<SettingsWorkspace {...current} />);
  expect(screen.getByRole("heading", { name: /外观/ })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "项目" }));
  expect(screen.getByRole("heading", { name: /项目目录/ })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "工具状态" }));
  fireEvent.click(screen.getByRole("button", { name: "重新检测" }));
  expect(current.onRefreshTools).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "定时任务" }));
  fireEvent.click(screen.getByRole("button", { name: "打开定时任务" }));
  expect(current.onOpenSchedule).toHaveBeenCalledOnce();
});

it("keeps unavailable external features out of the settings surface", () => {
  render(<SettingsWorkspace {...props()} tools={[]} projects={[]} />);
  expect(
    screen.queryByRole("button", { name: /邀请|连接应用|新建智能体/ }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "接单与交付" }));
  fireEvent.click(screen.getByRole("button", { name: "打开任务与接单" }));
});

it("shows a connections capability page with real local state and explicit unavailable items", () => {
  const current = props();
  render(<SettingsWorkspace {...current} />);
  fireEvent.click(screen.getByRole("button", { name: "连接与插件" }));

  // Connected local capabilities are surfaced with real counts and callbacks.
  expect(
    screen.getByRole("heading", { name: "连接与插件", level: 2 }),
  ).toBeTruthy();
  expect(screen.getByText("已检测到 1/1 个可用工具")).toBeTruthy();
  expect(screen.getByRole("list", { name: "本机 CLI 工具" })).toBeTruthy();
  expect(screen.getByRole("list", { name: "本机项目" })).toBeTruthy();

  // Unavailable capabilities are explicitly listed, not rendered as actions.
  const unavailable = screen.getByRole("list", { name: "未接入的能力" });
  expect(unavailable).toBeTruthy();
  expect(unavailable.textContent).toContain("未接入");

  // Refresh/update/add actions here reuse the existing real callbacks.
  fireEvent.click(screen.getByRole("button", { name: "重新检测" }));
  expect(current.onRefreshTools).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "检查更新" }));
  expect(current.onCheckUpdate).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "添加项目" }));
  expect(current.onAddProject).toHaveBeenCalledOnce();
});

it("shows empty states on the connections page when nothing is connected", () => {
  render(<SettingsWorkspace {...props()} tools={[]} projects={[]} />);
  fireEvent.click(screen.getByRole("button", { name: "连接与插件" }));
  expect(screen.getByText("还没有检测到本机 CLI 工具。")).toBeTruthy();
  expect(screen.getByText("还没有登记项目。")).toBeTruthy();
});

it("filters settings items and groups by search query", () => {
  render(<SettingsWorkspace {...props()} />);
  const search = screen.getByRole("searchbox", { name: "搜索设置项或分组" });
  fireEvent.change(search, { target: { value: "连接" } });

  // Matching group remains; unrelated items are filtered out.
  expect(screen.getByRole("button", { name: "连接与插件" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "外观" })).toBeNull();

  fireEvent.change(search, { target: { value: "不存在的能力" } });
  expect(screen.getByText(/没有匹配/)).toBeTruthy();
});
