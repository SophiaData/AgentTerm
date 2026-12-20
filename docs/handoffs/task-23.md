# v2.5 阶段 2：PR #153 复审微瑕、workflow_runtime 护栏与拆分、sessions 拆分、看板详情热路径（task-23）

- Base `main` `60d66d54c9b0d1c7644fe4159c3a595562705826`（PR #153 合并提交）；分支 `feat/v2.5-batch2-workflow-runtime`；Draft PR。
- 行数口径：`split("\n").length - 1`（含末尾换行），与 `docs/handoffs/task-22.md` 一致。
- 本批范围：PR #153 复审 2 处微瑕 + `workflow_runtime` 状态机护栏与三向拆分 + `sessions.rs` 拆分 + `BoardDetailDrawer` 前端热路径 + `togglePolicy` 乐观更新竞态修复。
- 提交（`git log --oneline 60d66d5..HEAD`）：`99b2168` 微瑕、`6bc40ee` 护栏测试、`7b9b63f` workflow_runtime 拆分、`576e63a` sessions 拆分、`8496015` 看板详情热路径、`ffe8967` togglePolicy 修复。

## 1. PR #153 复审 2 处微瑕（`99b2168`）

- `src/board/useWorkflowWorkspace.ts`：窗口租约提示（`windowLeaseHint*`）清理/过滤及 `reconcileWindowLeases` 启动，原条件是 `!boardIsStale && !automationIsStale`，现改为只看 `!automationIsStale`——该提示只由 automation 快照派生，board 迟到不应冻结它；`boardIsStale` 仍用于 `appliedBoardRevisionRef` 与 `setSnapshot`。
- `src-tauri/src/task_ledger/codec.rs:92`：`pub(super) fn checksum` → 私有 `fn checksum`（仅本模块 codec 内部使用）。
- 新增 `WorkflowWorkspace.test.tsx` 第 20 条：`clears and rebuilds the window-lease hint from fresh automation even when the board part is stale`。场景：board 回退到 rev 4 而 automation rev 5/6/7 前进，断言旧提示被清、由新快照重建（`run-other`），且不为旧 orphan 触发 per-run lookup。
- 变异验证：把两处条件改回 `!boardIsStale && !automationIsStale` → 新测试在 `expect(screen.queryByText("run-hinted", { selector: "strong" })).toBeNull()` 失败；恢复后 20 passed。

## 2. workflow_runtime 状态机护栏（`6bc40ee`）

先补测试、后拆分。`crates/agenttermd/src/workflow_runtime/tests.rs` 1857 → 2475 行，17 → 21 条测试（新增 4 条真实脚本+SQLite 的驱动循环/注册表测试）：

| 新测试                                                                            | 锁定的行为                                                                                                                                                                                                                                                                                                          |
| --------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `retained_lease_pause_stops_the_drive_loop_before_recording_a_late_result`        | Coder 运行中执行 `pause_workflow_keeping_lease`（WORKER_TERMINATION_FAILED）：暂停但租约保留；随后 Coder 正常退出并产生提交，drive loop 必须在结果落库前的租约/运行检查处停住——`pause_reason` 不被覆盖、`current_loop/current_turns/decision_repair_attempts/updated_at` 不变、租约仍保留、没有 `ReviewLoop` 通信。 |
| `stop_worker_registration_keeps_the_registration_when_the_child_lock_is_poisoned` | 子进程 `ManagedChild` 锁被毒化时 `stop_worker_registration` 返回 false、worker 注册保留（`active_workers=1`），留给后续终止重试；不得误判为已停止。                                                                                                                                                                 |
| `wait_worker_returns_stopping_after_shutdown_without_waiting_for_the_deadline`    | `board.shutdown()` 后即使 wall deadline 还很远，`wait_worker` 也立即走 `WorkerWait::Stopping` 分支（<2s）。                                                                                                                                                                                                         |
| `invalid_reviewer_output_pauses_the_run_after_the_repair_budget`                  | 连续 2 次无法解析为强决策的 Reviewer 输出：第 1 次修复、第 2 次触发 `INVALID_REVIEW_DECISION` 熔断并释放租约（`decision_repair_attempts=2`、reviewer 只被调用 2 次、有 `decision_repair` 通信）。                                                                                                                   |

