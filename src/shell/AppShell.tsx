import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { isEditableTarget, isImeComposing } from "../keyboard";
import { THEMES, getThemePreset, type ThemeId } from "../theme";
import {
  RATE_LIMIT_STATE_LABELS,
  type RuntimeStatus,
} from "../runtime/runtimeTypes";
import { RateLimitCountdown } from "../shared/liveIndicators";
import {
  DEFAULT_SIDE_WIDTH,
  DEFAULT_SIDEBAR_WIDTH,
  MIN_SIDE_WIDTH,
  MIN_SIDEBAR_WIDTH,
  resolvePanelLayout,
} from "../layout";

export type AppSpace = "inbox" | "threads" | "board" | "workflow" | "auto";

export const APP_SPACES: readonly {
  id: AppSpace;
  label: string;
  description: string;
}[] = [
  { id: "inbox", label: "收件箱", description: "待你决策" },
  { id: "threads", label: "会话", description: "会话与 Worktree" },
  { id: "board", label: "看板", description: "多 Worktree 看板" },
  { id: "workflow", label: "流转", description: "流转拓扑与审计" },
  { id: "auto", label: "自动化", description: "定时与自动化" },
];

export type ShellCommand = {
  id: string;
  label: string;
  detail: string;
  keywords?: string;
  run: () => void;
};

type Props = {
  activeSpace: AppSpace;
  onSpaceChange: (space: AppSpace) => void;
  sidebar: ReactNode;
  sidebarCollapsed: boolean;
  sidebarOpen: boolean;
  narrowSidebar: boolean;
  onToggleSidebar: () => void;
  onCloseSidebar: () => void;
  breadcrumb: string[];
  branchLabel?: string | null;
  children: ReactNode;
  rightDrawer?: ReactNode;
  secondaryPanel?: ReactNode;
  rightDrawerOpen: boolean;
  onToggleRightDrawer: () => void;
  onCloseRightDrawer: () => void;
  activeSessions: number;
  daemonOnline: boolean;
  /** Protocol/capability mismatches reported by the running agenttermd. */
  daemonCompatibilityIssues?: readonly string[];
  onReconnect: () => void;
  themeId: ThemeId;
  onThemeChange: (theme: ThemeId) => void;
  onOpenRemote: () => void;
  onCheckUpdate: () => void;
  preparedUpdateVersion?: string | null;
  onInstallPrepared?: () => void;
  onManageProjects: () => void;
  commands: ShellCommand[];
  runtimeStatus?: RuntimeStatus | null;
  runtimeError?: string | null;
  runtimeInspectorOpen?: boolean;
  onOpenRuntimeInspector?: () => void;
  inspector?: ReactNode;
  askOrchestratorOpen?: boolean;
  onOpenAskOrchestrator?: () => void;
  onCloseAskOrchestrator?: () => void;
  askOrchestrator?: ReactNode;
  sidebarWidth?: number;
  onSidebarWidthChange?: (width: number) => void;
  sideWidth?: number;
  onSideWidthChange?: (width: number) => void;
};

function ResizeHandle({
  label,
  value,
  min,
  max,
  side,
  onChange,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  side: "start" | "end";
  onChange: (width: number) => void;
}) {
  const start = useRef<{ x: number; width: number } | null>(null);
  const clamp = (width: number) =>
    Math.min(max, Math.max(min, Math.round(width)));
  return (
    <div
      className="at-resize-handle"
      data-side={side}
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={Math.round(value)}
      tabIndex={0}
      title="拖动调整宽度 · 方向键微调 · 双击复位"
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.preventDefault();
        start.current = { x: event.clientX, width: value };
        event.currentTarget.setPointerCapture?.(event.pointerId);
        event.currentTarget.focus();
      }}
      onPointerMove={(event) => {
        if (!start.current) return;
        const delta = event.clientX - start.current.x;
        onChange(
          clamp(start.current.width + (side === "start" ? delta : -delta)),
        );
      }}
      onPointerUp={(event) => {
        start.current = null;
        if (event.currentTarget.hasPointerCapture?.(event.pointerId)) {
          event.currentTarget.releasePointerCapture(event.pointerId);
        }
      }}
      onPointerCancel={() => {
        start.current = null;
      }}
      onDoubleClick={() =>
        onChange(
          clamp(side === "start" ? DEFAULT_SIDEBAR_WIDTH : DEFAULT_SIDE_WIDTH),
        )
      }
      onKeyDown={(event) => {
        if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
        event.preventDefault();
        const step = event.shiftKey ? 32 : 8;
        const direction =
          (event.key === "ArrowRight" ? 1 : -1) * (side === "start" ? 1 : -1);
        onChange(clamp(value + direction * step));
      }}
    />
  );
}

