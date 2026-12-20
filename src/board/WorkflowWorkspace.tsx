import { memo } from "react";
import {
  useWorkflowWorkspace,
  type WorkflowWorkspaceProps,
} from "./useWorkflowWorkspace";
import WorkflowWorkspaceView from "./WorkflowWorkspaceView";

function WorkflowWorkspace(props: WorkflowWorkspaceProps) {
  const model = useWorkflowWorkspace(props);
  return <WorkflowWorkspaceView model={model} />;
}

export default memo(WorkflowWorkspace);