验证：`cargo test -p agenttermd --lib workflow_runtime::tests` → 21 passed。

## 3. workflow_runtime 三向拆分（`7b9b63f`）

| 文件                                                        |           行数 | 职责                                                                                                                                   |
| ----------------------------------------------------------- | -------------: | -------------------------------------------------------------------------------------------------------------------------------------- |
| `workflow_runtime/mod.rs`                                   |            296 | 公开入口（`start_coder`/`start_coder_run`/`handle_thread_start_failure`）、`RunContext`、`fail_start`、协调与常量                      |
| `workflow_runtime/driver.rs`                                |            506 | 状态机驱动：`drive_run`、`run_reviewer_loop`、`ReviewArtifacts`（Drop 清理）、`pause`、worker key                                      |
| `workflow_runtime/worker.rs`                                |            461 | worker 生命周期：角色命令/程序解析、`spawn_coder`/`spawn_reviewer`、`wait_worker`、`stop_worker_registration`、诊断输出路径与有界 tail |
| `workflow_runtime/review.rs`                                |             87 | Reviewer 输出：`ReviewEnvelope`、`parse_review_envelope`、终端控制序列剥离、`provider_label`、`truncate_chars`                         |
| `workflow_runtime/tests.rs`                                 |           2475 | 既有测试（未改动语义，仅随 fmt）                                                                                                       |
| `workflow_runtime/{approval_gate,checkpoint,rate_limit}.rs` | 377 / 149 / 76 | 本批未动                                                                                                                               |

- 纯搬移：原 `mod.rs` 的 import 块保留，子模块 `use super::*;`；移动项只加 `pub(super)`（及 `SpawnedWorker`/`ResolvedProgram` 字段），新增模块文档。
- 归一化逐行比较（去 `pub(super)`、去新增 `use super::*;`/模块声明/文档行）：与原 1308 行逐行一致，唯一差异是 `worker_key_for` 的签名被 rustfmt 重排。
- 验证：`cargo check -p agenttermd --all-targets`；`cargo clippy -p agenttermd --all-targets -- -D warnings -A clippy::chunks-exact-to-as-chunks`；`cargo test -p agenttermd --lib workflow_runtime::tests` → 21 passed。

## 4. sessions.rs 三向拆分（`576e63a`）

| 文件                                                | 行数 | 职责                                                                                                                                                                           |
| --------------------------------------------------- | ---: | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `src-tauri/src/sessions/mod.rs`（原 `sessions.rs`） | 3317 | 类型/常量、`SessionWriter` 写队列、PTY 会话结构、`SessionManager` 与 Tauri 命令、内联 `mod tests`                                                                              |
| `src-tauri/src/sessions/cli_history.rs`             |  411 | CLI 会话历史查找：`CliSessionStores`、claude/codex/agy 候选读取、`resolve_missing_cli_sessions`、`resolve_single_session_on_exit`                                              |
| `src-tauri/src/sessions/pty_process.rs`             |  508 | PTY 进程后端：`build_pty_command`、`spawn_pty`、`Utf8Stream`/转义序列/`pump_reader`、`WinJob`、`kill_process_group`、`terminate_child`、`wait_for_drain`、`SessionReservation` |

