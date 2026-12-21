# v2.5 第五批 Part5 交接：src/App.tsx 首刀等价拆解（更新与会话恢复 + 侧栏/右侧抽屉状态 Hook）

## 基线与 PR

- Base main: `17555d9c65f6d619b7443db7e664b885848f71cc`（PR #160 合并）。
- Branch: `refactor/v2.5-batch5-app-hooks`；Draft PR: #161。
- 源码/测试 head: `f6c210e6943db6fe401da38d8266b3d8409dfd6d`；该 head 的线上 CI run `50773796400`：changes SUCCESS、frontend SUCCESS、rust-windows SUCCESS；quality (macos-latest) skipped。
- quality skipped 是 workflow 的路径门控：`.github/workflows/quality.yml:39-44,137` 只在 PR 改到 `src-tauri/`、`crates/`、`agentterm-tui/`、Cargo 或 workflow 时运行 macOS gate；本批只改 `src/` 前端文件、未改任何 Rust 文件，因此按设计跳过，不是失败。
- frontend 日志：Test Files 51 passed、Tests 481 passed；新增 `src/useAppUpdatesAndRestore.test.ts`（14 tests）与 `src/useWorkspacePanels.test.ts`（5 tests）。rust-windows 的 `pnpm build` 通过（说明 TypeScript 编译通过）。
- 首次 run `50773065919`（head caef112）：frontend lint 与 rust-windows build 均因 `src/App.tsx:187` 的未使用局部变量 `hasFileProject` 报错（TS6133 / no-unused-vars）；f6c210e 删除该行后通过 run 50773796400。
- 此 handoff 文档单独提交；最终 head 与对应 CI 以 PR #161 body 为准。
- 过程：agentterm-dev 因 QUOTA(HTTP 429)、agentterm-dev-ds 因 NO_ADAPTER 未产出任何改动；由 lead 接手实现、提交并仅通过线上 CI 验证。

## 拆分结果

原 `src/App.tsx` 1856 行 → 1600 行（-256 行）。新增/变更：

| 文件                                  | 行数 | 职责                                                                                        |
| ------------------------------------- | ---: | ------------------------------------------------------------------------------------------- |
| `src/App.tsx`                         | 1600 | 仅调用两个新 hook 并解构返回，其余 JSX 与逻辑未改                                           |
| `src/useAppUpdatesAndRestore.ts`      |  299 | UpdateNotice 类型、4 个更新/恢复 state、autoRestoreAttempted ref、6 个函数与自动恢复 effect |
| `src/useWorkspacePanels.ts`           |  110 | 10 个侧栏/右侧抽屉 UI 开关 state、hasSidePanel 与 4 个开关函数                              |
| `src/useAppUpdatesAndRestore.test.ts` |  423 | 14 个 Vitest 单测                                                                           |
| `src/useWorkspacePanels.test.ts`      |  117 | 5 个 Vitest 单测                                                                            |

### useAppUpdatesAndRestore

- 迁出原 `src/App.tsx` 的 `UpdateNotice` 类型、`checkingUpdate`/`updateNotice`/`preparedUpdate`/`restoringUpdates` 状态与 `autoRestoreAttempted` ref。
- 迁出 `handleCheckUpdate`、`handleDownloadUpdateOnly`、`handleInstallUpdate`、`triggerPreparedInstall`、`restoreOneSession`、`restoreAllSessions` 及紧随其后的自动恢复 `useEffect`（原 App.tsx 301–514 区域）。
- 入参：`sessions`、`launcherBusy`、`startSession`、`tools`、`toolsLoading`、`projects`、`recovery`、`recoveryLoading`、`consumeRecoverySession`、`setProjectId`。App 传入 `launcher.sessions`、`launcher.busy`、`launcher.start`、`tools.tools`、`tools.loading`、`projects.projects`、`updateRecovery.recovery`、`updateRecovery.loading`、`updateRecovery.consumeSession`、`setProjectId`。
- 逐行迁移：状态更新顺序、错误提示文案（`error instanceof Error ? error.message : String(error)`）、IPC 命令名与参数（check_for_update / get_update_activity / download_update / install_update）、`mergeUpdateActivity`/`projectForRecovery` 调用、`setCheckingUpdate(false)` 时机（含 triggerPreparedInstall 在调用 handleInstallUpdate 前的显式复位与 finally 复位）、恢复的 `resume && !cliSessionId?.trim()`/工具不存在提前返回、`startSession` 参数与 `consumeRecoverySession` 条件、自动恢复 effect 的条件顺序及依赖数组（recoveryLoading、toolsLoading、launcherBusy、restoringUpdates、hasAutoRestorableSession）均保持与原实现一致。

