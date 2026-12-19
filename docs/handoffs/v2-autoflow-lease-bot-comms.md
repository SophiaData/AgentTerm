# v2.0 自动流转、租约与 Bot Comms 交接

- 任务：AgentTerm v2.0 PR 2，租约与并发加固、有界自动流转 `review_loop`、Bot Comms 后端与前端联动。
- 分支：`feat/v2-autoflow-lease-bot-comms`，基于 PR #142 合入后的 `main` 提交 `b18899d`。
- 当前 PR：<https://github.com/SophiaData/AgentTerm/pull/143>（Draft）。
- 负责人：主 Agent 单线程实施与自检，未调用子 Agent。
- 允许修改范围：`crates/agentterm-core`、`crates/agenttermd`、`src-tauri` 的看板/工作流桥接、`src/board` 与相关样式/测试、设计对应架构和状态文档。
- 权威设计：`docs/design-system.md` v2.0；控制面演进背景见 `docs/decisions/agentterm-control-plane-evolution-rfc.md`。

## 已完成

- `agentterm-core` 以增量迁移方式增加 `worktree_leases`、`workflow_runs`、`thread_checkpoints`、`bot_comms` 与 `bot_comm_policies`，保留旧库兼容；`workflow_runs` 有同 issue 活跃运行部分唯一索引和预算列。
- `agenttermd` 使用 `std::sync::mpsc` 单写者串行提交 SQLite，WAL、`busy_timeout=5000`、`synchronous=NORMAL`；事务提交并推进 revision 后才广播带单调 `seq` 的事件。租约使用 `lease_epoch` 栅栏、10 秒心跳、30 秒 TTL；过期写入返回 `ERR_STALE_LEASE`。
- 启动恢复扫描孤儿租约，确认无存活进程树后终止残留、清理 `.git/index.lock`、将 Attempt 标为 `INTERRUPTED` 并写系统 Bot Comms 事件，不静默重拉。Windows 子进程使用带 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 的 Job Object，Unix 使用独立进程组。
- `Todo` 创建和 `workflow.dispatch` 支持独立 Worktree 自动派发；Coder 完成后写只创建隐藏检查点 ref 与 `diff_sha`，Reviewer 在按 commit 固定的 detached Worktree 中用 `git --no-optional-locks` 只读审查；强类型裁决支持一次格式修复，`REQUEST_CHANGES` 自动进入下一轮，`max_loops`、`max_turns`、`max_wall_secs`、连续非零退出与 `NOOP_DIFF` 熔断。
- 通信政策在执行前校验，禁用边以 `BLOCKED_POLICY` 落盘；审计 payload 去除 VT100/ANSI 控制序列。
- `/rpc` 增加 `workflow.dispatch`、`workflow.set_comm_policy`、`bot_comms.list`，`/ws` 增加 `bot_comms/appended`；Tauri 增加对应命令与事件桥接。
- `BotCommsPanel` 改为真实快照与增量事件；`WorkflowWorkspace` 增加真实 `max_loops` 派发、方向性通信权限和运行状态/暂停原因展示，未破坏 PR #142 五区壳层与主题规则。

## 验证

- `cargo test --workspace`：Tauri 324 passed / 4 ignored，`agentterm-core` 34 passed，TUI 18 passed，`agenttermd` 25 passed。
- `pnpm run typecheck`、`pnpm run lint`、`pnpm exec vitest run --maxWorkers=1`（35 files / 326 tests）、`pnpm run build` 全部通过。
- 新增集成测试覆盖：重复派发幂等、过期 epoch 拒绝、启动孤儿恢复不重拉、真实 Coder/Reviewer 进程 `REQUEST_CHANGES` 循环 `1 -> 2 -> 3` 后 `MAX_LOOPS` 暂停、连续相同 `diff_sha` 触发 `NOOP_DIFF`、禁用政策记录 `BLOCKED_POLICY`、旧库增量迁移、心跳、ANSI 清理。

## 边界与下一步

- 未新增 Rust crate；保留了现有的 `windows-sys` 依赖版本，只启用 Job Object/进程身份相关 feature，未引入 Tokio/Axum。
- 未修改 PR #142 已合入的 `AppShell`、主题 Token、断点与旧版视觉壳层，仅扩展 Workflow/Bot Comms 数据能力。
- 未自动合并、发布或执行真实生产/账号操作。后续需要人工复查 Draft PR、GitHub Actions 与真实桌面端验收；Inbox 与 Auto 的真实数据仍由后续 PR 接入。
