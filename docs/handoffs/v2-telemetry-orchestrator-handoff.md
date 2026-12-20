# v2 遥测、Ask Orchestrator 与 Thread Handoff 交接

- 负责人：agentterm-dev-ds
- 分支 `feat/v2-telemetry-orchestrator-handoff`，基线 `4ce15b667b6f877850c1f5647e83188617769224`（叠在 Draft PR #144 `feat/v2-inbox-approval-interject` 上）
- 不合并、不发布、不 force push；不修改 PR #144 的旧工作树

## 变更范围

### Runtime 遥测

文件：`crates/agentterm-core/src/{automation.rs,automation_store.rs,protocol.rs}`、`crates/agenttermd/src/{rpc.rs,workflow_runtime.rs}`、`src-tauri/src/{task_board.rs,daemon_client.rs,lib.rs}`、`src/runtime/`、`src/shell/AppShell.tsx`。

- 单写者 SQLite 表 `runtime_provider_limits` 持久化 Provider、状态、HTTP 状态码、退避时间与告警原因。
- Worker 非零退出时识别 429 / rate limit / 配额文本，按 30s 起指数退避（上限 15 分钟，优先使用 `Retry-After` 秒数）记录，提交后经 `runtime/changed` 广播；Coder 与 Reviewer 各自最多重试 3 次，配额耗尽直接暂停 Run，成功后清理限流记录。
- `runtime.status` 汇总活跃 Worker 槽位、Run 状态计数与未到期限流；状态栏显示 `Worker active/max` 与限流倒计时告警，右侧 Runtime Inspector 展示槽位明细、告警原因与刷新入口；数字使用 `tabular-nums`。

### Ask Orchestrator

文件：`automation.rs::plan_orchestrator`、`crates/agenttermd/src/rpc.rs` 的 `orchestrator.plan`、`src/orchestrator/AskOrchestrator.tsx`、`src/App.tsx`、`src/shell/AppShell.tsx`、`src/styles.css`。

- `Ctrl+J` / `⌘J` 与状态栏入口打开；输入框与全局快捷键保留 IME 守卫（`isComposing` 与 `keyCode === 229`）。
- 确定性解析自然语言为 `DISPATCH_TASK`（经 `board_create_task` 写入看板 Todo）、`INTERJECT_RUN`（默认 `QUEUE_NEXT_TURN`；高危 `INTERRUPT_AND_STEER` 必须显式勾选确认）或 `NEEDS_DETAILS`（信息不足时给出问题与候选项）。
- 保留 v2.0 五区壳层与既有主题 Token；新增样式只消费现有 token。

### Thread Handoff

文件：`automation.rs::{ThreadHandoff,ThreadHandoffRequest}`、`automation_store.rs::{create_thread_handoff,list_thread_handoffs}`、`protocol.rs` 的 `thread.handoff` 与 `thread.handoff_list`、`src-tauri/src/task_board.rs`、`src/handoff/ThreadHandoffPanel.tsx`、`src/board/BotCommsPanel.tsx`。

- 由 Run 读取任务目标、Worktree / 分支、最新 `thread_checkpoints` 不可变 ref 与 commit、最近 Reviewer 结论、未决约束；凭据文本经脱敏后以幂等键写入 `bot_comms`（edge `handoff`，payload `thread_handoff`）。
- Bot Comms Inspector 内提供“审阅 / 生成”折叠入口：展开后可按 Run 生成 Handoff 并查看历史；列表只展示 `thread_handoff` 载荷，不混入 workflow dispatch。

### PR #144 加固与 Unix CI

文件：`crates/agenttermd/src/rpc.rs`、`crates/agenttermd/src/{process.rs,workflow_runtime.rs}`、`.github/workflows/quality.yml`。

- 新增 RPC 测试：`approve: true` 且 `workflow_runtime_enabled` 时旧 Worker 终止失败返回 `WORKER_TERMINATION_FAILED`，Run 暂停且原因为 `WORKER_TERMINATION_FAILED`，不登记 / 不拉起第二个 Worker。
- `quality (macos-latest)` 的 `if` 改为 `github.event_name != 'pull_request'` 或 `needs.changes.outputs.rust == 'true'`：Rust 变更的 PR 会真实运行 Unix 测试。
- 启用 macOS 测试后暴露并修复的 Unix 兼容问题：Worker CLI 参数排在位置参数 prompt 之前（原顺序在 `/bin/sh` 脚本下把 prompt 当脚本路径）；`stop_orphan` 等待期间回收自己的僵尸子进程，使进程组清理得到验证；interrupt 端到端测试的 Unix 脚本改为与 Windows 分支一致的绝对 marker / restarted 路径并提交变更。

## 验证

- GitHub Actions `Project quality`（PR #145 最新提交）：`changes`、`frontend`、`rust-windows`、`quality (macos-latest)` 全部通过。
- 本地（Windows）：`cargo fmt --all -- --check`、`cargo test -p agentterm-core -p agenttermd`（50 + 45 通过）、新增 core / daemon 单测与 `cargo clippy -p agentterm-core -p agenttermd --all-targets` 通过；本机 rustc 1.100 对无关的 `cli.rs` 新 lint 需放行，CI 的 1.90 无此问题。
- 新增单测覆盖：限流识别、脱敏、编排计划（派发 / 队列插话 / 高危确认 / 信息不足）、限流退避递增与清理、运行时槽位聚合、Handoff 的 checkpoint / Reviewer / 幂等 / 脱敏 / 列表过滤、RPC 路由 roundtrip 与 approve 终止失败路径、`Retry-After` 解析，以及前端 `formatCountdown` / `normalizeRuntimeStatus` / Thread Handoff 展开加载测试。

## 已知边界

- 自然语言解析是确定性关键词 / 冒号规则，不接大模型；信息不足时返回 `NEEDS_DETAILS` 与候选项。
- Orchestrator 的 `DISPATCH_TASK` 只创建结构化看板任务（Todo）；需要先为任务挂载 Worktree 才会进入有界运行，不在本入口绕过 Worktree 绑定。
- Worker 限流遥测来自捕获的 Worker stderr 文本；不解析 Provider 专有 API 计量。
- 429 重试会按退避时长阻塞该 Run 的驱动线程（单 Run 单 Worker），不改变全局并发上限。
- `thread.handoff` 只落结构化交接快照与审计记录，不自动切换实际 CLI 进程或合并分支。
