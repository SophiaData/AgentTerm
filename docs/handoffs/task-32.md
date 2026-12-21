# v2.5 第五批 Part6 交接：src/App.tsx 核心展示区块纯结构等价拆解

## 基线与 PR

- Base main: `1c4c3a2d3e2f2de450be5b30e5a4088bf095e8c4`（PR #161 merge；main CI run 50777278968 四项 SUCCESS）。
- Branch: `refactor/v2.5-batch5-app-sections`；Draft PR #162。
- 源码/测试/交接最终 head 以 PR #162 body 为准；交接文档之前的源码 head 为 `0a827d471676ecf3b1bcf0a256660d6181c2d318`；该 head 的线上 CI run `50781962464`：changes SUCCESS、frontend SUCCESS、rust-windows SUCCESS、quality (macos-latest) skipped。
- quality skipped 属 workflow 路径门控（`.github/workflows/quality.yml:39-44,137`）：本批只改 `src/` 与 `docs/`，无 Rust/workflow 变更，macOS gate 按设计跳过；不是失败。
- 改动范围：`src/`（App.tsx、3 个新组件、3 个新组件测试、useAppUpdatesAndRestore.test.ts）与 `docs/`（本文件）。
- 实施经过：agentterm-dev 失败（QUOTA/HTTP 429）、agentterm-dev-ds 失败（NO_ADAPTER），均未留任何改动；由 lead 直接接手实现、提交并仅依据线上 CI 修复。

## 拆分结果

| 文件                           |                行数 | 说明                                                         |
| ------------------------------ | ------------------: | ------------------------------------------------------------ |
| `src/App.tsx`                  | 1600 → 1117（-483） | 原三块 JSX 改为组件调用；`openHistoryRecord` helper 留在 App |
| `src/WorkspaceStartView.tsx`   |                 276 | 原 App.tsx L1139–1399 空态/启动器 + 最近会话                 |
| `src/UpdateRecoveryBanner.tsx` |                 191 | 原 App.tsx L910–1077 更新后恢复面板                          |
| `src/WorkspaceNotices.tsx`     |                 164 | 原 App.tsx L1447–1587 更新提示与 task 通知                   |

### WorkspaceStartView（props 驱动，默认导出）

- 迁出：startError / toolError 错误条、无项目空态与「添加项目」、项目态 CLI 选择（含已安装/未安装/dsh 文案）、启动按钮与 busy/loading 禁用、项目路径、最近会话区（错误/重试、接续对话/再次打开、展开全部/收起、无确认会话禁用及 title、历史说明）、入口边界说明。
- props：`startError`、`toolError`、`selectedProject`、`selectedTool`、`tools`、`toolsLoading`、`launcherBusy`、`projectBusy`、`historyError`、`historyLoading`、`recentHistory`、`closedHistoryCount`、`historyExpanded`、`onSelectTool`、`onStartSession`、`onAddProject`、`onToggleHistory`、`onReloadHistory`、`onOpenHistory`。
- App 传参：`launcher.startError`、`tools.error`、`selectedProject`、`selectedTool`、`tools.tools`、`tools.loading`、`launcher.busy`、`projectBusy`、`history.error`、`history.loading`、`recentHistory`、`closedHistory.length`、`historyExpanded`、`setToolId`、`(project, tool) => void launcher.start(project, tool)`、`() => void projects.add()`、`() => setHistoryExpanded((open) => !open)`、`() => void history.reload()`、`openHistoryRecord`。
- 原历史按钮内联点击逻辑（!reopenTool 提前返回、现有项目查找 + setProjectId、projectFromRecord 回退、resume/cliSessionId/title 透传）迁为 App 的 `openHistoryRecord(record, reopenTool, resume)`；JSX 与 guard 仍在组件内，参数完全相同。

### UpdateRecoveryBanner（props 驱动，默认导出）

- 迁出：加载错误 alert + 重试、恢复标题（targetVersion 文案/回退）、恢复可接续会话按钮及禁用条件（restoringUpdates/launcherBusy/toolsLoading/无可用已安装工具或无确认会话）、暂不恢复、会话列表（label 回退、路径、无确认提示、恢复并继续/新开终端按钮及各自禁用态/参数）、任务工作台/定时任务说明与跳转按钮。
- props：`error`、`recovery`、`restoringUpdates`、`launcherBusy`、`toolsLoading`、`tools`、`onRetry`、`onDismiss`、`onRestoreAll`、`onRestoreOne`、`onOpenBoard`、`onOpenAuto`。App 保留 `updateRecovery.error || updateRecovery.recovery ? <UpdateRecoveryBanner/> : null` 守卫；onOpenBoard/onOpenAuto 内仍先 closeAllRightPanels 再 setActiveSpace("board"/"auto")，与原来一致。

### WorkspaceNotices（props 驱动，默认导出）

- 迁出：`taskNotice || updateNotice` 外层判断留在 App；组件内 updateNotice 的 status/isError alert、downloading、available（channel、版本、notes、activity 警告列表、暂不更新/稍后安装、仅下载安装包（稍后安装）、保存会话并立即更新、立即更新/立即重启并安装）以及 taskNotice 通知与关闭。
- props：`updateNotice`、`taskNotice`、`preparedUpdate`、`onDismissUpdate`、`onDismissTaskNotice`、`onDownloadUpdateOnly`、`onInstallUpdate`。App 传 `setUpdateNotice(null)`、`setTaskNotice(null)`、`void handleDownloadUpdateOnly(status)`、`void handleInstallUpdate(status, allowStopActive)` 的包装回调。

### 保持不变的边界

