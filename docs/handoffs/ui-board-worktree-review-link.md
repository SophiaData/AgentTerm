# U3 看板与 Worktree 审阅联动交接

- 分支：`codex/ui-board-worktree-review-link`
- 范围：按 [看板与工作区前端对齐决策](../decisions/workspace-board-design-alignment.md) 完成看板到行级 Diff、批注与交付面板的 U3 联动。
- 前置：U2 已由 PR #136 合入 `main`。

## 实现

- 看板抽屉为每个活跃 Worktree 提供「打开 Diff / 交付」入口，传入项目、Worktree 标识、路径与分支；归档 Worktree 只显示只读状态，不提供跳转。
- 结构化批注在对应 Worktree 活跃时显示可访问定位按钮，携带 `filePath`、`line` 与 `side`；Worktree 不存在或已归档时保持纯文本。
- 看板选中的任务提升到 `App` 管理。进入 Worktree 面板时隐藏任务上下文，关闭后恢复任务上下文，并再次打开原来的任务抽屉。
- `WorktreeReviewPanel` 接收显式外部目标，只响应用户从看板触发的请求；普通任务标识输入仍不会自动调用 `worktree_open_or_create`。外部目标包含批注位置时，Diff 自动聚焦对应行并显示定位结果。
- 已登记 Worktree 通过既有 `worktree_open_or_create` 的 `attachedWorktree` 上下文接入；后续继续复用 `worktree_snapshot`、`worktree_add_annotation`、`worktree_remove_annotation`、`worktree_commit`、`worktree_push`、`worktree_create_pr` 与 `worktree_handoff`。
- Worktree 表单在 IME 组合态下拦截 Enter/Escape，滚动区域使用细滚动条；打开/创建按钮保留唯一主色动作，批注保存使用次按钮。

## 安全与边界

- 外部 Worktree 必须是已登记项目内的绝对路径，拒绝符号链接、项目根目录、非 Git Worktree 与不在 `git worktree list` 中的目录；当前磁盘分支必须与看板登记一致。
- 不改变项目登记、Worktree 路径限制、会话写者租约和人工终审放行规则。Commit、Push 与 Draft PR 仍由用户显式点击触发。
- 无新增 Rust crate、npm 依赖或 daemon 协议；不包含 U3 工作流图，也不进入 Phase 2b、公网 Relay 或移动端真机联调。

## 测试

- 看板测试覆盖活跃 Worktree 直达上下文、批注行定位、归档项无跳转入口与返回后的任务抽屉恢复。
- Worktree 面板测试覆盖外部目标自动打开与行高亮、IME 防误触、唯一主色按钮；Rust 测试覆盖外部 Worktree 路径与项目归属边界。
- PR 阶段由 Ubuntu `frontend` 与 Windows `rust-windows` 执行完整质量检查，macOS `quality` 仅在 `push main` 或 `workflow_dispatch` 执行，避免 macOS runner 排队阻塞 PR；最新验证状态以本分支 PR 的 checks 为准。
- 自动化测试、构建和完整质量检查只在 GitHub Actions 执行。