function SpaceIcon({ id }: { id: AppSpace }) {
  const paths: Record<AppSpace, ReactNode> = {
    inbox: (
      <>
        <path d="M4 5.5h16v13H4z" />
        <path d="M4 13h4l1.5 2h5L16 13h4" />
      </>
    ),
    threads: (
      <>
        <path d="M5 5.5h14v10H9l-4 3z" />
        <path d="M8 9h8M8 12h5" />
      </>
    ),
    board: (
      <>
        <path d="M4 5h4v14H4zM10 5h4v9h-4zM16 5h4v11h-4z" />
      </>
    ),
    workflow: (
      <>
        <circle cx="6" cy="6" r="2" />
        <circle cx="18" cy="6" r="2" />
        <circle cx="12" cy="18" r="2" />
        <path d="M8 6h8M7 8l4 8M17 8l-4 8" />
      </>
    ),
    auto: (
      <>
        <circle cx="12" cy="12" r="8" />
        <path d="M12 8v5l3 2M8 3.5h8" />
      </>
    ),
  };
  return (
    <svg
      viewBox="0 0 24 24"
      width="19"
      height="19"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {paths[id]}
    </svg>
  );
}

export function shortcutLabel(key: string, mac = false): string {
  return `${mac ? "⌘" : "Ctrl+"}${key}`;
}

