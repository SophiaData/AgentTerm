import { displayPath } from "./projects/displayPath";
import type { ToolStatus } from "./tools/types";
import type {
  RecoverableSession,
  UpdateRecoverySnapshot,
} from "./updates/types";

type UpdateRecoveryBannerProps = {
  error: string | null;
  recovery: UpdateRecoverySnapshot | null;
  restoringUpdates: boolean;
  launcherBusy: boolean;
  toolsLoading: boolean;
  tools: ToolStatus[];
  onRetry: () => void;
  onDismiss: () => void;
  onRestoreAll: () => void;
  onRestoreOne: (item: RecoverableSession, resume: boolean) => void;
  onOpenBoard: () => void;
  onOpenAuto: () => void;
};

/** Recovery panel shown after an update when a snapshot or load error exists. */
export default function UpdateRecoveryBanner({
  error,
  recovery,
  restoringUpdates,
  launcherBusy,
  toolsLoading,
  tools,
  onRetry,
  onDismiss,
  onRestoreAll,
  onRestoreOne,
  onOpenBoard,
  onOpenAuto,
}: UpdateRecoveryBannerProps) {
  return (
    <section className="workspace-recovery-banner" aria-label="更新后恢复">
      {error ? (
        <div className="workspace-recovery-error" role="alert">
          <span>{error}</span>
          <button
            type="button"
            className="ghost-button"
            onClick={() => void onRetry()}
          >
            重试
          </button>
        </div>
      ) : null}
      {recovery ? (
        <>
          <div className="workspace-recovery-header">
            <div>
              <strong>
                {recovery.targetVersion
                  ? `应用已更新至 ${recovery.targetVersion}，发现更新前未结束的工作`
                  : "发现上次退出前未结束的工作"}
              </strong>
              <span>可接续已确认的原对话；其余会话可按原项目新开终端</span>
            </div>
            <div className="workspace-recovery-header-actions">
              {recovery.sessions.length > 0 ? (
                <button
                  type="button"
                  className="primary-button"
                  disabled={
                    restoringUpdates ||
                    launcherBusy ||
                    toolsLoading ||
                    !recovery.sessions.some(
                      (item) =>
                        !!item.cliSessionId?.trim() &&
                        tools.some(
                          (tool) =>
                            tool.id === item.toolId &&
                            tool.state.kind === "installed",
                        ),
                    )
                  }
                  onClick={() => void onRestoreAll()}
                >
                  {restoringUpdates ? "正在恢复…" : "恢复可接续会话"}
                </button>
              ) : null}
              <button
                type="button"
                className="ghost-button"
                disabled={restoringUpdates}
                onClick={() => void onDismiss()}
              >
                暂不恢复
              </button>
            </div>
          </div>
          {recovery.sessions.length > 0 ? (
            <ul className="workspace-recovery-list">
              {recovery.sessions.map((item) => {
                const availableTool = tools.find(
                  (tool) =>
                    tool.id === item.toolId && tool.state.kind === "installed",
                );
                const label =
                  item.title?.trim() ||
                  `${item.toolName} · ${displayPath(item.projectPath)}`;
                const hasConversationId = !!item.cliSessionId?.trim();
                return (
                  <li key={item.id} className="workspace-recovery-item">
                    <div className="workspace-recovery-meta">
                      <strong>{label}</strong>
                      <span title={displayPath(item.projectPath)}>
                        {item.toolName} · {displayPath(item.projectPath)}
                      </span>
                      {!hasConversationId ? (
                        <span>无法确认原对话，请选择「新开终端」。</span>
                      ) : null}
                    </div>
                    <div className="workspace-recovery-item-actions">
                      <button
                        type="button"
                        className="ghost-button"
                        disabled={
                          restoringUpdates ||
                          launcherBusy ||
                          toolsLoading ||
                          !availableTool ||
                          !hasConversationId
                        }
                        onClick={() => void onRestoreOne(item, true)}
                      >
                        恢复并继续
                      </button>
                      <button
                        type="button"
                        className="ghost-button"
                        disabled={
                          restoringUpdates ||
                          launcherBusy ||
                          toolsLoading ||
                          !availableTool
                        }
                        onClick={() => void onRestoreOne(item, false)}
                      >
                        新开终端
                      </button>
                    </div>
                  </li>
                );
              })}
            </ul>
          ) : null}
          {recovery.hadActiveDispatch ? (
            <div className="workspace-recovery-task-note">
              <span>
                更新前任务工作台有受控任务正在执行，可前往「任务记录」核实进程并接回。
              </span>
              <button
                type="button"
                className="ghost-button"
                onClick={() => {
                  onOpenBoard();
                }}
              >
                打开任务上下文
              </button>
            </div>
          ) : null}
          {recovery.interruptedScheduledTaskId ? (
            <div className="workspace-recovery-task-note">
              <span>
                更新前定时任务（
                {recovery.interruptedScheduledTaskId}
                ）被中断，可在「定时任务」中查看或立即重新运行。
              </span>
              <button
                type="button"
                className="ghost-button"
                onClick={() => {
                  onOpenAuto();
                }}
              >
                查看 Auto 说明
              </button>
            </div>
          ) : null}
        </>
      ) : null}
    </section>
  );
}
