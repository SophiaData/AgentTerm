# v2.1-PR2 安全加固与 Autopilot 深化交接

- 负责人：agentterm-dev-ds
- 分支 `feat/v2.1-autopilot-hardening-and-modularize`，基线 `6e1e594`（PR #147 head；#144 → #145 → #146 → #147 仍未合并，PR #147 保持 Draft）
- 编辑范围：`workflow.pause` 租约 epoch 预检与终止失败语义、无人值守 Worker 环境净化、Autopilot 可选 `taskId` 绑定、运行联动与事件推送、`scheduled_tasks` 模块拆分、`schedule_mcp` 回归测试

## 变更范围

### workflow.pause 过期 epoch 与租约保留

- `automation_store::Repository::assert_run_worktree_lease(run_id, lease_epoch, now)`：只读校验。run 不存在返回 `NotFound`，缺少 Worktree 返回 `Invalid`，epoch 不匹配或租约过期返回 `StaleLease`；不修改任何状态。
- `workflow.pause` 在调用 `terminate_run_workers_up_to` 之前先用上述断言校验 `(runId, leaseEpoch)`：过期 epoch 直接返回 `ERR_STALE_LEASE`，不存在的 run 返回 `NOT_FOUND`，都不会触碰新 epoch 注册的 Worker、租约或运行状态。
- 终止失败（`WORKER_TERMINATION_FAILED`）统一保留租约：新增 `pause_workflow_keeping_lease`，仅把运行的 `status` 写为 `Paused`、`pauseReason = WORKER_TERMINATION_FAILED`，不释放租约，并写入一条 `workflow_paused` 系统消息（payload 含 `leaseRetained: true`）。`pause_workflow_rpc`、`decide_action_approval`（approve）与 `interject_workflow` 的终止失败分支都改用该路径；approve / interject 传入已 bump 的新 epoch，保证能命中当前租约。
- 重试路径不变：Worker 确认退出后，用同一 epoch 再次调用 `workflow.pause` 即可暂停并释放租约。
- 状态门槛：
  - `record_coder_result`、`record_reviewer_decision`、`record_invalid_reviewer_output_with_diagnostic` 在事务内（`validate_lease` 之后）显式要求 `run.status == Running`，否则返回 `Conflict`；Paused 但保留同 epoch 租约的运行不再接受旧 Worker 的结果。
  - 新增 `pause_running_workflow`（与 `pause_workflow` 共用事务，事务内要求 `Running`）。驱动循环的内部暂停（`MAX_WALL_SECS`、`PROVIDER_QUOTA_EXHAUSTED`、`CODER_START_FAILED`、`LEASE_ATTACH_FAILED`、`CODER_THREAD_START_FAILED`、`APPROVAL_REQUEST_FAILED` 等）一律走该变体，无法释放外部保留的租约。
  - `BoardService::assert_running_worktree_lease`（`assert_running_run_worktree_lease`：租约有效且运行 `Running`）用于 `drive_run`（Worker 退出后、429 退避前、重 spawn 前、记录结果前）与 `run_reviewer_loop` 的每次 spawn 前；非 `Running` 立即退出，不再拉起 Reviewer 或重 spawn Coder。429 退避期间运行转为 Paused 时按 `LeaseLost` 退出。
- 按 epoch 有界的终止：
  - `terminate_run_workers_up_to(run_id, lease_epoch)` 只终止 key `{run_id}:loop-{n}:epoch-{epoch}:{role}` 可解析出 `epoch <= lease_epoch` 的 Worker；无法归属 epoch 的 key 不终止。`workflow.pause`、`request_action_approval`、`decide_action_approval`、`interject_workflow` 全部改用该函数，覆盖「预检通过后 epoch 已被并发 bump 并注册了新 Worker」的窗口。
  - `pause_workflow_keeping_lease` 返回 `Result<(), RpcError>`：写入失败时记录日志，`WORKER_TERMINATION_FAILED` 文案如实说明「未能写入暂停状态，租约仍保留：…」，只有确实写入了 Paused 才返回「运行已暂停但租约仍保留」。
  - 保留租约的系统消息使用独立幂等键 `pause-keep-lease:{reason}:{run_id}:{lease_epoch}`；随后以同一 reason 重试 `workflow.pause` 产生 `pause:{reason}:…` 新记录，不再复用 `leaseRetained: true` 的旧消息。

### 无人值守 Worker 环境净化（OS 级边界）

