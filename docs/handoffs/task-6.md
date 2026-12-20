# v2.1 Autopilot foundation 交接

- 分支 `feat/v2.1-autopilot-foundation`
- 基线 PR #146 head `2b30b853`
- 编辑范围：workflow_runtime 测试拆分、handoff 项目隔离、RuntimeInspector/ThreadHandoffPanel 尾项、scheduled_tasks 到 workflow.dispatch 的受控 Autopilot 桥接、Auto 空间规则台
- 安全边界：单写者并发上限 1，启用前默认关闭，workflow.dispatch 仍走既有 review_loop、worktree lease 与 Inbox 高危审批，不自动推送/发布
- 验证策略：本地仅源码与 diff review，完整质量门交 GitHub Actions