- `git mv sessions.rs sessions/mod.rs` + 两个新子模块；私有项加 `pub(super)`，原 `pub`/`pub(crate)` 可见性保持；`mod.rs` 保留 `pub(crate) use pty_process::{strip_windows_verbatim, WinJob, kill_process_group}`（按平台 `#[cfg]` 门控）以保持 `crate::sessions::*` 外部路径不变。
- 等价性：把三份新文件按原文件顺序拼回，归一化空白、`pub(super)`、尾部追加逗号后与 HEAD 原文逐字节相等（101 991 chars）。
- 验证：`cargo check -p agentterm --all-targets` 零 warning；`cargo test -p agentterm --lib sessions::tests` → 48 passed, 1 ignored；`cargo clippy -p agentterm --all-targets -- -D warnings -A clippy::chunks-exact-to-as-chunks -A clippy::needless_range_loop` 通过（`needless_range_loop` 是本机 rustc 在未改动的 `scheduled_tasks/schedule.rs:57` 的既有告警，CI 用的工具链另见 PR checks）。

## 5. 前端热路径：BoardDetailDrawer（`8496015`）

- 新增 `src/board/boardDetailModel.ts`（62 行）：纯派生 `deriveBoardDetailView(task, worktrees, attempts)` → `{ activeAttempt, coderAttempt, coderWorktree, needsHumanAction, showReviewerActions, activeWorktreeIds }`；`pickCommentWorktree(worktrees, preferredId, activeAttempt)`。
- `BoardDetailDrawer.tsx`（729 → 739 行）：派生值 `useMemo`；`handleKeyDown`、`openCommentForm`、`openComment` 改 `useCallback`；`WorkflowGraphView` 直接接收 `onOpenWorktree`（去掉每次渲染新建的箭头函数）；组件改 `export default memo(...)`。
- `BoardTimeline.tsx`、`WorkflowGraphView.tsx`：改 `memo(BoardTimeline)` / `memo(WorkflowGraphView)` 默认导出；`BoardPanel.tsx`：`onOpenWorktree`/`onClose` 提为 `useCallback`（依赖 `selectedTask`、`selectTask`、`onOpenWorktreeReview`），使 `BoardPanel` 的 loading/error/feedback 等无关状态变化不再重渲染抽屉。
- 新增 `src/board/boardDetailModel.test.ts`（149 行 / 6 条）：Active Coder 只认 Running、Reviewer 动作与 `InReview`、`isAwaitingHumanReview`、attempt 回退最后一个、archived worktree 排除、`pickCommentWorktree` 四级回退与空列表。
- 行为不变由现有 BoardPanel 18 条 + WorkflowGraphView 4 条 + 全套 `src/board` 56 passed 兜底；未做渲染次数基准，`memo` 收益不是实测数字。

## 6. togglePolicy 乐观更新与 revision 守卫（`ffe8967`）

- 缺陷（复核 task-22 §2.4 的既有低危项）：`togglePolicy` 先乐观 `setAutomation`（revision 不变），随后一个被 revision 守卫接受的 `load()` 响应（revision 相同或更高）仍带着 mutation 落库前的 `policies`，`setAutomation` 会接受它并把复选框翻回去，直到 `workflow_set_comm_policy` 返回才恢复。
- 修复：新增 `pendingPolicyRef` 保存进行中的乐观 policy；`load()` 的 `setAutomation` updater 在接受快照后把 pending policy 覆盖到 `policies`（按 fromRole/toRole/edgeType 匹配，`isSamePolicy` 助手统一三处比较）；成功回调先清 ref 再写服务端 `updated`，失败回调清 ref 并回滚到点击前的 `policy`。
- 回归测试（`WorkflowWorkspace.test.tsx` 第 21 条）：`keeps an in-flight optimistic policy flip when a refresh lands before the mutation resolves`——点击复选框变 false，mutation 挂起；点「刷新」拉回同一 revision 的 `allowed: true` automation；断言刷新完成后仍为 false，随后 mutation resolve 仍为 false。
- 变异验证：临时把 `pendingPolicy` 置空（去掉 overlay）→ 新测试在 `expect(checkbox.checked).toBe(false)` 失败（Received true）；恢复后 `WorkflowWorkspace.test.tsx` 21 passed、`src/board` 56 passed、`pnpm lint` / `pnpm typecheck` / `pnpm format:check` 通过。

