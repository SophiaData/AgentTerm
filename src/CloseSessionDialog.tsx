import type { ActiveSession } from "./terminal/useLauncher";

type CloseSessionDialogProps = {
  session: ActiveSession;
  launcherBusy: boolean;
  onContinue: () => void;
  onConfirm: () => void;
};

/** Confirmation shown before ending a running session. */
export default function CloseSessionDialog({
  session,
  launcherBusy,
  onContinue,
  onConfirm,
}: CloseSessionDialogProps) {
  return (
    <div
      className="workspace-close-confirmation"
      role="alertdialog"
      aria-modal="true"
      aria-label="确认结束运行中的会话"
    >
      <span>
        “{session.label}”仍在
        {session.statusUnknown ? "后台运行，当前连接状态未知" : "运行"}
        。结束会停止这个 CLI，尚未提交的输入可能丢失。
      </span>
      <button
        type="button"
        className="ghost-button"
        autoFocus
        disabled={launcherBusy}
        onClick={onContinue}
      >
        继续使用
      </button>
      <button
        type="button"
        className="danger-button"
        disabled={launcherBusy}
        onClick={onConfirm}
      >
        确认结束
      </button>
    </div>
  );
}
