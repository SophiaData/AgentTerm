# Phase 4b 工作流图与受控推进联动交接

- 基线：PR #138 合入后的 `origin/main`
- 分支：`codex/phase4b-workflow-canvas-ui`
- 范围：按 [控制面演进 RFC](../decisions/agentterm-control-plane-evolution-rfc.md) 与 [看板与工作区设计对齐](../decisions/workspace-board-design-alignment.md) 落地前端工作流图、Tauri 工作流桥与受控推进联动。
- 明确不含：重型拖拽白板或图形库、Phase 2b PTY/ACP 子进程托管迁移、公网 Relay 与移动端真机联调。

## 实现

- `task_board` 增加 `workflow_snapshot`、`workflow_upsert`、`workflow_advance` IPC；命令先校验绑定项目仍为已登记目录，再经现有 Bearer loopback RPC 调用 `agenttermd`，没有前端直写 SQLite 或静默本地回退。
- 现有 `DaemonBoardSubscription` 仍是唯一 `/ws` 线程：收到 `board/changed` 或 `workflow/changed` 时分别向 WebView 转发只含 `revision`/`resync` 的 Tauri 事件；重连时两类事件都发出重同步。endpoint、Bearer token 与 WebSocket 仍只由 Rust 持有。
- `WorkflowGraphView` 位于任务详情抽屉。无图时收折成单行初始化入口；标准模板包含 Planner、Coder、Reviewer，绑定当前任务的隔离 Worktree，并呈现 `handoff`、`review_loop`、`merge` 三类顺序受控边；`parallel` 仍由服务端模型与组件渲染支持，但不在单 current-node 模板中伪造并行状态。Planner 到 Coder 的交接只使用不含写权限的 `coordinate`，写权限继续仅允许 Coder 到 Coder。
- 节点仅显示角色、类型、活跃态与 Worktree/session 绑定；点击活跃节点直接打开既有 Worktree Diff/交付面板。边、方向权限、未授权与人工终审状态、推进动作和图事件时间线收拢在抽屉内，不增加主色按钮。
- 图视图监听 `workflow:changed` 与 `board:changed`，忽略不高于已应用 revision 的重复通知；在请求进行中收到更高 revision 时补拉一次，重连 `resync` 强制读取权威 `workflow_snapshot`。刷新期间不进入加载态，不改变既有布局。
- 无新增 Rust crate、npm 依赖或图形库；沿用 `--at-*` 深色令牌、细滚动条与既有抽屉样式。

## 测试

- Rust 测试覆盖工作流 IPC 的项目登记边界、方法/绑定/revision 转发；单条 WS 订阅测试覆盖看板与工作流 revision 转发、断线重连及两类 `resync`。
- `WorkflowGraphView` 测试覆盖空态单行初始化、标准三层角色与四类边、坐标型 Planner handoff、人工门禁与未授权提示、合法边推进、Worktree 节点联动、静默 revision 刷新、重复 revision 忽略及卸载清理。
- `BoardPanel` 测试覆盖抽屉内工作流分区到当前任务与活跃 Worktree 的绑定。
- 按项目纪律，自动化测试、构建和完整质量检查只在 GitHub Actions 执行；本轮本地只运行格式化、治理脚本与 `git diff --check`，最终结果以本分支 PR 的 `frontend` 与 `rust-windows` checks 为准。

## 安全边界

- 所有读写继续由 `agenttermd` 校验授权边、跨项目绑定、人工放行和统一 revision CAS；前端只发送最新权威快照中的 revision，不自行改变图状态。
- 标准模板不会把 Planner 或 Reviewer 变成写者；只有既有 Coder 写权限和写者租约规则可以保护工作区。
- 本切片不自动 Commit、Push 或创建 PR，不绕过人工终审，不把 Workflow 图推进等同于 Git 交付完成。