`spawn_coder` 在 `ApprovalGate::require_unattended_gate` 之后、创建 stderr 之前，`spawn_reviewer` 在 `role_command` 之后、重定向输出之前，都对 `is_unattended_issue(issue_id)`（`trim_start` 后 ASCII 大小写不敏感的 `autopilot:` 前缀，与门禁判定共用同一函数）为真的运行调用 `apply_unattended_env_sanitization`：

- 按变量名（大写后精确匹配）`env_remove` 42 个凭据名：`GH_TOKEN`、`GITHUB_TOKEN`、`GH_ENTERPRISE_TOKEN`、`GITHUB_ENTERPRISE_TOKEN`、`GIT_ASKPASS`、`GITLAB_TOKEN`、`GL_TOKEN`、`NPM_TOKEN`、`NODE_AUTH_TOKEN`、`YARN_NPM_AUTH_TOKEN`、`NPM_CONFIG__AUTH`、`NPM_CONFIG__AUTHTOKEN`、`CARGO_REGISTRY_TOKEN`、`CARGO_REGISTRIES_CRATES_IO_TOKEN`、`CRATES_IO_TOKEN`、`DOCKER_AUTH_CONFIG`、`TWINE_USERNAME`、`TWINE_PASSWORD`、`TWINE_API_KEY`、`PYPI_TOKEN`、`PYPI_API_TOKEN`、`UV_PUBLISH_TOKEN`、`POETRY_PYPI_TOKEN_PYPI`、`HATCH_INDEX_AUTH`、`NUGET_API_KEY`、`RUBYGEMS_API_KEY`、`GEM_HOST_API_KEY`、`COCOAPODS_TRUNK_TOKEN`、`APPLE_APP_SPECIFIC_PASSWORD`、`FASTLANE_APPLE_APPLICATION_SPECIFIC_PASSWORD`、`EXPO_TOKEN`、`VERCEL_TOKEN`、`NETLIFY_AUTH_TOKEN`、`CLOUDFLARE_API_TOKEN`、`CLOUDFLARE_API_KEY`、`HF_TOKEN`、`HUGGING_FACE_HUB_TOKEN`、`PUB_TOKEN`、`GOOGLE_APPLICATION_CREDENTIALS`、`GOOGLE_OAUTH_ACCESS_TOKEN`、`GOOGLE_OAUTH_TOKEN`、`GOOGLE_ACCESS_TOKEN`。
- 前缀剥离（14 个）：`AWS_`、`AZURE_`、`GCLOUD_`、`GCP_`、`TWINE_`、`PYPI_`、`DOCKER_`、`GH_`、`GITHUB_`、`NODE_AUTH_`、`CARGO_REGISTRY_`、`CLOUDFLARE_`、`VERCEL_`、`NETLIFY_`。
- 带普通配置的命名空间只剥凭据成员：`NPM_CONFIG_*` 仅名称含 `_AUTHTOKEN` 或 `:_AUTH` 的（如 `NPM_CONFIG_//registry.npmjs.org/:_AUTHTOKEN`），保留 `NPM_CONFIG_REGISTRY` / `PROXY` / `HTTPS_PROXY` / `CACHE` / `CAFILE`；`CARGO_REGISTRIES_*` 仅 `_TOKEN` 结尾，保留 `CARGO_REGISTRIES_CRATES_IO_PROTOCOL`；`CLOUDSDK_*` 仅 `CLOUDSDK_AUTH_*` 或含 `_TOKEN` / `CREDENTIAL` 的成员，保留 `CLOUDSDK_CORE_PROJECT`。`GOOGLE_CLOUD_PROJECT` 与 `GOOGLE_API_KEY` 不再被剥离。
- 同时设置 `GIT_TERMINAL_PROMPT=0`，避免无人值守时 git 交互式等待凭据。其它环境变量原样保留；交互式运行（非 `autopilot:`）不变。

已覆盖：

- 通过环境变量传入的常见远程推送 / 发布 / 云厂商凭证，在无人值守 Coder 与 Reviewer 子进程里不可见。
- 因 `GIT_TERMINAL_PROMPT=0`，git 不会在无人值守时提示输入用户名口令。

未覆盖（OS 级边界，不宣称已隔离）：

