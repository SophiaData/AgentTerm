# v2.3 跨语言契约黄金测试与 Daemon 跨进程 E2E 交接（task-17）

- 负责人：agentterm-dev-ds（task-17 / task-18）
- 分支 `feat/v2.3-contracts-e2e-hardening`，Draft PR [#151](https://github.com/SophiaData/AgentTerm/pull/151)，base `main`
- 分支起点 `429e74f`（#150 head）。#150 已合入 main（tip `1eb85cf`），`git diff 429e74f 1eb85cf` 为空，故相对 main 的 diff 只有本分支改动
- 不修改 #150、不 force push、不合并；验证以 GitHub Actions `Project quality` 为准
- 提交：`a33c8fa`（UI 收口）、`515410f`（daemon 保留租约指引）、`af3970b`（共享黄金夹具）、`fea3fbe`（真子进程 E2E）、`a8ef897`（首轮 handoff 格式化）、`51b362e` / `e912bac` / `0f6f58f`（第 1 轮复审修复，见 §7）

## 1. 阶段 A：PR #150 遗留低危项

### A1 看板窗口外保留租约提示

- `src/board/useWorkflowWorkspace.ts`：新增 `windowLeaseHintRunIdsRef` 记录当前 `windowLeaseHint` 覆盖的 runId。`reconcileWindowLeases` 成功写入提示时同步记录（无提示则清空）；`load` 收到新快照后，若存在旧提示且新 `orphanRunIds` 不再包含其中任一 runId，则在 `reconcileWindowLeases` 整体写入之前先清 `windowLeaseHint` 与 ref；`orphanRunIds` 为空时同样清理。不会提前清掉仍然 orphaned 的旧提示。
- 测试 `src/board/WorkflowWorkspace.test.tsx`：新增 `clears a stale window-lease hint when the next snapshot no longer reports its run as orphaned`（首轮提示 run-stale-hint；刷新后新快照只含 run-next-orphan，断言旧提示在新 lookup 返回前即消失，随后出现 run-next-orphan 的新提示）。

### A2 WorktreeReviewPanel 乱序守卫

- `src/worktree/useWorktreeReviewPanel.ts`：原先 `openReview`、`selectScope` 与 `workflowRunId` 查询共用一个 `guard`，改为三个独立的 `useLatestRequestGuard()`：`runLookupGuard`（仅 workflowRunId lookup effect 与 catch 的 invalidate）、`openReviewGuard`、`scopeGuard`。
- `openReview`：`openReviewGuard.begin()` 后 `scopeGuard.invalidate()`，await 之后仅当 `openReviewGuard.isCurrent(seq)` 才 `setReview` / `setLoading(false)` / `onNotice`；依赖加入 `openReviewGuard, scopeGuard`。
- `selectScope`：`scopeGuard.begin()` 后同时 `openReviewGuard.invalidate()`（复审修复 M1），await 之后同样按 `isCurrent` 守卫 `setReview` / loading / notice。
- 效果：快速切换 Diff Scope（unstaged/staged 等）时旧 diff 不覆盖新 diff；切换 target 时旧的 openReview 迟到响应不会写入新 target，且旧的 runId lookup 也不会干扰新 target 的 diff。
- 测试 `src/worktree/WorktreeReviewPanel.test.tsx`：新增 `keeps the newest Diff Scope snapshot when an older scope response resolves late`（同一批次点 `Loop Checkpoint` 与 `Branch vs Base` 两个 scope 标签，先 resolve 较新的 Branch，再 resolve 旧的 Loop Checkpoint，断言仍显示 Branch 的最新 diff）、`keeps the newest target when a previous openReview resolves after the target switched`（旧 target 的 openReview 挂起 → 切到新 target 并显示新 diff → 旧响应 resolve 后仍显示新 diff）。

### A3 确定性 fake timers

- `src/board/WorkflowWorkspace.test.tsx`：`keeps an in-flight load current and runs a queued refresh after it` 去掉真实 `setTimeout(150)`，改为 `vi.useFakeTimers()` + `await act(async () => { …; await vi.advanceTimersByTimeAsync(60); })`，`afterEach` 改为 `{ cleanup(); vi.useRealTimers(); }`。

### A4 Rust 保留租约暂停写入失败语义

- `crates/agenttermd/src/rpc/workflow.rs`：
  - 新增 `pub(crate) enum RetainedLeaseState { ExpiredSameEpoch, ActiveSameEpoch, SupersededOrMissing, Unavailable }`（`as_str()` → `expired_same_epoch` / `active_same_epoch` / `superseded_or_missing` / `unavailable`）与 `RetainedLeaseGuidance { state, retryable, message }`。
  - `BoardService::retained_lease_pause_guidance(run_id, lease_epoch)`：经 `list_bot_comms(run_id 过滤)` 回读 leases，同 runId+leaseEpoch 存在且 `expires_at <= now` → `ExpiredSameEpoch`（retryable=true，指引同一 runId+leaseEpoch 重试 `workflow.pause` 以暂停并释放）；存在未过期 → `ActiveSameEpoch`（retryable=true，多为存储错误，检查日志/SQLite 后同 epoch 重试）；不存在 → `SupersededOrMissing`（retryable=false，不要用旧 epoch 重试，改用 `bot_comms.list` 核对当前状态与 leaseEpoch）；回读失败 → `Unavailable`（retryable=true）。
  - `BoardService::worker_termination_failure(run_id, lease_epoch, keep_lease)`：`Ok(())` → `WORKER_TERMINATION_FAILED` retryable=true「旧 Worker 未能可靠终止，运行已暂停但租约仍保留，请用同一 runId 与 leaseEpoch 重试 workflow.pause 以释放租约」；`Err` → 结构化 `eprintln!`（`event=worker_termination_failed_pause_write_failed`、`runId`、`leaseEpoch`、`leaseState`、`retryable`、`guidance`、`errorCode`、`errorMessage`），RPC 文案「…：{pause error}。{guidance}」，`retryable = guidance.retryable`。
  - 三处调用（`pause_workflow_rpc`、`decide_action_approval` 的 approve 且非 duplicate 且 runtime enabled、`interject` 的旧 worker 未终止分支）统一传入 `&run_id, lease_epoch`；`decide_action_approval` 其余分支保持原文案/true。
- `crates/agenttermd/src/rpc/mod.rs`：`mod workflow;` → `pub(crate) mod workflow;`（供 workflow_runtime 引用状态枚举）。
- `crates/agenttermd/src/workflow_runtime/mod.rs` `handle_thread_start_failure` 的 `pause_workflow_keeping_lease` 失败分支复用 `retained_lease_pause_guidance`：结构化日志新增 `leaseState`、`retryable`、`guidance`，`leaseRetained = state != SupersededOrMissing`；错误文案追加指引，`retryable = guidance.retryable`。
- 测试 `crates/agenttermd/src/rpc/tests.rs`：新增 `retained_lease_pause_guidance_matches_the_observed_lease_state`（同一 run 依次观察 Active → heartbeat 置过期 → Expired → 新 epoch 接管后 SupersededOrMissing 且 `!retryable`、文案含「不要用旧 epoch 重试 workflow.pause」）。
- 测试清理：新增 `TempStderrLog`（`Drop` 删除临时文件），`a_failed_monitor_thread_start_that_cannot_stop_the_worker_keeps_the_lease` 与 `a_failed_monitor_thread_start_reports_a_rejected_pause_write_with_the_real_error` 改用它，后者新增「租约已过期但仍保留」「重试 workflow.pause」文案断言。

## 2. 阶段 B：TS ↔ Rust 共享 JSON 黄金夹具（`contracts/golden/`）

夹具为 `JSON.stringify(…, null, 2)` + 末尾换行；Rust（serde）与 TS（Vitest `node:fs`）读取同一文件。

| 文件                                       | 关键字段                                                                                                          | 校验方                                                                                            |
| ------------------------------------------ | ----------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| `healthz.json`                             | status、daemonId、protocolVersion=1、43 项 features                                                               | core `golden_contracts.rs`、TS `daemonGoldenContract.test.ts`、daemon E2E 场景 1                  |
| `healthz-legacy.json`                      | status、daemonId（缺 protocolVersion/features）                                                                   | core、TS（`daemonCompatibilityIssues` 报未上报协议版本）                                          |
| `capabilities.json`                        | protocolVersion、daemonId、schemaVersion=2、features、maxRpcBytes=262144、maxEventBytes=262144、maxConnections=16 | core、TS、daemon `golden_contracts.rs`（`rpc::capabilities("daemon-golden")`）、daemon E2E 场景 1 |
| `daemon-status.json`                       | connected、address、daemonId、error=null、protocolVersion、features                                               | Tauri `daemon_client.rs` `golden_contract_tests`、TS                                              |
| `daemon-status-legacy.json`                | protocolVersion=null、features=[]                                                                                 | Tauri、TS                                                                                         |
| `bot-comms-query.json`                     | runId、issueId、limit、runStatus、runLimit、worktreeId（6 个可选过滤字段）                                        | core、TS                                                                                          |
| `bot-comms-query-future.json`              | 上述 6 字段 + 未知 `futureFilter`                                                                                 | core（反序列化等于 query、未知字段被忽略）、TS                                                    |
| `bot-comms-snapshot.json`                  | revision、seq、comms[1]、policies[1]、runs[1]、runsTruncated、leases[1]                                           | core、TS                                                                                          |
| `workflow-run.json`                        | `WorkflowRun` 全字段（RUNNING 样例）                                                                              | core、TS 字段键                                                                                   |
| `worktree-lease.json`                      | `WorktreeLease` 全字段（CODER 样例）                                                                              | core、TS 字段键                                                                                   |
| `rpc-error-stale-lease.json`               | `ERR_STALE_LEASE` retryable=false                                                                                 | core、TS                                                                                          |
| `rpc-error-worker-termination-failed.json` | `WORKER_TERMINATION_FAILED` retryable=true                                                                        | core、TS                                                                                          |
| `rpc-error-limit-exceeded.json`            | `LIMIT_EXCEEDED` retryable=false                                                                                  | core、TS                                                                                          |

测试：

- `crates/agentterm-core/tests/golden_contracts.rs`（6 个）：`capabilities_golden_matches_the_protocol_constants_and_round_trips`、`healthz_golden_matches_the_protocol_constants_and_legacy_shape_is_tolerated`、`bot_comms_query_golden_covers_all_six_filters_and_tolerates_unknown_fields`、`bot_comms_snapshot_golden_round_trips_runs_leases_and_truncation_flag`、`workflow_run_and_worktree_lease_goldens_round_trip`、`rpc_error_goldens_round_trip_and_the_stale_lease_code_matches_the_protocol_constant`。断言 serde 反序列化 → 再序列化与夹具 JSON 相等、枚举值、`PROTOCOL_VERSION`、3 个 `FEATURE_*` 常量在 features 中精确存在、query 恰好 6 个键。
- `crates/agenttermd/tests/golden_contracts.rs`（1 个）：`daemon_capabilities_match_the_shared_golden_fixture`。
- `src-tauri/src/daemon_client.rs`：抽出纯函数 `daemon_status_from_health(address, result) -> DaemonStatus`（`health()` 复用），`#[cfg(test)] mod golden_contract_tests` 的 `daemon_status_ipc_shape_matches_the_shared_golden_fixtures` 校验两份 DaemonStatus 夹具。
- `src/shared/daemonGoldenContract.test.ts`（5 个）：常量与 `daemonCompatibilityIssues`（当前 / 旧版 / 离线 / 错版本）、DaemonStatus、BotCommsQuery 与未知字段、BotCommsSnapshot/WorkflowRun/WorktreeLease 字段键、RpcError 与 `ERR_STALE_LEASE`。
- `tsconfig.json`：`types` 调为 `["node", "vite/client", "vitest/globals"]`；第 1 轮复审后已拆分为生产 `tsconfig.json`（仅 `["vite/client"]`、排除 `src/**/*.test.{ts,tsx}`）与 `tsconfig.test.json`（见 §7）。
- 纳入既有流水线：`pnpm check:frontend` 含 `pnpm test`（vitest 自动发现 `src/**/*.test.ts`）；`pnpm check:rust` 含 `cargo test --workspace`（自动发现 `crates/*/tests/*.rs` 与 `src-tauri` 单测），未改 project-policy。

## 3. 阶段 C：`agenttermd` 真子进程 E2E

文件 `crates/agenttermd/tests/daemon_process_e2e.rs`，5 个 `#[test]`，启动 `env!("CARGO_BIN_EXE_agenttermd")`：`--port 0`、`AGENTTERM_DAEMON_DATA_DIR=<隔离临时目录>`、`AGENTTERM_MAX_CONCURRENT_WORKERS=1`、`AGENTTERM_CODER_BIN=<sleeper 脚本>`、`AGENTTERM_CODER_ARGS_JSON=[]`。真实 TCP HTTP（手写最小 HTTP/1.1 客户端）与 `tungstenite` WebSocket。

| 场景                                         | 测试函数                                                                                | 覆盖点                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| -------------------------------------------- | --------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1 启动、鉴权、健康检查                       | `process_e2e_startup_auth_and_health_share_the_golden_contract`                         | 无 token / 错 token 访问 `/healthz`、`/capabilities` → 401 且 error 为「需要有效的 Bearer token」；匿名 POST `/rpc` → 401；`/identity` 无需 token 且 daemonId 一致；`/healthz`、`/capabilities` 替换 daemonId 后等于共享黄金夹具；`hello`/`capabilities` RPC 的 `result.value` 与 `/capabilities` 完全相等；healthz 与 capabilities 的 protocolVersion/features 一致                                                                                                             |
| 2 跨进程并发派发限流                         | `process_e2e_concurrent_dispatch_over_real_http_connections_admits_only_one_run`        | 4 个独立 HTTP 连接在 `Barrier::new(4)` 同时发起 `workflow.dispatch`：4 个不同 issueId × 4 个各自独立 worktree（`wt-limit-0..3`，各配独立 task）→ 恰好 1 个成功 `created=true`、run RUNNING、lease 带真实 childPid 且 run/lease/worktree 同一 index；3 个 `LIMIT_EXCEEDED` retryable=false；`bot_comms.list` runs=1、leases=1、无孤儿 run/lease；同 epoch `workflow.pause` 后 run PAUSED 且租约释放                                                                               |
| 3 重启恢复保留租约                           | `process_e2e_restart_recovers_a_retained_lease_into_an_interrupted_run`                 | 派发 RUNNING 后 `daemon/stop`；直接以 `SqliteBoardRepository::open` 回读确认 run 仍 RUNNING、租约仍保留；同 data dir 起新 daemon（daemonId 不同）→ run INTERRUPTED、`pauseReason=ORPHAN_RECOVERED`、leases 空、存在 `orphan-recovery:<newDaemonId>:` 前缀 system comm（payload `kind=orphan_lease_recovered`、`worktreeId`、`leaseEpoch`、`autoRestarted=false`）；旧 `(runId, leaseEpoch)` 再 `workflow.pause` → `ERR_STALE_LEASE` retryable=false，run 仍 INTERRUPTED 且无租约 |
| 3b 同 epoch 过期租约经 `workflow.pause` 恢复 | `process_e2e_same_epoch_expired_lease_is_released_by_workflow_pause`                    | 运行中对同一 SQLite 文件 `SqliteBoardRepository::heartbeat_worktree_lease("wt-expired", run_id, lease_epoch, 0, 0)` 使 `expiresAt=0`（daemon 心跳只续 `expires_at > now` 的租约，过期状态稳定）；`assert_run_worktree_lease_allow_expired` 仍可读；错误 epoch `workflow.pause` → `ERR_STALE_LEASE` 且 RUNNING 与过期租约都保留；同 runId+leaseEpoch `workflow.pause` 成功：run PAUSED、`pauseReason=E2E_EXPIRED_RETRY`、租约删除（实际终止运行中的 sleeper）                     |
| 4 WebSocket 断线重连与 daemon 重启           | `process_e2e_websocket_events_resume_after_reconnect_and_restart_without_revision_loss` | WS 连接带 Bearer，先 `hello` 得 Capabilities；两次 `board/taskCreate` 的 `board/changed` revision r0+1、r0+2，seq 连续 +1；断开后创建 task 不回放，重连前 `board/snapshot` = r0+3 且 tasks=3；重连同 token，再 taskCreate → revision r0+4、seq 严格递增；`daemon/stop` 重启后 snapshot revision 仍 r0+4、tasks=4，新事件 revision/seq 均 r0+5，snapshot 最终 r0+5                                                                                                                |

实现要点：

- 临时 git：`git init` 一个 origin 仓并提交 seed，`git worktree add -b e2e/work <project>/wt HEAD`；并发场景用 `prepare_worktrees(4)` 在同一 origin 上建 `wt-0..3` 与分支 `e2e/work-0..3`；把 `fs::canonicalize` 结果作为 `projectId` / `worktree.path`；先 `board/taskCreate` 再 `board/worktreeAttach`（taskCreate 时 project 目录不是 git 工作树，不触发后台 auto-dispatch）。
- sleeper：Windows 为 `.cmd`（`@echo off` + `ping -n 60 127.0.0.1 >NUL`）；Unix 为 `#!/bin/sh` + `sleep 60` 并 chmod 755。
- 等待：`wait_until` 25 ms 轮询 + 20 s deadline；无固定 sleep。`DaemonHandle::drop` 在子进程仍在时 `kill()` + `wait()`；`Harness::drop` 递归删除本测试自建的临时目录。E2E 本地连续 4 次全通过，`%TEMP%` 无 `agenttermd-e2e-*` 残留。
- 本地 Windows 实际耗时：5 个用例并行 1.6–4.9 s（首轮；后续重复约 1.7 s）。
- 各用例独立随机端口、独立临时目录，可并行；未修改进程级环境变量。

## 4. 阶段 D：剩余热路径模块化盘点（不拆分，留 v2.4）

结论：本 PR 已含 A/B/C 大量改动，再做行为等价拆分会扩大评审面；按「宁精勿滥」只列清单不拆。按行数统计（`src/**/*.{ts,tsx}`、`crates/**/*.rs`、`src-tauri/src/**/*.rs`，不含测试文件；新文件 `daemon_process_e2e.rs` 1080 行、`files` 行数含末尾换行）：

| 文件                                                    | 行数 |
| ------------------------------------------------------- | ---- |
| `src-tauri/src/sessions.rs`                             | 4212 |
| `crates/agentterm-core/src/repository.rs`               | 2910 |
| `src-tauri/src/task_relay.rs`                           | 2782 |
| `src-tauri/src/acp.rs`                                  | 2639 |
| `src-tauri/src/task_ledger.rs`                          | 2369 |
| `src-tauri/src/task_document.rs`                        | 2091 |
| `src-tauri/src/task_commands.rs`                        | 1968 |
| `src/TaskWorkbench.tsx`                                 | 1893 |
| `src/App.tsx`                                           | 1857 |
| `crates/agenttermd/src/rpc/mod.rs`                      | 1695 |
| `src-tauri/src/worktree.rs`                             | 1578 |
| `src-tauri/src/schedule_mcp.rs`                         | 1502 |
| `src-tauri/src/task_team.rs`                            | 1453 |
| `crates/agentterm-core/src/automation_store/mod.rs`     | 1424 |
| `crates/agentterm-core/src/automation.rs`               | 1377 |
| `crates/agenttermd/src/workflow_runtime/mod.rs`         | 1306 |
| `src-tauri/src/autopilot.rs`                            | 1209 |
| `src-tauri/src/task_process.rs`                         | 1202 |
| `src-tauri/src/updates.rs`                              | 1140 |
| `src/acp/AcpSessionView.tsx`                            | 1133 |
| `crates/agenttermd/tests/daemon_process_e2e.rs`（新增） | 1080 |
| `src-tauri/src/daemon_client.rs`                        | 991  |
| `crates/agenttermd/src/daemon.rs`                       | 852  |
| `src-tauri/src/task_board.rs`                           | 841  |
| `crates/agenttermd/src/rpc/workflow.rs`                 | 827  |
| `src-tauri/src/session_history.rs`                      | 823  |
| `src/shell/AppShell.tsx`                                | 806  |
| `src/acp/AcpComposer.tsx`                               | 798  |
| `src-tauri/src/tools.rs`                                | 770  |
| `src-tauri/src/scheduled_tasks/mod.rs`                  | 743  |
| `src/board/BoardDetailDrawer.tsx`                       | 730  |
| `src-tauri/src/projects.rs`                             | 716  |
| `crates/agentterm-core/src/automation_store/leases.rs`  | 648  |
| `src/board/WorkflowGraphView.tsx`                       | 634  |
| `src/workbenchState.ts`                                 | 595  |
| `src/terminal/useLauncher.ts`                           | 586  |
| `src/acp/AcpRichText.tsx`                               | 578  |
| `crates/agenttermd/src/process.rs`                      | 565  |
| `crates/agenttermd/src/cli.rs`                          | 531  |
| `src/worktree/WorktreeReviewPanelView.tsx`              | 510  |
| `src/board/BoardPanel.tsx`                              | 508  |
| `src/board/useWorkflowWorkspace.ts`                     | 503  |

测试文件：`crates/agenttermd/src/rpc/tests.rs` 3139、`crates/agentterm-core/src/automation_store/tests.rs` 2132、`crates/agenttermd/src/workflow_runtime/tests.rs` 1858、`src/taskWorkbench.test.tsx` 1777、`src/AutoWorkspace.test.tsx` 1213、`src/board/WorkflowWorkspace.test.tsx` 1134、`src-tauri/src/scheduled_tasks/tests.rs` 968、`src/App.dom.test.tsx` 852、`src/worktree/WorktreeReviewPanel.test.tsx` 814。

v2.4 候选方向（仅评估，未实施）：`rpc/mod.rs` 的 RPC 路由/参数解析与各 handler 分文件；`automation_store/mod.rs` 按 board / workflow / bot comms 子域拆分（租约已独立为 `leases.rs`）；`App.tsx` 的顶层空间装配与状态编排拆 Hook；`sessions.rs` 的会话生命周期 / 终端事件拆分；测试模块共用 fixture 工厂。

## 5. 首轮验证记录

本地（Windows，rustc 1.100.0 / clippy 0.1.100）：

- `pnpm test`：44 个文件、429 passed（含 `daemonGoldenContract.test.ts` 5、`WorkflowWorkspace.test.tsx` 16、`WorktreeReviewPanel.test.tsx` 14）。
- `pnpm typecheck`、`pnpm lint`、`pnpm format:check`、`node scripts/contract_tests.mjs`（15 ok）、`node scripts/check-release-config.mjs` 全部通过。
- `cargo test --workspace`：exit 0；汇总 349 + 65 + 6 + 18 + 72 + 5 + 1 = 516 passed，4 ignored。其中 `rpc` 72（含新增 guidance 用例）、core `golden_contracts` 6、daemon `golden_contracts` 1、`daemon_process_e2e` 5。`cargo test -p agentterm --lib golden_contract_tests`：1 passed。
- E2E 套件本地连续运行 4 次均 5/5 通过（含 `--test-threads=1` 与默认并行），临时目录无残留。
- `cargo fmt --all -- --check`、`git diff --check` 通过。
- clippy：`cargo clippy -p agentterm-core -p agenttermd --all-targets -- -D warnings` 在本机 1.100 只剩既有 `cli.rs` 的 `chunks_exact_to_as_chunks`（本次未改的代码）；`-A clippy::chunks-exact-to-as-chunks` 后 core/daemon 全通过。`cargo clippy -p agentterm --all-targets -- -D warnings` 同理只剩既有 `scheduled_tasks/schedule.rs` 的 `needless_range_loop`，允许后通过。CI 固定 Rust 1.90.0，无这两个新 lint。
- 未在本机执行 `pnpm build`、`pnpm check:frontend` / `pnpm check:rust` 全量入口（只跑了组成检查）；完整验证以 CI 为准。

CI：代码 head `fea3fbe` 的 `Project quality` run [50655673751](https://github.com/SophiaData/AgentTerm/actions/runs/50655673751) 四个 job 全部 success（changes / frontend / rust-windows / quality (macos-latest)）。随后仅新增本 handoff 的 docs 提交在 run [50656176001](https://github.com/SophiaData/AgentTerm/actions/runs/50656176001) 中 frontend 因本文件未过 Prettier 格式检查失败（其余三个 job success）；已对本文档执行 `pnpm exec prettier --write` 并重跑；首轮最终 head `a8ef897` 的 run [50656614592](https://github.com/SophiaData/AgentTerm/actions/runs/50656614592) 四个 job 全部 success。第 1 轮复审修复后的验证见 §7。

## 6. 已知边界

- `retained_lease_pause_guidance` 是写失败后的回读推断：回读本身失败归类 `unavailable` 且 `retryable=true`（提示检查存储与日志后同 epoch 重试）；不会自动重试写操作。
- `pause_workflow_keeping_lease` 成功时 `WORKER_TERMINATION_FAILED` 文案统一为「请用同一 runId 与 leaseEpoch 重试 workflow.pause 以释放租约」，`retryable=true` 不变。
- 过期租约用例通过直接写同一 SQLite 文件把 `expiresAt` 置 0 模拟心跳超时，不等待真实 30 s TTL；只覆盖同 epoch 的 `workflow.pause` 恢复与错 epoch 拒绝。
- 重启场景走优雅 `daemon/stop`（终止 worker、保留 RUNNING run 与租约），未覆盖 SIGKILL 强杀 daemon；恢复走新进程启动时的 `recover_orphan_leases`。
- WebSocket 断线期间事件不回放（现有设计）：重连客户端先用 `board/snapshot` 取 revision，再消费后续事件；测试断言重连后 revision 不丢、seq 持续递增以及 daemon 重启后 revision 不回到旧值。
- 黄金夹具为手写共享 JSON，靠双侧测试防漂移；`BotCommsQuery` 仍不加 `deny_unknown_fields`（向前兼容），未知字段行为由 `bot-comms-query-future.json` 固定。
- 阶段 D 未做任何拆分；文件行数会随后续 PR 变化，清单为本次盘点结果。

## 7. 第 1 轮线上交叉复审修复（6 中危 + 3 低危，head `0f6f58f`）

复审结论「改后合并」（0 高危 / 6 中危 / 7 低危）。6 项中危与点名的 3 项低危已修；其余 4 项低危按「记录后续债、不扩大范围」处理（见本节末尾）。提交：`51b362e`（UI）、`e912bac`（daemon）、`0f6f58f`（TS 契约与 tsconfig 拆分）。

| 复审项                                                                | 修复                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | 验证                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| --------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| M1 `selectScope` 未作废 `openReviewGuard`                             | `src/worktree/useWorktreeReviewPanel.ts`：`selectScope` 在 `scopeGuard.begin()` 后同步调用 `openReviewGuard.invalidate()`，`openReview` 与 `selectScope` 现在真正互相作废（同时更新守卫注释）。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | `WorktreeReviewPanel.test.tsx` 新增 `keeps the newest Diff Scope snapshot when an in-flight openReview resolves after it` 与 `keeps loading until the newest Diff Scope snapshot lands when a superseded openReview resolves early`：同一批次点「刷新 Diff」+「Loop Checkpoint」标签让 openReview 与 worktree_snapshot 真正并发，覆盖两种情况（scope 先回、旧 openReview 晚回；旧 openReview 先回但不得清 loading）。临时移除该 invalidate 后两个新用例均失败，恢复后 16/16 通过 |
| M2 `workflow_runtime` 错误文案无条件声称「租约仍保留」                | `crates/agenttermd/src/workflow_runtime/mod.rs` `handle_thread_start_failure`：仅当 `guidance.state != RetainedLeaseState::SupersededOrMissing` 时拼上「，租约仍保留」；Superseded/Missing 分支不再声称保留。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | 定向 `cargo test -p agenttermd --lib` 的 3 个相关用例通过：`a_failed_monitor_thread_start_reports_a_rejected_pause_write_with_the_real_error`、`a_failed_monitor_thread_start_that_cannot_stop_the_worker_keeps_the_lease`、`retained_lease_pause_guidance_matches_the_observed_lease_state`                                                                                                                                                                                     |
| M3 `RetainedLeaseState::Unavailable` 分支缺测                         | `crates/agenttermd/src/rpc/tests.rs` `retained_lease_pause_guidance_matches_the_observed_lease_state` 末尾：`board.shutdown()` 关闭写队列后 `list_bot_comms` 返回 `Err`（与租约表缺失/不可读同走 `retained_lease_pause_guidance` 的 `Err(_)` 分支），断言 `state == Unavailable`、`retryable`、文案含「无法回读租约状态」与「重试 workflow.pause」。                                                                                                                                                                                                                                                                                                                                                 | 同用例通过（lib 72 passed）                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| M4 并发 E2E 共用同一 worktreeId 且无 Barrier                          | `crates/agenttermd/tests/daemon_process_e2e.rs`：`Harness::prepare_worktree` 拆出 `seed_origin` / `add_worktree`，新增 `prepare_worktrees(n)` 在同一 origin 上建 `wt-0..n-1` 与分支 `e2e/work-0..n-1`；`attach_worktree_via_rpc` 接收 branch。场景 2 建 4 个 task + 4 个 worktree（`task-limit-0..3` / `wt-limit-0..3`），4 线程 `Barrier::new(4)` 同时放行后各自真实 HTTP 连接派发；断言唯一被接受者的 run.issueId / taskId / worktreeId 与 lease.worktreeId 指向同一 index（`wt-limit-0..3` 之一），其余 3 个 `LIMIT_EXCEEDED`。                                                                                                                                                                   | `cargo test -p agenttermd --test daemon_process_e2e process_e2e_concurrent_dispatch` 1 passed（1.82 s）；整套 5/5 passed                                                                                                                                                                                                                                                                                                                                                         |
| M5 TS 黄金测试本地手写类型/字面量                                     | `src/shared/daemonCompatibility.ts` 新增生产类型 `DaemonStatus`、`DaemonHealthz`、`DaemonCapabilities`、`DaemonRpcError` 及常量 `ERR_STALE_LEASE` / `WORKER_TERMINATION_FAILED` / `LIMIT_EXCEEDED`；`useDaemonCompatibilityIssues.ts` 的 `daemon_status` invoke 改用 `DaemonStatus`。`src/shared/daemonGoldenContract.test.ts` 删除全部本地复写类型，改用生产类型/常量；每份键表用 `Record<keyof T, true>` 绑定生产类型（类型增删字段先在此 typecheck 失败），运行时断言 healthz / capabilities / daemonStatus / RpcError / WorkflowRun / WorktreeLease / BotCommsSnapshot / BotCommsQuery 的键集合，并补 `snapshot.comms[0]`（`BotComm`）与 `snapshot.policies[0]`（`BotCommPolicy`）的键集合断言。 | `daemonGoldenContract.test.ts` 5/5、`daemonCompatibility.test.tsx` 8/8；`pnpm typecheck` 通过                                                                                                                                                                                                                                                                                                                                                                                    |
| M6 根 `tsconfig.json` 把 `node`/`vitest/globals` 泄漏给生产浏览器代码 | `tsconfig.json`：`types: ["vite/client"]`、`exclude: ["src/**/*.test.ts", "src/**/*.test.tsx"]`（src 下无其它测试辅助文件）；新增 `tsconfig.test.json` 继承主配置、`types: ["node", "vite/client", "vitest/globals"]`、`include: ["src/**/*.test.ts", "src/**/*.test.tsx"]`、`exclude: ["node_modules", "dist"]`；`package.json` `typecheck` 改为 `tsc --noEmit && tsc --noEmit -p tsconfig.test.json`，`format` / `format:check` 纳入 `tsconfig.test.json`；`build` 的 `tsc --noEmit` 走生产配置。                                                                                                                                                                                                  | `tsc -p tsconfig.json --listFilesOnly`：383 files、0 个 `.test.ts(x)`（含 vite.config.ts）；`tsc -p tsconfig.test.json --listFilesOnly`：466 files、44 个测试文件；两份 `--showConfig` 的 `types` 分别为 `["vite/client"]` 与 `["node","vite/client","vitest/globals"]`；`pnpm typecheck` 通过                                                                                                                                                                                   |
| 低危：rpc 结构化日志缺 `leaseRetained`                                | `crates/agenttermd/src/rpc/workflow.rs` `worker_termination_failed_pause_write_failed` 日志补 `"leaseRetained": guidance.state != RetainedLeaseState::SupersededOrMissing`，与 runtime 一致。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | clippy / 定向测试通过                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| 低危：`TempStderrLog::create` 并发防撞                                | `crates/agenttermd/src/rpc/tests.rs`：`AtomicU64` 序号加入文件名（label + pid + 毫秒 + 序号），`OpenOptions::create_new(true)` 独占创建后写入。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | lib 72 passed                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| 低危：启动轮询遇瞬态连接错误直接 panic                                | `crates/agenttermd/tests/daemon_process_e2e.rs`：拆 `try_http_raw(...) -> io::Result<Reply>`（connect / 读写超时 / HTTP 解析都返回 Err），`http_raw` 仅包装 panic 供断言路径使用；`start_daemon` 的 `/healthz` `wait_until` 改用 `try_http_raw(...).ok()?` 失败继续重试。                                                                                                                                                                                                                                                                                                                                                                                                                            | E2E 5/5 passed                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |

本轮本地验证（Windows，rustc 1.100.0）：

- `pnpm test`：44 文件 431 passed（首轮 429 + WorktreeReviewPanel 新 2 例）。`pnpm typecheck`（两份 tsconfig）、`pnpm lint`、`pnpm format:check` 通过。
- `cargo test -p agenttermd --lib`：72 passed；`cargo test -p agenttermd --test daemon_process_e2e`：5 passed（并发场景单独运行 1 passed，1.82 s）。
- `cargo fmt --all -- --check` 通过；`cargo clippy -p agentterm-core -p agenttermd --all-targets -- -D warnings -A clippy::chunks-exact-to-as-chunks` 通过（本机 1.100 的既有 lint 见 §5）。
- 未在本机跑全量 `cargo test --workspace` / `pnpm build` / `pnpm check:frontend` / `pnpm check:rust`；完整矩阵以 CI 为准。

CI：修复 head `0f6f58f` 的 `Project quality` run [50661671154](https://github.com/SophiaData/AgentTerm/actions/runs/50661671154) 四个 job 全部 success（changes / frontend / rust-windows / quality (macos-latest)）。

仍留后续债的低危项（未在本轮改动，均非本 PR 回归）：

- Unix 下 `DaemonHandle::drop` 在用例中途 panic 时直接 SIGKILL daemon，独立进程组的 sleeper 可能存活到 `sleep 60` 自然结束（不锁目录）；Windows 有 Job Object 兜底。
- 暂停场景未轮询 childPid 确认退出；`WsClient::read_event` 未区分 Closed 与超时文案。
- `src/board/useWorkflowWorkspace.ts`：窗口外孤儿 >20 条时只追踪前 20 条 lookupIds；孤儿集合部分重叠（{A,B} → {A,C}）时会先整段清空 `windowLeaseHint` 再 reconcile（保守策略，宁清空不误导）。
- `decide_action_approval` / `interject_workflow` 未像 `pause_workflow_rpc` 那样在 `ERR_STALE_LEASE` 时自动回退到保留租约暂停（`RetainedLeaseGuidance` 已给出正确重试指引）；Rust `golden_contracts.rs` 中 `WORKER_TERMINATION_FAILED` / `LIMIT_EXCEEDED` 仍是字面量（待 `protocol.rs` 抽常量后绑定；本轮 TS 侧已导出同名生产常量）。
