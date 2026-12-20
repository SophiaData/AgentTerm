import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { isEditableTarget, isImeComposing } from "../keyboard";
import { THEMES, getThemePreset, type ThemeId } from "../theme";
import {
  RATE_LIMIT_STATE_LABELS,
  formatCountdown,
  type RuntimeStatus,
} from "../runtime/runtimeTypes";

export type AppSpace = "inbox" | "threads" | "board" | "workflow" | "auto";

export const APP_SPACES: readonly {
  id: AppSpace;
  label: string;
  description: string;
}[] = [
  { id: "inbox", label: "Inbox", description: "待你决策" },
  { id: "threads", label: "Threads", description: "会话与 Worktree" },
  { id: "board", label: "Board", description: "多 Worktree 看板" },
  { id: "workflow", label: "Workflow", description: "流转拓扑与审计" },
  { id: "auto", label: "Auto", description: "定时与自动化" },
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
};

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
}: Props) {
  const [clock, setClock] = useState(() => Date.now());
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteTitle, setPaletteTitle] = useState("Command Palette");
  const [query, setQuery] = useState("");
  const [themeMenuOpen, setThemeMenuOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [reviewTab, setReviewTab] = useState<"diff" | "comms" | "split">(
    "diff",
  );
  const paletteInput = useRef<HTMLInputElement | null>(null);
  const mac =
    typeof navigator !== "undefined" &&
    /Mac|iPhone|iPad/i.test(navigator.platform || navigator.userAgent);

  const openPalette = useCallback((title = "Command Palette") => {
    setPaletteTitle(title);
    setQuery("");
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
    if (!runtimeStatus?.rateLimits.some((limit) => limit.retryAt > Date.now()))
      return;
    setClock(Date.now());
    const timer = window.setInterval(() => setClock(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [runtimeStatus]);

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
        else openPalette("Ask Orchestrator");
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
        if (rightDrawerOpen || runtimeInspectorOpen) {
          event.preventDefault();
          onCloseRightDrawer();
        }
        return;
      }
      if (
        event.metaKey ||
        event.ctrlKey ||
        event.altKey ||
        isEditableTarget(event.target)
      ) {
        return;
      }
      if (event.key.toLowerCase() === "c") {
        event.preventDefault();
        onToggleSidebar();
      }
      if (event.key.toLowerCase() === "d") {
        event.preventDefault();
        onToggleRightDrawer();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    openPalette,
    onCloseRightDrawer,
    onToggleRightDrawer,
    onToggleSidebar,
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

  const theme = getThemePreset(themeId);
  const showSidebar = narrowSidebar ? sidebarOpen : !sidebarCollapsed;
  const hasPrimaryDrawer = Boolean(rightDrawer);
  const hasSecondaryDrawer = Boolean(secondaryPanel);
  const drawerVisible =
    (hasPrimaryDrawer || hasSecondaryDrawer) && rightDrawerOpen;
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
        {sidebar}
      </aside>

      <div className="at-shell-workspace">
        <header className="at-topbar">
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
                title="C · 切换上下文侧栏"
                onClick={onToggleSidebar}
              >
                Context
              </button>
              <button
                type="button"
                aria-pressed={rightDrawerOpen}
                aria-label={rightDrawerOpen ? "关闭右侧抽屉" : "打开右侧抽屉"}
                title="D · 切换右侧抽屉"
                onClick={onToggleRightDrawer}
              >
                Review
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
              {inspector}
            </aside>
          ) : drawerVisible ? (
            <aside className="at-right-drawer" aria-label="右侧审阅抽屉">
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
                          ["diff", "Diff"],
                          ["comms", "Bot Comms"],
                          ["split", "Split"],
                        ] as const)
                      : ([["diff", "Diff"]] as const)
                    : ([["comms", "Bot Comms"]] as const)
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
                <span className="at-runtime-slots" title="活跃 Worker 槽位">
                  Worker {runtimeStatus.activeWorkers}/
                  {runtimeStatus.maxWorkers}
                </span>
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
                    <span className="at-runtime-countdown">
                      {limit.retryAt > clock
                        ? formatCountdown(limit.retryAt - clock)
                        : "可重试"}
                    </span>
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
                Runtime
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
                else openPalette("Ask Orchestrator");
              }}
            >
              Ask Orchestrator
              <kbd>{shortcutLabel("J", mac)}</kbd>
            </button>
            <button
              type="button"
              className="at-subtle-button"
              onClick={() => {
                setThemeMenuOpen((open) => !open);
                setSettingsOpen(false);
              }}
            >
              主题
            </button>
            <button
              type="button"
              className="at-subtle-button"
              onClick={onOpenRemote}
            >
              远程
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
                paletteTitle === "Ask Orchestrator"
                  ? "描述你要切换的位置或动作"
                  : "输入空间、主题或动作"
              }
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (isImeComposing(event.nativeEvent)) return;
                if (event.key === "Escape") {
                  event.preventDefault();
                  event.stopPropagation();
                  setPaletteOpen(false);
                }
                if (event.key === "Enter") {
                  event.preventDefault();
                  const first = filteredCommands[0];
                  if (first) runCommand(first);
                }
              }}
            />
            <div
              className="at-command-list"
              role="listbox"
              aria-label="可用命令"
            >
              {filteredCommands.length ? (
                filteredCommands.map((command) => (
                  <button
                    key={command.id}
                    type="button"
                    role="option"
                    aria-selected="false"
                    className="at-command-item"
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
