// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { AppSpace } from "./shell/AppShell";
import type { WorktreeReviewTarget } from "./worktree/types";
import { useWorkspacePanels } from "./useWorkspacePanels";

const reviewTarget: WorktreeReviewTarget = {
  requestId: 1,
  projectId: "project-1",
  worktreeId: "worktree-1",
  path: "E:\\AgentTerm-worktree",
  branch: "feat/demo",
};

function setup(activeSpace: AppSpace = "threads", hasFileProject = true) {
  return renderHook(
    ({
      activeSpace,
      hasFileProject,
    }: {
      activeSpace: AppSpace;
      hasFileProject: boolean;
    }) => useWorkspacePanels({ activeSpace, hasFileProject }),
    { initialProps: { activeSpace, hasFileProject } },
  );
}

describe("useWorkspacePanels", () => {
  it("toggles the wide sidebar collapse and uses a drawer on narrow layouts", () => {
    const { result } = setup("threads", true);
    expect(result.current.sidebarCollapsed).toBe(false);
    expect(result.current.sidebarOpen).toBe(false);
    act(() => result.current.toggleSidebar());
    expect(result.current.sidebarCollapsed).toBe(true);
    expect(result.current.sidebarOpen).toBe(false);
    act(() => result.current.setNarrowLayout(true));
    act(() => result.current.toggleSidebar());
    expect(result.current.sidebarOpen).toBe(true);
    expect(result.current.sidebarCollapsed).toBe(true);
    act(() => result.current.toggleSidebar());
    expect(result.current.sidebarOpen).toBe(false);
  });

  it("toggles bot comms on workflow, closes the inspector first, then closes all panels", () => {
    const { result } = setup("workflow", true);
    act(() => result.current.toggleRightDrawer());
    expect(result.current.botCommsOpen).toBe(true);
    act(() => result.current.toggleRightDrawer());
    expect(result.current.botCommsOpen).toBe(false);

    act(() => {
      result.current.setRuntimeInspectorOpen(true);
      result.current.setFilesOpen(true);
    });
    expect(result.current.hasSidePanel).toBe(true);
    act(() => result.current.toggleRightDrawer());
    expect(result.current.runtimeInspectorOpen).toBe(false);
    expect(result.current.filesOpen).toBe(true);
    expect(result.current.botCommsOpen).toBe(false);

    act(() => result.current.toggleRightDrawer());
    expect(result.current.filesOpen).toBe(false);
    expect(result.current.worktreeOpen).toBe(false);
    expect(result.current.remoteOpen).toBe(false);
    expect(result.current.runtimeInspectorOpen).toBe(false);
    expect(result.current.botCommsOpen).toBe(false);
  });

  it("opens the worktree slot only with a file project and clears stale board state", () => {
    const { result, rerender } = setup("threads", false);
    act(() => result.current.toggleRightDrawer());
    expect(result.current.worktreeOpen).toBe(false);

    rerender({ activeSpace: "threads", hasFileProject: true });
    act(() => {
      result.current.setWorktreeTarget(reviewTarget);
      result.current.setWorktreeReturnsToBoard(true);
    });
    act(() => result.current.toggleRightDrawer());
    expect(result.current.worktreeOpen).toBe(true);
    expect(result.current.filesOpen).toBe(false);
    expect(result.current.remoteOpen).toBe(false);
    expect(result.current.worktreeTarget).toBeNull();
    expect(result.current.worktreeReturnsToBoard).toBe(false);
    expect(result.current.hasSidePanel).toBe(true);
  });

  it("opens the remote drawer and clears only the other right-hand panels", () => {
    const { result } = setup("threads", true);
    act(() => {
      result.current.setFilesOpen(true);
      result.current.setWorktreeOpen(true);
      result.current.setWorktreeTarget(reviewTarget);
      result.current.setWorktreeReturnsToBoard(true);
      result.current.setBotCommsOpen(true);
    });
    act(() => result.current.openRemoteDrawer());
    expect(result.current.remoteOpen).toBe(true);
    expect(result.current.filesOpen).toBe(false);
    expect(result.current.worktreeOpen).toBe(false);
    expect(result.current.worktreeTarget).toBeNull();
    expect(result.current.worktreeReturnsToBoard).toBe(false);
    expect(result.current.botCommsOpen).toBe(true);
  });

  it("counts open files as a side panel only when a file project exists", () => {
    const { result, rerender } = setup("threads", false);
    act(() => result.current.setFilesOpen(true));
    expect(result.current.hasSidePanel).toBe(false);
    rerender({ activeSpace: "threads", hasFileProject: true });
    expect(result.current.hasSidePanel).toBe(true);
    act(() => result.current.closeAllRightPanels());
    expect(result.current.hasSidePanel).toBe(false);
    expect(result.current.filesOpen).toBe(false);
  });
});