## 7. 验证汇总

- Rust：`cargo test -p agenttermd --lib workflow_runtime::tests` 21 passed；`cargo test -p agentterm --lib sessions::tests` 48 passed / 1 ignored；`cargo check -p agenttermd --all-targets`、`cargo check -p agentterm --all-targets` 零 warning；`cargo fmt --all -- --check` 通过。
- 前端：`pnpm exec vitest run src/board` → 5 files / 56 passed；`pnpm lint`、`pnpm typecheck`、`pnpm format:check` 通过。
- 本批新增测试：`workflow_runtime` +4、`boardDetailModel` +6、`WorkflowWorkspace` +2（第 20 条微瑕回归、第 21 条 togglePolicy 竞态）＝ 12 条。
- 未本地运行：`cargo test --workspace`、`pnpm build`（按约定交给 CI 的 `Project quality` 四项）。CI 结果见 PR body。

## 8. 剩余排序（task-22 体检表更新）

| 排序 | 候选                                                   | 状态                                                                                   |
| ---: | ------------------------------------------------------ | -------------------------------------------------------------------------------------- |
|    1 | `task_document` 纯校验拆出                             | task-22 已实施                                                                         |
|    2 | `task_ledger` codec 拆出 + checksum 收私有             | task-22 已实施；task-23 收私有                                                         |
|    3 | `workflow_runtime` 护栏 + 三向拆分                     | **task-23 已实施**（`approval_gate`/`checkpoint`/`rate_limit` 保留原样）               |
|    4 | `sessions.rs` 拆分                                     | **task-23 已实施**（`cli_history` + `pty_process`）                                    |
|    5 | `repository.rs` 按表域/查询写入拆分                    | 未实施（高风险：事务边界/SQLite 锁语义）                                               |
|    6 | `task_relay.rs` `run_observed` 状态机 / team 路径      | 未实施（真实子进程 + 恢复）                                                            |
|    7 | `acp.rs` 协议编解码 / 进程生命周期 / 事件              | 未实施                                                                                 |
|    8 | `task_commands.rs` `TaskLedgerState` 拆内部模块 + 薄壳 | 未实施                                                                                 |
|    9 | `TaskWorkbench.tsx` 面板子组件 + memo/useMemo          | 未实施                                                                                 |
|   10 | `App.tsx` 全局状态拆 hooks                             | 未实施                                                                                 |
|   11 | `BoardDetailDrawer` / `AcpComposer` 子组件拆分         | task-23 已实施 `BoardDetailDrawer` 派生模型 + memo/useCallback（`AcpComposer` 未实施） |
|   12 | `workflow_runtime` 其余子模块、`Rust let _ =` 审计等   | 未实施（下批）                                                                         |

## 9. 已知边界

- workflow_runtime / sessions 拆分均为搬移：等价性依据是「原文文本归一化后一致 + 编译零 warning + 对应模块单测 + clippy」；未逐条跑全部调用方集成场景（交给 CI rust-windows / macOS 与 daemon 集成测试）。
- sessions 的新模块可见性以 `pub(super)` 为主，`mod.rs` 的 `pub(crate) use pty_process::*`（cfg 门控）维持 `acp.rs` 对 `WinJob` / `kill_process_group` / `strip_windows_verbatim` 的原路径。
- 前端 `memo` 只做了结构与回调稳定性改造，未做 React Profiler/渲染计数基准；`BoardDetailDrawer` 的 JSX 结构未拆子组件（只拆了纯派生模型），表单 JSX 仍在原组件内。
- `pnpm lint`/`typecheck` 只覆盖 `src`；Rust 全量 clippy 本机受既有 `needless_range_loop`（未改动文件）影响，CI 结果以 PR checks 为准。
