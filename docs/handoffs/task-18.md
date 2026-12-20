# v2.4 低危债收口与热路径模块化拆分交接（task-18）

- 负责人：agentterm-dev-ds（task-18）
- 分支 `feat/v2.4-modularization-debt-closure`，Draft PR [#152](https://github.com/SophiaData/AgentTerm/pull/152)，base `main`
- 基线 `ff1663e`（PR #151 合并提交）；不 force push、不合并、不修改 main 或已合并历史
- 本轮提交（按时间）：`ea2dd50`（首轮 rpc / automation_store 拆分）、`3309213`、`7ab1251`、`3ae0691`（拆分可见性修复）、`de3f459`（错误码常量 + 过期边界统一）、`305ab46`（E2E 清理与诊断）、`e9bfdc9`（窗口租约 omitted 提示）、`72ef87c`（第二轮子域拆分）、`053cc21`（store 测试常量）

## 1. 阶段 A：低危债清零清单

### A1 Rust 错误码常量对齐

- `crates/agentterm-core/src/protocol.rs`：新增 `ERR_WORKER_TERMINATION_FAILED`、`ERR_LIMIT_EXCEEDED` 两个 `pub const`（与既有 `ERR_STALE_LEASE` 同风格，附用途注释）。
- 统一改用常量的位置：`crates/agenttermd/src/rpc/workflow.rs`（6 处：4 个 `protocol::error` 构造 + 2 处 keeping-lease 的 pause reason）、`crates/agenttermd/src/rpc/dispatch.rs` 的 `repository_error` `Limit` 分支、`crates/agenttermd/src/workflow_runtime/mod.rs`（结构化日志 `pauseReason` 与两处错误码）、`crates/agenttermd/src/rpc/tests.rs`（22 处）、`crates/agentterm-core/src/automation_store/tests.rs`（7 处 pause reason 断言/入参）、`crates/agenttermd/tests/daemon_process_e2e.rs`（`LIMIT_EXCEEDED`、`ERR_STALE_LEASE` 断言）。
- `crates/agentterm-core/tests/golden_contracts.rs`：三个 RPC error 黄金夹具循环改为对比 `protocol::ERR_*` 常量，并分别断言 stale / termination / limit 夹具的 code 等于对应常量（测试名改为 `rpc_error_goldens_round_trip_and_codes_match_the_protocol_constants`）。

### A2 终止耗时跨过租约过期边界的回退统一

- `crates/agenttermd/src/rpc/workflow.rs`：抽取私有 `BoardService::pause_workflow_keeping_lease_or_expired(run_id, lease_epoch)`：先走 `pause_workflow_keeping_lease`，仅当错误码为 `protocol::ERR_STALE_LEASE` 时改走 `pause_expired_workflow_keeping_lease`，其余错误原样返回。
- 三个终止失败分支统一调用该 helper：`pause_workflow_rpc`（原先内联的 `match` 回退）、`decide_action_approval`（approve + 非 duplicate + runtime enabled）、`interject_workflow`（旧 Worker 未终止分支）。都通过 `worker_termination_failure(run_id, lease_epoch, keep_lease)` 构造 `WORKER_TERMINATION_FAILED`，过期边界下同样写入 Paused 并保留租约。
- 新增回归（`crates/agenttermd/src/rpc/tests.rs`）：`approved_action_with_an_expired_lease_after_termination_failure_pauses_and_keeps_the_lease`、`interject_with_an_expired_lease_after_termination_failure_pauses_and_keeps_the_lease`。用旧业务时间戳（now=1000）让审批/插话的租约校验通过并把续租后的租约时间留在过去，真实时钟的 keeping-lease 写入因此命中过期；断言错误消息含「运行已暂停但租约仍保留」、run 为 PAUSED 且 `pauseReason=WORKER_TERMINATION_FAILED`、retained lease 行仍在、`pause-keep-lease:…` comm 带 `leaseRetained:true`。临时把两处调用改回旧的 `pause_workflow_keeping_lease` 时这两条用例都会失败（`ERR_STALE_LEASE`、未写入暂停），恢复后通过。

### A3 E2E 清理与诊断加固（`crates/agenttermd/tests/daemon_process_e2e.rs`）

- `DaemonHandle` 新增 `workers: Vec<(u32, u64)>` 与 `track_worker(&lease)`：从租约读取 `childPid` 与 `childStartTs`；场景 2（并发派发）、场景 3（重启恢复）、3b（同 epoch 过期租约后被 workflow.pause 暂停）首次拿到真实 running lease 时记录。
- `Drop for DaemonHandle`：先向真实 `/rpc` 发 `daemon/stop`，在 2s 预算内轮询 `try_wait` 等 daemon 优雅退出（会终止 worker、join writer）；超时才 `kill()+wait()`。无论走哪条路径，对已记录的 worker 若 `process::pid_alive(pid, start_ts)` 仍为真则 `process::stop_orphan(pid, start_ts)`（Unix 上是进程组清理；Windows 上按 pid/start_ts 终止）。临时 panic 探针（测试内 `panic!` 后检查 PID）验证 daemon 与 worker 都已退出；探针代码未提交。
- `wait_for_pid_exit(pid, start_ts, what)`：`wait_until` 里轮询 `process::pid_alive(pid, start_ts)` 直到为假，超时 20s 并带场景名报错。场景 2 在暂停并确认 dashboard 无租约后，用 `lease.childPid`/`childStartTs` 确认 worker 进程真的退出；场景 3b 在 `workflow.pause` 成功后同样确认。
- `WsClient::read` 返回 `WsRead { Message(Value), Closed, TimedOut }`：Close 帧 / `ConnectionClosed` / `AlreadyClosed` → `Closed`，超时 → `TimedOut`。`hello` 与 `read_event` 分别给出「timed out waiting…」/「websocket closed…」两种独立错误，避免把服务端意外断开误报为超时。

### A4 前端小瑕疵

- `src/shared/daemonGoldenContract.test.ts`：`BOT_COMMS_SNAPSHOT_KEYS`、`BOT_COMM_KEYS`、`BOT_COMMS_QUERY_KEYS` 拼写统一（`ea2dd50` 已包含）。
- `src/board/useWorkflowWorkspace.ts`：新增 `windowLeaseHintOmittedRef`。`reconcileWindowLeases` 写入提示时同时记录本次 `omitted = orphanRunIds.length - lookupIds.length`（无提示则记 0）；`load` 应用新快照时，计算新 `omitted = max(0, orphanRunIds.length - WINDOW_LEASE_LOOKUP_LIMIT)`，当旧提示的 runId 不再全部属于新 orphan 集合**或** omitted 数与记录的旧值不同，立即清 `windowLeaseHint` 与两个 ref（`orphanRunIds` 为空的分支同样清两项 ref）。
- 新增回归（`src/board/WorkflowWorkspace.test.tsx`）：`clears the stale hint when the orphaned run set only partially overlaps the previous one`（`{A,B} → {A,C}`：新快照落地即清旧提示且不对 B 发起 lookup，A/C 补齐后出现 `{A,C}` 新提示）、`clears the stale hint when the omitted orphan count changes`（23 条 orphan → omitted=3，刷新到 21 条 → omitted=1：前 20 个 lookup id 未变但旧提示仍立即消失，补齐后出现「另有 1 条」）。临时去掉 omitted 比较时后一条失败。

## 2. 阶段 B：热路径模块化拆分

### 2.1 行数对比（`git show ff1663e:<file>` 与当前 head，含末尾换行）

| 文件                                                          |        拆分前 |              拆分后 |
| ------------------------------------------------------------- | ------------: | ------------------: |
| `crates/agenttermd/src/rpc/mod.rs`                            |          1694 |                 153 |
| `crates/agenttermd/src/rpc/dispatch.rs`                       | （mod.rs 内） | 413（第二轮拆出后） |
| `crates/agentterm-core/src/automation_store/mod.rs`           |          1423 |                 213 |
| `crates/agentterm-core/src/automation_store/workflow_runs.rs` | （mod.rs 内） | 429（第二轮拆出后） |

本轮两轮拆分后的新模块：

| 模块                                   | 行数 | 职责                                                                                                                                                                                                                                                 |
| -------------------------------------- | ---: | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `rpc/board.rs`                         |  369 | BoardService open / 快照 / execute+mutate 写队列 / 迁移 / 导出 / 订阅 / shutdown / Drop / 租约心跳 / broadcast_change、broadcast                                                                                                                     |
| `rpc/dispatch.rs`                      |  413 | `new_state`、`capabilities`、JSON-RPC 路由 `handle_with_board`、`repository_error`/`lock_error`/`board_result`/`parse_params` 等公共错误与参数 helper、workflow 参数结构                                                                             |
| `rpc/tasks.rs`                         |  337 | `board.task.*`、`board.worktree.attach`、lease acquire/release、attempt.start、steer、comment、reviewer decision、human finalize、append event（含 create_task 的异步自动派发）                                                                      |
| `rpc/worktrees.rs`                     |  177 | `ensure_dispatch_worktree`（自动建 worktree/branch 的 dispatch 前置）、`hex_prefix`、`canonical_project_root`、`path_has_no_links`、`canonical_worktree_path`、`is_reparse_point`                                                                    |
| `rpc/control.rs`                       |  301 | session 注册、host register/connect、acp permission respond/sync/clear/list/drain、`add_approval`/`sync_approval`/`stopping`                                                                                                                         |
| `rpc/runtime.rs`（既有）               |  168 | runtime.status / worker slot 注册 / 限流上报与清理                                                                                                                                                                                                   |
| `rpc/workflow.rs`（既有）              |  841 | workflow.* / approval / interject / bot comm RPC 与 retained lease 指引                                                                                                                                                                              |
| `automation_store/bot_comms.rs`        |  367 | `insert_bot_comm`/`read_comm`/`parse_edge`/`system_comm`、payload 清洗（sanitize_payload_json/sanitize_json/strip_terminal_control）、`set_bot_comm_policy`、`route_bot_comm`、`list_bot_comms`                                                      |
| `automation_store/workflow_runs.rs`    |  429 | `connection_guard`、`dispatch_workflow(_with_limit)`、`pause_workflow` / `pause_running_workflow` / `pause_workflow_keeping_lease` / `pause_expired_workflow_keeping_lease` / `pause_expired_workflow_and_release`、`workflow_dispatch_counts`       |
| `automation_store/workflow_results.rs` |  436 | `record_coder_result`、`record_reviewer_decision`、`record_invalid_reviewer_output(_with_diagnostic)`                                                                                                                                                |
| `automation_store/mod.rs`              |  213 | 仅剩共享 helper：`write_transaction`、`bump_revision`、`read_run`/`read_run_row`/`read_active_run_for_issue`/`update_run`、`circuit_reason`、`ensure_run_running`、`current_millis`、`validate_nonempty`、`stable_hash`、各子模块 `mod` 声明与再导出 |
| `automation_store/` 其余既有模块       |    — | `leases.rs` 647、`approvals.rs` 480、`handoff.rs` 325、`interjections.rs` 229、`schema.rs` 193、`runtime.rs` 176                                                                                                                                     |

### 2.2 模块边界图

```text
crates/agenttermd/src/rpc/
├── mod.rs        153   BoardState / BoardService 门面、WorkerKey / WorkerRole、模块接线与 pub(crate) use 再导出
├── board.rs      369   BoardService 生命周期、execute/mutate 写队列、租约心跳、事件广播、shutdown/Drop
├── dispatch.rs   413   handle_with_board 路由、capabilities、repository_error、参数解析公共 helper
├── tasks.rs      337   board.task.* / worktree.attach / lease / attempt / steer / comment / reviewer / finalize / append event
├── worktrees.rs  177   ensure_dispatch_worktree、路径规范化与 symlink/reparse point 校验
├── control.rs    301   session / host / acp permission 控制面 handler 与 approval 队列辅助
├── runtime.rs    168   runtime.status / worker 槽 / 限流 RPC（既有）
└── workflow.rs   841   workflow.* / approval / interject / bot comm RPC 与 retained lease 指引（既有）

crates/agentterm-core/src/automation_store/
├── mod.rs               213   write_transaction、bump_revision、共享行映射（read_run/update_run/…）、校验/哈希 helper
├── workflow_runs.rs     429   dispatch_workflow(_with_limit)、pause* 状态转换、workflow_dispatch_counts
├── workflow_results.rs  436   record_coder_result、record_reviewer_decision、record_invalid_reviewer_output(_with_diagnostic)
├── bot_comms.rs         367   bot comm 行映射/插入/清洗、policy、route_bot_comm、list_bot_comms
├── leases.rs            647   租约校验/心跳/接管（既有）
├── approvals.rs         480   inbox / action approval（既有）
├── interjections.rs     229   人工插话（既有）
├── handoff.rs           325   线程交接（既有）
├── runtime.rs           176   运行时遥测（既有）
└── schema.rs            193   SQLite schema（既有）
```

### 2.3 等价性保证

- 纯结构移动：函数体、SQL 文本、`BEGIN IMMEDIATE`（`write_transaction` → `TransactionBehavior::Immediate`）事务边界、WAL、schema、公开 `SqliteBoardRepository` / `BoardService` 签名与 RPC 方法名、错误码、日志字段全部未改；仅调整模块归属、`use`/再导出与必要的 `pub(crate)`/`pub(super)` 可见性。
- 用脚本对比拆分前后的函数清单：`rpc/dispatch.rs` 39 个函数全部在新 `dispatch.rs`+`tasks.rs`+`worktrees.rs`+`control.rs` 中，无缺失/新增重名（`is_reparse_point` 的两个 cfg 版本为原有）；`automation_store` 的 `mod.rs`+`workflow_runs.rs` 36 个函数全部在新 4 个文件中，无缺失。拆分前两文件的非注释代码行（规范化 `pub(crate)`/`pub(super)` 前缀后）在新文件中漏配 0 行。
- 拆分过程中修掉的可见性编译问题（`3ae0691`）：`Drop for BoardService` 的 `drop` 去掉非法 `pub(crate)`；`rpc/mod.rs` 重新导出 `broadcast`，`dispatch::repository_error` / `dispatch::path_has_no_links` 对同 crate 可见；`ChangeKind` 提为 `pub(crate)`（原来 `pub(crate) fn execute` 暴露私有类型，产生 `private_interfaces` 警告）。最终 `cargo check --workspace --all-targets` 零 warning。
- 没有新增依赖；未触碰 `src/App.tsx`、`src-tauri/src/sessions.rs`、`TaskWorkbench.tsx` 等 v2.5 范围。

## 3. 更新后的 >500 行文件清单（生产源码，不含测试文件，head `053cc21`）

| 文件                                                   | 行数 |
| ------------------------------------------------------ | ---: |
| `src-tauri/src/sessions.rs`                            | 4211 |
| `crates/agentterm-core/src/repository.rs`              | 2909 |
| `src-tauri/src/task_relay.rs`                          | 2781 |
| `src-tauri/src/acp.rs`                                 | 2638 |
| `src-tauri/src/task_ledger.rs`                         | 2368 |
| `src-tauri/src/task_document.rs`                       | 2090 |
| `src-tauri/src/task_commands.rs`                       | 1967 |
| `src/TaskWorkbench.tsx`                                | 1892 |
| `src/App.tsx`                                          | 1856 |
| `src-tauri/src/worktree.rs`                            | 1577 |
| `src-tauri/src/schedule_mcp.rs`                        | 1501 |
| `src-tauri/src/task_team.rs`                           | 1452 |
| `crates/agentterm-core/src/automation.rs`              | 1376 |
| `crates/agenttermd/src/workflow_runtime/mod.rs`        | 1308 |
| `src-tauri/src/autopilot.rs`                           | 1208 |
| `src-tauri/src/task_process.rs`                        | 1201 |
| `src-tauri/src/updates.rs`                             | 1139 |
| `src/acp/AcpSessionView.tsx`                           | 1132 |
| `src-tauri/src/daemon_client.rs`                       |  990 |
| `crates/agenttermd/src/daemon.rs`                      |  851 |
| `crates/agenttermd/src/rpc/workflow.rs`                |  841 |
| `src-tauri/src/task_board.rs`                          |  840 |
| `src-tauri/src/session_history.rs`                     |  822 |
| `src/shell/AppShell.tsx`                               |  805 |
| `src/acp/AcpComposer.tsx`                              |  797 |
| `src-tauri/src/tools.rs`                               |  769 |
| `src-tauri/src/scheduled_tasks/mod.rs`                 |  742 |
| `src/board/BoardDetailDrawer.tsx`                      |  729 |
| `src-tauri/src/projects.rs`                            |  715 |
| `crates/agentterm-core/src/automation_store/leases.rs` |  647 |
| `src/board/WorkflowGraphView.tsx`                      |  633 |
| `src/workbenchState.ts`                                |  594 |
| `src/terminal/useLauncher.ts`                          |  585 |
| `src/acp/AcpRichText.tsx`                              |  577 |
| `crates/agenttermd/src/process.rs`                     |  564 |
| `crates/agenttermd/src/cli.rs`                         |  530 |
| `src/board/useWorkflowWorkspace.ts`                    |  516 |
| `src/worktree/WorktreeReviewPanelView.tsx`             |  509 |
| `src/board/BoardPanel.tsx`                             |  507 |

v2.5 候选：

- `src/App.tsx`（1856）、`src-tauri/src/sessions.rs`（4211）、`src/TaskWorkbench.tsx`（1892）——本轮明确不拆，留 v2.5 独立 PR；
- 其余较大生产模块：`crates/agentterm-core/src/repository.rs` 2909、`src-tauri/src/task_relay.rs` 2781、`src-tauri/src/acp.rs` 2638、`crates/agenttermd/src/workflow_runtime/mod.rs` 1308、`crates/agenttermd/src/rpc/workflow.rs` 841、`automation_store/leases.rs` 647、`crates/agenttermd/src/process.rs` 564；
- 测试 fixture 工厂抽取：`crates/agenttermd/src/rpc/tests.rs` 3394、`crates/agentterm-core/src/automation_store/tests.rs` 2156、`crates/agenttermd/src/workflow_runtime/tests.rs` 1857、`src/board/WorkflowWorkspace.test.tsx` 1287（本轮新增回归后）；
- `src/board/useWorkflowWorkspace.ts` 516（本轮 omitted 记录后从 503 增加 13 行，仍略超 500）。

## 4. 验证记录（本地最小集 + CI 全量门）

本地（Windows，rustc 1.100.0；完整 fmt/单元/构建以 CI 为准）：

- `cargo check --workspace --all-targets`：通过，零 warning。
- `cargo fmt --all -- --check`、`git diff --check`：通过。
- `cargo clippy -p agentterm-core -p agenttermd --all-targets -- -D warnings -A clippy::chunks-exact-to-as-chunks`：通过（本机 1.100 仅有既有的 `cli.rs` `chunks_exact_to_as_chunks` lint，CI 固定的 1.90 无此 lint）。
- `cargo test -p agenttermd --lib`：74 passed（含本轮新增的 2 条过期边界用例）。
- `cargo test -p agentterm-core --lib`：65 passed（含 `automation_store` 36 条；`automation_store` 过滤运行 36 passed）。
- `cargo test -p agentterm-core --test golden_contracts`：6 passed；`cargo test -p agenttermd --test golden_contracts`：1 passed。
- `cargo test -p agenttermd --test daemon_process_e2e -- --test-threads=1`：5 passed（head `053cc21` 上在拆分后重跑通过）。
- `pnpm exec vitest run src/board/WorkflowWorkspace.test.tsx`：18 passed（原 16 + 新 2）。
- `pnpm typecheck`、`pnpm lint`、`pnpm format:check`：通过。
- 未在本机运行全量 `cargo test --workspace`、`pnpm test`、`pnpm build`；这些由 GitHub Actions 全量执行。

CI：代码 head `053cc21` 的 `Project quality` run [50666393858](https://github.com/SophiaData/AgentTerm/actions/runs/50666393858)：`changes` / `frontend` / `rust-windows` / `quality (macos-latest)` 4/4 success（`gh run view` 回读）。本文档为之后的 docs-only 提交，其 head 与对应 run 见 PR #152 最终 head 与 checks。

## 5. 已知边界

- 过期边界回退只在契约规定的 `ERR_STALE_LEASE` 错误码上触发，其他存储错误原样交由 `worker_termination_failure` 的 guidance 分类（`active_same_epoch` / `unavailable` 等）；不会自动无限重试写操作。
- `useWorkflowWorkspace` 的 omitted 记录仍是 ref（不触发渲染），提示文本只在 `windowLeaseHint` 里；若下一快照与旧提示 runId 集合、omitted 数都相同则保留旧提示，直到本轮 `reconcileWindowLeases` 整体写入。
- 已拆出的 `rpc/workflow.rs`（841）、`workflow_runtime/mod.rs`（1308）、`automation_store/leases.rs`（647）以及 `rpc/mod.rs` 之外的较大子模块仍是后续拆分候选，本轮不做。
- E2E `DaemonHandle::drop` 在 Unix 上主要依靠 `daemon/stop` 优雅退出与 `stop_orphan` 的进程组清理；若 worker 在测试结束前已自行退出，`pid_alive` 会因 start_ts 校验直接返回 false，不会误伤被复用的 PID。