### useWorkspacePanels

- 迁出 10 个 UI 开关状态：`runtimeInspectorOpen`、`sidebarCollapsed`、`filesOpen`、`worktreeOpen`、`botCommsOpen`、`worktreeTarget`、`worktreeReturnsToBoard`、`remoteOpen`、`sidebarOpen`、`narrowLayout`，以及 `hasSidePanel = worktreeOpen || remoteOpen || (filesOpen && hasFileProject)`。
- 逐行迁移 `toggleSidebar`、`closeAllRightPanels`、`toggleRightDrawer`、`openRemoteDrawer`，含原 useCallback 依赖数组（[narrowLayout]、[]、[activeSpace, closeAllRightPanels, hasFileProject, hasSidePanel, runtimeInspectorOpen]）。
- 入参 `activeSpace`、`hasFileProject`；返回全部状态/setter、hasSidePanel 与 4 个函数。App 仍保留 matchMedia 窄屏 effect 与 bot comms 自动关闭 effect（调用 hook 返回的 setter），行为未改；`openWorktreeReview`/`closeWorktreeReview` 仍在 App，使用 hook 返回的 setter。

## 测试覆盖

- `useWorkspacePanels.test.ts`（5）：宽屏折叠 sidebarCollapsed / 窄屏切 sidebarOpen 的 toggleSidebar；workflow 下 botCommsOpen 切换、runtimeInspector 优先关闭、hasSidePanel 时 closeAllRightPanels 全清；有文件项目时打开 worktree 槽并清 worktreeTarget/worktreeReturnsToBoard；openRemoteDrawer 清 files/worktree/target/returnsToBoard 且不改 botCommsOpen（与原实现一致）；filesOpen 的 hasSidePanel 依赖 hasFileProject。
- `useAppUpdatesAndRestore.test.ts`（14）：无更新时状态提示；available 时合并前端 running sessions 的 activity；check 失败错误提示；下载 prepared 记录；install blocked/installing 两种结果；prepared install 有活动工作 blocked、无活动工作 allowStopActive:false；restoreOneSession 成功（resume+cliSessionId、setProjectId、consumeRecoverySession）；无效 resume/缺工具不启动；restoreAllSessions 无 snapshot 返回；自动恢复在 loading 解除后仅触发一次；缺 cliSessionId 不自动恢复。

## 验证边界

- 本地仅源码阅读/编辑、已有 prettier 格式化、git/gh 与只读文本统计；未本地安装依赖、未运行 build/tsc/vitest/lint；未做真实桌面手测；无 target/node_modules/dist。
- 全部验证走线上 GitHub Actions：run 50773796400 的 changes/frontend/rust-windows SUCCESS，quality skipped 属上述路径门控（纯前端，无 Rust 变更）。
- 首次 run 50773065919 因 App.tsx 未使用局部变量 hasFileProject 失败，f6c210e 删除后通过。
- 本批是纯结构等价重构；无 JSX/视觉/交互行为变更，未新增真实桌面手测。

## 未完成项（留待后续）

- `src/App.tsx` 剩余大块 JSX 拆解（Part 6）。
- 全仓剩余生产路径 Rust `let _ =` 审计（约 127 处：`src-tauri/src/` 58、`crates/` 58、`agentterm-tui/` 11；优先审计 `crates/agenttermd/src/process.rs`、`crates/agenttermd/src/rpc/board.rs`、`src-tauri/src/journal.rs`、`src-tauri/src/task_relay/team.rs`、`src-tauri/src/daemon_client.rs`、`crates/agenttermd/src/approval_gate.rs`、`src-tauri/src/lib.rs`、`src-tauri/src/tools.rs`）。
- `crates/agenttermd/src/workflow_runtime/tests.rs`（2,475 行）按场景拆分。
- `src-tauri/src/autopilot.rs` 与 `src-tauri/src/worktree.rs` 测试夹具防碰撞加固。
- React Profiler 真实桌面性能基准。
- 本批不宣称 v2.5 或整个项目已完成。
