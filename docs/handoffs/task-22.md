# v2.5 阶段 1：v2.4 小债收口、全仓库量化体检与首批等价拆分（task-22）

- Base `main` `37eac5d6cba59b11d71c9962d562a143cb63bb25`（PR #152 合并提交）；分支 `feat/v2.5-architecture-audit-debt-closure`；Draft PR。
- 本轮范围：v2.4 遗留 4 项小债 + 全仓库量化体检清单 + 首批 2 个低风险等价拆分。**体检清单里其余高收益项未实施**，见 §4。
- 行数口径：`split("\n").length - 1`（含末尾换行），与 v2.4 交接（`docs/handoffs/task-18.md`）一致；「生产」= 去掉文件末尾 `#[cfg(test)] mod tests` 之后的行。

## 1. 阶段一：v2.4 遗留 4 项小债

### 1.1 `automation_store` 显式导入收口（`ee8104e`）

- 删除 `crates/agentterm-core/src/automation_store/mod.rs` 的 `#![allow(unused_imports)]`，并删掉 `use approvals::*;` 等 6 条 glob 再导出与整块父模块重导入。
- 9 个子模块（`approvals`/`bot_comms`/`handoff`/`interjections`/`leases`/`runtime`/`schema`/`workflow_results`/`workflow_runs`）的 `use super::*;` 全部换成显式最小导入：`std` / `rusqlite` / `crate::automation` / `crate::repository` / `super::{`共享 helper`}` / `super::<兄弟模块>::{`所用函数`}`。跨子模块只导入实际调用的函数（例如 `workflow_runs` 只从 `leases` 取 `upsert_lease/validate_lease/read_lease_for_run/read_lease_for_run_epoch`）。
- `tests.rs` 的两行重复 `use super::*;` 换成一份显式导入（`super::bot_comms::insert_bot_comm`、`super::write_transaction` 等）。`mod.rs` 只剩它自己用到的 `Connection/OptionalExtension/Transaction/TransactionBehavior/params`、`WorkflowRun/WorkflowRunStatus`、`RepositoryError`。
- `mod.rs` 从 213 → 187 行；`tests.rs` 2156 → 2170 行（显式导入列表）。
- 结果：`cargo check --workspace --all-targets` 零 warning（之前靠 `allow` 压着 4+1 条 unused import）；`cargo clippy -p agentterm-core -p agenttermd --all-targets -- -D warnings -A clippy::chunks-exact-to-as-chunks` 通过；`cargo test -p agentterm-core --lib` 65 passed。全仓已无 `use super::*;` 与 `#![allow(unused_imports)]`（`automation_store` 目录内）。

### 1.2 `useWorkflowWorkspace.ts` revision 守卫顺序（`106a995`）

- 问题：`load()` 在 `setSnapshot/setAutomation` 的 revision 单调守卫**之前**就清 `windowLeaseHint` / `windowLeaseHintRunIdsRef` / `windowLeaseHintOmittedRef`、过滤 `windowLeaseRuns`、并启动 `reconcileWindowLeases`。乱序到达的旧 revision 快照虽然会被 state updater 丢弃，却已经把与更新状态匹配的租约提示清掉。
- 修复：新增 `appliedBoardRevisionRef` / `appliedAutomationRevisionRef` 记录已接受的最高 revision；`load()` 先判定 `boardIsStale` / `automationIsStale`（任一为旧即整体跳过副作用），把 `setSnapshot`/`setAutomation` 提前到清理块之前；仅当两个 revision 都被接受时才执行 hint 清理 / `windowLeaseRuns` 过滤 / `reconcileWindowLeases`。状态 updater 的原有 guard 保留不变。
- 新增 Vitest 回归 `keeps the window-lease hint when a late snapshot has an older revision`（`src/board/WorkflowWorkspace.test.tsx`）：先得到 board rev 5 + automation rev 5 的提示「…暂停运行：run-hinted」，第二次响应是 board rev 4 + automation rev 4 且 orphan 集不同；断言新 board 标题仍在、旧标题未出现、提示与 strong 行仍在、没有为旧 orphan 启动 per-run lookup；第三次响应 rev 6 且无 orphan 时才清提示。
- 变异验证：把清理块临时改回无条件执行 → 新回归失败在 `保留租约告警` 断言；恢复后 19 passed（原 18 + 新 1）。`pnpm typecheck`、`pnpm lint`、`pnpm format:check` 通过。文件 516 → 541 行，测试 1287 → 1404 行。

