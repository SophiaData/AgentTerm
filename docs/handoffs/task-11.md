# v2.1-PR3 Worker 注册表强类型化与保留租约恢复闭环交接

- 负责人：agentterm-dev-ds
- 分支 `feat/v2.1-registry-recovery-modularize`，基线 `ed25344`（PR #148 head；base `feat/v2.1-autopilot-hardening-and-modularize`；#144～#148 未合并且本 PR 保持 Draft）
- 编辑范围：daemon Worker 注册表强类型 key；保留租约 Paused 运行的 `leases` 快照、`workflow_pause` 命令与 WorkflowWorkspace 告警 / 重试；AutoWorkspace 拆分与空间导航 Hook；规则最近运行摘要与按项目筛选

## 1. Daemon Worker 注册表强类型化

- `rpc/mod.rs`：新增 `WorkerRole { Coder, Reviewer }`（`as_str()` 仍是 `coder` / `reviewer`）与 `WorkerKey { run_id, loop_index, lease_epoch, role }`；`BoardState.workers` 改为 `Mutex<HashMap<WorkerKey, Arc<Mutex<ManagedChild>>>>`。
- `rpc/workflow.rs`：`terminate_run_workers_up_to(run_id, lease_epoch)` 直接过滤 `key.run_id == run_id && key.lease_epoch <= lease_epoch`（整数比较），不再解析字符串 key；已删除 `terminate_matching_workers` / `worker_lease_epoch` 及其无法归属 key 的隐式分支。终止失败仍保留注册项并返回 `false`，全部成功才移除并 `emit_runtime_change`。
- `rpc/runtime.rs`：`register_worker(key: WorkerKey, child)` / `unregister_worker(&WorkerKey)`；`active_worker_slots` 由结构化字段生成 `RuntimeWorkerSlot { run_id, role, loop_index, lease_epoch, pid }`，排序与 `active_workers` 计数口径不变。
- `workflow_runtime/mod.rs`：Coder / Reviewer 的注册、`wait_worker`、启动失败分支全部使用 `WorkerKey` + `WorkerRole`；Worker 日志文件名仍沿用 `epoch-N` 命名（不是注册表 key）。
- 协议兼容：`runtime.status` 的 `workers[].role` 仍是小写 `coder` / `reviewer`，`loopIndex` / `leaseEpoch` / `pid` 字段与 JSON 形态未变。
- 测试 `crates/agenttermd/src/rpc/tests.rs`：新增 `structured_worker_keys_scope_termination_to_run_and_lease_epoch`（同 run 的旧 epoch Coder / Reviewer 与边界 epoch=5 被终止并等待退出，epoch 6 与其它 run 的 Worker 存活且仍在注册表，`runtime.status` 的角色 / loop / epoch / pid 与 `active_workers` 正确，空范围内再次调用仍成功）；既有 pause / approve / interject 用例改为结构化 key。

## 2. 保留租约的 Paused 运行恢复入口

- `agentterm-core`：`BotCommsSnapshot` 新增 `#[serde(default)] leases: Vec<WorktreeLease>`；`automation_store::list_bot_comms` 从 `worktree_leases` 读取全部当前租约（`ORDER BY acquired_at, worktree_id`）填入。旧 daemon 不返回该字段时前端视为空数组，其它 `BotCommsSnapshot` 构造点与协议不变。
- `src-tauri`：新增 `workflow_pause(run_id, lease_epoch, reason) -> WorkflowTransitionResult` 命令（注册在 `lib.rs` invoke handler）。先 `ensure_run_project` 校验项目，再用 `automation_call(..., "WorkflowPaused")` 调 daemon `workflow.pause`；参数为 `runId` / `leaseEpoch` / `reason`。daemon 侧先用 `assert_active_run_lease` 校验 run 与当前租约 epoch，过期 epoch 被拒绝且不触碰任何 Worker；通过后只终止该 run `lease_epoch <= 当前 epoch` 的 Worker，全部退出才暂停并释放租约，否则保留租约并返回 `WORKER_TERMINATION_FAILED`。
- `src/board/botCommsTypes.ts`：`BotCommsSnapshot` 增加可选 `leases?: WorktreeLease[]`。
- `src/board/WorkflowWorkspace.tsx`：对 `status === "PAUSED" && pauseReason === "WORKER_TERMINATION_FAILED"` 且在快照 `leases` 中仍持有租约（`runId` 匹配）的运行行，显示「保留租约告警」，列出当前 `leaseEpoch` 并说明不会放行新写入者；提供唯一按钮「重试停止并释放租约」。
  - 点击调用 `invoke("workflow_pause", { runId, leaseEpoch: lease.leaseEpoch, reason: "OPERATOR_RETRY_RELEASE_LEASE" })`，只使用快照中的真实租约 epoch，不猜测；成功后显示 `role="status"` 反馈「已停止 Worker 并释放运行 <runId> 的租约」并静默重载快照（告警随租约消失而消失）。
  - 失败（包括再次返回 `WORKER_TERMINATION_FAILED`）时在告警内显示 `role="alert"` 的「重试仍未释放租约：<daemon 文案>」，保留告警与按钮，按钮恢复可用可再次重试；再次点击前清除旧错误。
  - 未持有租约（例如状态是 PAUSED 但没有对应 lease）时不显示告警与按钮。
