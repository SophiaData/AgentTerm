import { useCallback, useRef, useState } from "react";
import type { AppSpace } from "./shell/AppShell";

export type WorkflowFocus = { runId: string; seq: number };

/**
 * Primary-space selection plus the deep-link state that moves between spaces:
 * the Auto rule list can focus a workflow run, and the orchestrator can focus
 * a Board task. Callbacks are stable so memoized space panes are not
 * re-rendered by unrelated DesktopApp state (session output, dialogs, etc.).
 */
export function useWorkspaceNavigation() {
  const [activeSpace, setActiveSpace] = useState<AppSpace>("threads");
  const [workflowFocus, setWorkflowFocus] = useState<WorkflowFocus | null>(
    null,
  );
  const [boardTaskId, setBoardTaskId] = useState<string | null>(null);
  const workflowFocusSeq = useRef(0);

  const openWorkflowRun = useCallback((runId: string) => {
    workflowFocusSeq.current += 1;
    setWorkflowFocus({ runId, seq: workflowFocusSeq.current });
    setActiveSpace("workflow");
  }, []);

  const openBoardTask = useCallback((taskId: string) => {
    setBoardTaskId(taskId);
    setActiveSpace("board");
  }, []);

  const openWorkflowSpace = useCallback(() => {
    setActiveSpace("workflow");
  }, []);

  return {
    activeSpace,
    setActiveSpace,
    workflowFocus,
    boardTaskId,
    setBoardTaskId,
    openWorkflowRun,
    openBoardTask,
    openWorkflowSpace,
  };
}