export default function AppShell({
  activeSpace,
  onSpaceChange,
  sidebar,
  sidebarCollapsed,
  sidebarOpen,
  narrowSidebar,
  onToggleSidebar,
  onCloseSidebar,
  breadcrumb,
  branchLabel,
  children,
  rightDrawer,
  secondaryPanel,
  rightDrawerOpen,
  onToggleRightDrawer,
  onCloseRightDrawer,
  activeSessions,
  daemonOnline,
  daemonCompatibilityIssues = [],
  onReconnect,
  themeId,
  onThemeChange,
  onOpenRemote,
  onCheckUpdate,
  preparedUpdateVersion,
  onInstallPrepared,
  onManageProjects,
  commands,
  runtimeStatus = null,
  runtimeError = null,
  runtimeInspectorOpen = false,
  onOpenRuntimeInspector,
  inspector,
  askOrchestratorOpen = false,
  onOpenAskOrchestrator,
  onCloseAskOrchestrator,
  askOrchestrator,
  sidebarWidth = DEFAULT_SIDEBAR_WIDTH,
  onSidebarWidthChange,
  sideWidth = DEFAULT_SIDE_WIDTH,
  onSideWidthChange,
}: Props) {
  const [viewportWidth, setViewportWidth] = useState(() =>
    typeof window === "undefined" ? Infinity : window.innerWidth,
  );
  useEffect(() => {
    const onResize = () => setViewportWidth(window.innerWidth);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteTitle, setPaletteTitle] = useState("命令面板");
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const [themeMenuOpen, setThemeMenuOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [reviewTab, setReviewTab] = useState<"diff" | "comms" | "split">(
    "diff",
  );
  const paletteInput = useRef<HTMLInputElement | null>(null);
  const themeButtonRef = useRef<HTMLButtonElement | null>(null);
  const themeMenuRef = useRef<HTMLDivElement | null>(null);
  const settingsButtonRef = useRef<HTMLButtonElement | null>(null);
  const settingsMenuRef = useRef<HTMLDivElement | null>(null);
  const mac =
    typeof navigator !== "undefined" &&
    /Mac|iPhone|iPad/i.test(navigator.platform || navigator.userAgent);

  const openPalette = useCallback((title = "命令面板") => {
    setPaletteTitle(title);
    setQuery("");
    setActiveIndex(0);
    setThemeMenuOpen(false);
    setSettingsOpen(false);
    setPaletteOpen(true);
  }, []);

  useEffect(() => {
    if (!paletteOpen) return;
    const frame = window.requestAnimationFrame(() =>
      paletteInput.current?.focus(),
    );
    return () => window.cancelAnimationFrame(frame);
  }, [paletteOpen]);

  useEffect(() => {
    if (!themeMenuOpen && !settingsOpen) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (!target) return;
      if (
        themeMenuOpen &&
        !themeMenuRef.current?.contains(target) &&
        !themeButtonRef.current?.contains(target)
      ) {
        setThemeMenuOpen(false);
      }
      if (
        settingsOpen &&
        !settingsMenuRef.current?.contains(target) &&
        !settingsButtonRef.current?.contains(target)
      ) {
        setSettingsOpen(false);
      }
    };
    window.addEventListener("pointerdown", onPointerDown);
    return () => window.removeEventListener("pointerdown", onPointerDown);
  }, [themeMenuOpen, settingsOpen]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (isImeComposing(event)) return;
      const commandKey = event.metaKey || event.ctrlKey;
      if (commandKey && event.key.toLowerCase() === "k") {
        event.preventDefault();
        openPalette();
        return;
      }
      if (commandKey && event.key.toLowerCase() === "j") {
        event.preventDefault();
        if (onOpenAskOrchestrator) onOpenAskOrchestrator();
        else openPalette("编排助手");
        return;
      }
      if (event.key === "Escape") {
        if (askOrchestratorOpen && onCloseAskOrchestrator) {
          event.preventDefault();
          onCloseAskOrchestrator();
          return;
        }
        if (paletteOpen) {
          event.preventDefault();
          setPaletteOpen(false);
          return;
        }
        if (themeMenuOpen || settingsOpen) {
          event.preventDefault();
          setThemeMenuOpen(false);
          setSettingsOpen(false);
          return;
        }
        if (narrowSidebar && sidebarOpen) {
          event.preventDefault();
          onCloseSidebar();
          return;
        }
        if (rightDrawerOpen || runtimeInspectorOpen) {
          event.preventDefault();
          onCloseRightDrawer();
        }
        return;
      }
      // Bare letter shortcuts are gone: they fired while reading or scrolling.
      if (commandKey && !event.altKey) {
        const letter = event.key.toLowerCase();
        if (letter === "b" && !event.shiftKey) {
          event.preventDefault();
          onToggleSidebar();
          return;
        }
        if (letter === "d" && event.shiftKey) {
          event.preventDefault();
          onToggleRightDrawer();
          return;
        }
      }
      if (
        event.metaKey ||
        event.ctrlKey ||
        event.altKey ||
        isEditableTarget(event.target)
      ) {
        return;
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    openPalette,
    onCloseRightDrawer,
    onToggleRightDrawer,
    onToggleSidebar,
    onCloseSidebar,
    narrowSidebar,
    sidebarOpen,
    paletteOpen,
    rightDrawerOpen,
    runtimeInspectorOpen,
    settingsOpen,
    themeMenuOpen,
    askOrchestratorOpen,
    onCloseAskOrchestrator,
    onOpenAskOrchestrator,
  ]);

  const filteredCommands = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) return commands;
    return commands.filter((command) =>
      `${command.label} ${command.detail} ${command.keywords ?? ""}`
        .toLowerCase()
        .includes(needle),
    );
  }, [commands, query]);

  function runCommand(command: ShellCommand) {
    setPaletteOpen(false);
    command.run();
  }

  const activeCommandIndex = Math.min(
    activeIndex,
    Math.max(0, filteredCommands.length - 1),
  );

  useEffect(() => {
    if (!paletteOpen) return;
    const command = filteredCommands[activeCommandIndex];
    if (!command) return;
    document
      .getElementById(`palette-option-${command.id}`)
      ?.scrollIntoView?.({ block: "nearest" });
  }, [paletteOpen, activeCommandIndex, filteredCommands]);

  const theme = getThemePreset(themeId);
  const showSidebar = narrowSidebar ? sidebarOpen : !sidebarCollapsed;
  const hasPrimaryDrawer = Boolean(rightDrawer);
  const hasSecondaryDrawer = Boolean(secondaryPanel);
  const drawerVisible =
    (hasPrimaryDrawer || hasSecondaryDrawer) && rightDrawerOpen;
  const panelLayout = resolvePanelLayout({
    viewportWidth,
    sidebarWidth,
    sideWidth,
    sidebarVisible: showSidebar && !narrowSidebar,
    drawerVisible: drawerVisible || Boolean(runtimeInspectorOpen && inspector),
  });
  const activeReviewTab = !hasPrimaryDrawer
    ? "comms"
    : hasSecondaryDrawer
      ? reviewTab
      : "diff";
  const reviewPanes =
    hasPrimaryDrawer && hasSecondaryDrawer
      ? "split"
      : hasPrimaryDrawer
        ? "primary"
        : "comms";

  return (
    <div
      className="at-shell"
      data-sidebar={showSidebar ? "open" : "collapsed"}
      data-space={activeSpace}
      style={
        {
          "--at-sidebar-width": `${panelLayout.sidebar}px`,
          "--at-side-width": `${panelLayout.drawer}px`,
        } as CSSProperties
      }
    >
      <nav className="at-rail" aria-label="一级空间">
        <div className="at-rail-logo" aria-label="AgentTerm">
          AT
        </div>
        <div className="at-rail-spaces">
          {APP_SPACES.map((space) => (
            <button
              key={space.id}
              type="button"
              className="at-rail-button"
              aria-label={`${space.label}：${space.description}`}
              aria-current={activeSpace === space.id ? "page" : undefined}
              title={`${space.label} · ${space.description}`}
              onClick={() => onSpaceChange(space.id)}
            >
              <SpaceIcon id={space.id} />
              <span className="at-visually-hidden">{space.label}</span>
            </button>
          ))}
        </div>
        <div className="at-rail-footer">
          <button
            ref={themeButtonRef}
            type="button"
            className="at-rail-button"
            aria-label={`切换皮肤，当前：${theme.name}`}
            aria-haspopup="menu"
            aria-expanded={themeMenuOpen}
            title={`皮肤：${theme.name}`}
            onClick={() => {
              setThemeMenuOpen((open) => !open);
              setSettingsOpen(false);
            }}
          >
            <span
              className="at-theme-swatch"
              style={{ background: theme.swatch }}
              aria-hidden="true"
            />
          </button>
          <button
            type="button"
            className="at-rail-button"
            aria-label="远程配对"
            title="远程配对"
            onClick={onOpenRemote}
          >
            <svg
              viewBox="0 0 24 24"
              width="18"
              height="18"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.5"
              aria-hidden="true"
            >
              <path d="M9 7H5v10h4M15 7h4v10h-4M12 5v14" />
            </svg>
          </button>
          <button
            ref={settingsButtonRef}
            type="button"
            className="at-rail-button"
            aria-label="设置"
            aria-expanded={settingsOpen}
            title="设置"
            onClick={() => {
              setSettingsOpen((open) => !open);
              setThemeMenuOpen(false);
            }}
          >
            <svg
              viewBox="0 0 24 24"
              width="18"
              height="18"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.5"
              aria-hidden="true"
            >
              <circle cx="12" cy="12" r="3" />
              <path d="M12 3.5v2M12 18.5v2M3.5 12h2M18.5 12h2M6 6l1.5 1.5M16.5 16.5 18 18M18 6l-1.5 1.5M7.5 16.5 6 18" />
            </svg>
          </button>
        </div>
      </nav>

      {themeMenuOpen ? (
        <div
          ref={themeMenuRef}
          className="at-popover at-theme-menu"
          role="menu"
          aria-label="选择界面皮肤"
        >
          {THEMES.map((item) => (
            <button
              key={item.id}
              type="button"
              role="menuitemradio"
              aria-checked={item.id === themeId}
              className="at-theme-option"
              onClick={() => {
                onThemeChange(item.id);
                setThemeMenuOpen(false);
              }}
            >
              <span
                className="at-theme-swatch"
                style={{ background: item.swatch }}
                aria-hidden="true"
              />
              <span>
                <strong>{item.name}</strong>
                <small>{item.description}</small>
              </span>
            </button>
          ))}
        </div>
      ) : null}

      {settingsOpen ? (
        <div
          ref={settingsMenuRef}
          className="at-popover at-settings-menu"
          role="menu"
          aria-label="设置"
        >
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              setSettingsOpen(false);
              onManageProjects();
            }}
          >
            管理项目
          </button>
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              setSettingsOpen(false);
              onCheckUpdate();
            }}
          >
            检查更新
          </button>
          {preparedUpdateVersion && onInstallPrepared ? (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setSettingsOpen(false);
                onInstallPrepared();
              }}
            >
              安装 {preparedUpdateVersion}
            </button>
          ) : null}
        </div>
      ) : null}

      {narrowSidebar && sidebarOpen ? (
        <button
          type="button"
          className="at-sidebar-backdrop"
          aria-label="关闭上下文侧栏"
          onClick={onCloseSidebar}
        />
      ) : null}

      <aside
        className="at-context-shell"
        aria-label="仓库、Worktree 与 Runtime"
        aria-hidden={!showSidebar ? true : undefined}
        inert={!showSidebar ? true : undefined}
      >
        {showSidebar && !narrowSidebar && onSidebarWidthChange ? (
          <ResizeHandle
            label="调整上下文侧栏宽度"
            value={panelLayout.sidebar}
            min={MIN_SIDEBAR_WIDTH}
            max={panelLayout.sidebarMax}
            side="start"
            onChange={onSidebarWidthChange}
          />
        ) : null}
        {sidebar}
      </aside>

      <div className="at-shell-workspace">
        <header className="at-topbar" data-tauri-drag-region>
          <div className="at-breadcrumb" aria-label="当前位置">
            {breadcrumb.filter(Boolean).map((item, index) => (
              <span key={`${item}-${index}`}>
                {index > 0 ? <b aria-hidden="true">/</b> : null}
                <span>{item}</span>
              </span>
            ))}
          </div>
          <div className="at-topbar-actions">
            <button
              type="button"
              className="at-command-trigger"
              onClick={() => openPalette()}
            >
              <span>跳转或执行</span>
              <kbd>{shortcutLabel("K", mac)}</kbd>
            </button>
            {branchLabel ? (
              <span className="at-branch-chip" title={branchLabel}>
                {branchLabel}
              </span>
            ) : null}
            <div
              className="at-sidebar-toggle"
              role="group"
              aria-label="侧栏显示"
            >
              <button
                type="button"
                aria-pressed={showSidebar}
                aria-label={showSidebar ? "收起上下文侧栏" : "展开上下文侧栏"}
                title={`${shortcutLabel("B", mac)} · 切换上下文侧栏`}
                onClick={onToggleSidebar}
              >
                上下文
              </button>
              <button
                type="button"
                aria-pressed={rightDrawerOpen}
                aria-label={rightDrawerOpen ? "关闭右侧抽屉" : "打开右侧抽屉"}
                title={`${shortcutLabel("Shift+D", mac)} · 切换右侧抽屉`}
                onClick={onToggleRightDrawer}
              >
                审阅
              </button>
            </div>
          </div>
        </header>

        {daemonOnline ? (
          <div className="at-offline-slot" aria-hidden="true" />
        ) : (
          <div className="at-offline-banner" role="alert">
            <strong>Runtime 连接中断</strong>
            <span>当前显示的内容可能已过期。</span>
            <button
              type="button"
              className="at-subtle-button"
              onClick={onReconnect}
            >
              重新连接
            </button>
          </div>
        )}
        {daemonCompatibilityIssues.length > 0 ? (
          <div
            className="at-offline-banner at-compatibility-banner"
            role="status"
            aria-label="daemon 协议兼容性"
          >
            <strong>daemon 协议不兼容</strong>
            {daemonCompatibilityIssues.map((issue) => (
              <span key={issue}>{issue}</span>
            ))}
          </div>
        ) : null}

        <div className="at-shell-body">
          <main className="at-main-view">{children}</main>
          {runtimeInspectorOpen && inspector ? (
            <aside
              className="at-right-drawer at-runtime-inspector-drawer"
              aria-label="运行态 Inspector"
            >
              {onSideWidthChange ? (
                <ResizeHandle
                  label="调整右侧抽屉宽度"
                  value={panelLayout.drawer}
                  min={Math.min(MIN_SIDE_WIDTH, panelLayout.drawerMax)}
                  max={panelLayout.drawerMax}
                  side="end"
                  onChange={onSideWidthChange}
                />
              ) : null}
              {inspector}
            </aside>
          ) : drawerVisible ? (
            <aside className="at-right-drawer" aria-label="右侧审阅抽屉">
              {onSideWidthChange ? (
                <ResizeHandle
                  label="调整右侧抽屉宽度"
                  value={panelLayout.drawer}
                  min={Math.min(MIN_SIDE_WIDTH, panelLayout.drawerMax)}
                  max={panelLayout.drawerMax}
                  side="end"
                  onChange={onSideWidthChange}
                />
              ) : null}
              <div
                className="at-review-shell"
                data-tab={activeReviewTab}
                data-panes={reviewPanes}
              >
                <div
                  className="at-review-tabs"
                  role="tablist"
                  aria-label="右侧审阅视图"
                >
                  {(hasPrimaryDrawer
                    ? hasSecondaryDrawer
                      ? ([
                          ["diff", "差异"],
                          ["comms", "协作"],
                          ["split", "分栏"],
                        ] as const)
                      : ([["diff", "差异"]] as const)
                    : ([["comms", "协作"]] as const)
                  ).map(([id, label]) => (
                    <button
                      key={id}
                      type="button"
                      role="tab"
                      aria-selected={activeReviewTab === id}
                      onClick={() => setReviewTab(id)}
                    >
                      {label}
                    </button>
                  ))}
                </div>
                <div className="at-review-panes">
                  {hasPrimaryDrawer ? (
                    <div className="at-review-primary" data-pane="diff">
                      {rightDrawer}
                    </div>
                  ) : null}
                  {hasSecondaryDrawer ? (
                    <div className="at-review-secondary" data-pane="comms">
                      {secondaryPanel}
                    </div>
                  ) : null}
                </div>
              </div>
            </aside>
          ) : null}
        </div>

        <footer className="at-statusbar">
          <div className="at-statusbar-left">
            <span className="at-runtime-dot" data-online={daemonOnline} />
            <span>{activeSessions} 个活跃会话</span>
            <span>{daemonOnline ? "Runtime 在线" : "Runtime 离线"}</span>
            {runtimeError ? (
              <span className="at-runtime-error" title={runtimeError}>
                遥测受限
              </span>
            ) : null}
            {runtimeStatus ? (
              <>
                {runtimeStatus.rateLimits.map((limit) => (
                  <button
                    key={limit.provider}
                    type="button"
                    className="at-runtime-alert"
                    data-state={limit.state}
                    title={limit.reason || "Provider 限流"}
                    onClick={onOpenRuntimeInspector}
                  >
                    {limit.provider}{" "}
                    {RATE_LIMIT_STATE_LABELS[limit.state] ?? limit.state}{" "}
                    <RateLimitCountdown
                      className="at-runtime-countdown"
                      retryAt={limit.retryAt}
                    />
                  </button>
                ))}
              </>
            ) : null}
          </div>
          <div className="at-statusbar-right">
            {onOpenRuntimeInspector ? (
              <button
                type="button"
                className="at-subtle-button"
                aria-pressed={runtimeInspectorOpen}
                aria-label="运行态 Inspector"
                onClick={onOpenRuntimeInspector}
              >
                运行态
                <span className="at-runtime-count">
                  {runtimeStatus
                    ? `${runtimeStatus.activeWorkers}/${runtimeStatus.maxWorkers}`
                    : "—"}
                </span>
              </button>
            ) : null}
            <button
              type="button"
              className="at-subtle-button"
              onClick={() => {
                if (onOpenAskOrchestrator) onOpenAskOrchestrator();
                else openPalette("编排助手");
              }}
            >
              编排助手
              <kbd>{shortcutLabel("J", mac)}</kbd>
            </button>
          </div>
        </footer>
      </div>

      {askOrchestratorOpen && askOrchestrator ? askOrchestrator : null}

      {paletteOpen ? (
        <div
          className="at-palette-backdrop"
          role="presentation"
          onClick={(event) => {
            if (event.target === event.currentTarget) setPaletteOpen(false);
          }}
        >
          <section
            className="at-command-palette"
            role="dialog"
            aria-modal="true"
            aria-label={paletteTitle}
          >
            <div className="at-palette-heading">
              <strong>{paletteTitle}</strong>
              <button
                type="button"
                className="at-icon-button"
                aria-label="关闭命令面板"
                onClick={() => setPaletteOpen(false)}
              >
                ×
              </button>
            </div>
            <input
              ref={paletteInput}
              value={query}
              aria-label="筛选命令"
              placeholder={
                paletteTitle === "编排助手"
                  ? "描述你要切换的位置或动作"
                  : "输入空间、主题或动作"
              }
              onChange={(event) => {
                setQuery(event.target.value);
                setActiveIndex(0);
              }}
              aria-activedescendant={
                filteredCommands.length
                  ? `palette-option-${filteredCommands[activeCommandIndex].id}`
                  : undefined
              }
              onKeyDown={(event) => {
                if (isImeComposing(event.nativeEvent)) return;
                if (event.key === "Escape") {
                  event.preventDefault();
                  event.stopPropagation();
                  setPaletteOpen(false);
                  return;
                }
                if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                  event.preventDefault();
                  if (!filteredCommands.length) return;
                  const step = event.key === "ArrowDown" ? 1 : -1;
                  setActiveIndex((current) =>
                    Math.min(
                      filteredCommands.length - 1,
                      Math.max(
                        0,
                        Math.min(current, filteredCommands.length - 1) + step,
                      ),
                    ),
                  );
                  return;
                }
                if (event.key === "Home" || event.key === "End") {
                  event.preventDefault();
                  setActiveIndex(
                    event.key === "Home"
                      ? 0
                      : Math.max(0, filteredCommands.length - 1),
                  );
                  return;
                }
                if (event.key === "Enter") {
                  event.preventDefault();
                  const target =
                    filteredCommands[activeCommandIndex] ?? filteredCommands[0];
                  if (target) runCommand(target);
                }
              }}
            />
            <div
              className="at-command-list"
              role="listbox"
              aria-label="可用命令"
            >
              {filteredCommands.length ? (
                filteredCommands.map((command, index) => (
                  <button
                    key={command.id}
                    id={`palette-option-${command.id}`}
                    type="button"
                    role="option"
                    aria-selected={index === activeCommandIndex}
                    className={`at-command-item${
                      index === activeCommandIndex ? " is-active" : ""
                    }`}
                    onMouseEnter={() => setActiveIndex(index)}
                    onClick={() => runCommand(command)}
                  >
                    <span>{command.label}</span>
                    <small>{command.detail}</small>
                  </button>
                ))
              ) : (
                <div className="at-command-empty">
                  <strong>没有匹配命令</strong>
                  <span>换一个空间、主题或动作名称。</span>
                </div>
              )}
            </div>
          </section>
        </div>
      ) : null}
    </div>
  );
}
