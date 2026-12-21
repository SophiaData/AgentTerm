import { memo } from "react";
import { AtPopup, AttachmentStrip, SlashPopup } from "./composer/ComposerViews";
import type { AcpComposerProps } from "./composer/model";
import { useAcpComposer } from "./composer/useAcpComposer";

const AcpComposer = memo(function AcpComposer(props: AcpComposerProps) {
  const {
    phase,
    running,
    busy,
    modelBusy,
    footerLeft,
    stopping = false,
    stopUnconfirmed = false,
    onCancelTurn,
  } = props;
  const {
    draft,
    sending,
    pendingImages,
    dragOver,
    setDragOver,
    fileMatches,
    popupIndex,
    setPopupIndex,
    setPopupDismissedKey,
    inputRef,
    fileInputRef,
    composingRef,
    slashItems,
    showSlashPopup,
    showAtPopup,
    readingImages,
    canSend,
    updateDraft,
    setCaretPos,
    removeImage,
    addImageFiles,
    applySlashItem,
    applyAtFile,
    submitPrompt,
    handlePaste,
    handleDrop,
    handleKeyDown,
  } = useAcpComposer(props);

  return (
    <div className="acp-composer-wrap">
      {showSlashPopup ? (
        <SlashPopup
          items={slashItems}
          activeIndex={popupIndex}
          onSelect={applySlashItem}
        />
      ) : null}

      {showAtPopup ? (
        <AtPopup
          files={fileMatches}
          activeIndex={popupIndex}
          onSelect={applyAtFile}
        />
      ) : null}

      <AttachmentStrip images={pendingImages} onRemove={removeImage} />

      {readingImages > 0 ? (
        <div role="status">正在读取图片（{readingImages}）…</div>
      ) : null}

      <form
        className={`acp-composer${dragOver ? " is-drag-over" : ""}`}
        onDragOver={(event) => {
          event.preventDefault();
          if (running && phase === "ready" && !busy) {
            setDragOver(true);
          }
        }}
        onDragLeave={() => setDragOver(false)}
        onDrop={handleDrop}
        onSubmit={(event) => {
          event.preventDefault();
          void submitPrompt();
        }}
      >
        <input
          ref={fileInputRef}
          type="file"
          accept="image/png,image/jpeg,image/webp,image/gif"
          multiple
          hidden
          aria-label="上传图片附件"
          onChange={(event) => {
            if (event.target.files?.length) {
              void addImageFiles(event.target.files);
            }
            event.target.value = "";
          }}
        />
        <div className="acp-composer-editor">
          <textarea
            ref={inputRef}
            className="acp-input"
            rows={1}
            aria-label="发送消息给 DeepSeek Harness"
            placeholder={
              phase === "connecting"
                ? "等待 ACP 就绪…"
                : !running
                  ? "会话已结束"
                  : modelBusy
                    ? "Agent 执行中… 可先编辑下一条草稿，按 Esc 停止本轮"
                    : "输入需求（/ 命令 · @ 引用文件 · 粘贴/拖入图片 · Enter 发送）…"
            }
            value={draft}
            disabled={!running || phase !== "ready" || busy}
            onChange={(event) => {
              const nextVal = event.target.value;
              updateDraft(nextVal);
              setCaretPos(event.target.selectionStart ?? nextVal.length);
              setPopupIndex(0);
              setPopupDismissedKey(null);
            }}
            onClick={(event) =>
              setCaretPos(event.currentTarget.selectionStart ?? draft.length)
            }
            onKeyUp={(event) =>
              setCaretPos(event.currentTarget.selectionStart ?? draft.length)
            }
            onPaste={handlePaste}
            onKeyDown={handleKeyDown}
            onCompositionStart={() => {
              composingRef.current = true;
            }}
            onCompositionEnd={() => {
              composingRef.current = false;
              const el = inputRef.current;
              if (el) {
                el.style.height = "auto";
                el.style.height = `${Math.min(180, Math.max(38, el.scrollHeight))}px`;
              }
            }}
          />
        </div>
        <div className="acp-composer-footer">
          <div className="acp-composer-footer-left">{footerLeft}</div>
          <div className="acp-composer-actions">
            <button
              type="button"
              className="ghost-button acp-attach-btn"
              disabled={!running || phase !== "ready" || busy}
              title="上传图片（也可直接粘贴截图或拖入图片）"
              onClick={() => fileInputRef.current?.click()}
            >
              + 图片
            </button>
            {modelBusy && running ? (
              <button
                type="button"
                className="danger-button"
                disabled={stopping}
                onClick={() => void onCancelTurn()}
              >
                {stopping
                  ? stopUnconfirmed
                    ? "等待停止确认"
                    : "正在停止…"
                  : "停止本轮"}
              </button>
            ) : (
              <button
                type="submit"
                className="primary-button"
                disabled={!canSend}
              >
                {sending ? "发送中…" : "发送"}
              </button>
            )}
          </div>
        </div>
      </form>
    </div>
  );
});

export default AcpComposer;
