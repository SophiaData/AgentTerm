# v2.1 Autopilot foundation 交接

- 负责人：agentterm-dev-ds
- 分支 `feat/v2.1-autopilot-foundation`，基线 `2b30b853`（PR #146 head，叠在 #144/#145 上）；PR #147 保持 Draft，未合并、未发布、未 force push
- 编辑范围：`workflow_runtime` 测试拆分与无人值守门禁、handoff 项目隔离、RuntimeInspector / ThreadHandoffPanel 竞态收口、`scheduled_tasks` → `workflow.dispatch` 的受控 Autopilot 桥接、Auto 空间规则台

## 变更范围

### workflow_runtime 与审批门禁

- `workflow_runtime/mod.rs` 2443 → 1135 行，测试抽到 `workflow_runtime/tests.rs`（1317 行）；拆分保留 12 个 `#[test]`。
- 无人值守运行 fail-closed：`spawn_coder` 在 `ApprovalGate::prepare` 之后调用 `ApprovalGate::require_unattended_gate`；`issue_id.trim_start()` 以 `autopilot:` 开头（ASCII 大小写不敏感）且 gate 为 `None` 时拒绝启动 Coder，错误进入该次运行的失败记录。普通交互式运行保持原行为。没有可包装工具时 `prepare` 会清掉刚建的空 gate 目录。
- `workflow.dispatch` 新增可选 `initialInstruction`（trim 后非空，最多 16000 字符）；只在首个 Coder turn 以 `Scheduled directive for this run:` 注入。该 turn 遇到 429 限流重启时仍带同一指令（同一 turn 的续跑）；进入 review 续轮后不重复注入。Autopilot 不再调用 `workflow.interject` 冒充 `HUMAN`。
- `workflow.pause` 新增公开 RPC（`runId` / `leaseEpoch` / `reason`），供调度器在派发后检测到取消时暂停运行。RPC 入口先终止该 run 的全部 Worker（`terminate_run_workers`），成功后才写 Paused 并释放 lease；任一 Worker 终止失败返回 `WORKER_TERMINATION_FAILED` 且不先暂停 / 不释放租约，便于重试，杜绝旧 Worker 与新 Worker 双写同一 Worktree。`pause_workflow`（仅 DB）只留给内部失败回退路径。

### 受控 Autopilot

- 规则存于既有 `scheduled_tasks` 单写者 JSON journal（`tool_id = "autopilot"`），payload 保存 `projectId`、`prompt`、`maxLoops`、`maxWallSecs`、`concurrencyLimit`；创建 / 更新把项目路径规范化并写入同一个 canonical id。
- 预算在创建、执行与 dispatch 三层复核：Autopilot `max_loops` 1..=8、`max_wall_secs` 60..=10800、并发固定 1，`maxTurns` 固定 8；`dispatch_workflow` 硬上限 `max_loops` 1..=12、`max_turns` 1..=64、`max_wall_secs` 1..=43200。
- `run_autopilot`：取消检查 → payload / 预算复核 → 项目登记复核 → `board.snapshot` → 目标选择 → `workflow.dispatch`。目标必须且只能有一个：同项目、非 Done、存在未归档且无 writer lease、目录真实存在的 Worktree 的 Board 任务；0 个或多个都拒绝并说明原因。
- 幂等键 `autopilot:{ruleId}:{triggerMs}`；`tick_with` 在推进 `next_run_at_ms` 前捕获本次到期槽位，`run_now` 用触发时刻，连续手动触发不再碰撞。`idempotency_key_from_output` 只接受合法键字符（ASCII 字母数字与 `:` `_` `.` `-`）并去掉尾部 `:`，失败文案中的中文括号 / 标点不再污染键值。dispatch 失败、响应缺 `value`、响应解析失败、未进入 RUNNING 的文案均携带 `idempotencyKey=…`；派发后若检测到取消同样携带 `run=…` 与 `idempotencyKey=…` 报错并调用 `workflow.pause`。
- 通用定时任务 IPC 与 Autopilot 隔离：`list_scheduled_tasks` / `scheduled_tasks_snapshot` 过滤 Autopilot 规则及运行标记；`set_scheduled_task_enabled` / `remove_scheduled_task` / `run_scheduled_task_now` 对 Autopilot 规则返回明确拒绝；`trigger_scheduled_event` 不触发 Autopilot，且 Autopilot 不允许 GitEvent 调度。`cancel_scheduled_task` 保留可用，作为停止在跑任务的安全出口。
- `autopilot_list` 对损坏规则返回带 `error` 占位条目并隔离，不阻断其它规则；`autopilot_set_enabled` 对损坏规则拒绝并提示先编辑保存；`autopilot_update` 可修复损坏规则，且修复保存时后端强制 `enabled = false`（不沿用损坏记录上的 `enabled: true`），需操作员核验后显式启用。`autopilot_dry_run` 只读预检项目登记、Board 快照与目标选择，返回 `accepted` 与包含 `max_turns=8` 的摘要，不写 journal、不推进 `next_run_at_ms`、不调用 dispatch。
- `src/AutoWorkspace.tsx`：编辑已启用且可读的规则保存时保留原 `enabled`；修复带 `error` 的损坏规则时草稿固定 `enabled: false`，成功反馈为「损坏规则已修复保存，默认停用，请核验后手动启用」；`reset()` 同时清 `actionError`；数字输入以字符串暂存，提交前校验整数与区间；`loadError` / 操作错误（`.at-inline-error` + `role="alert"`）与成功反馈（`.at-inline-feedback` + `role="status"`）分离，轮询与 `workflow:changed` 重载不清除反馈；`load` 带请求序号与卸载守卫，`toggle` / `dryRun` / 保存有 per-rule pending 与防连点；`listen(...).then(...).catch(...)`，监听在卸载后才 resolve 时立即调用返回的 unlisten；项目列表变化时重置无效 project；规则行按钮 `aria-label` 含规则名。
- `src/styles.css` 的 `.autopilot-*` 改用已定义的 `--at-*` 令牌（边框、表面、文本、焦点环、圆角），tabular-nums、px 字号、`.autopilot-grid` 1440px 居中，媒体查询对齐 1360 / 1100 断点。