### 1.3 `process.rs` 测试平台门控（`b2bae50`）

- 给 `pid_alive_reports_the_current_process_and_its_start_timestamp`、`pid_alive_rejects_a_mismatched_start_timestamp`、`pid_alive_is_false_for_an_exited_child_even_before_it_is_reaped`、`stop_orphan_refuses_to_kill_a_process_with_a_different_start_timestamp` 4 条加 `#[cfg(any(windows, target_os = "linux", target_os = "macos"))]`。
- 原因：其他 Unix 分支 `process_start_ts` 固定 `None`、`process_alive` 回退 `kill(pid, 0)`，这 4 条会在 `expect` panic 或僵尸轮询满 10s 失败。生产代码未动；`cargo test -p agenttermd --lib process::tests` 7 passed。文件 690 → 694 行。

### 1.4 `daemon_process_e2e.rs` 细节（`e47ba6c`）

- **`try_http_raw_with_timeout` 改为单一 wall-clock deadline**：`let deadline = Instant::now() + timeout;`，connect 仍用 `connect_timeout(timeout)`；write 前、以及响应读循环的**每一次** read 前用 `remaining()` 重设 `set_write_timeout/set_read_timeout`；超时返回 `io::ErrorKind::TimedOut`。旧的按段超时（connect/write/read 各一份）会被逐字节滴流服务端反复重置单次 read 超时。
- 新增回归 `try_http_raw_with_timeout_stops_a_trickling_loopback_response`：listener 每 40ms 写 1 字节；300ms 的请求必须 `Err` 且总耗时 < 2s。变异验证：把 read 循环改回 `set_read_timeout(Some(timeout))` → 断言失败「took 4.038069s」；恢复后通过。E2E 6 → 7 passed（`--test-threads=1`）。
- **`wait_for_running_lease` 收紧**：`childStartTs` 在 Windows/Linux/macOS 上要求 `is_u64 && > 0`（`cfg!(any(windows, target_os = "linux", target_os = "macos"))`），因为 `attach_lease_child` 与 pid 同一次更新写入真实启动时间。这样三条用 `wait_for_running_lease` 的用例（并发 dispatch、restart 恢复、过期租约重试）都会等到真实 start_ts，而不是在字段缺失时用 0 跳过校验。
- **`track_worker` 的 0 回退保留并写明原因**：`WorktreeLease.child_start_ts` 是 `Option<u64>`（`crates/agentterm-core/src/automation.rs:52`），其他 Unix 目标 `process_start_ts` 返回 `None`；`0` 是 `process::stop_orphan`/`pid_alive` 的「不校验启动时间」约定值（`process.rs`），因此契约不保证所有平台非零，不能直接断言。
- 文件 1324 → 1409 行。

## 2. 全仓库量化体检（基线 `37eac5d`）

扫描口径：`crates/**`、`src/**`、`src-tauri/src/**`、`agentterm-tui/**` 的全部 `.rs/.ts/.tsx`；排除 `node_modules`、`target`、`dist`、`.git`。基线生产文件 157 个 / 68,988 行；测试文件 51 个 / 24,431 行（另有内联 `#[cfg(test)] mod tests`，见「生产行数」列）。

### 2.1 超大文件清单 — Rust > 700 行（基线，23 个）

