// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type {
  PreparedUpdateStatus,
  UpdateActivity,
  UpdateStatus,
} from "./updates/types";
import type { UpdateNotice } from "./useAppUpdatesAndRestore";
import WorkspaceNotices from "./WorkspaceNotices";

afterEach(cleanup);

const activityIdle: UpdateActivity = {
  liveSessions: [],
  dispatchActive: false,
  scheduledTaskId: null,
  hasActiveWork: false,
};

const activityBusy: UpdateActivity = {
  liveSessions: [
    {
      id: "s-1",
      toolId: "codex",
      toolName: "Codex",
      projectPath: "E:\\Demo",
      title: "修登录",
    },
  ],
  dispatchActive: false,
  scheduledTaskId: null,
  hasActiveWork: true,
};

const updateStatus: UpdateStatus = {
  currentVersion: "0.1.0",
  latestVersion: "0.2.0",
  updateAvailable: true,
  downloadUrl: "https://example.test/setup.exe",
  notes: "修复若干问题",
  channel: "prerelease",
  message: "发现新版本 0.2.0",
};

function makeProps(
  overrides: Partial<Parameters<typeof WorkspaceNotices>[0]> = {},
): Parameters<typeof WorkspaceNotices>[0] {
  return {
    updateNotice: null,
    taskNotice: null,
    preparedUpdate: null,
    onDismissUpdate: vi.fn(),
    onDismissTaskNotice: vi.fn(),
    onDownloadUpdateOnly: vi.fn(),
    onInstallUpdate: vi.fn(),
    ...overrides,
  };
}

