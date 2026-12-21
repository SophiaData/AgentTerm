import { useCallback, useState } from "react";
import type { AppSpace } from "./shell/AppShell";
import type { WorktreeReviewTarget } from "./worktree/types";

type WorkspacePanelsOptions = {
  activeSpace: AppSpace;
  hasFileProject: boolean;
};

/** Sidebar collapse plus the mutually exclusive right-hand panels. */
export function useWorkspacePanels({
  activeSpace,
  hasFileProject,
}: WorkspacePanelsOptions) {
  const [runtimeInspectorOpen, setRuntimeInspectorOpen] = useState(false);
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [filesOpen, setFilesOpen] = useState(false);
  const [worktreeOpen, setWorktreeOpen] = useState(false);
  const [botCommsOpen, setBotCommsOpen] = useState(false);
  const [worktreeTarget, setWorktreeTarget] =
    useState<WorktreeReviewTarget | null>(null);
  const [worktreeReturnsToBoard, setWorktreeReturnsToBoard] = useState(false);
  const [remoteOpen, setRemoteOpen] = useState(false);
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const [narrowLayout, setNarrowLayout] = useState(false);

  const hasSidePanel =
    worktreeOpen || remoteOpen || (filesOpen && hasFileProject);

  const toggleSidebar = useCallback(() => {
    if (narrowLayout) {
      setSidebarOpen((open) => !open);
      return;
    }
    setSidebarCollapsed((collapsed) => !collapsed);
  }, [narrowLayout]);

  const closeAllRightPanels = useCallback(() => {
    setFilesOpen(false);
    setWorktreeOpen(false);
    setWorktreeTarget(null);
    setWorktreeReturnsToBoard(false);
    setRemoteOpen(false);
    setBotCommsOpen(false);
    setRuntimeInspectorOpen(false);
  }, []);

  const toggleRightDrawer = useCallback(() => {
    if (runtimeInspectorOpen) {
      setRuntimeInspectorOpen(false);
      return;
    }
    if (hasSidePanel) {
      closeAllRightPanels();
      return;
    }
    if (activeSpace === "workflow") {
      setBotCommsOpen((open) => !open);
      return;
    }
    if (!hasFileProject) return;
    setWorktreeTarget(null);
    setWorktreeReturnsToBoard(false);
    setWorktreeOpen(true);
    setFilesOpen(false);
    setRemoteOpen(false);
  }, [
    activeSpace,
    closeAllRightPanels,
    hasFileProject,
    hasSidePanel,
    runtimeInspectorOpen,
  ]);

  function openRemoteDrawer() {
    setRemoteOpen(true);
    setFilesOpen(false);
    setWorktreeOpen(false);
    setWorktreeTarget(null);
    setWorktreeReturnsToBoard(false);
  }

  return {
    runtimeInspectorOpen,
    setRuntimeInspectorOpen,
    sidebarCollapsed,
    setSidebarCollapsed,
    filesOpen,
    setFilesOpen,
    worktreeOpen,
    setWorktreeOpen,
    botCommsOpen,
    setBotCommsOpen,
    worktreeTarget,
    setWorktreeTarget,
    worktreeReturnsToBoard,
    setWorktreeReturnsToBoard,
    remoteOpen,
    setRemoteOpen,
    sidebarOpen,
    setSidebarOpen,
    narrowLayout,
    setNarrowLayout,
    hasSidePanel,
    toggleSidebar,
    closeAllRightPanels,
    toggleRightDrawer,
    openRemoteDrawer,
  };
}
