import {
  useEffect,
  useRef,
  useState,
  type ClipboardEvent as ReactClipboardEvent,
  type DragEvent as ReactDragEvent,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { copyToClipboard } from "../AcpRichText";
import {
  appendDraftText,
  sameWorkspacePath,
} from "../../handoff/manualHandoff";
import {
  ALLOWED_IMAGE_MIMES,
  AT_SEARCH_DEBOUNCE_MS,
  buildSlashItems,
  detectAtMention,
  type AcpComposerProps,
  type SlashItem,
} from "./model";
import { usePendingImages } from "./usePendingImages";

export function useAcpComposer({
  sessionId,
  projectPath,
  phase,
  running,
  busy,
  modelBusy,
  visible,
  focused,
  focusRequest,
  availableCommands,
  lastAssistantText,
  onSendPrompt,
  onCancelTurn,
  onFocusConfig,
  onActionError,
  fileReference,
  handoffDraft,
}: AcpComposerProps) {
  const [draft, setDraft] = useState("");
  const [caretPos, setCaretPos] = useState(0);
  const [sending, setSending] = useState(false);
  const [dragOver, setDragOver] = useState(false);
  const [fileMatches, setFileMatches] = useState<string[]>([]);
  const [popupIndex, setPopupIndex] = useState(0);
  const [popupDismissedKey, setPopupDismissedKey] = useState<string | null>(
    null,
  );

  const inputRef = useRef<HTMLTextAreaElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const promptHistoryRef = useRef<string[]>([]);
  const historyIndexRef = useRef(-1);
  const savedDraftRef = useRef("");
  const draftRevisionRef = useRef(0);
  const sessionEpochRef = useRef(0);
  const sendingRef = useRef(false);
  const composingRef = useRef(false);
  const lastReference = useRef<AcpComposerProps["fileReference"]>(undefined);
  const lastHandoff = useRef<AcpComposerProps["handoffDraft"]>(undefined);
  const {
    pendingImages,
    pendingImagesRef,
    readingImages,
    updateImages,
    abortImageReads,
    removeImage,
    addImageFiles,
  } = usePendingImages({
    running,
    phase,
    busy,
    onActionError,
    sessionEpochRef,
  });

  function updateDraft(value: string) {
    draftRevisionRef.current += 1;
    setDraft(value);
  }

  useEffect(() => {
    sessionEpochRef.current += 1;
    sendingRef.current = false;
    draftRevisionRef.current += 1;
    promptHistoryRef.current = [];
    historyIndexRef.current = -1;
    savedDraftRef.current = "";
    setDraft("");
    setCaretPos(0);
    updateImages([]);
    composingRef.current = false;
    setDragOver(false);
    setFileMatches([]);
    setPopupDismissedKey(null);
    setSending(false);
    return () => {
      sessionEpochRef.current += 1;
      pendingImagesRef.current = [];
      abortImageReads();
    };
  }, [sessionId]);

  useEffect(() => {
    if (!fileReference || lastReference.current === fileReference) return;
    if (fileReference.sessionId !== sessionId) {
      fileReference.complete(false);
      return;
    }
    if (phase === "connecting") return;
    lastReference.current = fileReference;
    if (
      !visible ||
      !focused ||
      !running ||
      phase !== "ready" ||
      busy ||
      composingRef.current
    ) {
      fileReference.complete(false);
      return;
    }
    const inserted = "@" + fileReference.relativePath + " ";
    const nextDraft = draft
      ? draft + (draft.endsWith(" ") ? "" : " ") + inserted
      : inserted;
    updateDraft(nextDraft);
    setCaretPos(nextDraft.length);
    inputRef.current?.focus();
    fileReference.complete(true);
  }, [fileReference, sessionId, visible, focused, running, phase, busy, draft]);

  useEffect(() => {
    if (!handoffDraft || lastHandoff.current === handoffDraft) return;
    if (
      handoffDraft.targetSessionId !== sessionId ||
      !projectPath ||
      !sameWorkspacePath(handoffDraft.targetProjectPath, projectPath) ||
      (handoffDraft.validate && !handoffDraft.validate())
    ) {
      lastHandoff.current = handoffDraft;
      handoffDraft.complete(false);
      return;
    }
    if (phase === "connecting") return;
    if (
      !visible ||
      !focused ||
      !running ||
      phase !== "ready" ||
      busy ||
      composingRef.current
    ) {
      lastHandoff.current = handoffDraft;
      handoffDraft.complete(false);
      return;
    }
    lastHandoff.current = handoffDraft;
    const nextDraft = appendDraftText(draft, handoffDraft.text);
    updateDraft(nextDraft);
    setCaretPos(nextDraft.length);
    inputRef.current?.focus();
    handoffDraft.complete(true);
  }, [
    handoffDraft,
    projectPath,
    sessionId,
    visible,
    focused,
    running,
    phase,
    busy,
    draft,
  ]);

  useEffect(() => {
    if (visible && focused && phase === "ready") {
      inputRef.current?.focus();
    }
  }, [visible, focused, focusRequest, phase]);

  useEffect(() => {
    if (composingRef.current) return;
    let raf = 0;
    const syncHeight = () => {
      const el = inputRef.current;
      if (!el) return;
      el.style.height = "auto";
      el.style.height = `${Math.min(180, Math.max(38, el.scrollHeight))}px`;
    };
    if (typeof requestAnimationFrame === "function") {
      raf = requestAnimationFrame(syncHeight);
    } else {
      syncHeight();
    }
    return () => {
      if (raf && typeof cancelAnimationFrame === "function") {
        cancelAnimationFrame(raf);
      }
    };
  }, [draft, visible, phase]);

  const slashMatch = draft.match(/^\/([^\s]*)$/);
  const atMatch = slashMatch ? null : detectAtMention(draft, caretPos);
  const atStart = atMatch?.start ?? -1;
  const atQuery = atMatch?.query ?? null;
  const slashItems: SlashItem[] = buildSlashItems(
    slashMatch,
    availableCommands,
  );

  const activePopupKey = slashMatch
    ? `slash:${draft}`
    : atQuery !== null
      ? `at:${atStart}:${atQuery}`
      : null;

  useEffect(() => {
    if (
      atQuery === null ||
      !running ||
      phase !== "ready" ||
      popupDismissedKey === `at:${atStart}:${atQuery}`
    ) {
      setFileMatches([]);
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      void import("@tauri-apps/api/core")
        .then(({ invoke }) =>
          invoke<string[] | undefined>("acp_search_project_files", {
            sessionId,
            query: atQuery,
          }),
        )
        .then((results) => {
          if (!cancelled) {
            setFileMatches(Array.isArray(results) ? results : []);
            setPopupIndex(0);
          }
        })
        .catch(() => {
          if (!cancelled) setFileMatches([]);
        });
    }, AT_SEARCH_DEBOUNCE_MS);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [sessionId, running, phase, atStart, atQuery, popupDismissedKey]);

  const showSlashPopup =
    Boolean(slashMatch) &&
    slashItems.length > 0 &&
    popupDismissedKey !== activePopupKey;
  const showAtPopup =
    atQuery !== null &&
    fileMatches.length > 0 &&
    popupDismissedKey !== activePopupKey;

  const canSend =
    running &&
    !busy &&
    !sending &&
    phase === "ready" &&
    !modelBusy &&
    readingImages === 0 &&
    (draft.trim().length > 0 || pendingImages.length > 0);

  function applySlashItem(item: SlashItem) {
    setPopupDismissedKey(null);
    if (item.local === "clear") {
      updateDraft("");
      setCaretPos(0);
      abortImageReads();
      updateImages([]);
      onActionError(null);
      return;
    }
    if (item.local === "stop") {
      updateDraft("");
      setCaretPos(0);
      if (modelBusy && running) {
        void onCancelTurn();
      }
      return;
    }
    if (item.local === "model") {
      updateDraft("");
      setCaretPos(0);
      onFocusConfig();
      return;
    }
    if (item.local === "copy") {
      updateDraft("");
      setCaretPos(0);
      if (lastAssistantText) {
        void copyToClipboard(lastAssistantText);
      } else {
        onActionError("当前会话还没有可复制的助手回复");
      }
      return;
    }
    const filled = `/${item.name} `;
    updateDraft(filled);
    setCaretPos(filled.length);
    inputRef.current?.focus();
  }

  function applyAtFile(filePath: string) {
    if (!atMatch) return;
    const before = draft.slice(0, atMatch.start);
    const after = draft.slice(atMatch.end);
    const inserted = `@${filePath} `;
    const nextDraft = `${before}${inserted}${after}`;
    const nextCaret = before.length + inserted.length;
    updateDraft(nextDraft);
    setCaretPos(nextCaret);
    setFileMatches([]);
    setPopupDismissedKey(null);
    requestAnimationFrame(() => {
      const el = inputRef.current;
      if (el) {
        el.focus();
        el.setSelectionRange(nextCaret, nextCaret);
      }
    });
  }

  async function submitPrompt() {
    const text = draft.trim();
    const images = pendingImagesRef.current;
    if (
      (!text && images.length === 0) ||
      !canSend ||
      sendingRef.current ||
      composingRef.current ||
      images.some((image) => image.reading)
    )
      return;
    sendingRef.current = true;
    const submittedRevision = draftRevisionRef.current;
    const submittedEpoch = sessionEpochRef.current;
    const submittedImageIds = new Set(images.map((image) => image.id));
    if (text) {
      const history = promptHistoryRef.current;
      if (history[history.length - 1] !== text) {
        history.push(text);
      }
    }
    historyIndexRef.current = -1;
    savedDraftRef.current = "";
    const imagesToSend = images.map(({ mimeType, data, name }) => ({
      mimeType,
      data,
      name,
    }));
    setSending(true);
    try {
      const ok = await onSendPrompt(text, imagesToSend);
      if (ok && sessionEpochRef.current === submittedEpoch) {
        if (draftRevisionRef.current === submittedRevision) {
          updateDraft("");
          setCaretPos(0);
          setFileMatches([]);
          setPopupDismissedKey(null);
        }
        updateImages(
          pendingImagesRef.current.filter(
            (image) => !submittedImageIds.has(image.id),
          ),
        );
      }
    } catch (error) {
      if (sessionEpochRef.current === submittedEpoch) {
        onActionError(error instanceof Error ? error.message : String(error));
      }
    } finally {
      if (sessionEpochRef.current === submittedEpoch) {
        sendingRef.current = false;
        setSending(false);
      }
    }
  }

  function handlePaste(event: ReactClipboardEvent<HTMLTextAreaElement>) {
    const items = event.clipboardData?.items;
    if (!items) return;
    const imageFiles: File[] = [];
    for (const item of Array.from(items)) {
      if (item.kind === "file" && ALLOWED_IMAGE_MIMES.has(item.type)) {
        const file = item.getAsFile();
        if (file) imageFiles.push(file);
      }
    }
    if (imageFiles.length > 0) {
      event.preventDefault();
      void addImageFiles(imageFiles);
    }
  }

  function handleDrop(event: ReactDragEvent<HTMLFormElement>) {
    event.preventDefault();
    setDragOver(false);
    if (!running || phase !== "ready" || busy) return;
    if (event.dataTransfer?.files?.length) {
      void addImageFiles(event.dataTransfer.files);
    }
  }

  function handleKeyDown(event: ReactKeyboardEvent<HTMLTextAreaElement>) {
    if (
      composingRef.current ||
      event.nativeEvent.isComposing ||
      event.nativeEvent.keyCode === 229
    ) {
      event.stopPropagation();
      return;
    }
    if (showSlashPopup || showAtPopup) {
      const count = showSlashPopup ? slashItems.length : fileMatches.length;
      if (event.key === "ArrowDown") {
        event.preventDefault();
        setPopupIndex((idx) => (idx + 1) % count);
        return;
      }
      if (event.key === "ArrowUp") {
        event.preventDefault();
        setPopupIndex((idx) => (idx - 1 + count) % count);
        return;
      }
      if (
        (event.key === "Enter" || event.key === "Tab") &&
        !event.shiftKey &&
        !event.nativeEvent.isComposing
      ) {
        event.preventDefault();
        const safeIdx = Math.min(popupIndex, count - 1);
        if (showSlashPopup) {
          applySlashItem(slashItems[safeIdx]);
        } else {
          applyAtFile(fileMatches[safeIdx]);
        }
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setPopupDismissedKey(activePopupKey);
        return;
      }
    }
    if (event.key === "Escape" && modelBusy && running) {
      event.preventDefault();
      event.stopPropagation();
      void onCancelTurn();
      return;
    }
    if (
      event.key === "Enter" &&
      !event.shiftKey &&
      !event.nativeEvent.isComposing
    ) {
      event.preventDefault();
      void submitPrompt();
      return;
    }
    const history = promptHistoryRef.current;
    if (history.length === 0 || event.nativeEvent.isComposing) return;
    const textarea = event.currentTarget;
    if (
      event.key === "ArrowUp" &&
      !event.shiftKey &&
      !event.altKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      textarea.selectionStart === 0 &&
      textarea.selectionEnd === 0
    ) {
      event.preventDefault();
      if (historyIndexRef.current === -1) {
        savedDraftRef.current = draft;
        historyIndexRef.current = history.length - 1;
      } else if (historyIndexRef.current > 0) {
        historyIndexRef.current -= 1;
      }
      updateDraft(history[historyIndexRef.current] ?? "");
    } else if (
      event.key === "ArrowDown" &&
      !event.shiftKey &&
      !event.altKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      historyIndexRef.current >= 0 &&
      textarea.selectionStart === draft.length &&
      textarea.selectionEnd === draft.length
    ) {
      event.preventDefault();
      if (historyIndexRef.current < history.length - 1) {
        historyIndexRef.current += 1;
        updateDraft(history[historyIndexRef.current] ?? "");
      } else {
        historyIndexRef.current = -1;
        updateDraft(savedDraftRef.current);
      }
    }
  }

  return {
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
  };
}
