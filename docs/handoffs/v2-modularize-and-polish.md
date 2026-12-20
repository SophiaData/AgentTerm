# v2.0 模块化与体验补强交接

- 负责人：agentterm-dev-ds
- 分支 `refactor/v2-modularize-and-polish`，基线 `72c9daed5d51c89860fb3fd7e2abb30e51eb5c27`（Draft PR #145 `feat/v2-telemetry-orchestrator-handoff` 的 head，叠在 Draft PR #144 `feat/v2-inbox-approval-interject` 上）
- 不合并、不发布、不 force push；不修改 PR #144 / #145 的旧工作树

## 变更范围

### 后端模块拆分（行为与协议不变）

| 原文件                                          | 行数 | 拆分后文件（行数）                                                                                                                                                             |
| ----------------------------------------------- | ---: | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `crates/agentterm-core/src/automation_store.rs` | 4311 | `automation_store/mod.rs` 1103、`schema.rs` 190、`leases.rs` 565、`approvals.rs` 480、`interjections.rs` 229、`runtime.rs` 176、`handoff.rs` 309、`tests.rs` 1314（合计 4366） |
| `crates/agenttermd/src/rpc.rs`                  | 3570 | `rpc/mod.rs` 1624、`runtime.rs` 157、`workflow.rs` 477、`tests.rs` 1315（合计 3573）                                                                                           |
| `crates/agenttermd/src/workflow_runtime.rs`     | 2844 | `workflow_runtime/mod.rs` 2443、`approval_gate.rs` 214、`checkpoint.rs` 149、`rate_limit.rs` 73（合计 2879）                                                                   |

- `automation_store`：按 schema / leases / approvals / interjections / runtime / handoff 领域拆出子模块，`SqliteBoardRepository` 的 `pub fn` 方法与 SQLite Schema 未改，`create_automation_schema` 仍由 `crate::automation_store` 导出；原 26 个 `#[test]` 集中到 `tests.rs`。
- `rpc`：`runtime.rs` 承载 `runtime.status`、限流上报/清理、`thread.handoff` / `thread.handoff_list`、`orchestrator.plan` 与 Worker 槽位登记；`workflow.rs` 承载派发、审批、插话、Worker 回收与 Worktree 租约校验；`mod.rs` 保留请求分发、参数类型、广播与事件 helper；原 18 个 `#[test]` 集中到 `tests.rs`。
- `workflow_runtime`：`approval_gate.rs` 承载审批门禁构造、hook / shim 与门禁请求读取；`rate_limit.rs` 承载 429 退避等待与 `Retry-After` 解析；`checkpoint.rs` 承载 Git 检查点与 Reviewer 快照；主流程留在 `mod.rs`，`GATE_TOOLS` 常量随门禁模块归属。
- `src/styles.css`：v2 runtime / handoff / orchestrator 样式抽为 `src/styles/runtime.css`（114 行）、`src/styles/handoff.css`（92 行）、`src/styles/orchestrator.css`（95 行），由 `src/main.tsx` 在 `styles.css` 之后引入；只消费既有 `--at-*` Token，未改主题值与对比度。

### 体验补强

1. `runtime_clear_rate_limit` Tauri 命令（`src-tauri/src/task_board.rs`，在 `lib.rs` 的 `invoke_handler` 注册）：按 provider 调用 `runtime.clear_rate_limit`，返回 `RateLimitCleared` 布尔值；`RuntimeInspector` 每条限流记录新增描边「清除限流」按钮，成功后 `refresh()` 重新读取快照，失败在面板内以 `role="alert"` 展示错误。
2. `thread_handoff_list` 项目隔离：命令新增 `tauri::State<ProjectStore>` 参数，`query.run_id` 非空时先走 `ensure_run_project(&projects, run_id)`，校验失败不向 daemon 发起查询；无 `run_id` 的列表查询行为不变。
3. `ThreadHandoffPanel` 每条历史 Handoff 新增「复制 Markdown 交接摘要」按钮：`handoffMarkdown` 导出纯函数输出标题、交接 actor、Run / Issue / 任务 / 目标、Worktree / 分支、Checkpoint、Reviewer 结论与摘要、创建时间、未决约束；复用 `AcpRichText` 的 `copyToClipboard`（Tauri Clipboard 插件优先，浏览器剪贴板回退），成功 / 失败分别用 `role="status"` / `role="alert"` 提示。
4. `AskOrchestrator` 的 `DISPATCH_TASK` 经 `board_create_task` 成功后记录新建任务 id 并显示「前往 Board 挂载 Worktree」按钮；`App.tsx` 经 `onOpenBoard(taskId)` 关闭右侧面板与 Orchestrator、写入 `boardTaskId` 并切到 Board 空间。不传 `onOpenBoard` 时按钮不渲染，既有调用不受影响。

### 新增测试

- `src-tauri/src/task_board.rs`：`handoff_list_checks_the_run_project_before_querying_the_daemon`（有 runId 时先校验、校验失败不查询 daemon、无 runId 不校验且原样透传）。
- `src/runtime/RuntimeInspector.test.tsx`：清除限流成功调用 `runtime_clear_rate_limit` 并刷新、失败显示错误且不刷新、按钮为描边而非 primary。
- `src/handoff/ThreadHandoffPanel.test.tsx`：复制 Markdown 成功写入剪贴板并展示状态、复制失败显示 `role="alert"` 不宣称成功。
- `src/orchestrator/AskOrchestrator.test.tsx`：Todo 创建成功后出现跳转按钮并回传创建的任务 id，确认前不出现。

## 验证

- 提交前本地只执行 `cargo fmt --all`（含 `--check`）与 Prettier 格式化；按任务约束不在本地运行任何自动测试 / 类型检查 / lint / 构建，完整验证交 GitHub Actions `Project quality`。
- GitHub Actions `Project quality`（PR #146，run `50603643191`，head `dbfe89900e0dd365fc7f717083f369d076ee2ff3`）：`changes`、`frontend`、`rust-windows`、`quality (macos-latest)` 全部通过。
- CI 首轮暴露并已修复：`automation_store/leases.rs` 的 `detach_lease_child` 文档注释与函数间空行触发 `clippy::empty_line_after_doc_comments`；交接文档未过 Prettier；`ThreadHandoffPanel` 复制失败用例需覆盖浏览器剪贴板回退分支。

## 已知边界

- `runtime_clear_rate_limit` 只清除已记录的限流退避状态并返回是否确有记录，不探测 Provider Key 是否已恢复可用。
- `thread_handoff_list` 只在 `query.run_id` 非空时做项目归属校验；不带 runId 的审计列表查询保持原行为。
- Markdown 摘要来自 `thread.handoff_list` 已脱敏后的历史快照，不重新读取仓库，也不替代实际交接。
- 跳转到 Board 只把任务设为当前选中并展开看板；挂载 Worktree 仍需用户在 Board 内完成。
