# v2.1-PR2 安全加固与 Autopilot 深化交接

- 负责人：agentterm-dev-ds
- 分支 `feat/v2.1-autopilot-hardening-and-modularize`，基线 `6e1e594`（PR #147 head；#144 → #145 → #146 → #147 仍未合并，PR #147 保持 Draft）
- 编辑范围：`workflow.pause` 租约 epoch 预检与终止失败语义、无人值守 Coder 环境净化、Autopilot 可选 `taskId` 绑定、运行联动与事件推送、`scheduled_tasks` 模块拆分、`schedule_mcp` 回归测试

## 变更范围

### workflow.pause 过期 epoch 与租约保留

- `automation_store::Repository::assert_run_worktree_lease(run_id, lease_epoch, now)`：只读校验。run 不存在返回 `NotFound`，缺少 Worktree 返回 `Invalid`，epoch 不匹配或租约过期返回 `StaleLease`；不修改任何状态。
- `workflow.pause` 在调用 `terminate_run_workers` 之前先用上述断言校验 `(runId, leaseEpoch)`：过期 epoch 直接返回 `ERR_STALE_LEASE`，不存在的 run 返回 `NOT_FOUND`，都不会触碰新 epoch 注册的 Worker、租约或运行状态。
- 终止失败（`WORKER_TERMINATION_FAILED`）统一保留租约：新增 `pause_workflow_keeping_lease`，仅把运行的 `status` 写为 `Paused`、`pauseReason = WORKER_TERMINATION_FAILED`，不释放租约，并写入一条 `workflow_paused` 系统消息（payload 含 `leaseRetained: true`）。`pause_workflow_rpc`、`decide_action_approval`（approve）与 `interject_workflow` 的终止失败分支都改用该路径；approve / interject 传入已 bump 的新 epoch，保证能命中当前租约。
- 重试路径不变：Worker 确认退出后，用同一 epoch 再次调用 `workflow.pause` 即可暂停并释放租约。
- 未改动：`request_action_approval` 与 reject 分支的原有错误文案；本轮只收口题目点名的三条路径。

### 无人值守 Coder 环境净化（OS 级边界）

`spawn_coder` 在 `ApprovalGate::require_unattended_gate` 之后、创建 stderr 之前，对 `is_unattended_issue(issue_id)`（`trim_start` 后 ASCII 大小写不敏感的 `autopilot:` 前缀，与门禁判定共用同一函数）为真的运行调用 `apply_unattended_env_sanitization`：

- 按变量名（大写后精确或前缀匹配）`env_remove`：`GH_TOKEN`、`GITHUB_TOKEN`、`GH_ENTERPRISE_TOKEN`、`GITHUB_ENTERPRISE_TOKEN`、`NPM_TOKEN`、`NODE_AUTH_TOKEN`、`YARN_NPM_AUTH_TOKEN`、`NPM_CONFIG__AUTH`、`NPM_CONFIG__AUTHTOKEN`、`CARGO_REGISTRY_TOKEN`、`CARGO_REGISTRIES_CRATES_IO_TOKEN`、`CRATES_IO_TOKEN`、`DOCKER_AUTH_CONFIG`、`TWINE_USERNAME`、`TWINE_PASSWORD`、`TWINE_API_KEY`、`PYPI_TOKEN`、`PYPI_API_TOKEN`、`UV_PUBLISH_TOKEN`、`POETRY_PYPI_TOKEN_PYPI`、`HATCH_INDEX_AUTH`、`NUGET_API_KEY`、`RUBYGEMS_API_KEY`、`GEM_HOST_API_KEY`、`COCOAPODS_TRUNK_TOKEN`、`APPLE_APP_SPECIFIC_PASSWORD`、`FASTLANE_APPLE_APPLICATION_SPECIFIC_PASSWORD`、`EXPO_TOKEN`、`VERCEL_TOKEN`、`NETLIFY_AUTH_TOKEN`、`CLOUDFLARE_API_TOKEN`、`CLOUDFLARE_API_KEY`、`HF_TOKEN`、`HUGGING_FACE_HUB_TOKEN`、`PUB_TOKEN`。
- 前缀剥离：`AWS_`、`AZURE_`、`GOOGLE_`、`GCLOUD_`、`GCP_`、`TWINE_`、`PYPI_`、`DOCKER_`、`GH_`、`GITHUB_`、`NPM_`、`NODE_AUTH_`、`CARGO_REGISTRY_`、`CARGO_REGISTRIES_`、`CLOUDFLARE_`、`VERCEL_`、`NETLIFY_`。
- 同时设置 `GIT_TERMINAL_PROMPT=0`，避免无人值守时 git 交互式等待凭据。其它环境变量原样保留；交互式运行（非 `autopilot:`）不变。

