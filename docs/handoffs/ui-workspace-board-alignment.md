# 看板与工作区前端对齐交接

- 分支：`codex/ui-workspace-board-alignment`
- 范围：设计决策落盘与切片 U1；不含 U2 daemon WS 事件驱动、U3 工作流图/行级 Diff 联动。
- 权威设计： [看板与工作区前端对齐决策](../decisions/workspace-board-design-alignment.md)。

## U1 产出

- `BoardPanel` 拆分为看板编排、`WorktreeOverview`、`BoardDetailDrawer` 与 `BoardTimeline`。
- 卡片只保留标题、项目/Worktree 数、角色/状态/轮次徽标和 `Blocked`/待终审提示；操作全部移入右侧详情抽屉。
- 活跃 Worktree 总览显示分支、写者占用、当前角色和待人工数，点击聚焦并打开对应任务。
- 抽屉覆盖 Worktree、当前执行、事件与批注；空分区使用单行入口，事件与批注统一倒序时间线。无 Worktree 时批注操作只显示“请先挂载 Worktree”，不得打开空表单；导出 JSON 位于看板顶部操作栏。
- 输入框在 IME 组合态下阻止 Enter 提交和 Esc 关闭；看板使用细滚动条，静默轮询不触发按钮加载态。
- `BoardPanel.test.tsx` 覆盖紧凑卡片、抽屉命令、空分区、总览聚焦、P1 按钮上限与 IME 防误触。

## 边界与验证

- 未修改 Rust、SQLite、daemon RPC 或依赖清单。
- 自动化测试、构建和完整质量检查只在 GitHub Actions 执行；当前提交验证状态以对应 PR checks 为准。
- U2 必须使用 `board/changed` revision 通知后重新拉取 `board/snapshot`，客户端不自行拼接状态。
