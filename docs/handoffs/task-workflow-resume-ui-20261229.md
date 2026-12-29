# 受管运行恢复界面

- 负责人为 Codex 主会话。基线为 main 合并提交 856f4da，分支为 codex/task-workflow-resume-ui-20261229。改动范围为工作流恢复行、前端回归和台账。
- 任一残留租约会禁用暂停或中断运行的恢复按钮。无租约时向原运行发送恢复命令，版本校验失败显示在运行行内。
- 主 Agent 核对实际差异。恢复状态机覆盖见 [任务 21](task-workflow-resume-20261228.md)，本次前端与 Windows 检查由 GitHub Actions 执行。
