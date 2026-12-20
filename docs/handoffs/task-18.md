# v2.4 modularization debt closure

## 基线与范围

- 基线 main `ff1663e`，分支 `feat/v2.4-modularization-debt-closure`
- 新 Draft PR base `main`，不修改已合并历史
- 阶段 A 收口 PR #151 遗留错误码常量、契约命名和窗口提示状态
- 阶段 B 纯结构拆分 `rpc/mod.rs` 与 `automation_store/mod.rs`，保持 API、RPC 名称、事务边界与行为等价

## 阶段 A 处理

- 新增 `ERR_WORKER_TERMINATION_FAILED` 与 `ERR_LIMIT_EXCEEDED` 协议常量并统一引用。
- 统一 `BOT_COMMS_SNAPSHOT_KEYS`、`BOT_COMM_KEYS`、`BOT_COMMS_QUERY_KEYS` 拼写。
- 保留现有 `useWorkflowWorkspace` omitted/window lease reconcile 逻辑，并记录本轮校验结果。
- E2E 清理和 WsClient Closed/Timeout 低危项沿用 PR #151 已通过实现，本轮未重复扩大行为改动。

## 阶段 B 行数与边界

| 模块                                                | 拆分前 | 拆分后 | 子模块边界                                                                                        |
| --------------------------------------------------- | -----: | -----: | ------------------------------------------------------------------------------------------------- |
| `crates/agenttermd/src/rpc/mod.rs`                  |   1694 |    147 | `rpc/board.rs` 承载 BoardService 生命周期与事件广播，`rpc/dispatch.rs` 承载 RPC 路由与参数解析    |
| `crates/agentterm-core/src/automation_store/mod.rs` |   1423 |    384 | `automation_store/workflow_runs.rs` 承载工作流 dispatch、pause、record、bot comm 查询与共享状态机 |

本轮只移动实现与导入关系，没有改变公开 API、RPC 方法名、错误码字段、SQLite schema、BEGIN IMMEDIATE 事务边界或 WAL 行为。

## 大文件清单与 v2.5 候选

- `src/App.tsx`：1856 行
- `src-tauri/src/sessions.rs`：4211 行
- `src/TaskWorkbench.tsx`：1892 行
- 测试 fixture 工厂：后续结合测试目录盘点抽取
- `rpc/dispatch.rs` 与 `automation_store/workflow_runs.rs` 仍超过 500 行，保留为后续按更细子域拆分候选，避免本轮扩大风险面。

## 验证边界

本地只做源码审查、`cargo fmt`、Prettier 和 `git diff --check`，没有运行全量 cargo test、clippy、pnpm build 或完整前端测试。完整质量门交 GitHub Actions。
