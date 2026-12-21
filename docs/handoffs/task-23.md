# v2.5 阶段 2：PR #153 复审微瑕、workflow_runtime 护栏与拆分、sessions 拆分、看板详情热路径（task-23）

- Base `main` `60d66d54c9b0d1c7644fe4159c3a595562705826`（PR #153 合并提交）；分支 `feat/v2.5-batch2-workflow-runtime`；Draft PR。
- 行数口径：`split("\n").length - 1`（含末尾换行），与 `docs/handoffs/task-22.md` 一致。
- 本批范围：PR #153 复审 2 处微瑕 + `workflow_runtime` 状态机护栏与三向拆分 + `sessions.rs` 拆分 + `BoardDetailDrawer` 前端热路径 + `togglePolicy` 乐观更新竞态修复 + PR #154 首轮复审修复（§10）。
- 提交（`git log --oneline 60d66d5..HEAD`）：`99b2168` 微瑕、`6bc40ee` 护栏测试、`7b9b63f` workflow_runtime 拆分、`576e63a` sessions 拆分、`8496015` 看板详情热路径、`ffe8967` togglePolicy 修复、`33e58e8` togglePolicy 同步互斥、`44b1d00` BoardPanel 抽屉 props 稳定、`2d322b3` Rust 可见性收紧。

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
| `workflow_runtime/driver.rs`                                |            501 | 状态机驱动：`drive_run`、`run_reviewer_loop`、`ReviewArtifacts`（Drop 清理）、`pause`、worker key                                      |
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
| `src-tauri/src/sessions/cli_history.rs`             |  409 | CLI 会话历史查找：`CliSessionStores`、claude/codex/agy 候选读取、`resolve_missing_cli_sessions`、`resolve_single_session_on_exit`                                              |
| `src-tauri/src/sessions/pty_process.rs`             |  508 | PTY 进程后端：`build_pty_command`、`spawn_pty`、`Utf8Stream`/转义序列/`pump_reader`、`WinJob`、`kill_process_group`、`terminate_child`、`wait_for_drain`、`SessionReservation` |

- `git mv sessions.rs sessions/mod.rs` + 两个新子模块；先给被移出的项加 `pub(super)`，task-24 再把只在子模块内部使用的项收为私有（§10.3），原 `pub`/`pub(crate)` 可见性保持；`mod.rs` 保留 `pub(crate) use pty_process::{strip_windows_verbatim, WinJob, kill_process_group}`（按平台 `#[cfg]` 门控）以保持 `crate::sessions::*` 外部路径不变。
- 等价性：把三份新文件按原文件顺序拼回，归一化空白、`pub(super)`、尾部追加逗号后与 base 的 `sessions.rs` 原文相等（`152 946` 个 Unicode code point；JS `length` 为 152 950，原稿误写 101 991）。task-24 收私有后重做同一归一化比对，三段仍相等。
- 验证：`cargo check -p agentterm --all-targets` 零 warning；`cargo test -p agentterm --lib sessions::tests` → 48 passed, 1 ignored；`cargo clippy -p agentterm --all-targets -- -D warnings -A clippy::chunks-exact-to-as-chunks -A clippy::needless_range_loop` 通过（`needless_range_loop` 是本机 rustc 在未改动的 `scheduled_tasks/schedule.rs:57` 的既有告警，CI 用的工具链另见 PR checks）。

## 5. 前端热路径：BoardDetailDrawer（`8496015`）

