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