- 文本、className、ARIA、按钮顺序/disabled 条件、回调参数、`preparedUpdate.downloadUrl === status.downloadUrl` 判定、`describeUpdateActivity` 合并后的 activity 来源、launcherBusy/projectBusy 的 App 派生关系、更新/恢复 hooks 与全部既有 state/effect（含 API 更新通知自动关闭与 Escape 关闭）均未改。
- App 删除仅被迁走 JSX 使用的 import：`historyDisplayTitle`、`historySubtitleText`、`installedToolForRecord`、`badgeLabel`、`detailText`、`describeUpdateActivity`；新增 `SessionHistoryRecord`/`ToolStatus` 类型 import 与 3 个组件 import。

## 单测覆盖与线上验证

- `src/WorkspaceStartView.test.tsx`（439 行，12 tests）：项目态与 CLI 选项/aria-pressed/禁用、选择/启动/忙碌标签、projectBusy/toolsLoading 禁用、无 CLI 文案、无项目空态添加项目、start/tool 错误、历史恢复与再次打开的回调参数及无确认对话禁用、无已安装/缺失工具禁用与 title、busy/loading 禁用、展开/收起阈值、历史加载错误与重新读取、无记录隐藏。
- `src/UpdateRecoveryBanner.test.tsx`（279 行，12 tests）：错误重试、targetVersion 标题与回退、恢复全部（无确认会话/无已安装工具禁用）、单条恢复两种模式、无确认对话禁用恢复并保留新开、无工具双禁用、restoring/launcherBusy/toolsLoading 锁定、任务工作台/Auto 跳转、错误与恢复同显+暂不恢复、空快照无恢复全部。
- `src/WorkspaceNotices.test.tsx`（293 行，10 tests）：status 关闭、error alert/样式、downloading、available 无活动更新安装/暂不更新（参数 false）、阻塞态警告与仅下载/保存并立即更新（参数 true）、prepared 匹配时立即重启并安装/隐藏仅下载、stable 与无 currentVersion/notes、taskNotice 关闭、同时显示两者且关闭互不影响。
- `src/useAppUpdatesAndRestore.test.ts`：14 → 19 tests（+5），补 download_update/install_update/triggerPreparedInstall(get_update_activity) 抛错后的 isError 与状态复位、restoreAllSessions 多会话部分失败仍继续且仅成功者 consume、restoreOneSession resume:false 路径；并给 installing 用例补 `allowStopActive:false` 入参断言；新用例位于 updates describe 内。
- 最终 CI run `50781962464`（head `0a827d4`）：changes / frontend / rust-windows SUCCESS，quality skipped（路径门控）。frontend 摘要：Test Files 54 passed、Tests 520 passed；其中 useAppUpdatesAndRestore.test.ts (19 tests)、WorkspaceStartView.test.tsx (12)、WorkspaceNotices.test.tsx (10)、UpdateRecoveryBanner.test.tsx (12)、useWorkspacePanels.test.ts (5)。rust-windows 的 `pnpm build` 通过。
- 此前失败与修复（全部仅据线上日志）：run `50779640765`（head 6619257）frontend 在 `tsc -p tsconfig.test.json` 报 `WorkspaceNotices.test.tsx(197,7)/(218,7) TS2322: string | null not assignable to string`（PreparedUpdateStatus.downloadUrl 直接用 UpdateStatus.downloadUrl），6400677 改为同 URL 字面量；run `50780355676`（head 6400677）frontend 仅 1 test 失败 `WorkspaceStartView.test.tsx:145 busy.disabled expected true`（测试在 launcherBusy 时未同步传 App 派生的 projectBusy），4dd5713 同步传两个值并追加已安装 CLI 禁用断言；run `50781113775`（head 4dd5713）三绿、54 files / 515 tests；c2affa8 的 run 50781914162 被新 push 取消；0a827d4 的成功 run 为 50781962464。
- 交接文档提交后将以新 head 的最终 CI run 为准（PR body 同步）。

## 验证边界

- 本地仅源码阅读/编辑、已有 Prettier 格式化（以当前 worktree 为 cwd）、git/gh 与只读文本统计；未本地安装依赖、未运行 build/tsc/vitest/lint/eslint；未做真实桌面手测；未生成 target/node_modules/dist（已核实）。
- 所有验证来自线上 GitHub Actions：changes、frontend（typecheck/lint/vitest/contract checks）、rust-windows（Rust checks + pnpm build）；quality 因无 Rust 路径变更被 workflow 正常跳过。

## 未完成项（留待后续）

- `src/App.tsx` 剩余 Sidebar / 会话条等大块 JSX 的继续拆解。
- 全仓剩余生产路径 Rust `let _ =` 审计（约 127 处：`src-tauri/src/` 58、`crates/` 58、`agentterm-tui/` 11；优先 `crates/agenttermd/src/process.rs`、`crates/agenttermd/src/rpc/board.rs`、`src-tauri/src/journal.rs`、`src-tauri/src/task_relay/team.rs`、`src-tauri/src/daemon_client.rs`、`crates/agenttermd/src/approval_gate.rs`、`src-tauri/src/lib.rs`、`src-tauri/src/tools.rs`）。
- `crates/agenttermd/src/workflow_runtime/tests.rs`（2,475 行）按场景拆分。
- `src-tauri/src/autopilot.rs` 与 `src-tauri/src/worktree.rs` 测试夹具防碰撞加固。
- React Profiler 真实桌面性能基准。
- PR #161 的 7 条低危（均非阻塞）未在本批改动，保留为后续观察项。
- 本批不宣称 v2.5 或整个项目已完成。
