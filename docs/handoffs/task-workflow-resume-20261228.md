# 暂停运行安全恢复

- 负责人为 Codex 主会话。分支 `codex/task-workflow-resume-20261228`，基线为 `main` 合并提交 `34dc005`。
- 范围是 PRD 的安全暂停/恢复和未知状态核实。新增 `workflow.resume` RPC 与 Tauri 命令，桌面在 `PAUSED`/`INTERRUPTED` 运行上提供版本核对恢复入口。
- 恢复前由 daemon 核对 Worktree 仍登记且未归档、分支仍为受管 `agentterm/*`/`agent/*`、HEAD 可读且工作树干净。SQLite 事务再次核对任务绑定、无残留 lease、无 writer lease/Running attempt 和全局容量，再原子换发新的 lease epoch、置回 `RUNNING`、清除 pause reason 并追加 `workflow_resumed` 回执。
- 运行中、残留租约、残留写者或版本核对失败均保持原状态。启动 Coder 失败会进入既有暂停失败关闭路径，不自动重复派发。
- 核心回归覆盖新 epoch 与恢复回执，以及运行中和保留租约拒绝。两条新增前端恢复用例在合入前移除，按钮和 `workflow_resume { runId }` 入参待补定向验收。
- [Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52369726550) 在最终提交 `3335e60` 上通过前端和 Windows 检查。[PR #198](https://github.com/SophiaData/AgentTerm/pull/198) 已合入 main（640e6e3）。macOS 暂停。