|   # | 文件                                            | 总行数 | 生产行数 | 内联测试占比 | 判断                                                        |
| --: | ----------------------------------------------- | -----: | -------: | -----------: | ----------------------------------------------------------- |
|   1 | `src-tauri/src/sessions.rs`                     |   4211 |     2469 |          41% | 会话/PTY 生命周期，Tauri 命令面最大；多职责混合             |
|   2 | `crates/agentterm-core/src/repository.rs`       |   2909 |     2083 |          28% | 核心 SQLite repository（非 automation 域），只读/写事务杂多 |
|   3 | `src-tauri/src/task_relay.rs`                   |   2781 |     1155 |          58% | 受控 CLI relay：进程拉起 + 恢复 + team 调度状态机           |
|   4 | `src-tauri/src/acp.rs`                          |   2638 |     1852 |          30% | ACP 会话/协议桥，事件转发与进程管理                         |
|   5 | `src-tauri/src/task_ledger.rs`                  |   2368 |     1232 |          48% | 占位账本（文件锁 + 追加日志）；本轮已拆出 codec             |
|   6 | `src-tauri/src/task_document.rs`                |   2090 |     1033 |          51% | 任务文档存储 + 校验；本轮已拆出 validation                  |
|   7 | `src-tauri/src/task_commands.rs`                |   1967 |     1171 |          40% | `TaskLedgerState` 门面 + 20+ Tauri 命令                     |
|   8 | `src-tauri/src/worktree.rs`                     |   1577 |     1388 |          12% | worktree 增删/git 操作                                      |
|   9 | `src-tauri/src/schedule_mcp.rs`                 |   1501 |     1064 |          29% | 调度 MCP 工具 + 17 处 `let _ =`                             |
|  10 | `src-tauri/src/task_team.rs`                    |   1452 |      541 |          63% | 团队任务解析/校验（测试占比高）                             |
|  11 | `crates/agentterm-core/src/automation.rs`       |   1376 |     1376 |           0% | automation 领域模型/常量（纯数据 + 少量 helper）            |
|  12 | `crates/agenttermd/src/workflow_runtime/mod.rs` |   1308 |     1306 |           0% | 工作流 drive loop 状态机（Rust 侧最高耦合热路径）           |
|  13 | `src-tauri/src/autopilot.rs`                    |   1208 |      398 |          67% | 规则求值（生产部分不大）                                    |
|  14 | `src-tauri/src/task_process.rs`                 |   1201 |      897 |          25% | 受控子进程/PTY 抽象                                         |
|  15 | `src-tauri/src/updates.rs`                      |   1139 |      841 |          26% | 更新下载/校验                                               |
|  16 | `src-tauri/src/daemon_client.rs`                |    990 |      744 |          25% | 前端到 daemon 的 RPC/WS 客户端                              |
|  17 | `crates/agenttermd/src/rpc/workflow.rs`         |    868 |      868 |           0% | workflow/approval/interject/bot comm RPC                    |
|  18 | `crates/agenttermd/src/daemon.rs`               |    851 |      543 |          36% | daemon 启动/恢复/单实例锁                                   |
|  19 | `src-tauri/src/task_board.rs`                   |    840 |      588 |          30% | 看板命令桥                                                  |
|  20 | `src-tauri/src/session_history.rs`              |    822 |      420 |          49% | 会话历史扫描                                                |
|  21 | `src-tauri/src/tools.rs`                        |    769 |      477 |          38% | 工具清单/探测                                               |
|  22 | `src-tauri/src/scheduled_tasks/mod.rs`          |    742 |      679 |           8% | 定时任务持久化                                              |
|  23 | `src-tauri/src/projects.rs`                     |    715 |      357 |          50% | 项目管理命令                                                |

### 2.2 超大文件清单 — TS/TSX > 400 行（基线，16 个）

|   # | 文件                                       |      行数 | 判断                                                                                     |
| --: | ------------------------------------------ | --------: | ---------------------------------------------------------------------------------------- |
|   1 | `src/TaskWorkbench.tsx`                    |      1892 | 任务工作台：5 `useState`/6 `useEffect`/0 `useMemo`/0 `memo`，11 处 `.map(`；最大 UI 单体 |
|   2 | `src/App.tsx`                              |      1856 | 全局状态拼装：16 `useState`/11 `useEffect`；应用壳层依赖复杂                             |
|   3 | `src/acp/AcpSessionView.tsx`               |      1132 | ACP 会话视图（已含 2 个 memo 子组件）                                                    |
|   4 | `src/shell/AppShell.tsx`                   |       805 | 壳层布局 + 导航                                                                          |
|   5 | `src/acp/AcpComposer.tsx`                  |       797 | 输入框：0 `useMemo`/0 `useCallback`                                                      |
|   6 | `src/board/BoardDetailDrawer.tsx`          |       729 | 表单抽屉：9 `useState`/0 `useMemo`/0 `useCallback`                                       |
|   7 | `src/board/WorkflowGraphView.tsx`          |       633 | 工作流图 + 事件刷新/revision 守卫                                                        |
|   8 | `src/workbenchState.ts`                    |       594 | 工作台派生状态纯函数                                                                     |
|   9 | `src/terminal/useLauncher.ts`              |       585 | 终端启动器（12 处 `.map(`）                                                              |
|  10 | `src/acp/AcpRichText.tsx`                  |       577 | 富文本渲染                                                                               |
|  11 | `src/board/useWorkflowWorkspace.ts`        | 516 → 541 | 本轮修 §1.2                                                                              |
|  12 | `src/worktree/WorktreeReviewPanelView.tsx` |       509 | 审阅面板视图                                                                             |
|  13 | `src/board/BoardPanel.tsx`                 |       507 | 看板面板（5 `useMemo`/4 `useCallback`，无 `memo`）                                       |
|  14 | `src/worktree/useWorktreeReviewPanel.ts`   |       497 | 审阅 hook                                                                                |
|  15 | `src/terminal/TerminalView.tsx`            |       479 | xterm 挂载 + 事件订阅                                                                    |
|  16 | `src/theme.ts`                             |       394 | 样式常量（近阈值）                                                                       |

