import { describeUpdateActivity } from "./updates/updateHelpers";
import type { PreparedUpdateStatus, UpdateStatus } from "./updates/types";
import type { UpdateNotice } from "./useAppUpdatesAndRestore";

type WorkspaceNoticesProps = {
  updateNotice: UpdateNotice | null;
  taskNotice: string | null;
  preparedUpdate: PreparedUpdateStatus | null;
  onDismissUpdate: () => void;
  onDismissTaskNotice: () => void;
  onDownloadUpdateOnly: (status: UpdateStatus) => void;
  onInstallUpdate: (status: UpdateStatus, allowStopActive: boolean) => void;
};

/** Floating update prompts and the transient task notice. */
export default function WorkspaceNotices({
  updateNotice,
  taskNotice,
  preparedUpdate,
  onDismissUpdate,
  onDismissTaskNotice,
  onDownloadUpdateOnly,
  onInstallUpdate,
}: WorkspaceNoticesProps) {
  return (
    <div className="workspace-notices">
      {updateNotice ? (
        <section
          className={`workspace-update-card${
            updateNotice.kind === "status" && updateNotice.isError
              ? " is-error"
              : ""
          }`}
          role={
            updateNotice.kind === "status" && updateNotice.isError
              ? "alert"
              : "status"
          }
          aria-label="版本更新"
        >
          {updateNotice.kind === "status" ? (
            <div className="workspace-update-status-row">
              <div className="workspace-update-copy">
                <strong>
                  {updateNotice.isError ? "检查更新失败" : "版本状态"}
                </strong>
                <p>{updateNotice.text}</p>
              </div>
              <button
                type="button"
                className="ghost-button"
                onClick={() => onDismissUpdate()}
              >
                关闭
              </button>
            </div>
          ) : updateNotice.kind === "downloading" ? (
            <div className="workspace-update-status-row">
              <div className="workspace-update-copy">
                <strong>正在准备更新</strong>
                <p>正在下载并校验 {updateNotice.version}…</p>
              </div>
            </div>
          ) : (
            <div className="workspace-update-available">
              <div className="workspace-update-head">
                <strong>
                  {updateNotice.blockedAfterDownload
                    ? `更新包 ${updateNotice.status.latestVersion ?? ""} 已就绪，当前仍有任务运行`
                    : `发现新版本 ${updateNotice.status.latestVersion}`}
                </strong>
                <span className="workspace-update-channel">
                  {updateNotice.status.channel === "stable"
                    ? "正式版"
                    : "测试版"}
                </span>
              </div>
              {updateNotice.status.currentVersion ? (
                <p className="workspace-update-versions">
                  当前 {updateNotice.status.currentVersion} →{" "}
                  {updateNotice.status.latestVersion}
                </p>
              ) : null}
              {updateNotice.status.notes ? (
                <pre className="workspace-update-notes">
                  {updateNotice.status.notes}
                </pre>
              ) : null}
              {updateNotice.activity.hasActiveWork ? (
                <div className="workspace-update-warning">
                  <p>
                    更新需要退出 AgentTerm
                    并终止运行中的进程；若现在更新，系统会在退出前保存会话，并在更新重启后提示恢复：
                  </p>
                  <ul>
                    {describeUpdateActivity(updateNotice.activity).map(
                      (line) => (
                        <li key={line}>{line}</li>
                      ),
                    )}
                  </ul>
                </div>
              ) : null}
              <div className="workspace-update-actions">
                <button
                  type="button"
                  className="ghost-button"
                  onClick={() => onDismissUpdate()}
                >
                  {updateNotice.blockedAfterDownload ? "稍后安装" : "暂不更新"}
                </button>
                {updateNotice.activity.hasActiveWork &&
                preparedUpdate?.downloadUrl !==
                  updateNotice.status.downloadUrl ? (
                  <button
                    type="button"
                    className="ghost-button"
                    onClick={() =>
                      void onDownloadUpdateOnly(updateNotice.status)
                    }
                  >
                    仅下载安装包（稍后安装）
                  </button>
                ) : null}
                {updateNotice.activity.hasActiveWork ? (
                  <button
                    type="button"
                    className="danger-button"
                    onClick={() =>
                      void onInstallUpdate(updateNotice.status, true)
                    }
                  >
                    保存会话并立即更新
                  </button>
                ) : (
                  <button
                    type="button"
                    className="primary-button"
                    onClick={() =>
                      void onInstallUpdate(updateNotice.status, false)
                    }
                  >
                    {preparedUpdate?.downloadUrl ===
                    updateNotice.status.downloadUrl
                      ? "立即重启并安装"
                      : "立即更新"}
                  </button>
                )}
              </div>
            </div>
          )}
        </section>
      ) : null}
      {taskNotice ? (
        <div className="workspace-task-notice" role="status">
          {taskNotice}
          <button type="button" onClick={() => onDismissTaskNotice()}>
            关闭
          </button>
        </div>
      ) : null}
    </div>
  );
}
