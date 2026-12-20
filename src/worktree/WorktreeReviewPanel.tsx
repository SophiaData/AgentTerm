import {
  useWorktreeReviewPanel,
  type WorktreeReviewPanelProps,
} from "./useWorktreeReviewPanel";
import WorktreeReviewPanelView from "./WorktreeReviewPanelView";

export default function WorktreeReviewPanel(props: WorktreeReviewPanelProps) {
  const model = useWorktreeReviewPanel(props);
  return <WorktreeReviewPanelView model={model} />;
}