### 2.3 按收益/风险排序的候选（体检结论）

收益（减少主路径耦合并行/回归面/可读性）与风险（行为回归/公开契约变动）综合排序：

| 排序 | 候选                                                               | 收益                                         | 风险                                        | 状态                                                                                 |
| ---: | ------------------------------------------------------------------ | -------------------------------------------- | ------------------------------------------- | ------------------------------------------------------------------------------------ |
|    1 | `task_document` 纯校验规则拆出                                     | 高：校验规则 300+ 行、纯函数、被大量测试覆盖 | 低：仅可见性/pub 重导出                     | **本轮已实施**                                                                       |
|    2 | `task_ledger` 记录/队列 codec 拆出                                 | 中高：编码/解码/校验独立成层                 | 低：纯函数，41 测试覆盖                     | **本轮已实施**                                                                       |
|    3 | `workflow_runtime/mod.rs` 状态机拆分子阶段（spawn/wait/审批/恢复） | 最高：daemon 驱动核心，1306 行无内联测试     | 高：并发/epoch/租约语义                     | **task-23 已实施**（+4 护栏测试，三向拆分）                                          |
|    4 | `sessions.rs` 按 PTY 生命周期 / 历史 / 会话命名拆分                | 高：Tauri 最大命令面 2469 行                 | 高：PTY/子进程/跨平台                       | **task-23 已实施**（`cli_history` + `pty_process`）                                  |
|    5 | `repository.rs` 按任务/尝试/评审/worktree 拆分子模块               | 高：核心存储 2083 行                         | 高：事务边界/ SQL 文本                      | **task-25 已实施**（`repository/` 表域子模块）                                       |
|    6 | `task_relay.rs` 的 `run_observed` 状态机与 team 路径拆出           | 中高：进程/恢复状态机                        | 高：真实子进程 + 恢复逻辑                   | **task-25 已实施**（`task_relay/` 职责子模块）                                       |
|    7 | `acp.rs` 按协议编解码 / 进程生命周期 / 会话事件拆                  | 中高                                         | 中高：真实 CLI 进程                         | 未实施                                                                               |
|    8 | `task_commands.rs` 的 `TaskLedgerState` 拆成内部模块 + 命令薄壳    | 中                                           | 中：30+ Tauri 命令                          | 未实施                                                                               |
|    9 | `TaskWorkbench.tsx` 拆面板子组件并补 `memo`/`useMemo`              | 中高：最大 UI 单体且 0 `useMemo`             | 中：DOM 结构/可访问名须不变（DOM 测试覆盖） | **task-25 已实施**（模型/子视图/回复 hook）                                          |
|   10 | `App.tsx` 的全局状态拆 hooks                                       | 中高                                         | 中高：全局事件/刷新链                       | 未实施                                                                               |
|   11 | `BoardDetailDrawer.tsx` / `AcpComposer.tsx` 子组件拆分             | 中                                           | 中低                                        | task-23 已实施 `BoardDetailDrawer` 派生模型 + memo/useCallback；`AcpComposer` 未实施 |
|   12 | `workflow_runtime` 其余子模块（`approval_gate` 等）                | 中                                           | 中                                          | 未实施                                                                               |

### 2.4 前后端契约与错误处理一致性（体检发现）

