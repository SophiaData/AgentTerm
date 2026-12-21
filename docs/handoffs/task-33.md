# v2.5 第五批 Part7 交接：src/App.tsx 剩余视图区块拆解 + PR #162 低危补强

## 基线与 PR

- Base main: `f90a0fd940f822eb3e705d0186e7ed2e4e6c556d`（PR #162 merge；main CI run 50789161049 四项 SUCCESS）。
- Branch: `refactor/v2.5-batch5-app-shell-views`；Draft PR #163。
- 文档提交前源码验证 CI run：`50791100659`（源码 head `3a9fccb6e4a08e9f62e0fd662ce7a1247218a693`）：changes SUCCESS、frontend SUCCESS（57 test files / 547 tests passed）、rust-windows SUCCESS、quality (macos-latest) skipped。最终 head 与最终 run 以 PR #163 body 为准。
- quality skipped 属 workflow 路径门控（`.github/workflows/quality.yml:39-44,137`）：本批只改 `src/` 与 `docs/`，无 Rust/workflow 变更，macOS gate 按设计跳过；不是失败。
- 改动范围：`src/`（App.tsx、3 个新组件与 3 个新组件测试、Part6 组件与测试、useAppUpdatesAndRestore.test.ts）与 `docs/`（本文件）。
- 实施经过：agentterm-dev 失败（QUOTA/HTTP 429）、agentterm-dev-ds 失败（NO_ADAPTER），均未留任何改动；由 lead 直接接手实现、提交并仅依据线上 CI 修复。

## 拆分结果

| 文件                         |               行数 | 说明                                                               |
| ---------------------------- | -----------------: | ------------------------------------------------------------------ |
| `src/App.tsx`                | 1117 → 804（-313） | 三块 JSX 改为组件调用；新增 `selectProject` 与 `projectDetailsRef` |
| `src/WorkspaceSidebar.tsx`   |                281 | 原 App.tsx L475–671 Sidebar + L353–387 `sessionLink`               |
| `src/SessionTabStrip.tsx`    |                125 | 原 App.tsx L825–932 会话标签条                                     |
| `src/CloseSessionDialog.tsx` |                 48 | 原 App.tsx L957–993 关闭确认弹窗                                   |

### WorkspaceSidebar（props 驱动，默认导出）

- 迁出：品牌头（Context / PRODUCT_NAME / 本地）、项目列表与会话链接（`sessionLink` 的 activity dot、agent 徽标、activity 文案、aria-current、title）、其他已打开会话、Runtime 健康卡（检测中 / N/M CLI 就绪 / 刷新按钮 disabled / toolsError alert）、项目管理 `<details>`（当前徽标、路径、移除项目记录 disabled/title）与移除确认流（取消 / 确认移除）。
- props（26）：`projects`、`projectsLoading`、`projectsError`、`pendingRemoval`、`selectedProject`、`projectBusy`、`sessions`、`activeSessionId`、`sessionActivities`、`launcherBusy`、`launcherStarting`、`daemonOnline`、`tools`、`toolsLoading`、`toolsError`、`runningCount`、`unknownCount`、`detailsRef`、`onAddProject`、`onShowLauncher`、`onSelectProject`、`onSelectSession`、`onRefreshRuntime`、`onRequestRemove`、`onCancelRemove`、`onConfirmRemove`。
- App 把原项目按钮内联点击（setProjectId、找该项目最近会话、无则 showLauncher）迁为 `selectProject(project)`，函数体等价；`onAddProject`/`onRefreshRuntime`/`onRequestRemove`/`onConfirmRemove` 仍由 App 包装（`void projects.add()` 等），与原来一致。
- 消除 DOM 耦合：`onManageProjects` 不再 `document.querySelector(".sidebar-details")?.setAttribute("open","")`，改为 App 的 `projectDetailsRef = useRef<HTMLDetailsElement | null>(null)` 透传 `detailsRef`，组件把它挂到同一个 `<details className="sidebar-details">`；App 仍在原有 `window.requestAnimationFrame` 里设置 `open = true`，窄屏展开侧栏与取消折叠顺序不变。

### SessionTabStrip（props 驱动，默认导出）

- 迁出：`role="tablist"` + `aria-label="已打开的会话"`；每个 `role="tab"` 的 id/aria-controls/aria-selected/tabIndex/title/className、点击选中、Delete/Backspace 关闭（preventDefault + onRequestClose）、ArrowLeft/ArrowRight/Home/End 焦点移动与循环（仍从 tablist 统一查询 `[role="tab"]`）、状态点（is-working/is-unknown/is-running）、agent 徽标、label、「输出中」状态、关闭按钮（aria-label `关闭 ${label}`）及末尾新建会话按钮（`aria-label="新建会话"`，launcherStarting 禁用）。外层 `{launcher.sessions.length ? ... : null}` 守卫留在 App。
- props（7）：`sessions`、`activeId`、`sessionActivities`、`launcherStarting`、`onSelectSession`、`onRequestClose`、`onShowLauncher`。

### CloseSessionDialog（props 驱动，默认导出）

- 迁出：`role="alertdialog"`、`aria-modal="true"`、`aria-label="确认结束运行中的会话"`、会话文案（运行 / 状态未知时「后台运行，当前连接状态未知」）、`autoFocus` 的「继续使用」与「确认结束」按钮及其 launcherBusy 禁用。App 仍保留 `{closeConfirmation ? ... : null}` 守卫；onConfirm 闭包仍先保存 target、`setCloseConfirmation(null)`、再 `void launcher.close(target.info.id)`。
- props（4）：`session`、`launcherBusy`、`onContinue`、`onConfirm`。