- 新增 `src/board/boardDetailModel.ts`（62 行）：纯派生 `deriveBoardDetailView(task, worktrees, attempts)` → `{ activeAttempt, coderAttempt, coderWorktree, needsHumanAction, showReviewerActions, activeWorktreeIds }`；`pickCommentWorktree(worktrees, preferredId, activeAttempt)`。
- `BoardDetailDrawer.tsx`（729 → 739 行）：派生值 `useMemo`；`handleKeyDown`、`openCommentForm`、`openComment` 改 `useCallback`；`WorkflowGraphView` 直接接收 `onOpenWorktree`（去掉每次渲染新建的箭头函数）；组件改 `export default memo(...)`。
- `BoardTimeline.tsx`、`WorkflowGraphView.tsx`：改 `memo(BoardTimeline)` / `memo(WorkflowGraphView)` 默认导出；`BoardPanel.tsx`：`onOpenWorktree`/`onClose` 提为 `useCallback`（依赖 `selectedTask`、`selectTask`、`onOpenWorktreeReview`）。让 `BoardPanel` 的 loading/error/feedback 等无关状态变化不再重渲染抽屉，还需要 task-24 的 `mutate` 稳定化与空数组常量（§10.2）；`busy` 变化时 `mutate` 因依赖变化，抽屉仍会重渲染。
- 新增 `src/board/boardDetailModel.test.ts`（149 行 / 6 条）：Active Coder 只认 Running、Reviewer 动作与 `InReview`、`isAwaitingHumanReview`、attempt 回退最后一个、archived worktree 排除、`pickCommentWorktree` 四级回退与空列表。
- 行为不变由现有 BoardPanel 18 条 + WorkflowGraphView 4 条 + 全套 `src/board` 60 passed 兜底；没有 React Profiler 基准，`memo` 收益不是实测数字，只有 §10.2 的抽屉渲染计数回归。

## 6. togglePolicy 乐观更新与 revision 守卫（`ffe8967`）

- 缺陷（复核 task-22 §2.4 的既有低危项）：`togglePolicy` 先乐观 `setAutomation`（revision 不变），随后一个被 revision 守卫接受的 `load()` 响应（revision 相同或更高）仍带着 mutation 落库前的 `policies`，`setAutomation` 会接受它并把复选框翻回去，直到 `workflow_set_comm_policy` 返回才恢复。
- 修复：新增 `pendingPolicyRef` 保存进行中的乐观 policy；`load()` 的 `setAutomation` updater 在接受快照后把 pending policy 覆盖到 `policies`（按 fromRole/toRole/edgeType 匹配，`isSamePolicy` 助手统一三处比较）；成功回调先清 ref 再写服务端 `updated`，失败回调清 ref 并回滚到点击前的 `policy`。
- 回归测试（`WorkflowWorkspace.test.tsx` 第 21 条）：`keeps an in-flight optimistic policy flip when a refresh lands before the mutation resolves`——点击复选框变 false，mutation 挂起；点「刷新」拉回同一 revision 的 `allowed: true` automation；断言刷新完成后仍为 false，随后 mutation resolve 仍为 false。
- 变异验证：临时把 `pendingPolicy` 置空（去掉 overlay）→ 新测试在 `expect(checkbox.checked).toBe(false)` 失败（Received true）；恢复后 `WorkflowWorkspace.test.tsx` 21 passed、`src/board` 56 passed、`pnpm lint` / `pnpm typecheck` / `pnpm format:check` 通过。
- 该版只有 React state `policyBusy` 守卫且先结算者无条件清 overlay；同帧重入的缺口在 §10.1 补上（`33e58e8`）。

## 7. 验证汇总

- Rust：`cargo test -p agenttermd --lib workflow_runtime::tests` 21 passed；`cargo test -p agentterm --lib sessions::tests` 48 passed / 1 ignored；`cargo check -p agenttermd --all-targets`、`cargo check -p agentterm --all-targets` 零 warning；`cargo fmt --all -- --check` 通过。
- 前端：`pnpm exec vitest run src/board` → 6 files / 60 passed；`pnpm lint`、`pnpm typecheck`、`pnpm format:check` 通过。
- 本批新增测试：`workflow_runtime` +4、`boardDetailModel` +6、`WorkflowWorkspace` +4（第 20 条微瑕回归、第 21 条 togglePolicy 竞态、第 22/23 条 task-24 单飞互斥）、`BoardPanel.memo` +2 ＝ 16 条。
- 未本地运行：`cargo test --workspace`、`pnpm build`（按约定交给 CI 的 `Project quality` 四项）。CI 结果见 PR body。

## 8. 剩余排序（task-22 体检表更新）

