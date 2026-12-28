import type { Project } from "../projects/types";
import type { ActiveSession } from "../terminal/useLauncher";
import type { ToolStatus } from "../tools/types";
import type { WorktreeReviewTarget } from "../worktree/types";
import ProjectFiles from "../files/ProjectFiles";
import RemoteApp from "../remote/RemoteApp";
import WorktreeReviewPanel from "../worktree/WorktreeReviewPanel";

type Props = {
  filesOpen: boolean;
  filesProject: Project | null;
  remoteOpen: boolean;
  worktreeOpen: boolean;
  worktreeProject: Project | null;
  worktreeSession: ActiveSession | null;
  worktreeTarget: WorktreeReviewTarget | null;
  tools: ToolStatus[];
  onStartHandoff: (
    tool: ToolStatus,
    mode: "chat" | "terminal",
    worktreeId: string,
    sourceSessionId: string,
  ) => Promise<boolean>;
  onNotice: (message: string) => void;
  onCloseFiles: () => void;
  onCloseRemote: () => void;
  onCloseWorktree: () => void;
  onReferenceFile?: (relativePath: string) => void;
};

export default function RightDrawer({
  filesOpen,
  filesProject,
  remoteOpen,
  worktreeOpen,
  worktreeProject,
  worktreeSession,
  worktreeTarget,
  tools,
  onStartHandoff,
  onNotice,
  onCloseFiles,
  onCloseRemote,
  onCloseWorktree,
  onReferenceFile,
}: Props) {
  if (filesOpen && filesProject) {
    return (
      <ProjectFiles
        key={filesProject.id}
        project={filesProject}
        onClose={onCloseFiles}
        onReferenceFile={onReferenceFile}
      />
    );
  }
  if (worktreeOpen && worktreeProject) {
    return (
      <WorktreeReviewPanel
        key={worktreeTarget?.requestId ?? "manual"}
        project={worktreeProject}
        currentSession={worktreeSession}
        target={worktreeTarget}
        tools={tools}
        onStartHandoff={onStartHandoff}
        onClose={onCloseWorktree}
        onNotice={onNotice}
      />
    );
  }
  if (remoteOpen) {
    return (
      <section className="at-remote-drawer" aria-label="远程 Host 与移动配对">
        <div className="at-drawer-heading">
          <strong>远程 Host / 移动配对</strong>
          <button
            type="button"
            className="at-icon-button"
            aria-label="关闭远程 Host 面板"
            onClick={onCloseRemote}
          >
            ×
          </button>
        </div>
        <RemoteApp embedded />
      </section>
    );
  }
  return null;
}