已覆盖：

- 通过环境变量传入的常见远程推送 / 发布 / 云厂商凭证，在无人值守 Coder 子进程里不可见。
- 因 `GIT_TERMINAL_PROMPT=0`，git 不会在无人值守时提示输入用户名口令。

未覆盖（OS 级边界，本轮不宣称已隔离）：

- 只按变量名剥离；不阻止 Worker 读取磁盘上的凭据文件（如 `~/.git-credentials`、`~/.netrc`、`~/.npmrc`、`gh` 的 hosts 配置）。
- 不阻止 SSH agent、git credential helper、`gh` 已登录会话或系统钥匙串被使用；凭据若由 helper 而非环境变量提供，仍可用。
- PATH shim / `core.hooksPath` 仍可被绝对路径、`--no-verify` 或显式 `-c core.hooksPath=…` 绕过；脚本可直接调用 HTTP API 或云 SDK，不经过被包裹的 CLI。
- 无网络出口限制、无文件系统 / 注册表权限收窄，也不是 OS 级沙箱（未使用 seccomp、AppContainer、Job Object 网络限制等）。
- 只作用于 `spawn_coder` 的无人值守运行；`spawn_reviewer` 与其它进程不在本轮净化范围。

### Autopilot 可选显式 taskId 绑定

- `AutopilotPayload` 新增 `#[serde(default, skip_serializing_if = "Option::is_none")] task_id: Option<String>`；`AutopilotRuleDraft` 新增 `#[serde(default)] task_id: Option<String>`；`AutopilotRule` 返回 `taskId` 与 `lastRunId`。旧规则（无 `taskId`）反序列化为 `None`，仍走「唯一可派发候选」自动选择；草稿里 trim 后为空的 `taskId` 归一为 `None`。
- 新增 `select_autopilot_target_for(board, project_id, task_id)`：`Some(task_id)` 时只接受该任务，校验同项目、非 Done、存在未归档且无 writer lease、目录真实存在的有效 Worktree，否则返回拒绝原因；`None` 时保持原有自动选择。`select_autopilot_target` 委托 `None`，旧调用与测试不变。`autopilot_dry_run` 与 `run_autopilot` 都走同一选择函数并报告目标任务。
- `run_autopilot` 成功输出改为 `Autopilot 已派发 workflow.dispatch，run={runId}，idempotencyKey={key}`；新增 `run_id_from_output` 解析 `lastRunId`（与幂等键相同的最后标记 + 合法字符规则）。`AutopilotRule.lastIdempotencyKey` 与 `lastRunId` 都从最近一次运行的输出派生，失败文案不会污染 ID。
- `AutoWorkspace.tsx`：项目选择后新增可选「目标任务」下拉（默认「自动选择唯一候选」），候选来自 `board_snapshot` 中同项目、非 Done 且存在未归档无 lease Worktree 的任务；读取失败不阻塞规则台。编辑已有规则时保留其绑定；草稿仅在选了任务时带 `taskId`（不选则不下发该字段，保持旧规则语义）。
- 规则卡片显示绑定的 `taskId`（或「自动选择唯一候选」）、最近幂等键与关联 Run id，并提供「打开 Handoff 运行」「在 Board 查看任务」两个入口。
- 联动：`App.tsx` 增加 `workflowFocus` 状态并把 `onOpenRun` / `onOpenTask` 传给 `AutoWorkspace`；`WorkflowWorkspace` 接收 `focusRun` 后切到该 Run 所属任务与 Worktree；`BotCommsPanel` → `ThreadHandoffPanel` 接收 `focusRun` 后展开并预选该 Run（不在当前列表时仍保留 selected 值并显示提示项），同时打开右侧抽屉。
- 事件推送：`Scheduler` 新增只可配置一次的变更回调（`attach_change_notifier`，不依赖 Tauri 类型）；`lib.rs` setup 挂上 `AppHandle::emit("scheduled-tasks-changed", ())`。`save` / `update` / `set_enabled_scoped` / `remove_scoped` / `run_now_scoped` 启动、`tick_with` 启动、`complete_run`、`trigger_event` 改期后（在释放锁之后）触发。`autopilot_create` / `autopilot_update` / `autopilot_set_enabled` 经 `Scheduler` 的 save / update / set_enabled 自动覆盖。`AutoWorkspace.tsx` 同时监听 `workflow:changed` 与 `scheduled-tasks-changed`，并刷新目标任务列表。

