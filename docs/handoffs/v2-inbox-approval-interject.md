# v2.0 Inbox、审批门禁与人工插话交接

- 任务：AgentTerm v2.0 PR 3，`Inbox (Needs You)`、Approval Drawer、高危动作硬审批、有界自动流转的人工插话，以及 Threads 的 Chat/PTY 与 3-Scope Diff 行级锚点。
- 分支：`feat/v2-inbox-approval-interject`，基于 PR #143 合并后的 `main` 提交 `ef3c173`。
- 负责人：主 Agent 单线程实施与自检，未调用子 Agent。
- 允许修改范围：`agentterm-core`、`agenttermd`、Tauri 控制面桥接、Workflow/Inbox/Threads/Diff 前端、对应测试和架构/状态文档。
- 权威设计：`docs/design-system.md` v2.0；控制面背景见 `docs/decisions/agentterm-control-plane-evolution-rfc.md`。

## 已完成

- `agentterm-core` 增量增加 `workflow_approvals` 与 `workflow_interjections`，提供 `inbox_snapshot`、高危动作审批、幂等插话与待处理插话取出接口；不修改已有表语义，不新增依赖。
- `agenttermd` 将审批与插话纳入单写者事务，提交成功后才广播 `workflow/changed`、`board/changed`、`inbox/changed` 与 `bot_comms/appended`。审批裁决校验 `lease_epoch` 和幂等键；重复裁决不会重复重拉 Worker。
- Coder 的受控 PATH shim 与 Git `pre-push` hook 拦截 `git push`、`gh pr create/release`、包/镜像发布；命中后创建审批项并阻塞，批准后仅消费一次精确命令，驳回后保持 `INTERRUPTED`。
- `workflow.interject` 支持默认 `QUEUE_NEXT_TURN`，下一轮 Coder Prompt 自动带入；显式 `INTERRUPT_AND_STEER` 会终止当前 Worker、递增租约 epoch、记录 `bot_comms` 并重拉同一 Run。默认 `workflow.dispatch` 保持幂等，不重复创建活跃运行。
- Tauri 增加 `inbox_snapshot`、`workflow_request_approval`、`workflow_decide_approval`、`workflow_interject` 与 `inbox:changed` 转发；Workflow 打开 Worktree 时携带对应 Run，便于 Diff 行锚点直接插话。
- `InboxWorkspace` 接入真实待办、审批、错误/骨架/空态与后台事件刷新；Approval Drawer 保留全站唯一实心主 CTA。Threads 使用 `Chat / PTY` 切换；Diff 提供 `Uncommitted / Loop Checkpoint / Branch vs Base` 三个真实 Scope，行级锚点可直接排队或中断转向。
- 顺手加固 PR #143 遗留项：孤儿租约二次校验同时比较 PID/启动时间；大 Prompt 的 stdin 由短生命周期线程异步写入；`BotCommsPanel` 清理无效过滤。

## 验证

- `cargo test --workspace`：Tauri 324 passed / 4 ignored，`agentterm-core` 44 passed，TUI 18 passed，`agenttermd` 38 passed。
- `pnpm run typecheck`、`pnpm run lint`、`pnpm exec vitest run --maxWorkers=1`（36 files / 339 tests）、`pnpm run build` 全部通过。
- 新增测试覆盖审批门禁拦截/放行/驳回与 stale epoch、重复幂等键、审批后一次消费、`QUEUE_NEXT_TURN`、`INTERRUPT_AND_STEER` 终止重拉、Inbox 事件联动、Approval Drawer 唯一 CTA、IME 守卫、3-Scope Diff 与行锚点插话。

## 边界与下一步

- 未新增 Rust crate，未引入 Tokio/Axum；保留 `windows-sys` 现有 `Win32_Security` feature，因为 `CreateJobObjectW` 的生成签名依赖 `SECURITY_ATTRIBUTES`。
- 保留 PR #142 五区壳层、`--at-*` Token、五套主题、断点、细滚动条和 IME 守卫；未增加假按钮，未改变 Auto 的 v2.1 占位。
- 未自动合并或发布。下一步由人工并行复审当前 Draft PR，并决定是否进入后续自动化切片。