| 排序 | 候选                                                   | 状态                                                                                                   |
| ---: | ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------ |
|    1 | `task_document` 纯校验拆出                             | task-22 已实施                                                                                         |
|    2 | `task_ledger` codec 拆出 + checksum 收私有             | task-22 已实施；task-23 收私有                                                                         |
|    3 | `workflow_runtime` 护栏 + 三向拆分                     | **task-23 已实施**（`approval_gate`/`checkpoint`/`rate_limit` 保留原样）                               |
|    4 | `sessions.rs` 拆分                                     | **task-23 已实施**（`cli_history` + `pty_process`）                                                    |
|    5 | `repository.rs` 按表域/查询写入拆分                    | **task-25 已实施**（`repository/` 表域子模块）                                                         |
|    6 | `task_relay.rs` `run_observed` 状态机 / team 路径      | **task-25 已实施**（`task_relay/` 职责子模块）                                                         |
|    7 | `acp.rs` 协议编解码 / 进程生命周期 / 事件              | 未实施                                                                                                 |
|    8 | `task_commands.rs` `TaskLedgerState` 拆内部模块 + 薄壳 | 未实施                                                                                                 |
|    9 | `TaskWorkbench.tsx` 面板子组件 + memo/useMemo          | **task-25 已实施**（`TaskCard`/`PlanForm`/`QueueList`/`TeamReplyForm`/`taskCardModel`/`useTeamReply`） |
|   10 | `App.tsx` 全局状态拆 hooks                             | 未实施                                                                                                 |
|   11 | `BoardDetailDrawer` / `AcpComposer` 子组件拆分         | task-23 已实施 `BoardDetailDrawer` 派生模型 + memo/useCallback（`AcpComposer` 未实施）                 |
|   12 | `workflow_runtime` 其余子模块、`Rust let _ =` 审计等   | 未实施（下批）                                                                                         |

## 9. 已知边界

- workflow_runtime / sessions 拆分均为搬移：等价性依据是「原文文本归一化后一致 + 编译零 warning + 对应模块单测 + clippy」；未逐条跑全部调用方集成场景（交给 CI rust-windows / macOS 与 daemon 集成测试）。
- sessions / workflow_runtime 的新子模块只保留父模块或兄弟模块实际用到的 `pub(super)`；仅本模块内部使用的已在 task-24 收为私有（§10.3）。`mod.rs` 的 `pub(crate) use pty_process::*`（cfg 门控）维持 `acp.rs` 对 `WinJob` / `kill_process_group` / `strip_windows_verbatim` 的原路径。
- 前端 `memo` 做了结构与回调稳定性改造，未做 React Profiler 基准；有 `BoardPanel.memo.test.tsx` 的抽屉渲染计数回归（§10.2）。`BoardDetailDrawer` 的 JSX 结构未拆子组件（只拆了纯派生模型），表单 JSX 仍在原组件内。
- `pnpm lint`/`typecheck` 只覆盖 `src`；Rust 全量 clippy 本机受既有 `needless_range_loop`（未改动文件）影响，CI 结果以 PR checks 为准。

## 10. PR #154 首轮复审修复（task-24）

复审结论：改后合并 0 高危 / 2 中危 / 6 低危。中危两条与可顺手处理的低危项在本节；其余低危留债见 §10.5。

### 10.1 togglePolicy 同帧互斥与 overlay 归属（`33e58e8`）