- 测试 `src/board/WorkflowWorkspace.test.tsx`：新增「保留租约告警 + 按当前 epoch 重试成功释放、告警消失」与「重试仍返回 `WORKER_TERMINATION_FAILED` 时保留告警并提示错误、按钮可再次点击」两个用例。
- 测试 `crates/agenttermd/src/rpc/tests.rs`：在既有 worker 终止失败保留租约用例中断言快照 `leases` 暴露该 run / epoch 的租约；同一 epoch 重试成功后断言快照不再包含该 run 的租约。

## 3. 前端模块化拆分与空间导航 Hook

- `src/AutoWorkspace.tsx` 仍是默认导出的 `AutoWorkspace`（`memo` 包装），只负责组合与规则动作（保存 / 启停 / Dry-Run / 编辑状态、错误与反馈）：
  - `src/AutoRuleForm.tsx`：规则表单（字段、label、placeholder、按钮文案与无障碍属性原样保留）；导出 `RuleFormValues` / `EMPTY_RULE_FORM`。
  - `src/AutoRuleList.tsx`：规则列表卡片、规则动作按钮、最近一次运行摘要与按项目筛选。
  - `src/useAutopilotRules.ts`：规则 / 可选 Board 任务 / Workflow 运行三类读取（各自请求序号防乱序、卸载后忽略迟到响应）；15 秒 `autopilot_list` 轮询；监听 `workflow:changed` / `scheduled-tasks-changed` 后重新加载三类数据；导出 `Rule` / `ScheduledRun` / `BoardTaskOption` / `DryRunResult` / `RulePending` / `errorText` 等类型与工具。
- `src/App.tsx`：新增 `src/useWorkspaceNavigation.ts`，集中 `activeSpace`、`workflowFocus { runId, seq }`（含递增序号 ref）、`boardTaskId` 与稳定回调 `openWorkflowRun` / `openBoardTask` / `openWorkflowSpace`；`App.tsx` 从 Hook 取值，`openAutoWorkflowRun` 只把 `openWorkflowRun` 与右侧面板关闭 / 打开 Handoff 面板组合；`openWorktreeReview` 改为 `useCallback`。
- 跨空间重渲染收敛：`WorkflowWorkspace` / `AutoWorkspace` / `InboxWorkspace` 用 `memo` 导出；`InboxWorkspace` 的 `onOpenWorkflow` 使用 Hook 的稳定回调，`AutoWorkspace` 的 `onOpenRun` / `onOpenTask` 为 `useCallback`。空间切换语义、深链 `focusRun` 序号与面包屑 / 右侧抽屉依赖 `activeSpace` 的行为不变。
- 既有 19 个 `src/AutoWorkspace.test.tsx` 用例的文案、label、aria-label、class / role 查询兼容（列表空态、目标提示词 / 数值校验、任务的加载防乱序、提交内容等均保持原样）。

## 4. Autopilot 规则观测增强

- 数据来源：`useAutopilotRules` 额外调用 `bot_comms_list`（`{ query: { limit: 200 } }`，只读取 `runs`），按 daemon 返回的 `updated_at DESC` 顺序只保留前 200 条 Workflow 运行；超过 200 条时标记降级。该读取失败不影响规则列表与已有摘要（保留上一次数据）。
- 规则卡片的上一次运行摘要（`<span className="autopilot-last-run-summary">`，仍是 `autopilot-rule-list` 卡片）：
  - `lastRunId` 能在最近 200 条 Workflow 运行中找到时：状态标签用 `WORKFLOW_RUN_STATUS_LABELS`（如 已完成 / 失败 / 已暂停 / 已中断），耗时用 `updatedAt - startedAt`；`QUEUED` / `RUNNING` / `WAITING_APPROVAL` 显示「进行中」而不虚构耗时。
  - 否则退回落为调度器记录的 `lastRun.status` 与 `finishedAtMs - startedAtMs`；没有 `lastRun` 显示「最近一次运行：尚未运行」；时间戳非法 / 缺失显示「耗时未知」；格式化：`<1s`「不足 1 秒」、`<60s`「N 秒」、否则「M 分 S 秒」。
  - 已超 200 条且 `lastRunId` 不在窗口内：摘要降级为调度记录并附温和说明「（Workflow 运行超过 200 条，已降级为调度记录）」，列表顶部提示仅最近 200 条用于摘要。
  - 原有 `loops N · wall Ns` 文本、幂等键 / 关联 Run / 错误说明与全部动作按钮保持不变；卡片新增 `data-run-source="workflow" | "scheduled" | "none"`。
- 按项目筛选：规则列表头部新增 `<select>`（label「按项目筛选」，默认「全部项目」）；选项来自已登记项目与规则里出现的 `projectId`；默认未筛选计数仍为 `n/50`，筛选后显示 `可见数/总数 条`；无匹配时显示「没有符合筛选条件的规则」；项目消失时回到全部项目。表单里的「项目」选择器不受影响。
- 测试 `src/AutoWorkspace.test.tsx`：新增 4 个用例（`lastRunId` 关联 Workflow Run 的已完成状态与耗时；RUNNING 在用运行显示进行中；超过 200 条降级为调度记录并显示说明；未运行规则文案 + 按项目筛选与恢复全部）。

## 验证

- 本地按约束只做源码审查、`cargo fmt --all`、Prettier 与 `git diff --check`，不运行 cargo test / clippy / tsc / vitest / 构建。
- 完整验证由该分支 Draft PR 的 GitHub Actions `changes` / `frontend` / `rust-windows` / `quality (macos-latest)` 给出；run id、head 与结论记录在 PR 描述中。