### Handoff 项目隔离与前端竞态收口

- `ThreadHandoffQuery.project_ids` 下推到 daemon `thread_handoff_list` 与 SQL：`bot_comms JOIN workflow_runs JOIN tasks`，在 `LIMIT` 之前按 `tasks.project_id IN (…)` 过滤；空项目列表直接返回空；`run_id` 统一 trim 后判空。Tauri 侧用 `ProjectStore.list()` 的已登记项目 id 覆盖 `project_ids`，有 `run_id` 时只做一次 `ensure_run_project` 且 RPC / 解析错误向上返回；不再逐条拉快照，也不再内存 retain 截断。
- `ThreadHandoffPanel.copyHandoff` 用递增 `copySeqRef` 只接受最后一次复制结果；`load` 带请求序号与 mounted 守卫，`createHandoff` 复用 mounted 守卫。
- `RuntimeInspector.clearRateLimit` 的异步状态写入加 mounted 守卫。

## 验证

- 本地按约束只做源码 / diff review、`cargo fmt --all` 与 Prettier，不运行自动测试 / 类型检查 / lint / 构建。
- GitHub Actions `Project quality`：`changes` / `frontend` / `rust-windows` / `quality (macos-latest)` 全绿（最终 head 与 run 见 PR #147）。
- 新增 / 更新测试：
  - `automation_store/tests.rs`：跨项目 `thread_handoff_list` 在全局 LIMIT 前按 `project_ids` 过滤、trim run id、空 scope、组合 scope。
  - `autopilot.rs`：项目登记与 canonical id、损坏规则隔离与修复（修复不会隐式启用）、只读 Dry-Run 预检（含 max_turns）、执行前预算 / 项目复核、幂等键解析（含中文标点包裹的真实失败文案）。
  - `scheduled_tasks.rs`：通用 IPC 对 Autopilot 的过滤与拒绝、运行标记隔离、GitEvent 拒绝、幂等键锚定触发槽位、目标选择跳过 Done / archived / leased / 缺失目录 / 多候选。
  - `workflow_runtime/tests.rs`：Autopilot 无 gate 时 fail-closed（`autopilot:` 标记大小写不敏感），普通运行保持原行为；空 gate 目录清理；首轮 Coder 429 重试仍带 `initialInstruction`、loop 2 不重复注入。
  - `rpc/tests.rs`：`workflow.pause` 终止注册的 Coder / Reviewer Worker 并移除注册、释放 lease、状态 Paused；Worker 无法终止时返回 `WORKER_TERMINATION_FAILED` 且 run 仍 Running、lease 保留。
  - `task_board.rs`：`thread_handoff_list_scoped` 推送 `projectIds`、trim run id、错误上抛、空 scope。
  - `AutoWorkspace.test.tsx`：创建草稿与防连点、编辑已启用规则保留 enabled、修复损坏规则提交 `enabled: false` 与新反馈、Dry-Run 成功 / 拒绝的反馈分离、启停 pending 防连点、`workflow:changed` 重载不清反馈、卸载与迟到响应、卸载后才 resolve 的监听立即 unlisten、监听失败、数字校验、项目移除重置、列表失败告警。

## 已知边界

- 审批门禁依赖 PATH shim 与 pre-push hook：子进程用绝对路径（如 `/usr/bin/git`）、`git -c core.hooksPath=/dev/null`、`--no-verify` 或脚本直调 API 仍可绕过；无人值守 Worker 不应注入带远程推送 / 发布权限的凭证，这是后续里程碑的职责。
- Autopilot 规则只能自动选中唯一可派发任务；Board 上有多个未完成任务时会拒绝，需要先把可派发任务收敛为一个。规则未绑定显式 task_id。
- Dry-Run 不预留目标，预检与真正触发之间 Board 可能变化；执行时会重新选择并可能失败。
- Auto 空间实时刷新依赖 daemon `workflow:changed` 与 15s 轮询；其它入口直接改 scheduled_tasks journal 不会主动推送。
- `cancel_scheduled_task` 仍与通用面板共用，可停止在跑的 Autopilot；列表 / 启停 / 删除 / 手动触发只经 `autopilot_*` 命令。
- 不含 Webhook、浏览器 Preview Diff、Tokio/Axum。
