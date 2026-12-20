# v2.2 模块化与契约加固交接（task-16）

- 负责人：agentterm-dev-ds（task-16）
- 分支 `feat/v2.2-modularize-contract-hardening`，base `feat/v2.1-registry-recovery-modularize`（PR #149 head `33e68cd`），Draft PR #150
- 不 force push、不合并、不发布；验证以 GitHub Actions `Project quality` 为准
- 编辑范围：`src/board/*`、`src/worktree/*`、`src/shared/*`、`src/shell/*`、`src/App.tsx`、`src/useAutopilotRules.ts`、`src/AutoWorkspace.tsx`、`src/orchestrator/AskOrchestrator.tsx`、`crates/agentterm-core/src/{automation_store,protocol.rs}`、`crates/agenttermd/src/{daemon.rs,rpc/*}`、`src-tauri/src/daemon_client.rs`

## 1. 阶段 A：PR #149 低危收口

- WorkflowWorkspace 窗口外保留租约补拉：按 runId 去重，单次上限 `WINDOW_LEASE_LOOKUP_LIMIT = 20`；主快照先应用，补拉失败与超上限分别提示（`leaseRetryError` / `windowLeaseHint`）；补拉序号（最新请求守卫）防止旧补拉覆盖新快照。
- WorktreeReviewPanel：target 切换到无 run 时在任何新的 `bot_comms_list` 之前同步清空 `workflowRunId` 与 `workflowRunsTruncated`，避免旧 run 被插话。
- `workflow_runtime::handle_thread_start_failure`：Coder 监控线程启动失败时，终止 Worker 成功后走原 `pause_running_workflow` 并删除 stderr；终止失败则 `pause_workflow_keeping_lease` 保留租约、保留 stderr、写结构化告警并返回可重试的 `WORKER_TERMINATION_FAILED`（暂停写入被拒时错误如实说明「未能写入暂停状态，租约仍保留」并附 pause 错误）。`rpc::pause_workflow_keeping_lease` 改为 `pub(crate)`。
- `automation_store` 测试补断言：派发计数查询 `EXPLAIN QUERY PLAN` 命中 `workflow_runs_running_idx`。
- 测试：`src/board/WorkflowWorkspace.test.tsx` 3 个新用例、`src/worktree/WorktreeReviewPanel.test.tsx` 1 个新用例、`crates/agenttermd/src/rpc/tests.rs` `a_failed_monitor_thread_start_that_cannot_stop_the_worker_keeps_the_lease`。

## 2. 阶段 B：共享 async 原语与拆分

- 新增 `src/shared/async/latestRequest.ts`（`createLatestRequestGuard`）、`useLatestRequestGuard.ts`、`useDebouncedEventRefresh.ts`（`EVENT_RELOAD_DEBOUNCE_MS = 120`）；`src/shared/async/asyncGuards.test.tsx` 6 个用例。
- `WorkflowWorkspace.tsx` → `useWorkflowWorkspace.ts`（状态、加载、派发、补拉、`clampMaxLoopsDraft`）+ `WorkflowWorkspaceView.tsx` + `WorkflowRunRow.tsx`（`memo` 行组件）+ 薄壳。
- `WorktreeReviewPanel.tsx` → `useWorktreeReviewPanel.ts` + `WorktreeReviewPanelView.tsx` + `worktreeReviewFormat.ts`（含 `emptyDiffText`、`REVIEW_SCOPES`、`WORKTREE_RUN_LOOKUP_LIMIT` 等纯函数）+ 薄壳。
- `useAutopilotRules.ts`：`mountedRef` + 3 个序号 ref 改为 3 个 `useLatestRequestGuard()`，事件监听改为 `useDebouncedEventRefresh`；返回值 `mountedRef` 改名 `requestGuard`，`AutoWorkspace.tsx` 12 处调用点同步。
- `AskOrchestrator.tsx`：活跃 Run 查询改用 `useLatestRequestGuard`。

## 3. 阶段 C1：派发并发上限与幂等判断放入同一事务