## 新增组件测试（23 条）

- `src/WorkspaceSidebar.test.tsx`（464 行，11 tests）：品牌与项目选择；项目下会话链接的 activity 文案/状态点/aria-current 与「其他已打开会话」分组；无其他会话时不给该区块；加载/错误/空态；添加项目与新建会话的 busy 禁用；Runtime 健康摘要/刷新/禁用/toolsError；项目管理移除记录禁用与 title；移除确认流与 busy 禁用；details ref 透传；会话汇总 note。
- `src/SessionTabStrip.test.tsx`（183 行，7 tests）：tablist/tab wiring 与 tabIndex（含无 active 时首个可聚焦）；关闭按钮与 Delete/Backspace（preventDefault）；Arrow/Home/End 焦点移动与回绕；无关键不 preventDefault；working 状态标记仅限 running 且非 unknown；新建会话按钮与 launcherStarting 禁用。
- `src/CloseSessionDialog.test.tsx`（102 行，5 tests）：alertdialog ARIA 与运行文案；autoFocus 落到继续使用；unknown 状态文案；两个回调不自行关闭弹窗；launcherBusy 禁用。

## PR #162 低危补强

- `src/WorkspaceStartView.tsx`：启动按钮 `disabled` 补齐 `launcherBusy`（`projectBusy || launcherBusy || toolsLoading || !selectedTool`）；历史记录接续判定与 title 均用 `!record.cliSessionId?.trim()`；去掉三处 `() => void onXxx(...)` 冗余 wrapper（无参按钮直接传函数引用，onStartSession 等仍保留原 guard）。
- `src/UpdateRecoveryBanner.tsx`：去掉 `() => void onRetry/onRestoreAll/onDismiss` 冗余 wrapper；`onRestoreOne(item, true/false)` 不再多余 void。
- `src/WorkspaceNotices.tsx`：去掉 onDownloadUpdateOnly/onInstallUpdate 调用前的三重 `void`（App 传入的箭头函数本身已 `void handle...`，原行为不变）。
- `src/WorkspaceStartView.test.tsx`：改为点击未选中的 `dsh` 选项；新增「仅 launcherBusy 时启动按钮 disabled」；新增「cliSessionId 仅空白时接续禁用且再次打开可用」。
- `src/WorkspaceNotices.test.tsx`：修正「立即重启并安装」用例标题（不再误称隐藏仅下载按钮）并断言点击调用 `onInstallUpdate(updateStatus, false)`；新增 `downloadUrl: null` 回退到「立即更新」用例；关闭按钮用 `within(updateCard/taskNotice)` 取代全局下标。
- `src/useAppUpdatesAndRestore.test.ts`：下载/安装失败用例断言 `invoke("download_update"/"install_update", {...})` 具体入参；prepared-install activity 失败用例断言只调用了 `get_update_activity`、未调用 `install_update` 且 `preparedUpdate` 保留、`checkingUpdate` 复位；为 `recoveryLoading: true` 压制自动恢复 effect 加注释；新增 startSession reject 时 `restoringUpdates` 复位用例。

## 测试与 CI 证据

- 源码验证 run https://github.com/SophiaData/AgentTerm/actions/runs/50791100659（head 3a9fccb）：changes SUCCESS；frontend SUCCESS（Test Files 57 passed (57)，Tests 547 passed (547)）；rust-windows SUCCESS；quality (macos-latest) skipped。
- 基线 main f90a0fd：54 files / 520 tests（PR #162 后）。本批：57 files / 547 tests（+3 文件、+27 条：新增 23 条 + WorkspaceStartView 12→14、WorkspaceNotices 10→11、useAppUpdatesAndRestore 19→20）。
- 新增套件在 CI 日志中的结果：WorkspaceSidebar.test.tsx 11 tests、SessionTabStrip.test.tsx 7 tests、CloseSessionDialog.test.tsx 5 tests、WorkspaceStartView.test.tsx 14 tests、WorkspaceNotices.test.tsx 11 tests、useAppUpdatesAndRestore.test.ts 20 tests、UpdateRecoveryBanner.test.tsx 12 tests。

## 验证边界与未完成项

- 本地只做源码/文档阅读与编辑、已有 Prettier 格式化（cwd=worktree）、git/gh 与只读文本统计；未做本地 install/build/typecheck/test/lint，未做桌面手工验证；未生成 target/node_modules/dist。所有验证只依据线上 GitHub Actions CI。
- 本批为纯结构等价拆解 + 低危测试/小修；未改样式与数据流，未触碰 `src-tauri/`、`crates/`、`agentterm-tui/`、`Cargo.*`、`.github/workflows/*`。
- 未完成（留给后续）：Rust 生产路径 `let _ =` 审计（约 127 处：src-tauri 58 / crates 58 / agentterm-tui 11，优先 `crates/agenttermd/src/process.rs`、`crates/agenttermd/src/rpc/board.rs`、`src-tauri/src/journal.rs`、`src-tauri/src/task_relay/team.rs`、`src-tauri/src/daemon_client.rs`、`crates/agenttermd/src/approval_gate.rs`、`src-tauri/src/lib.rs`、`src-tauri/src/tools.rs`）；`crates/agenttermd/src/workflow_runtime/tests.rs`（2475 行）按场景拆分；`src-tauri/src/autopilot.rs`/`worktree.rs` 测试夹具防碰撞（AtomicUsize 模式，参考 PR #160）；React Profiler 真实桌面基准。PR #163 低危（非阻塞）若复审提出，留待下一轮。本 PR 不宣告 v2.5 或整个项目完成。