- 只按变量名剥离；不阻止 Worker 读取磁盘上的凭据文件（如 `~/.git-credentials`、`~/.netrc`、`~/.npmrc`、`gh` 的 hosts 配置）。
- 不阻止 SSH agent、git credential helper、`gh` 已登录会话或系统钥匙串被使用；凭据若由 helper 而非环境变量提供，仍可用。
- PATH shim / `core.hooksPath` 仍可被绝对路径、`--no-verify` 或显式 `-c core.hooksPath=…` 绕过；脚本可直接调用 HTTP API 或云 SDK，不经过被包裹的 CLI。
- 无网络出口限制、无文件系统 / 注册表权限收窄，也不是 OS 级沙箱（未使用 seccomp、AppContainer、Job Object 网络限制等）。
- 只作用于无人值守运行的 `spawn_coder` 与 `spawn_reviewer`；其它进程不在净化范围。

### Autopilot 可选显式 taskId 绑定

- `AutopilotPayload` 新增 `#[serde(default, skip_serializing_if = "Option::is_none")] task_id: Option<String>`；`AutopilotRuleDraft` 新增 `#[serde(default)] task_id: Option<String>`；`AutopilotRule` 返回 `taskId` 与 `lastRunId`。旧规则（无 `taskId`）反序列化为 `None`，仍走「唯一可派发候选」自动选择；草稿里 trim 后为空的 `taskId` 归一为 `None`。
- 新增 `select_autopilot_target_for(board, project_id, task_id)`：`Some(task_id)` 时只接受该任务，校验同项目、非 Done、存在未归档且无 writer lease、目录真实存在的有效 Worktree，否则返回拒绝原因；`None` 时保持原有自动选择。`select_autopilot_target` 委托 `None`，旧调用与测试不变。`autopilot_dry_run` 与 `run_autopilot` 都走同一选择函数并报告目标任务。
- `run_autopilot` 成功输出改为 `Autopilot 已派发 workflow.dispatch，run={runId}，idempotencyKey={key}`；新增 `run_id_from_output` 解析 `lastRunId`（与幂等键相同的最后标记 + 合法字符规则）。`AutopilotRule.lastIdempotencyKey` 与 `lastRunId` 都从最近一次运行的输出派生，失败文案不会污染 ID。
- `AutoWorkspace.tsx`：项目选择后新增可选「目标任务」下拉（默认「自动选择唯一候选」），候选来自 `board_snapshot` 中同项目、非 Done 且存在未归档无 lease Worktree 的任务；读取失败不阻塞规则台。编辑已有规则时保留其绑定；草稿仅在选了任务时带 `taskId`（不选则不下发该字段，保持旧规则语义）。
- 规则卡片显示绑定的 `taskId`（或「自动选择唯一候选」）、最近幂等键与关联 Run id，并提供「打开 Handoff 运行」「在 Board 查看任务」两个入口。
- 联动：`App.tsx` 增加 `workflowFocus` 状态并把 `onOpenRun` / `onOpenTask` 传给 `AutoWorkspace`；`WorkflowWorkspace` 接收 `focusRun` 后切到该 Run 所属任务与 Worktree；`BotCommsPanel` → `ThreadHandoffPanel` 接收 `focusRun` 后展开并预选该 Run（不在当前列表时仍保留 selected 值并显示提示项），同时打开右侧抽屉。
- 加固：
  - `to_rule` 对持久化 payload 里的 `taskId` 同样 trim 并把空白归一为 `None`；`make_draft` 仍归一草稿。
  - `run_id_from_output` 从右向左扫描所有 `run=`，只接受位于开头或前一字节不是 ASCII 字母 / 数字 / `_` 的命中，空 token（`run=`、`run=   `、`run=.`）跳过继续左扫；`dry_run=true`、`rerun=`、`overrun=` 不再误命中。
  - `autopilot_dispatch.rs` 的派发失败、派发响应解析失败、派发后非 RUNNING、取消后自动暂停成功/失败等输出，把动态 `error` / 状态 / 暂停原因放在 `run=` 与 `idempotencyKey=` 之前，解析器取到的最后标记来自本程序。
  - `select_autopilot_target_for` 的 `match` 直接返回 `(task, worktree)`，`Some(bound)` 分支与自动选择都只调用一次 `idle_worktree`（一次 `is_dir()`）。
  - `AutoWorkspace.loadBoardTasks` 用 `boardTasksSeqRef` 丢弃乱序的旧 `board_snapshot` 响应，卸载时递增；读取失败或结构非法时保留既有选项，不清空下拉。
  - `WorkflowWorkspace` 深链：自动化首次加载完成（`loading == false` 且已有快照）后仍未找到 `focusRun.runId` 时消费该 seq 并显示 `at-inline-feedback` 提示「未在当前最近 200 条自动化运行中找到 …，可能已超出列表范围。」；命中时清除提示。