- `automation_store::dispatch_workflow_with_limit(request, max_workers)`：在同一个 `BEGIN IMMEDIATE` 事务内先查该 issue 是否已有活跃 Run（有则按幂等返回 `created: false`，不受上限影响），再 `SELECT COUNT(*) FROM workflow_runs WHERE status = 'RUNNING'`，达到上限返回 `RepositoryError::Limit("活跃 Coder 已达到全局并发上限")`（RPC `LIMIT_EXCEEDED`），否则继续原有的插入 Run / 租约 / 首条 Bot Comm / 策略阻断逻辑并提交。原先分开的 `workflow_dispatch_counts` + `dispatch_workflow` 之间存在跨连接 TOCTOU，现已消除；`dispatch_workflow` 保留为 `max_workers = usize::MAX` 的委托，`workflow_dispatch_counts` 保留供只读调用。
- `rpc::dispatch_workflow` 直接调用 `repository.dispatch_workflow_with_limit(&request, max_workers)`。
- 测试：`automation_store/tests.rs` 新增 `dispatch_with_limit_rejects_at_the_cap_without_writing_and_keeps_idempotent_retries`、`concurrent_capped_dispatches_admit_only_one_new_run`；`rpc/tests.rs` 新增 `workflow_dispatch_limit_rejection_leaves_no_run_lease_or_revision_delta`。

## 4. 阶段 C2：协议版本 / capabilities 自描述与 UI 不兼容提示

- `agentterm-core/src/protocol.rs` 新增行为级 capability 常量 `FEATURE_BOT_COMMS_RUN_FILTERS`（`bot_comms.list.runFilters`）、`FEATURE_BOT_COMMS_WORKTREE_SCOPE`（`bot_comms.list.worktreeScope`）、`FEATURE_WORKFLOW_RETAINED_LEASES`（`workflow.retainedLeases`），`rpc::capabilities` 的 `features` 一并公布。
- daemon `GET /healthz` 增加 `protocolVersion`（1）与 `features`；Tauri `DaemonStatus` 增加 `protocolVersion: Option<u32>`、`features: Vec<String>`（serde camelCase），`health()` 从 `/healthz` 读取，失败路径填 `None` / 空数组。
- 前端 `src/shared/daemonCompatibility.ts`（`daemonCompatibilityIssues` 纯函数、`EXPECTED_DAEMON_PROTOCOL_VERSION = 1`、`REQUIRED_DAEMON_FEATURES`）与 `useDaemonCompatibilityIssues.ts`（调 Tauri `daemon_status`，30s 轮询，失败或形状未知时静默；离线由现有连接告警负责）。`AppShell` 新增可选 `daemonCompatibilityIssues`，在离线告警下方渲染 `role="status"` 的「daemon 协议不兼容」提示；`App.tsx` 挂载该 Hook。
- 测试：`src/shared/daemonCompatibility.test.tsx` 8 个用例（纯函数 + Hook）、`src/shell/AppShell.test.tsx` 2 个新用例、`crates/agenttermd/src/daemon.rs` `healthz_reports_the_protocol_version_and_feature_list`。

## 5. 契约说明

- `BotCommsQuery` 仍不加 `deny_unknown_fields`：新版客户端向旧版 daemon 发送新过滤字段时，旧 daemon 需忽略未知字段才能保持向前兼容；字段语义由 capability（`bot_comms.list.runFilters` / `bot_comms.list.worktreeScope`）协商，不靠反序列化失败。

## 6. 未完成 / 已知边界

- 未新增 TS↔Rust 共享 JSON 黄金样例契约测试（C3）。现有跨语言覆盖仍是各侧单测 + 既有 RPC wire 断言。
- 未新增 agenttermd 跨进程生命周期集成测试（C4：daemon 重启后租约恢复、心跳超时接管、WS 断线重连、并发派发限流的真实子进程端到端）。相关行为目前由 in-process 测试覆盖（`rpc/tests.rs` 的 pause/lease 用例、`daemon.rs` 的 HTTP/WS 测试、`src-tauri/src/daemon_client.rs` 的重连 mock 测试）。
- 前端不兼容提示只在桌面壳 AppShell 中显示；Board / Workflow 等接口本身仍向后兼容（旧 daemon 忽略未知过滤字段），不会阻断旧 daemon 使用。