describe("WorkspaceNotices", () => {
  it("renders a status notice and dismisses it", () => {
    const onDismissUpdate = vi.fn();
    render(
      <WorkspaceNotices
        {...makeProps({
          updateNotice: { kind: "status", text: "当前已是最新版本" },
          onDismissUpdate,
        })}
      />,
    );
    const card = screen.getByRole("status", { name: "版本更新" });
    expect(card.className).toBe("workspace-update-card");
    expect(card.textContent).toContain("版本状态");
    expect(card.textContent).toContain("当前已是最新版本");
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    expect(onDismissUpdate).toHaveBeenCalledTimes(1);
  });

  it("renders an error notice as an alert", () => {
    render(
      <WorkspaceNotices
        {...makeProps({
          updateNotice: { kind: "status", text: "offline", isError: true },
        })}
      />,
    );
    const card = screen.getByRole("alert", { name: "版本更新" });
    expect(card.className).toContain("is-error");
    expect(card.textContent).toContain("检查更新失败");
    expect(card.textContent).toContain("offline");
    expect(screen.queryByRole("status", { name: "版本更新" })).toBeNull();
  });

  it("renders the downloading state without action buttons", () => {
    render(
      <WorkspaceNotices
        {...makeProps({
          updateNotice: { kind: "downloading", version: "0.2.0" },
        })}
      />,
    );
    expect(screen.getByText("正在准备更新")).toBeTruthy();
    expect(screen.getByText("正在下载并校验 0.2.0…")).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("renders an available update without active work and installs it", () => {
    const onInstallUpdate = vi.fn();
    const onDismissUpdate = vi.fn();
    const onDownloadUpdateOnly = vi.fn();
    const notice: UpdateNotice = {
      kind: "available",
      status: updateStatus,
      activity: activityIdle,
      blockedAfterDownload: false,
    };
    render(
      <WorkspaceNotices
        {...makeProps({
          updateNotice: notice,
          onInstallUpdate,
          onDismissUpdate,
          onDownloadUpdateOnly,
        })}
      />,
    );
    const card = screen.getByRole("status", { name: "版本更新" });
    expect(card.textContent).toContain("发现新版本 0.2.0");
    expect(card.textContent).toContain("测试版");
    expect(card.textContent).toMatch(/当前 0\.1\.0\s*→\s*0\.2\.0/);
    expect(card.textContent).toContain("修复若干问题");
    expect(card.querySelector(".workspace-update-warning")).toBeNull();
    expect(
      screen.queryByRole("button", { name: "仅下载安装包（稍后安装）" }),
    ).toBeNull();
    expect(
      screen.queryByRole("button", { name: "保存会话并立即更新" }),
    ).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "立即更新" }));
    expect(onInstallUpdate).toHaveBeenCalledWith(updateStatus, false);
    fireEvent.click(screen.getByRole("button", { name: "暂不更新" }));
    expect(onDismissUpdate).toHaveBeenCalledTimes(1);
    expect(onDownloadUpdateOnly).not.toHaveBeenCalled();
  });

  it("shows the busy warning and all blocked-install actions", () => {
    const onInstallUpdate = vi.fn();
    const onDismissUpdate = vi.fn();
    const onDownloadUpdateOnly = vi.fn();
    const notice: UpdateNotice = {
      kind: "available",
      status: updateStatus,
      activity: activityBusy,
      blockedAfterDownload: true,
    };
    const prepared: PreparedUpdateStatus = {
      downloadUrl: "https://example.test/other.exe",
      latestVersion: "0.2.0",
      ready: true,
    };
    render(
      <WorkspaceNotices
        {...makeProps({
          updateNotice: notice,
          preparedUpdate: prepared,
          onInstallUpdate,
          onDismissUpdate,
          onDownloadUpdateOnly,
        })}
      />,
    );
    const card = screen.getByRole("status", { name: "版本更新" });
    expect(card.textContent).toContain("更新包 0.2.0 已就绪，当前仍有任务运行");
    expect(card.textContent).toContain("运行中的终端会话（1 个）：修登录");
    expect(card.textContent).toContain("更新需要退出 AgentTerm");
    fireEvent.click(
      screen.getByRole("button", { name: "仅下载安装包（稍后安装）" }),
    );
    expect(onDownloadUpdateOnly).toHaveBeenCalledWith(updateStatus);
    fireEvent.click(screen.getByRole("button", { name: "保存会话并立即更新" }));
    expect(onInstallUpdate).toHaveBeenCalledWith(updateStatus, true);
    fireEvent.click(screen.getByRole("button", { name: "稍后安装" }));
    expect(onDismissUpdate).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("button", { name: "立即更新" })).toBeNull();
    expect(screen.queryByRole("button", { name: "暂不更新" })).toBeNull();
  });

  it("restarts with a matching prepared package without stopping active work", () => {
    const onInstallUpdate = vi.fn();
    const notice: UpdateNotice = {
      kind: "available",
      status: updateStatus,
      activity: activityIdle,
    };
    const prepared: PreparedUpdateStatus = {
      downloadUrl: "https://example.test/setup.exe",
      latestVersion: "0.2.0",
      ready: true,
    };
    render(
      <WorkspaceNotices
        {...makeProps({
          updateNotice: notice,
          preparedUpdate: prepared,
          onInstallUpdate,
        })}
      />,
    );
    expect(screen.queryByRole("button", { name: "立即更新" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "立即重启并安装" }));
    expect(onInstallUpdate).toHaveBeenCalledWith(updateStatus, false);
  });

  it("falls back to the plain install label when the status has no download URL", () => {
    const onInstallUpdate = vi.fn();
    const status: UpdateStatus = { ...updateStatus, downloadUrl: null };
    const notice: UpdateNotice = {
      kind: "available",
      status,
      activity: activityIdle,
    };
    render(
      <WorkspaceNotices
        {...makeProps({
          updateNotice: notice,
          preparedUpdate: null,
          onInstallUpdate,
        })}
      />,
    );
    expect(screen.queryByRole("button", { name: "立即重启并安装" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "立即更新" }));
    expect(onInstallUpdate).toHaveBeenCalledWith(status, false);
  });

  it("keeps download-only hidden for a matching prepared package while work is active", () => {
    const notice: UpdateNotice = {
      kind: "available",
      status: updateStatus,
      activity: activityBusy,
      blockedAfterDownload: true,
    };
    const prepared: PreparedUpdateStatus = {
      downloadUrl: "https://example.test/setup.exe",
      latestVersion: "0.2.0",
      ready: true,
    };
    render(
      <WorkspaceNotices
        {...makeProps({ updateNotice: notice, preparedUpdate: prepared })}
      />,
    );
    expect(
      screen.getByRole("button", { name: "保存会话并立即更新" }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "仅下载安装包（稍后安装）" }),
    ).toBeNull();
  });

  it("renders the stable channel and omits the version row without a current version", () => {
    const notice: UpdateNotice = {
      kind: "available",
      status: {
        ...updateStatus,
        channel: "stable",
        currentVersion: "",
        notes: null,
      },
      activity: activityIdle,
    };
    render(<WorkspaceNotices {...makeProps({ updateNotice: notice })} />);
    const card = screen.getByRole("status", { name: "版本更新" });
    expect(card.textContent).toContain("正式版");
    expect(card.querySelector(".workspace-update-versions")).toBeNull();
    expect(card.querySelector(".workspace-update-notes")).toBeNull();
  });

  it("renders a task notice with its own dismiss handler", () => {
    const onDismissTaskNotice = vi.fn();
    render(
      <WorkspaceNotices
        {...makeProps({
          taskNotice: "已复制路径",
          onDismissTaskNotice,
        })}
      />,
    );
    const notice = screen.getByRole("status");
    expect(notice.className).toBe("workspace-task-notice");
    expect(notice.textContent).toContain("已复制路径");
    expect(document.querySelector(".workspace-update-card")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    expect(onDismissTaskNotice).toHaveBeenCalledTimes(1);
  });

  it("renders both notices at once and keeps their dismiss actions separate", () => {
    const onDismissUpdate = vi.fn();
    const onDismissTaskNotice = vi.fn();
    render(
      <WorkspaceNotices
        {...makeProps({
          updateNotice: { kind: "status", text: "已是最新版本" },
          taskNotice: "已复制路径",
          onDismissUpdate,
          onDismissTaskNotice,
        })}
      />,
    );
    const updateCard = screen.getByRole("status", { name: "版本更新" });
    const taskNotice = document.querySelector(".workspace-task-notice");
    expect(taskNotice).toBeTruthy();
    fireEvent.click(within(updateCard).getByRole("button", { name: "关闭" }));
    fireEvent.click(
      within(taskNotice as HTMLElement).getByRole("button", { name: "关闭" }),
    );
    expect(onDismissUpdate).toHaveBeenCalledTimes(1);
    expect(onDismissTaskNotice).toHaveBeenCalledTimes(1);
  });
});
