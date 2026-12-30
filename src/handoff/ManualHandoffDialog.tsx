import { useEffect, useId, useMemo, useState } from "react";
import { isImeComposing } from "../keyboard";
import type { ActiveSession } from "../terminal/useLauncher";
import {
  MAX_MANUAL_HANDOFF_TEXT_BYTES,
  buildManualHandoffText,
  manualHandoffSourceError,
  manualHandoffTargetError,
  manualHandoffTextError,
  sameWorkspace,
} from "./manualHandoff";

type Props = {
  source: ActiveSession;
  sessions: ActiveSession[];
  closingId: string | null;
  onCancel: () => void;
  onConfirm: (targetSessionId: string, text: string) => void;
};

/** Explicit, draft-only handoff between manual sessions in one workspace. */
export default function ManualHandoffDialog({
  source,
  sessions,
  closingId,
  onCancel,
  onConfirm,
}: Props) {
  const [selectedTargetId, setSelectedTargetId] = useState<string | null>(null);
  const [note, setNote] = useState("");
  const titleId = useId();
  const sourceError = manualHandoffSourceError(source, {
    closingSource: closingId === source.info.id,
  });
  const candidates = useMemo(
    () =>
      sessions
        .filter(
          (session) =>
            session.info.id !== source.info.id &&
            sameWorkspace(source, session),
        )
        .map((session) => ({
          session,
          error:
            sourceError ??
            manualHandoffTargetError(source, session, {
              closingSource: closingId === source.info.id,
              closingTarget: closingId === session.info.id,
            }),
        })),
    [closingId, sessions, source, sourceError],
  );
  const selected = candidates.find(
    ({ session }) => session.info.id === selectedTargetId,
  );
  const selectedError = selected?.error ?? null;
  const noteError = note.trim() ? null : "请填写交接说明";
  const preview =
    selected && !selectedError
      ? buildManualHandoffText(source, selected.session, note)
      : "";
  const previewError = preview
    ? (manualHandoffTextError(preview) ?? noteError)
    : null;
  const canConfirm = Boolean(
    !sourceError &&
      selected &&
      !selectedError &&
      !previewError &&
      !noteError &&
      preview,
  );

  useEffect(() => {
    const escape = (event: KeyboardEvent) => {
      if (isImeComposing(event) || event.key !== "Escape") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      onCancel();
    };
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  }, [onCancel]);

  return (
    <div
      className="at-manual-handoff-backdrop"
      onClick={(event) => {
        if (event.target === event.currentTarget) onCancel();
      }}
    >
      <section
        className="at-manual-handoff-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
      >
        <header className="at-manual-handoff-heading">
          <div>
            <span className="at-kicker">Manual session handoff</span>
            <h2 id={titleId}>把任务交给已有会话</h2>
          </div>
          <button
            type="button"
            className="at-icon-button"
            aria-label="关闭交接对话框"
            onClick={onCancel}
          >
            ×
          </button>
        </header>
        <div className="at-manual-handoff-body">
          <p className="at-manual-handoff-source">
            来源会话：<strong>{source.label}</strong>（{source.info.toolName}）
          </p>
          {sourceError ? (
            <div className="at-manual-handoff-error" role="alert">
              {sourceError}
            </div>
          ) : null}
          <fieldset
            className="at-manual-handoff-targets"
            disabled={Boolean(sourceError)}
          >
            <legend>选择同一项目或工作树内的已打开会话</legend>
            {candidates.length ? (
              <div className="at-manual-handoff-target-list">
                {candidates.map(({ session, error }) => (
                  <label
                    key={session.info.id}
                    className={`at-manual-handoff-target${
                      error ? " is-disabled" : ""
                    }`}
                  >
                    <input
                      type="radio"
                      name="manual-handoff-target"
                      aria-label={`交接目标：${session.label}`}
                      checked={selectedTargetId === session.info.id}
                      disabled={Boolean(error)}
                      onChange={() => setSelectedTargetId(session.info.id)}
                    />
                    <span>
                      <strong>{session.label}</strong>
                      <small>
                        {session.info.toolName} ·{" "}
                        {error ? error : "ACP 可编辑草稿"}
                      </small>
                    </span>
                  </label>
                ))}
              </div>
            ) : (
              <p className="at-manual-handoff-empty">
                当前没有其他同项目或同工作树的已打开会话。请先在该工作区打开目标会话。
              </p>
            )}
          </fieldset>
          <label className="at-manual-handoff-note">
            <span>交接说明</span>
            <textarea
              aria-label="交接说明"
              rows={5}
              value={note}
              disabled={Boolean(sourceError)}
              placeholder="写下目标会话需要继续确认的目标、已完成事项、限制和待办…"
              onChange={(event) => setNote(event.target.value)}
            />
          </label>
          <section
            className="at-manual-handoff-preview"
            aria-label="目标草稿预览"
          >
            <div className="at-manual-handoff-preview-heading">
              <strong>目标草稿预览</strong>
              {preview ? (
                <span>
                  {new TextEncoder().encode(preview).length} /{" "}
                  {MAX_MANUAL_HANDOFF_TEXT_BYTES} 字节
                </span>
              ) : null}
            </div>
            {preview ? (
              <pre aria-label="交接预览">{preview}</pre>
            ) : (
              <p>选择目标并填写说明后显示预览。</p>
            )}
            {previewError ? (
              <span
                className="at-manual-handoff-error"
                role={note ? "alert" : undefined}
              >
                {previewError}
              </span>
            ) : null}
          </section>
          <p className="at-manual-handoff-policy">
            只会把预览文字追加到目标会话已有草稿末尾，不会自动发送或覆盖草稿。不会复制来源会话的终端输出、凭据或原生上下文，也不表示来源任务已完成。
          </p>
        </div>
        <footer className="at-manual-handoff-actions">
          <button type="button" className="ghost-button" onClick={onCancel}>
            取消
          </button>
          <button
            type="button"
            className="primary-button"
            disabled={!canConfirm}
            onClick={() => {
              if (!selected || !canConfirm) return;
              onConfirm(selected.session.info.id, preview);
            }}
          >
            放入目标草稿
          </button>
        </footer>
      </section>
    </div>
  );
}