## 7. 验证记录

- 本地：`cargo fmt --all`、`git diff --check`、Prettier、eslint（改动文件 0 告警）、`pnpm exec tsc --noEmit` 通过；定向 vitest：`WorktreeReviewPanel` 12/12、`WorkflowWorkspace` 15/15、`daemonCompatibility` 8/8、`asyncGuards` 6/6、`AppShell` 10/10（5 个文件 51/51）。未在本地跑 `cargo test` / clippy / 全量前端检查，以 CI 为准。
- CI：最新 head 的 `Project quality` 结论与 run 链接见 PR #150 正文。

## 8. PR #150 第 1 轮 Gemini 复审修复

- `useWorktreeReviewPanel`：`workflowRunId` 查询 effect 在提前返回之前无条件 `guard.invalidate()`，并把 `guard` 加入依赖。切换 target 后旧 Worktree 的迟到 `bot_comms_list` 响应不再覆盖新 target 的 runId（新 target 自带 runId 或 target 被清空都成立）。测试：`WorktreeReviewPanel.test.tsx` 新增「keeps the runId of a target that brings its own run when the previous worktree lookup resolves late」「does not revive a runId when a cleared target's previous lookup resolves late」。
- `useWorkflowWorkspace::load`：`guard.begin()` 移到 `fullLoadRef` 重入判断之后，在途期间收到的刷新只入队、不作废在途请求；catch 改用 `guard.isCurrent(seq)`，`guard` 进入相关 `useCallback` 依赖。存在窗口外保留租约时保留仍在补拉中的旧行与提示，直到本轮补拉整体替换。测试：`WorkflowWorkspace.test.tsx` 新增「keeps an in-flight load current and runs a queued refresh after it」。
- `retryReleaseRetainedLease` 改为 `useCallback` 并直接传给 memo 化的 `WorkflowRunRow`（prop 允许返回 `Promise<void>`），不再因内联箭头每次渲染失效。
- `workflow_runtime::handle_thread_start_failure`：stderr 只在 `stop_worker_registration` 确认终止（`stopped`）后删除；`pause_workflow_keeping_lease` 的 `Err` 分支返回可重试的 `WORKER_TERMINATION_FAILED`，文案为「…未能写入暂停状态，租约仍保留：<pause_error.message>（<error>）」，不再声称运行已暂停；两处结构化告警补 `triggerReason: CODER_THREAD_START_FAILED` 与 `pauseReason: WORKER_TERMINATION_FAILED`（保留 `reason` 与 `errorCode`/`errorMessage`）。测试：`rpc/tests.rs` 新增 `a_failed_monitor_thread_start_reports_a_rejected_pause_write_with_the_real_error`（过期租约使暂停写入被拒），`a_failed_monitor_thread_start_that_cannot_stop_the_worker_keeps_the_lease` 改为断言 stderr 保留。
- `automation_store::tests::concurrent_capped_dispatches_admit_only_one_new_run`：改为同一 SQLite 文件上的两个独立 `SqliteBoardRepository` 连接（真正触发 `BEGIN IMMEDIATE` 写锁竞争），由第三个连接回读提交结果。
- `agentterm-core::protocol::PROTOCOL_VERSION = 1`，`rpc::capabilities` 引用该常量。
- `useDaemonCompatibilityIssues` 的 catch 用函数式更新复用空数组，轮询失败不再产生新数组。
- 第 5 节 `BotCommsQuery` 兼容方向更正为「新版客户端 → 旧版 daemon」。
- 新增测试计数（相对 PR base `33e68cd`）：前端 23 个用例（`asyncGuards` 6、`daemonCompatibility` 8、`AppShell` 2、`WorkflowWorkspace` 4、`WorktreeReviewPanel` 3）；Rust 6 个测试函数（`automation_store` 2、`rpc` 3、`daemon` 1）。