- **契约黄金测试**：`crates/agentterm-core/tests/golden_contracts.rs`（6 条：错误码常量 + golden fixture）+ `crates/agenttermd/tests/golden_contracts.rs`（1 条 daemon capabilities）；`contracts/golden/*.json` 与 `protocol.rs` 的 41 个 `pub const` 对齐。v2.4 已删重复断言并补过期租约断言；本轮未改契约。
- **revision 单调守卫**：`useWorkflowWorkspace.ts`（本轮 §1.2 已补副作用守卫）、`WorkflowGraphView.tsx`（`lastAppliedRevisionRef` + `resync` 重载，读 `payload.revision`）、`BoardPanel.tsx`（`pendingResync`，读 `payload.revision/resync`）、`BotCommsPanel.tsx`（`merged.revision < current.revision ? current : merged` 已守卫）、`useRuntimeStatus.ts`（`next.revision < current.revision ? current : next` 已守卫）。**发现的同类隐式假设**：`useWorkflowWorkspace` 的 `togglePolicy` 乐观更新 `setAutomation(current => ...policies...)` 不 bump revision，与并发的 `load()` 结果按到达顺序覆盖；属既有低危，已在 task-23 修复（pending policy overlay 跨刷新保持乐观翻转 + 回归测试，见 `docs/handoffs/task-23.md` §6）；task-24 又补了同步 ref 互斥与 overlay 归属（`docs/handoffs/task-23.md` §10.1）。
- **事件去抖**：`useDebouncedEventRefresh` 统一 `listen` + 120ms（默认）/60ms（workspace）静默期合并；`useWorkflowWorkspace` 订阅 `workflow:changed`/`board:changed` 时**不读 payload revision**，只触发 `load(true)`，revision 只在 `load()` 的响应上比较——因此乱序事件不会直接破坏状态，但「乱序响应」是真实路径（§1.2 已修）。`BoardPanel`/`WorkflowGraphView` 读 revision + resync 决定是否强制拉取。
- **静默吞错**：前端生产代码空 `catch {}` 共 7 处（`AcpRichText`、`AcpSessionView`、`ErrorBoundary`、`layout.ts`、`useLauncher`、`theme.ts`、`useAutopilotRules`），多为可选 localStorage/剪贴板/样式探测；未发现事件链上的空 catch（`useDebouncedEventRefresh` 的 `onError` 已接 `setError`）。Rust 生产段 `let _ =` 共 129 处 / 26 个文件（`schedule_mcp.rs` 17、`workflow_runtime/mod.rs` 16、`task_process.rs` 8 等），主要是 drop/`eprintln`/尽力清理；列为后续逐条审查项。
- **错误码**：v2.4 新增 `ERR_WORKER_TERMINATION_FAILED` / `ERR_LIMIT_EXCEEDED` 已对齐 RPC/tests；本轮复查未新增魔数错误码。

### 2.5 跨平台可靠性与资源生命周期（体检发现）

- **子进程/PTY**：`crates/agenttermd/src/process.rs`（`ManagedChild`、进程组、`stop_orphan`、Windows Job Object）、`workflow_runtime`、`src-tauri/src/task_process.rs`、`task_relay.rs`、`sessions.rs`。v2.4 已补：Windows 读不到启动时间 fail-closed、macOS `proc_pidinfo` 僵尸过滤 + 毫秒 start_ts、E2E drop 2s 预算 → 本轮再补单一 wall-clock deadline 与 `childStartTs` 断言（§1.4）。
- **文件锁**：`src-tauri/src/task_ledger`（`lock` 走 `fs::File` `try_lock`/`lock`）、`task_document`（`File::try_lock` 语义 + 退避重试）、`crates/agenttermd/src/lock.rs`（daemon 单实例锁，`#[cfg(unix)]/#[cfg(windows)]` 各自的实现）。`task_ledger` 的 `OperationGuard`/`DataGuard` 用 Drop 释放，codec 拆分保持原样。
- **SQLite**：`crates/agentterm-core/src/repository.rs`（`connection_guard()`）+ `automation_store` 的 `write_transaction`（`BEGIN IMMEDIATE`）；`automation_store` 本轮只改导入。
- **生产代码 panic 面**：对 23 个 Rust 大文件的生产段（去掉内联 tests，基线 `37eac5d`）做启发式统计：21/23 个文件 `unwrap()=0`，21/23 个 `panic!`/`unreachable!`/`todo!`=0；仅 `automation.rs` 4 个 `unwrap`、`daemon.rs` 4 个 `unwrap`（另 1 `expect`）、`task_relay.rs` 5 `expect`+1 `panic!`、`schedule_mcp.rs` 1 `panic!`、`daemon_client.rs` 1 `expect`。整文件的高 `unwrap` 数（如 task_relay 198）几乎全在内联测试。后续审查聚焦上述少数点即可。
- **无界阻塞**：本轮把 E2E `try_http_raw_with_timeout` 从分段超时改为总 deadline；生产侧 `daemon_client` 等 HTTP 超时、SQLite 等锁超时未在本次逐一核验（留作后续）。
- **已知契约边界**：`child_start_ts` 为 `Option<u64>`——其他 Unix 目标为 `None`（该项本轮已由测试门控与 `track_worker` 注释固定）。