- 缺陷：`policyBusy` 只是 React state，重渲染前仍是 `null`；同一帧里的第二次 `togglePolicy`（另一条策略，或同一复选框的第二次点击）仍会继续发写请求并覆盖 `pendingPolicyRef.current`，先结算的那次还无条件清空 ref、`setPolicyBusy(null)`，把仍在飞行的第一次的 overlay 与忙碌态一起清掉。
- 修复（`useWorkflowWorkspace.ts`，576 行）：新增 `policyBusyRef` 作同步互斥——在算 key / 乐观更新之前 `if (policyBusyRef.current || policyBusy) return; policyBusyRef.current = true;`；`finally` 里无条件 `policyBusyRef.current = false`（仅 `setPolicyBusy(null)` 受 `guard.active` 门控，卸载后也不留锁）；成功、失败两条路径都只在 `pendingPolicyRef.current === optimistic` 时清 ref；成功分支用 `isSamePolicy(item, updated)` 匹配后写入服务端返回值；`load()` 的 `setAutomation` updater 在 `nextAutomation.revision < current.revision` 时整体 `return current`，不再重建对象，也不会重算/冲掉已接受的 pending overlay。
- 回归测试（`WorkflowWorkspace.test.tsx` 第 22、23 条，+2）：
  - 22 `keeps a policy update single-flight through rapid clicks and releases the lock after settlement`：UI 层连续点三次（策略 A → 策略 B → 策略 A）只发 1 次 `workflow_set_comm_policy`（A 的 `allowed:false`）；两个复选框均 disabled；点「刷新」拉回旧 `allowed:true` 时 A 仍为 false、B 仍为 true；A resolve（`updatedAt:5`）后锁释放，再点 B 能发出第 2 次请求并生效。
  - 23 `blocks a same-tick second togglePolicy before React re-renders and keeps the first flight's overlay`：`renderHook` 在同一个渲染闭包里同步调 `togglePolicy(A)`、`togglePolicy(B)`、`togglePolicy(A)`，断言只调用 1 次（A 的 `allowed:false`）、`policyBusy === "REVIEWER_SNAPSHOT:CODER:review_loop"`、A 已乐观翻 false 而 B 仍 true；`await load(true)` 拉回旧快照后 overlay 仍在（只读 1 次新 automation）；resolve 后 `policyBusy === null`、A `updatedAt:5`、B 未变；锁释放后再切 B 成功。
  - 变异：把守卫改回只查 `policyBusy` → 第 23 条在 `expect(policyCalls).toHaveLength(1)` 处收到 3 而失败；恢复后 23 条全过。第 22 条是 UI 流程覆盖（React 第一次 click 后用 `act` 已同步重渲染并禁用复选框，所以它在无 ref 时也通过），锁定同帧互斥的是第 23 条。

### 10.2 BoardPanel 抽屉 props 引用稳定（`44b1d00`）

- 缺陷：`BoardPanel` 传给 `<BoardDetailDrawer mutate={mutate} />` 的 `mutate` 是每次渲染新建的普通函数；`selectedWorktrees/Attempts/Comments/Events` 的 `?? []` / `: []` 也每次新建数组 → `memo(BoardDetailDrawer)` 浅比较失败，loading/error/feedback 等无关渲染仍重渲染抽屉。
- 修复（`BoardPanel.tsx`，542 行）：`mutate` 改 `useCallback(async (...) => {...}, [busy, applySnapshot])`；新增模块级 `EMPTY_WORKTREES` / `EMPTY_ATTEMPTS` / `EMPTY_COMMENTS` / `EMPTY_EVENTS` 四个常量作空列表回退。`busy` 是并发 mutation 守卫的依赖（`busy` 变化时 `mutate` 变化、抽屉重渲染是有意的），`applySnapshot` 本身是稳定 `useCallback`。
- 新增 `src/board/BoardPanel.memo.test.tsx`（254 行 / 2 条）：`vi.mock("./BoardDetailDrawer")` 用 `React.memo` 包真实抽屉并计数提交渲染（与真实导出的 `memo(BoardDetailDrawer)` 同一浅比较语义）；用 deferred 的第二次 `board_snapshot` 让「刷新看板」停在「读取中…」以观察 loading 翻转。
  - `does not re-render the drawer while a manual refresh only toggles loading`：打开详情后点「刷新看板」，loading 中与刷新完成（同快照签名）`drawerRenders` 不增，`mutate` 引用不变。
  - `keeps the empty-list and mutate props by reference for a task without rows`：空 worktrees/attempts/comments/events 时四个数组与 `mutate` 在刷新前后引用相等且抽屉不重渲染。
  - 变异：`mutate` 依赖加 `loading` → 两条都失败（`drawerRenders` 2≠1）；把回退常量换回内联 `[]` → 第 2 条失败；恢复后 2 passed。

### 10.3 收紧本轮拆分的 `pub(super)`（`2d322b3`）