- 事件推送：`Scheduler` 新增只可配置一次的变更回调（`attach_change_notifier`，不依赖 Tauri 类型）；`lib.rs` setup 挂上 `AppHandle::emit("scheduled-tasks-changed", ())`。`save` / `update` / `set_enabled_scoped` / `remove_scoped` / `run_now_scoped` 启动、`tick_with` 启动、`complete_run`、`trigger_event` 改期后（在释放锁之后）触发。`autopilot_create` / `autopilot_update` / `autopilot_set_enabled` 经 `Scheduler` 的 save / update / set_enabled 自动覆盖。`AutoWorkspace.tsx` 同时监听 `workflow:changed` 与 `scheduled-tasks-changed`，并刷新目标任务列表。

### scheduled_tasks 模块拆分

`src-tauri/src/scheduled_tasks.rs`（2451 行）拆为 `src-tauri/src/scheduled_tasks/`：

- `mod.rs`（742 行）：公开类型、`Scheduler` 与 `SchedulerInner`、`impl Scheduler`、`normalize_draft`、`load_if_configured` / `persist`、`mod tests;` 与 8 个 `#[tauri::command]`（路径仍为 `scheduled_tasks::<command>`，IPC 签名、错误文案不变）。
- `schedule.rs`（275 行）：`validate_schedule` / `effective_schedule` / `next_run`、Cron 解析与下次时间计算、`next_daily` / `next_daily_in`、`clean_text` / `clean_token` / `unique_id`。
- `autopilot_dispatch.rs`（421 行）：`execute_task_with_cancel` / `run_process` / `failed_run`、`AutopilotPayload` / `AutopilotTarget`、目标选择、`run_autopilot`、`board_snapshot`、工具解析与命令拼装、`now_ms` 等。
- `storage.rs`（245 行）：`StoreRecord`、`read_store` / `write_store`、journal 追加与修复、摘要校验、`validate_tasks`。
- `tests.rs`（967 行）：基线 `6e1e594` 的 `scheduled_tasks.rs` 实际 2451 行、含 30 个 `#[test]`；拆分后原样保留并新增 1 个，共 31 个 `#[test]`。
- 子模块项统一为 `pub(crate)` 并在 `mod.rs` 用 `pub(crate) use …::*;` 重导出，`crate::scheduled_tasks::*` 的既有引用路径不变。

### schedule_mcp 回归

- 新增 `mcp_schedule_list_never_exposes_autopilot_rules`：同一会话里同时存在普通定时任务与 `tool_id == "autopilot"` 规则时，`list_schedules` 只返回普通任务、文本计数不含 Autopilot、输出不含该规则 id，而 `scheduler.list()` 仍保存两条。

## 新增 / 更新的测试

