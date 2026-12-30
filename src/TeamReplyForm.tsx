import { memo } from "react";
import {
  teamRoleLabel,
  TEAM_MAX_REPLY_ROUNDS,
  TEAM_REPLY_MAX_BYTES,
} from "./workbenchState";
import { useTeamReply } from "./useTeamReply";

function TeamReplyFormView({
  identity,
  busy,
  latestIsBlockedTeam,
  canReplyTeam,
  replyBlocker,
  latestAttemptStepId,
  replyRounds,
  cliLabel,
  onReplyTeam,
}: {
  identity: string;
  busy: boolean;
  latestIsBlockedTeam: boolean;
  canReplyTeam: boolean;
  replyBlocker: string | null;
  latestAttemptStepId: string;
  replyRounds: number;
  cliLabel: string;
  onReplyTeam?:
    | ((reply: string) => void | boolean | Promise<boolean | undefined>)
    | undefined;
}) {
  const { replyText, replyErrorText, replyBusy, changeReply, submitTeamReply } =
    useTeamReply(identity, busy, canReplyTeam, onReplyTeam);
  if (!latestIsBlockedTeam) return null;
  return canReplyTeam ? (
    <form
      className="task-form"
      aria-label="回复所问步骤"
      onSubmit={(event) => void submitTeamReply(event)}
      style={{ marginTop: 16 }}
    >
      <div>
        <h3>回复当前步骤</h3>
        <p className="tool-detail">
          回答 {teamRoleLabel(latestAttemptStepId)}{" "}
          的问题。只会重试当前所问步骤，并带入前序回报和历次问答。
        </p>
        {latestAttemptStepId === "team-reviewer" ? (
          <p className="tool-detail">
            如果最终审查因排障材料不足而阻塞，请先在“交付文件 →
            生成排障报告”按阻塞原因续查原作业、核对原回执或补证，生成包含当前相关证据且待核实为空的新报告，再提交回复重试。
          </p>
        ) : null}
      </div>
      <label>
        你的回复
        <textarea
          name="team-reply"
          value={replyText}
          onChange={(event) => changeReply(event.target.value)}
          rows={3}
          disabled={busy || replyBusy}
          placeholder="只填写当前步骤需要的补充信息"
          aria-describedby="team-reply-hint"
        />
      </label>
      <small id="team-reply-hint">
        仅依据给定材料回答；继续运行会消耗 {cliLabel}{" "}
        会话费用；回报不代表审批通过或任务完成。回答后只重试当前所问步骤。最多
        {TEAM_REPLY_MAX_BYTES} 字节（UTF-8）。
      </small>
      {replyErrorText ? (
        <p className="form-error" role="alert">
          {replyErrorText}
        </p>
      ) : null}
      <div className="form-submit">
        <button
          type="submit"
          className="primary-button"
          disabled={busy || replyBusy || !replyText.trim()}
        >
          {busy || replyBusy ? "正在提交回复…" : "提交回复并重试当前步骤"}
        </button>
        <span>
          全任务所有步骤共享最多 {TEAM_MAX_REPLY_ROUNDS} 次回复，已使用{" "}
          {replyRounds} 次。
        </span>
      </div>
    </form>
  ) : (
    <div className="task-notice notice-attention" role="note">
      <p>{replyBlocker}</p>
    </div>
  );
}

export const TeamReplyForm = memo(TeamReplyFormView);
