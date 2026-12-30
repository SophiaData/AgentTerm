import { useEffect, useRef, useState } from "react";
import type { DragEvent as ReactDragEvent } from "react";
import { DEFAULT_THEME_ID, getThemePreset, type ThemeId } from "../theme";
import { createPromptLineTracker } from "./sessionNaming";
import {
  connectSession,
  type ConnectionPhase,
  type ReattachStatus,
} from "./sessionTransport";
import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { createTerminalClipboard } from "./terminalClipboard";
import { quoteTerminalPath, quoteTerminalPaths } from "./terminalPaths";
import type { SessionInfo } from "./types";
import type { FileReferenceRequest } from "../files/ProjectFiles";
import { displayPath } from "../projects/displayPath";

const MAX_DROPPED_FILE_BYTES = 64 * 1024 * 1024;
const MAX_PENDING_OUTPUT_CHARS = 2 * 1024 * 1024;

type Props = {
  session: SessionInfo;
  visible: boolean;
  focused: boolean;
  focusRequest: number;
  running: boolean;
  busy: boolean;
  themeId?: ThemeId;
  onExit: (id: string, reason: string) => void;
  onConnection: (
    id: string,
    phase: ConnectionPhase,
    error: string | null,
  ) => void;
  onPromptLine?: (id: string, line: string) => void;
  onOutputActivity?: (id: string, text?: string) => void;
  onUserInput?: (id: string) => void;
  fileReference?: FileReferenceRequest;
};