- `crates/agentterm-core/src/automation_store/tests.rs`：新增 `paused_run_that_keeps_its_lease_rejects_old_worker_results`（Coder 阶段还保留原 role/epoch 的 Paused 运行：`pause_running_workflow` 被 `Conflict` 拒绝且租约仍在；`record_coder_result` 返回 `Conflict`，turns / loop / repair / diff 未被改写）与 `paused_run_that_keeps_its_lease_rejects_old_reviewer_results`（Coder 结果推进到 Reviewer 阶段后保留租约 Paused：`record_reviewer_decision` 与 `record_invalid_reviewer_output` 在 epoch 与 role 都匹配时仍因状态门槛返回 `Conflict`，repair 次数与 loop 未变）与 `pause_keeping_lease_uses_its_own_idempotency_key`（keep-lease 重试幂等；释放重试生成不同的 comm 与 `pause:` 幂等键，且新消息不含 `leaseRetained`）。
- `crates/agenttermd/src/rpc/tests.rs`：新增 `workflow_pause_with_stale_lease_epoch_does_not_terminate_new_epoch_workers`（过期 epoch 调 `WORKFLOW_PAUSE` 得到 `ERR_STALE_LEASE`，新 epoch 的 Worker 仍注册存活、租约仍有效、run 仍 Running；不存在的 runId 得到 `NOT_FOUND` 且不触碰 Worker）；新增 `epoch_bounded_termination_spares_a_newer_epoch_worker`（同时注册 epoch E 与 E+1 的 Worker，`terminate_run_workers_up_to(E)` 只终止 E，E+1 仍注册存活，旧 epoch 再调 pause 得到 `ERR_STALE_LEASE` 且新 epoch 租约仍有效）；新增 `workflow_interject_termination_failure_pauses_and_keeps_the_bumped_lease`（interject 终止失败后 run 为 Paused、pause_reason 正确、bump 后新 epoch 租约保留且写入 `leaseRetained:true` 的 keep-lease comm）；更新 `workflow_pause_refuses_to_release_the_lease_when_a_worker_cannot_be_terminated`（keep-lease comm id 与 `pause:` 重试 comm 不同，重试文案不含 `leaseRetained`）与 approve 终止失败用例（bump 后的新 epoch 租约保留，重试后释放）；两处旧 Worker key（`:0:{epoch}:CODER`）统一为运行期格式 `{run_id}:loop-1:epoch-{epoch}:coder`。
- `crates/agenttermd/src/workflow_runtime/tests.rs`：更新 `unattended_coder_env_strips_publish_credentials_and_keeps_other_variables`（42 个精确凭据名含 `NPM_CONFIG_*` 凭据、`GIT_ASKPASS`、`GITLAB_TOKEN`、`GOOGLE_*` 凭据、`CLOUDSDK_AUTH_*`，以及 `NPM_CONFIG_REGISTRY` / `PROXY` / `HTTPS_PROXY` / `CACHE` / `CAFILE`、`CARGO_REGISTRIES_CRATES_IO_PROTOCOL`、`GOOGLE_CLOUD_PROJECT`、`GOOGLE_API_KEY`、`CLOUDSDK_CORE_PROJECT` 保留；`GIT_TERMINAL_PROMPT=0`、`is_unattended_issue` 判定）；新增 `unattended_reviewer_spawn_strips_publish_credentials_and_keeps_other_variables`（真实调用 `spawn_reviewer` 让子进程打印环境：`GH_TOKEN` / `NPM_TOKEN` / `GOOGLE_APPLICATION_CREDENTIALS` 不在，`NPM_CONFIG_REGISTRY` 与 `GOOGLE_CLOUD_PROJECT` 仍在）。
- `src-tauri/src/autopilot.rs`：`run_id_parser_reads_the_run_marker_from_dispatch_output` 扩充词边界断言（`dry_run=true` / `rerun=manual` / `overrun=2` 不算，`run=   ` 跳过并继续向左）；`rule_view_exposes_task_binding_and_run_id_from_the_last_output` 增加持久化 payload 空白 / 带空格 `taskId` 归一断言；新增 `task_id_is_optional_and_old_payloads_and_drafts_stay_compatible`、`explicit_task_id_selects_the_bound_task_among_multiple_candidates`、`dry_run_reports_the_explicitly_bound_task`；解析用例中的输出文案随字段重排同步更新。
- `src-tauri/src/scheduled_tasks/tests.rs`：`scheduler_change_notifier_fires_for_journal_mutations_and_ticks`（save / update / set_enabled / tick 启动与完成 / remove 都触发回调，重复 attach 被拒绝）。
- `src/AutoWorkspace.test.tsx`：监听 `scheduled-tasks-changed` 并刷新；卸载后 resolve 的监听器会被逐个 unlisten；目标任务下拉只列同项目、非 Done、无 lease / 未归档 Worktree 的任务并提交 `taskId`；编辑保留已有绑定；卡片显示幂等键 / runId 并调用跳转回调；新增两次 `workflow:changed` / `scheduled-tasks-changed` 触发的乱序 `board_snapshot` 用例（后发先至时旧响应被丢弃）与 `board_snapshot` 重载失败保留既有选项用例。
- `src/board/WorkflowWorkspace.test.tsx`：新增深链 `run-missing` 不在当前自动化列表时的提示用例（提示含 runId、不产生 alert）。
- `src-tauri/src/schedule_mcp.rs`：上述 `list_schedules` 用例。

## 验证

- 本地按约束只做源码审查、`cargo fmt --all` 与 Prettier，不运行测试 / clippy / 类型检查 / 构建。
- 完整验证由该分支 Draft PR 的 GitHub Actions `changes` / `frontend` / `rust-windows` / `quality (macos-latest)` 给出；run id、head 与结论记录在 PR 描述中。