### 2.6 前端渲染与交互性能（体检发现）

- 高频路径：终端输出 `src/terminal/sessionTransport.ts`（`MAX_PENDING_OUTPUT = 512 * 1024`、输入分片 `16 KiB`、`offsetStitch.ts` 拼接）、`TerminalView.tsx`（xterm 挂载，2 `useState`/6 `useEffect`）；WS/事件增量：`BoardPanel`/`BotCommsPanel`/`WorkflowGraphView`/`useWorkflowWorkspace`/`InboxWorkspace`/`ScheduledTasks`/`useRuntimeStatus`。
- 观察：`TaskWorkbench.tsx`（1892 行）0 `useMemo`/0 `memo`、11 处 `.map(`；`BoardDetailDrawer` 0 `useMemo`/0 `useCallback`；`AcpComposer` 0 `useMemo`/0 `useCallback`；`App.tsx` 16 `useState` 一次刷新会重渲整棵子树。已存在局部 memo：`WorkflowRunRow`（稳定 callback 注释见 `useWorkflowWorkspace.ts:479`）、`AcpSessionView` 2 个 memo、`useDebouncedEventRefresh` 合并突发。
- 未发现虚拟化列表（`.map` 渲染 run/task 行），当前窗口大小 `RUN_WINDOW_LIMIT=200`、bot comm `DEFAULT_COMM_LIMIT=200/MAX 500` 已限流，风险中低；本轮未改前端渲染。

## 3. 已实施拆分（首批 2 个，行为等价）

### 3.1 `task_document.rs` → `task_document/mod.rs` + `task_document/validation.rs`（`f99e20b`）

- 原文件 2090 行（生产 1033 + 内联测试 1057）→ `mod.rs` 1786 行（生产 730）+ `validation.rs` 326 行。生产部分净增 23 行（`mod` 声明、`use` 列表、`pub(crate) use validation::validate_assignments;` / `pub use validation::validate_new_plan;`）。
- 搬出范围 = 原 L553–L865 的 313 行：`evidence_valid_document`、`validate_new_plan`、`validate_plan`、`validate_roots`、`validate_assignments`、`role_for_step`、`valid_session_hash`、`validate_team_event`、`validate_event`、`validate_process_identity`、`validate_session_link`、`validate_document`。
- 公开契约不变：`validate_new_plan` 保持 `pub`、`validate_assignments` 保持 `pub(crate)`（原 `task_team.rs` 的 `use crate::task_document::{..., validate_assignments}` 不受影响）；`evidence_valid_document` 等其余函数改为 `pub(super)` 仅供父模块（及 `Document::evidence_valid`）调用。`task_commands.rs` 仍调 `crate::task_document::validate_new_plan`。
- 等价性证据：用 `git show 37eac5d:src-tauri/src/task_document.rs` 的 313 行与 `validation.rs` 对应块逐行对比（先归一化 `pub(super) `/`pub(crate) `/`pub ` 前缀）→ **0 行差异**。`cargo check -p agentterm --all-targets` 零 warning；`cargo test -p agentterm --lib task_document` 25 passed。
- 内联测试仍留在 `mod.rs` 的 `mod tests`（`use super::*` 通过父模块的 `use validation::{...}` 仍可见这些私有导入名 —— Rust 子模块可 glob 父模块私有 `use` 名），未改一行测试。

### 3.2 `task_ledger.rs` → `task_ledger/mod.rs` + `task_ledger/codec.rs`（`b96eb6b`）