export default function TerminalView({
  session,
  visible,
  focused,
  focusRequest,
  running,
  busy,
  themeId = DEFAULT_THEME_ID,
  onExit,
  onConnection,
  onPromptLine,
  onOutputActivity,
  onUserInput,
  fileReference,
}: Props) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const lastReference = useRef<FileReferenceRequest | undefined>(undefined);
  const viewGenerationRef = useRef(0);
  const current = useRef({
    visible,
    focused,
    running,
    busy,
    themeId,
    onExit,
    onConnection,
    onPromptLine,
    onOutputActivity,
    onUserInput,
  });
  current.current = {
    visible,
    focused,
    running,
    busy,
    themeId,
    onExit,
    onConnection,
    onPromptLine,
    onOutputActivity,
    onUserInput,
  };
  const controls = useRef<{
    focus: () => void;
    scroll: () => void;
    layout: () => void;
    reveal: () => void;
    input: () => void;
    invalidatePaste: () => void;
    setTheme: (themeId: ThemeId) => void;
    search: (query: string, direction: "next" | "previous") => boolean;
    clearSearch: () => void;
    pasteText: (text: string) => void;
  } | null>(null);
  const [phase, setPhase] = useState<ConnectionPhase>("connecting");
  const [problem, setProblem] = useState<string | null>(null);
  const [snapshotReattach, setSnapshotReattach] =
    useState<ReattachStatus | null>(null);
  const [clipboardProblem, setClipboardProblem] = useState<string | null>(null);
  const [clipboardNotice, setClipboardNotice] = useState<string | null>(null);
  const [connection, setConnection] = useState(0);
  const [scrolledUp, setScrolledUp] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [searchMiss, setSearchMiss] = useState(false);
  const searchInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    const viewGeneration = viewGenerationRef.current + 1;
    viewGenerationRef.current = viewGeneration;
    let disposed = false;
    let localPhase: ConnectionPhase = "connecting";
    const cleanups: (() => void)[] = [];
    const frames: number[] = [];
    let resizeTimer: ReturnType<typeof setTimeout> | undefined;
    setPhase("connecting");
    setProblem(null);
    setSnapshotReattach(null);
    setClipboardProblem(null);
    setClipboardNotice(null);
    setSearchOpen(false);
    setSearchQuery("");
    setSearchMiss(false);

    async function mount() {
      const [
        { Terminal },
        { FitAddon },
        { WebglAddon },
        { Unicode11Addon },
        { WebLinksAddon },
        { SearchAddon },
        { listen },
        { invoke },
        clipboardApi,
      ] = await Promise.all([
        import("@xterm/xterm"),
        import("@xterm/addon-fit"),
        import("@xterm/addon-webgl"),
        import("@xterm/addon-unicode11"),
        import("@xterm/addon-web-links"),
        import("@xterm/addon-search"),
        import("@tauri-apps/api/event"),
        import("@tauri-apps/api/core"),
        import("@tauri-apps/plugin-clipboard-manager"),
      ]);
      if (disposed || !hostRef.current) return;

      const terminal = new Terminal({
        fontFamily:
          "'Cascadia Mono', 'Cascadia Code', 'SFMono-Regular', Consolas, 'Microsoft YaHei', 'Noto Sans SC', monospace",
        fontSize: 14,
        windowsPty:
          typeof navigator !== "undefined" &&
          /Windows/i.test(navigator.userAgent)
            ? { backend: "conpty", buildNumber: 22621 }
            : undefined,
        scrollback: 5000,
        cursorBlink: true,
        disableStdin: true,
        theme: getThemePreset(current.current.themeId).terminal,
      });
      cleanups.push(() => terminal.dispose());
      const fit = new FitAddon();
      terminal.loadAddon(fit);
      terminal.open(hostRef.current);
      let searchAddon: InstanceType<typeof SearchAddon> | null = null;
      try {
        terminal.loadAddon(new Unicode11Addon());
        terminal.unicode.activeVersion = "11";
      } catch {
        // Unsupported environments keep the default Unicode table.
      }
      try {
        // Never let the addon call window.open itself: only http/https links
        // are handed to the system browser through a validated command.
        terminal.loadAddon(
          new WebLinksAddon((event, uri) => {
            event.preventDefault();
            void tauriInvoke("open_external_link", { url: uri }).catch(() => {
              if (!disposed) {
                setClipboardProblem("未能在系统浏览器中打开该链接。");
              }
            });
          }),
        );
      } catch {
        // Links stay plain text when the addon cannot attach.
      }
      try {
        const loadedSearch = new SearchAddon();
        terminal.loadAddon(loadedSearch);
        searchAddon = loadedSearch;
      } catch {
        // Search is optional: Ctrl+F simply does nothing when unavailable.
      }
      try {
        const webgl = new WebglAddon();
        let webglDisposed = false;
        const disposeWebgl = () => {
          if (webglDisposed) return;
          webglDisposed = true;
          try {
            webgl.dispose();
          } catch {
            // Already disposed by xterm after the canvas was detached.
          }
        };
        const contextLoss = webgl.onContextLoss(() => {
          // Drop the GL renderer so xterm falls back to its DOM renderer.
          disposeWebgl();
        });
        cleanups.push(() => contextLoss.dispose());
        terminal.loadAddon(webgl);
        cleanups.push(disposeWebgl);
      } catch {
        // No WebGL context: keep the built-in DOM renderer.
      }
      const input = () => {
        terminal.options.disableStdin =
          localPhase !== "ready" ||
          !current.current.visible ||
          !current.current.running ||
          current.current.busy;
      };
      const focus = () => {
        if (current.current.visible && localPhase === "ready") terminal.focus();
      };
      let lastSize = "";
      let followBottom = true;
      let isResizing = false;
      let scrollFrame = 0;
      let revealFrame = 0;
      let outputFrame = 0;
      let pendingOutput = "";
      const syncScrollState = () => {
        const activeBuffer = terminal.buffer?.active;
        const atBottom =
          !activeBuffer || activeBuffer.viewportY >= activeBuffer.baseY;
        followBottom = atBottom;
        setScrolledUp(!atBottom);
      };
      syncScrollState();
      const scrollToBottomHard = (forceFollow = false) => {
        if (disposed) return;
        if (forceFollow) {
          followBottom = true;
          setScrolledUp(false);
        }
        terminal.scrollToBottom();
      };
      const resize = () => {
        const host = hostRef.current;
        if (
          disposed ||
          !current.current.visible ||
          !host ||
          host.clientHeight < 80 ||
          host.clientWidth < 160
        )
          return;
        isResizing = true;
        try {
          fit.fit();
        } finally {
          isResizing = false;
        }
        if (followBottom) {
          scrollToBottomHard();
        }
        const { rows, cols } = terminal;
        if (
          !Number.isFinite(rows) ||
          !Number.isFinite(cols) ||
          rows < 3 ||
          rows > 300 ||
          cols < 10 ||
          cols > 500 ||
          localPhase !== "ready" ||
          !current.current.running
        )
          return;
        const size = `${rows}:${cols}`;
        if (size === lastSize) return;
        lastSize = size;
        void invoke("resize_session", {
          sessionId: session.id,
          rows,
          cols,
        }).catch(() => {
          if (!disposed && localPhase === "ready" && current.current.running) {
            lastSize = "";
            setProblem("终端尺寸同步失败。请重新连接显示后再继续操作。");
          }
        });
      };
      const layout = () => {
        clearTimeout(resizeTimer);
        resizeTimer = setTimeout(resize, 60);
      };
      const reveal = () => {
        layout();
        cancelAnimationFrame(revealFrame);
        revealFrame = requestAnimationFrame(() => {
          revealFrame = 0;
          if (disposed || !current.current.visible) return;
          resize();
          if (followBottom) {
            scrollToBottomHard();
          }
        });
      };
      cleanups.push(() => {
        cancelAnimationFrame(scrollFrame);
        cancelAnimationFrame(revealFrame);
        cancelAnimationFrame(outputFrame);
        pendingOutput = "";
      });
      if (typeof terminal.onScroll === "function") {
        const scrollSub = terminal.onScroll(() => {
          if (disposed || !current.current.visible || isResizing) return;
          syncScrollState();
        });
        cleanups.push(() => scrollSub.dispose());
      }
      const clipboard = createTerminalClipboard({
        terminal,
        readText: clipboardApi.readText,
        writeText: clipboardApi.writeText,
        canPaste: () =>
          !disposed &&
          localPhase === "ready" &&
          current.current.visible &&
          current.current.focused &&
          current.current.running &&
          !current.current.busy,
        readAttachment: async () => {
          if (disposed) return null;
          let files: string[] = [];
          try {
            const listed = await invoke<string[]>(
              "read_terminal_clipboard_files",
            );
            if (Array.isArray(listed)) {
              files = listed.filter(
                (path) => typeof path === "string" && path.length > 0,
              );
            }
          } catch {
            files = [];
          }
          if (files.length > 0) {
            return {
              paths: files,
              hint: `已粘贴 ${files.length} 个剪贴板文件的路径，Codex CLI 可直接读取。`,
            };
          }
          try {
            const imagePath = await invoke<string | null>(
              "save_terminal_clipboard_image",
            );
            if (typeof imagePath === "string" && imagePath) {
              return {
                paths: [imagePath],
                hint: "已将剪贴板图片保存为临时 PNG 并粘贴其路径，Codex CLI 可据此读取图片。",
              };
            }
          } catch {
            // Not an image clipboard, or the image could not be saved.
          }
          return null;
        },
        problem: setClipboardProblem,
        notice: setClipboardNotice,
      });
      terminal.attachCustomKeyEventHandler((event) => {
        if (
          event.type === "keydown" &&
          !event.isComposing &&
          (event.ctrlKey || event.metaKey) &&
          !event.altKey &&
          event.key.toLowerCase() === "f"
        ) {
          // Do not open a search bar the addon cannot drive.
          if (!searchAddon) return true;
          event.preventDefault();
          setSearchOpen(true);
          return false;
        }
        return clipboard.key(event);
      });
      cleanups.push(clipboard.dispose);
      controls.current = {
        focus,
        scroll: () => {
          scrollToBottomHard(true);
          cancelAnimationFrame(scrollFrame);
          scrollFrame = requestAnimationFrame(() => {
            scrollFrame = 0;
            if (!disposed && current.current.visible) {
              scrollToBottomHard(true);
            }
          });
        },
        layout,
        reveal,
        input,
        invalidatePaste: clipboard.invalidate,
        setTheme: (nextThemeId: ThemeId) => {
          terminal.options.theme = getThemePreset(nextThemeId).terminal;
        },
        search: (query: string, direction: "next" | "previous") => {
          if (!searchAddon || !query) return false;
          return direction === "next"
            ? searchAddon.findNext(query)
            : searchAddon.findPrevious(query);
        },
        clearSearch: () => {
          searchAddon?.clearDecorations();
        },
        pasteText: (text: string) => {
          if (disposed || localPhase !== "ready" || !text) return;
          terminal.paste(text);
          terminal.focus();
        },
      };
      const observer = new ResizeObserver(layout);
      observer.observe(hostRef.current);
      cleanups.push(() => observer.disconnect());

      const transport = connectSession(
        session.id,
        { listen, invoke },
        {
          output: (text) => {
            if (disposed || !text) return;
            pendingOutput += text;
            if (pendingOutput.length > MAX_PENDING_OUTPUT_CHARS) {
              // Keep the newest output bounded when frames do not run.
              pendingOutput = pendingOutput.slice(
                pendingOutput.length - MAX_PENDING_OUTPUT_CHARS,
              );
            }
            // One xterm write per animation frame instead of one per PTY chunk;
            // xterm renders and scrolls inside this single write. A hidden page
            // never runs the frame callback, so flush synchronously instead.
            const flushPendingOutput = () => {
              if (disposed || !pendingOutput) return;
              const chunk = pendingOutput;
              pendingOutput = "";
              terminal.write(chunk, () => {
                if (!disposed && followBottom && current.current.visible) {
                  terminal.scrollToBottom();
                }
              });
            };
            if (
              typeof document !== "undefined" &&
              document.visibilityState === "hidden"
            ) {
              if (outputFrame) {
                cancelAnimationFrame(outputFrame);
                outputFrame = 0;
              }
              flushPendingOutput();
            } else if (!outputFrame) {
              outputFrame = requestAnimationFrame(() => {
                outputFrame = 0;
                flushPendingOutput();
              });
            }
            if (localPhase === "ready") {
              current.current.onOutputActivity?.(session.id, text);
            }
          },
          phase: (next, error) => {
            if (disposed) return;
            localPhase = next;
            clipboard.invalidate();
            setClipboardProblem(null);
            setClipboardNotice(null);
            setPhase(next);
            setProblem(error);
            current.current.onConnection(session.id, next, error);
            input();
            if (next === "ready") {
              frames.push(
                requestAnimationFrame(() => {
                  if (disposed) return;
                  resize();
                  if (followBottom && current.current.visible) {
                    scrollToBottomHard();
                  }
                  if (current.current.focused) focus();
                }),
              );
            }
          },
          exit: (id, reason) => {
            if (!disposed) current.current.onExit(id, reason);
          },
          problem: (message) => {
            // Non-fatal: the connection stays ready; only that input was
            // refused or dropped.
            if (!disposed) setProblem(message);
          },
          reattach: (status) => {
            if (!disposed) setSnapshotReattach(status);
          },
        },
      );
      cleanups.push(transport.dispose);
      const tracker = createPromptLineTracker();
      const data = terminal.onData((text) => {
        if (
          current.current.visible &&
          current.current.running &&
          !current.current.busy
        ) {
          setClipboardProblem(null);
          current.current.onUserInput?.(session.id);
          transport.send(text);
          for (const line of tracker.feed(text)) {
            current.current.onPromptLine?.(session.id, line);
          }
        }
      });
      cleanups.push(() => data.dispose());
      frames.push(
        requestAnimationFrame(() => {
          if (!disposed) frames.push(requestAnimationFrame(resize));
        }),
      );
      await transport.ready;
    }

    void mount().catch(() => {
      if (!disposed) {
        setPhase("error");
        setProblem("终端界面未能加载。请重新连接显示；不会重新启动 CLI。");
      }
    });
    return () => {
      disposed = true;
      viewGenerationRef.current += 1;
      controls.current = null;
      clearTimeout(resizeTimer);
      for (const frame of frames) cancelAnimationFrame(frame);
      for (const cleanup of cleanups.reverse()) cleanup();
    };
  }, [session.id, connection]);

  const prevVisibleRef = useRef(visible);
  useEffect(() => {
    controls.current?.invalidatePaste();
    controls.current?.input();
  }, [visible, focused, running, busy]);

  useEffect(() => {
    const wasVisible = prevVisibleRef.current;
    prevVisibleRef.current = visible;
    if (visible && !wasVisible) {
      controls.current?.reveal();
    }
  }, [visible]);

  useEffect(() => {
    controls.current?.setTheme(themeId);
  }, [themeId]);

  useEffect(() => {
    if (!fileReference || lastReference.current === fileReference) return;
    if (
      fileReference.sessionId !== session.id ||
      fileReference.projectPath !== session.projectPath
    ) {
      fileReference.complete(false);
      return;
    }
    if (phase === "connecting") return;
    lastReference.current = fileReference;
    if (
      !visible ||
      !focused ||
      !running ||
      busy ||
      phase !== "ready" ||
      !controls.current
    ) {
      fileReference.complete(false);
      return;
    }
    const root = displayPath(session.projectPath);
    const separator = /^[A-Za-z]:|^\\/.test(root) ? "\\" : "/";
    const absolute =
      root.replace(/[\\/]+$/, "") +
      separator +
      fileReference.relativePath.replaceAll("/", separator);
    if (/\p{Cc}/u.test(absolute)) {
      fileReference.complete(false);
      return;
    }
    controls.current.pasteText(" " + quoteTerminalPath(absolute) + " ");
    fileReference.complete(true);
  }, [
    fileReference,
    session.id,
    session.projectPath,
    visible,
    focused,
    running,
    busy,
    phase,
  ]);

  useEffect(() => {
    if (!focusRequest || !current.current.visible || !current.current.focused)
      return;
    // Tab activation and the close dialog can still move focus in the same
    // commit. Wait until the newly visible xterm has been laid out.
    const previous = document.activeElement;
    const frame = requestAnimationFrame(() => {
      const active = document.activeElement;
      if (active !== previous && active !== document.body) return;
      const { visible, focused, running, busy } = current.current;
      if (visible && focused && running && !busy) {
        controls.current?.focus();
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [focusRequest]);

  useEffect(() => {
    if (!clipboardProblem) return;
    const timer = setTimeout(() => {
      setClipboardProblem(null);
    }, 6000);
    return () => clearTimeout(timer);
  }, [clipboardProblem]);

  useEffect(() => {
    if (!clipboardNotice) return;
    const timer = setTimeout(() => {
      setClipboardNotice(null);
    }, 6000);
    return () => clearTimeout(timer);
  }, [clipboardNotice]);

  useEffect(() => {
    if (searchOpen) searchInputRef.current?.focus();
  }, [searchOpen]);

  const closeSearch = () => {
    setSearchOpen(false);
    setSearchQuery("");
    setSearchMiss(false);
    controls.current?.clearSearch();
    controls.current?.focus();
  };

  const handleDrop = (event: ReactDragEvent<HTMLDivElement>) => {
    const files = Array.from(event.dataTransfer?.files ?? []);
    if (files.length === 0) return;
    event.preventDefault();
    if (!visible || !running || busy || phase !== "ready") return;
    const generation = viewGenerationRef.current;
    void (async () => {
      const paths: string[] = [];
      let failed = 0;
      for (const file of files) {
        // Reject before reading: an oversized file would be expanded into a
        // JSON number array and exhaust the WebView bridge.
        if (file.size === 0 || file.size > MAX_DROPPED_FILE_BYTES) {
          failed += 1;
          continue;
        }
        const direct = (file as File & { path?: unknown }).path;
        if (typeof direct === "string" && direct) {
          paths.push(direct);
          continue;
        }
        try {
          const buffer = await file.arrayBuffer();
          const saved = await tauriInvoke<string>(
            "save_terminal_dropped_file",
            {
              name: file.name,
              bytes: Array.from(new Uint8Array(buffer)),
            },
          );
          if (typeof saved === "string" && saved) paths.push(saved);
          else failed += 1;
        } catch {
          failed += 1;
        }
      }
      // The view, session or connection may have changed while files were read.
      if (viewGenerationRef.current !== generation) return;
      if (paths.length === 0) {
        setClipboardNotice(null);
        setClipboardProblem(
          `拖入的 ${failed} 个文件未能保存为临时附件（空文件或超过 64 MB），请改用「复制为路径」后粘贴。`,
        );
        return;
      }
      controls.current?.pasteText(quoteTerminalPaths(paths));
      setClipboardProblem(null);
      setClipboardNotice(
        failed > 0
          ? `已把 ${paths.length} 个拖入文件的路径粘贴到终端；${failed} 个文件未能处理（空文件或超过 64 MB）。`
          : `已把 ${paths.length} 个拖入文件的路径粘贴到终端，Codex CLI 可直接读取。`,
      );
    })();
  };

  const reattached = snapshotReattach?.reattached ?? session.reattached;
  const replayGap = snapshotReattach?.replayGap ?? session.replayGap;
  const reattachMessage =
    snapshotReattach?.reattachNotice ??
    session.reattachNotice ??
    (replayGap
      ? "回放窗口已裁剪或发生非连续 epoch，终端前缀丢失；已恢复最新尾部画面，请核对输出。"
      : reattached
        ? "已重新附着到后台会话并恢复新终端尾部画面。"
        : session.daemonFailureReason
          ? "后台会话状态待核实，未伪造运行或退出；请核实后再操作。"
          : null);
  const reattachAlert =
    replayGap === true || Boolean(session.daemonFailureReason);

  return (
    <div className="terminal-view">
      {phase !== "ready" || !running ? (
        <div className="terminal-toolbar">
          <span role="status">
            {phase === "connecting"
              ? "正在连接终端…"
              : phase === "error"
                ? "终端连接需要处理"
                : "进程已结束，输出保留在下方"}
          </span>
        </div>
      ) : null}
      {reattachMessage ? (
        <div
          className={`terminal-problem ${
            reattachAlert ? "" : "terminal-reattach-ok"
          }`}
          role={reattachAlert ? "alert" : "status"}
        >
          <span>{reattachMessage}</span>
        </div>
      ) : null}
      {clipboardProblem ? (
        <div className="terminal-problem" role="alert">
          <span>{clipboardProblem}</span>
          <button
            type="button"
            className="ghost-button"
            onClick={() => setClipboardProblem(null)}
          >
            关闭
          </button>
        </div>
      ) : null}
      {clipboardNotice ? (
        <div className="terminal-problem" role="status">
          <span>{clipboardNotice}</span>
          <button
            type="button"
            className="ghost-button"
            onClick={() => setClipboardNotice(null)}
          >
            关闭
          </button>
        </div>
      ) : null}
      {problem ? (
        <div className="terminal-problem" role="alert">
          <span>{problem}</span>
          <button
            type="button"
            className="ghost-button"
            disabled={busy}
            onClick={() => setConnection((value) => value + 1)}
          >
            重新连接显示
          </button>
        </div>
      ) : null}
      <div
        className="terminal-frame"
        title="选中文字后 Ctrl+C 复制 · Ctrl+V 粘贴 · 未选择时 Ctrl+C 中断"
        onDragOver={(event) => {
          if (running && phase === "ready" && !busy) event.preventDefault();
        }}
        onDrop={handleDrop}
      >
        <div
          className="terminal-host"
          ref={hostRef}
          aria-label="CLI 输入与输出"
          onBlurCapture={() => controls.current?.invalidatePaste()}
        />
        {searchOpen ? (
          <div className="terminal-search" role="search">
            <input
              ref={searchInputRef}
              className="terminal-search-input"
              aria-label="在终端中搜索"
              placeholder="搜索终端输出"
              value={searchQuery}
              onChange={(event) => {
                const query = event.target.value;
                setSearchQuery(query);
                const found = query
                  ? controls.current?.search(query, "next")
                  : false;
                setSearchMiss(Boolean(query) && !found);
              }}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing) return;
                if (event.key === "Escape") {
                  event.preventDefault();
                  closeSearch();
                } else if (event.key === "Enter") {
                  event.preventDefault();
                  const found = controls.current?.search(
                    searchQuery,
                    event.shiftKey ? "previous" : "next",
                  );
                  setSearchMiss(Boolean(searchQuery) && !found);
                }
              }}
            />
            {searchMiss ? (
              <span className="terminal-search-miss" role="status">
                无匹配
              </span>
            ) : null}
            <button
              type="button"
              className="ghost-button"
              aria-label="上一个匹配"
              onClick={() => {
                const found = controls.current?.search(searchQuery, "previous");
                setSearchMiss(Boolean(searchQuery) && !found);
              }}
            >
              ↑
            </button>
            <button
              type="button"
              className="ghost-button"
              aria-label="下一个匹配"
              onClick={() => {
                const found = controls.current?.search(searchQuery, "next");
                setSearchMiss(Boolean(searchQuery) && !found);
              }}
            >
              ↓
            </button>
            <button
              type="button"
              className="ghost-button"
              aria-label="关闭搜索"
              onClick={closeSearch}
            >
              关闭
            </button>
          </div>
        ) : null}
        {scrolledUp ? (
          <button
            type="button"
            className="acp-float-scroll"
            aria-label="回到底部"
            onClick={() => controls.current?.scroll()}
          >
            ↓ 回到底部
          </button>
        ) : null}
      </div>
    </div>
  );
}