- `workflow_runtime` 10 个符号 / 11 处定义收为模块私有：`driver.rs` 的 `ReviewArtifacts`、`run_reviewer_loop`、`worker_key_for`；`worker.rs` 的 `RoleInvocation`、`role_command`、`is_cmd_program`（Windows 与非 Windows 两个 `cfg` 定义）、`worker_stderr_path`、`worker_path`；`review.rs` 的 `ReviewEnvelope`、`truncate_chars`。
- `sessions` 13 处收为私有：`cli_history.rs` 8 个函数（`normalize_comparable_path`、`encode_claude_project_dir`、`parse_rfc3339_ms`、`system_time_ms`、`read_claude_session_candidates`、`collect_codex_files`、`read_codex_session_candidates`、`read_agy_session_candidates`）；`pty_process.rs` 的 `windows_console_codepage_utf8`、`escape_sequence_complete`、`find_escape_end` 与 `Utf8Stream.pending`、`WinJob.handle` 两个字段。两个子模块文件头注释从 “visibility widened to `pub(super)` only” 改为“只在本文件用的保持私有、共享的才是 `pub(super)`”。
- 仍保留 `pub(super)`：`resolve_on_path`、`strip_terminal_sequences` 被 `approval_gate.rs` 经 `use super::*` 使用，不能收（复审提示的待收清单含这两个，实际不可行）；`drive_run`/`pause`/`worker_key`/`SpawnedWorker`/`ResolvedProgram` 字段、`spawn_coder`/`spawn_reviewer`/`resolve_program`/`wait_worker`/`stop_worker_registration`/`reviewer_output_path`/`reviewer_stderr_path`/`read_bounded_tail`/`now_millis`/`parse_review_envelope`/`provider_label` 由父模块或 `driver.rs`/`tests.rs` 使用；sessions 的 `has_utf8_locale`、`Utf8Stream::push`/`finish` 由 `mod.rs` 的 `tests` 使用，`build_pty_command`、`pump_reader`、`terminate_child`、`wait_for_drain`、`SessionReservation` 及其字段、`strip_windows_verbatim`、`kill_process_group`、`WinJob` 由 `mod.rs` 使用。
- 验证：`cargo fmt --all -- --check`；`cargo check -p agenttermd --all-targets`、`cargo check -p agentterm --all-targets` 零 warning；两个 crate 的 `cargo clippy ... -D warnings`（allow 列表同 §7）通过；`workflow_runtime::tests` 21 passed；`sessions::tests` 48 passed / 1 ignored。收私有后重做归一化比对：三段文本仍与 base 的 `sessions.rs` 对应切片相等。

### 10.4 文档与 PR body 修正

- `BoardTimeline.tsx` 基线实为 118 行（现 121，旧 §5 与 PR body 误写 121→121）；`driver.rs` 收私有后 fmt 重排为 501 行（原 506），`cli_history.rs` 为 409 行（原 411）。
- sessions 原文为 `152 946` 个 Unicode code point（JavaScript `length` 152 950），旧稿写 101 991；§4 已改。
- §5 的 memo 声明现在才成立：`BoardPanel` 的 loading/error/feedback 在 `busy` 不变时不再重渲抽屉；`busy` 变化时 `mutate` 变、抽屉会重渲。仍无 React Profiler 基准。

### 10.5 本轮验证与留债

- 前端：`pnpm exec vitest run src/board` → 6 files / 60 passed（原 56，+4）；`pnpm lint`、`pnpm typecheck`、`pnpm format:check` 通过。
- Rust：命令与结果同 §10.3；未在本地跑 `cargo test --workspace`、`pnpm build`（交 CI）。
- 未处理（上一轮复审列为低危可留）：`retained_lease_pause` 测试的 `sleep(3)` 时序窗口、`restore_env` 无 RAII、临时目录清理方式。

## 11. task-25 续批进度

- task-25（PR #155）已完成排序 #5 `repository.rs`、#6 `task_relay.rs`、#9 `TaskWorkbench.tsx` 的模块化与测试，以及本文件未收尾的两处 togglePolicy 极小留债；交接与验证证据见 [`task-25.md`](task-25.md)。剩余 #7 `acp.rs`、#8 `task_commands.rs`、#10 `App.tsx`、#12 等留给下一批。
