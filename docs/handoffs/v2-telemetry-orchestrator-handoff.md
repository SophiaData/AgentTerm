# v2 遥测、Ask Orchestrator 与 Thread Handoff 交接

- 负责人：agentterm-dev-ds
- 分支 `feat/v2-telemetry-orchestrator-handoff`，基线 `4ce15b667b6f877850c1f5647e83188617769224`（叠在 Draft PR #144 `feat/v2-inbox-approval-interject` 上）
- 不合并、不发布、不 force push；不修改 PR #144 的旧工作树

## 变更范围

| 主题             | 主要文件                                                                                                                                                                                                                                                   | 说明                                                                                                                                                                                                                                                                                                                                                                             |
| ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Runtime 遥测     | `crates/agentterm-core/src/{automation.rs,automation_store.rs,protocol.rs}`、`crates/agenttermd/src/{rpc.rs,workflow_runtime.rs}`、`src-tauri/src/{task_board.rs,daemon_client.rs,lib.rs}`、`src/runtime/`、`src/shell/AppShell.tsx`                       | 单写者 SQLite 持久化 `runtime_provider_limits`；Worker 非零退出时识别 429 / rate limit / 配额，按 30s 起指数退避（上限 15 分钟，支持 `Retry-After` 秒数）记录并在 `runtime/changed` 广播；Coder / Reviewer 各自最多重试 3 次，配额耗尽直接暂停；成功后清理限流记录。状态栏显示活跃 Worker 槽位与退避倒计时，右侧 Runtime Inspector 展示真实槽位、Run 计数、HTTP 状态与告警原因。 |
| Ask Orchestrator | `automation.rs::plan_orchestrator`、`rpc.rs` 的 `orchestrator.plan`、`src/orchestrator/AskOrchestrator.tsx`、`src/App.tsx`、`src/shell/AppShell.tsx`                                                                                                       | `Ctrl+J` / `⌘J` 与状态栏入口打开；IME 守卫保留；确定性解析自然语言为 `DISPATCH_TASK`（经 `board_create_task` 写入看板 Todo，挂 Worktree 后可在 Board 派发有界运行）、`INTERJECT_RUN`（默认 `QUEUE_NEXT_TURN`；高危转向 `INTERRUPT_AND_STEER` 必须先勾选显式确认）或 `NEEDS_DETAILS`。                                                                                            |
| Thread Handoff   | `automation.rs::{ThreadHandoff,ThreadHandoffRequest}`、`automation_store.rs::{create_thread_handoff,list_thread_handoffs}`、`protocol.rs` 的 `thread.handoff` / `thread.handoff_list`、`src-tauri/src/task_board.rs`、`src/handoff/ThreadHandoffPanel.tsx` | 由 Run 读取任务目标、Worktree/分支、最新 `thread_checkpoints` 不可变 ref/commit、最近 Reviewer 结论与未决约束，经凭据脱敏后以幂等键写入 `bot_comms`（edge `handoff`，payload `thread_handoff`）；Bot Comms Inspector 提供生成表单与历史列表，历史读取只展示 `thread_handoff` 载荷，不混入 workflow dispatch。                                                                    |
| PR #144 加固     | `crates/agenttermd/src/rpc.rs`、`.github/workflows/quality.yml`                                                                                                                                                                                            | 新增 RPC 测试：`approve: true` 且 `workflow_runtime_enabled` 时旧 Worker 终止失败返回 `WORKER_TERMINATION_FAILED`、将 Run 暂停为 `WORKER_TERMINATION_FAILED` 且不登记/拉起第二个 Worker。`quality (macos-latest)` 的 `if` 改为 `github.event_name != 'pull_request'                                                                                                              |     | needs.changes.outputs.rust == 'true'`，让 Rust 变更的 PR 真正运行 Unix 测试（覆盖 `process.rs`的`ESRCH` 容忍与进程组清理）。 |

## 验证策略

- 本地只做源码编辑、diff review 与文档检查；`cargo fmt --all` 与 prettier 仅用于格式化。
- 完整测试 / 构建 / 质量检查由 GitHub Actions 执行：`changes`、`frontend`、`rust-windows` 与新增触发的 `quality (macos-latest)`。
- 新增单测覆盖：限流识别、脱敏、编排计划（派发 / 队列插话 / 高危确认 / 信息不足）、限流退避递增与清理、运行时槽位聚合、Handoff 的 checkpoint / Reviewer / 幂等 / 脱敏 / 列表过滤、RPC 路由 roundtrip 与 approve 终止失败路径、`Retry-After` 解析。

## 已知边界

- 自然语言解析是确定性关键词 / 冒号规则，不接大模型；信息不足时返回 `NEEDS_DETAILS` 与候选项。
- Orchestrator 的 `DISPATCH_TASK` 只创建结构化看板任务（Todo）；需要先为任务挂载 Worktree 才会进入有界运行，不在本入口绕过 Worktree 绑定。
- Worker 限流遥测来自捕获的 Worker stderr 文本；不解析 Provider 专有 API 计量。
- 429 重试会按退避时长阻塞该 Run 的驱动线程（单 Run 单 Worker），不改变全局并发上限。
- `thread.handoff` 只落结构化交接快照与审计记录，不自动切换实际 CLI 进程或合并分支。