### scheduled_tasks 模块拆分

`src-tauri/src/scheduled_tasks.rs`（约 2600 行）拆为 `src-tauri/src/scheduled_tasks/`：

- `mod.rs`（739 行）：公开类型、`Scheduler` 与 `SchedulerInner`、`impl Scheduler`、`normalize_draft`、`load_if_configured` / `persist`、`mod tests;` 与 8 个 `#[tauri::command]`（路径仍为 `scheduled_tasks::<command>`，IPC 签名、错误文案不变）。
- `schedule.rs`（271 行）：`validate_schedule` / `effective_schedule` / `next_run`、Cron 解析与下次时间计算、`next_daily` / `next_daily_in`、`clean_text` / `clean_token` / `unique_id`。
- `autopilot_dispatch.rs`（410 行）：`execute_task_with_cancel` / `run_process` / `failed_run`、`AutopilotPayload` / `AutopilotTarget`、目标选择、`run_autopilot`、`board_snapshot`、工具解析与命令拼装、`now_ms` 等。
- `storage.rs`（239 行）：`StoreRecord`、`read_store` / `write_store`、journal 追加与修复、摘要校验、`validate_tasks`。
- `tests.rs`（968 行）：原 `mod tests` 全部用例（31 个 `#[test]`）。
- 子模块项统一为 `pub(crate)` 并在 `mod.rs` 用 `pub(crate) use …::*;` 重导出，`crate::scheduled_tasks::*` 的既有引用路径不变。

### schedule_mcp 回归

- 新增 `mcp_schedule_list_never_exposes_autopilot_rules`：同一会话里同时存在普通定时任务与 `tool_id == "autopilot"` 规则时，`list_schedules` 只返回普通任务、文本计数不含 Autopilot、输出不含该规则 id，而 `scheduler.list()` 仍保存两条。

## 新增 / 更新的测试

- `crates/agenttermd/src/rpc/tests.rs`：新增 `workflow_pause_with_stale_lease_epoch_does_not_terminate_new_epoch_workers`（过期 epoch 调 `WORKFLOW_PAUSE` 得到 `ERR_STALE_LEASE`，新 epoch 的 Worker 仍注册存活、租约仍有效、run 仍 Running；不存在的 runId 得到 `NOT_FOUND` 且不触碰 Worker）；更新 `workflow_pause_refuses_to_release_the_lease_when_a_worker_cannot_be_terminated`（终止失败后 run 为 Paused、`pause_reason = WORKER_TERMINATION_FAILED`、租约保留，Worker 退出后同一 epoch 重试成功并释放租约）与 approve 终止失败用例（bump 后的新 epoch 租约保留，重试后释放）。
- `crates/agenttermd/src/workflow_runtime/tests.rs`：新增 `unattended_coder_env_strips_publish_credentials_and_keeps_other_variables`（credential 变量全部被移除、大小写不敏感、`GIT_TERMINAL_PROMPT=0`、无关变量保留；`is_unattended_issue` 前缀判定）。
- `src-tauri/src/autopilot.rs`：`run_id_parser_reads_the_run_marker_from_dispatch_output`、`task_id_is_optional_and_old_payloads_and_drafts_stay_compatible`、`explicit_task_id_selects_the_bound_task_among_multiple_candidates`、`dry_run_reports_the_explicitly_bound_task`、`rule_view_exposes_task_binding_and_run_id_from_the_last_output`。
- `src-tauri/src/scheduled_tasks/tests.rs`：`scheduler_change_notifier_fires_for_journal_mutations_and_ticks`（save / update / set_enabled / tick 启动与完成 / remove 都触发回调，重复 attach 被拒绝）。
- `src/AutoWorkspace.test.tsx`：监听 `scheduled-tasks-changed` 并刷新；卸载后 resolve 的监听器会被逐个 unlisten；目标任务下拉只列同项目、非 Done、无 lease / 未归档 Worktree 的任务并提交 `taskId`；编辑保留已有绑定；卡片显示幂等键 / runId 并调用跳转回调。
- `src-tauri/src/schedule_mcp.rs`：上述 `list_schedules` 用例。

## 验证

- 本地按约束只做源码审查、`cargo fmt --all -- --check` 与 Prettier，不运行测试 / clippy / 类型检查 / 构建。
- 完整验证由该分支 Draft PR 的 GitHub Actions `changes` / `frontend` / `rust-windows` / `quality (macos-latest)` 给出；run id、head 与结论记录在 PR 描述中。