- 原文件 2368 行（生产 1232 + 内联测试 1136）→ `mod.rs` 2006 行（生产 871）+ `codec.rs` 383 行。生产部分净增 22 行（`mod codec;`、`use codec::{...}`、`#[cfg(test)] use codec::record_v1;`）。
- 搬出范围 = 原 L864–L1232 的 369 行：`validate_file_path`、`lock`、`validate_field`、`next`、`require_owner`、`encode`/`decode`、`checksum`、`encode_queue`/`encode_queue_v1`/`decode_queue`、`record`/`record_v1`/`legacy_record`、`parse_record`、`validate_queue`、`validate_transition`、`read_state`、`append`。`Ledger` 的公共 API、`owner_has_exited`/`process_has_exited`、`OperationGuard`/`DataGuard` 全部留在 `mod.rs`。
- 可见性：父模块调用的 10 个 helper（`validate_file_path/lock/validate_field/next/require_owner/checksum/record/record_v1/read_state/append`）改 `pub(super)`；其余保持模块私有。`record_v1` 在非测试构建未用，单独 `#[cfg(test)] use codec::record_v1;` 供内联测试。
- 等价性证据：原 L864–L1232 与 `codec.rs` 对应块逐行归一化对比 → **0 行差异**；`cargo check -p agentterm --all-targets` 零 warning；`cargo test -p agentterm --lib task_ledger` 41 passed / 1 ignored（与基线同）。

## 4. 未实施 / 后续候选

- 体检表中排序 3–12 的候选在 task-22 当时均未实施（后续进展见 `task-23.md` / `task-25.md`）：`workflow_runtime/mod.rs`、`sessions.rs`、`repository.rs`、`task_relay.rs`、`acp.rs`、`task_commands.rs`、`TaskWorkbench.tsx`、`App.tsx`、`BoardDetailDrawer.tsx`/`AcpComposer.tsx`。
- 契约/错误处理：`togglePolicy` 乐观更新不带 revision（§2.4）；Rust 生产段 `let _ =` 共 129 处（26 个文件）未逐条审；`useWorkflowWorkspace` 的 hint refs 在 `togglePolicy` 期间不参与。
- 性能：未加虚拟化 / `memo`；未做 profiling，故「60fps」无实测数据，体检仅给出结构性风险与文件规模。
- 未做：全量 `cargo test --workspace`、`pnpm test`、`pnpm build` 本地运行（以 GitHub Actions 为准）。

## 5. 验证记录（本地 Windows，rustc 1.100.0）

- `cargo check --workspace --all-targets`：通过，零 warning。
- `cargo fmt --all -- --check`、`git diff --check`：通过。
- `cargo clippy -p agentterm-core -p agenttermd --all-targets -- -D warnings -A clippy::chunks-exact-to-as-chunks`：通过；`cargo clippy -p agenttermd --all-targets -- -D warnings -A clippy::chunks-exact-to-as-chunks` 通过。
- `cargo test -p agentterm-core --lib`：65 passed。
- `cargo test -p agenttermd --lib process::tests`：7 passed（4 条已门控，Windows 上仍运行）。
- `cargo test -p agenttermd --test daemon_process_e2e -- --test-threads=1`：7 passed（原 6 + 滴流回归）。
- `cargo test -p agentterm --lib task_document`：25 passed；`task_ledger`：41 passed / 1 ignored。
- `pnpm exec vitest run src/board/WorkflowWorkspace.test.tsx`：19 passed（原 18 + 乱序快照回归）。
- `pnpm typecheck`、`pnpm lint`、`pnpm format:check`：通过。
- 变异验证：revision 守卫回归在旧行为下失败；滴流响应回归在分段超时下失败（4.04s）。
- 本机磁盘插曲：E: 曾满（0 free）导致 cargo 写 rmeta 失败；清理了**已合并**的 v2.4 worktree 与已废弃 v2.3 worktree 的 `target`（`cargo clean`，仅生成物），之后检查全部通过。未动任何源码/工作区外内容。
- CI：见 PR body（本轮最终 head 的 `Project quality` 四项）。

## 6. 已知边界

- `task_document` / `task_ledger` 拆分为纯代码移动；其「公开契约不变」的实证是「归一化逐行 diff = 0 + workspace check + 对应单测通过」，未逐条跑其全部调用方集成场景（CI 的 rust-windows / macOS 承担）。
- macOS/Linux 的真实运行未在本地执行；本轮 Rust 改动均为纯导入/搬移/测试门控/测试代码，无平台条件编译生产逻辑改动。CI 的 `quality (macos-latest)` 会跑 `task_document`/`task_ledger` 测试。
- 体检的 `unwrap/expect/panic` 统计为文本启发式（排除内联测试段靠 `#[cfg(test)]\nmod tests` 定位），不是运行时证明。
