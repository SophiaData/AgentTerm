# 并行开发与中断保存规则

- 负责人：本次 Codex 主会话；任务标识 `parallel-checkpoints`。
- Worktree：`E:/AgentTerm/worktrees/collaboration-rules-20261204`；分支：`docs/parallel-checkpoints`；基准：`origin/main` 的 `fe505b660abf0fd4cb05c6d13677ee88bf5fae69`。
- 修改范围：`AGENTS.md`、`CLAUDE.md`、`docs/workflow.md`、`docs/development.md`，以及本任务 handoff、tasks/testing/CHANGELOG/月度日志的文档增量。产品代码、CI 配置和其他 worktree 不在范围内。
- 已完成：规则统一为会话内串行、独立 worktree 并行、集成串行；增加 WIP 提交推送、失败说明、共享资源归属及中断恢复要求。入口、开发手册及公共记录增量已同步，主会话已读实际 diff 自审。
- 验证：`git diff --check` 通过；`python scripts/verify_project.py` 的 21 个必需文件校验通过；`python scripts/run_contract_tests.py` 的 15 项通过；本次 9 个 Markdown 文件的 Prettier 检查通过；旧的全项目单任务和全绿才可提交条款在四份规则入口中已无匹配。规则候选 `5a3718790e4c0edc480ebf9528dd5d5bf8dd6d68` 的 [完整 CI 47285942900](https://github.com/SophiaData/AgentTerm/actions/runs/47285942900) 已在 Linux/macOS/Windows 三端通过 `pnpm check`；此后仅补验证记录，最新记录提交的 CI 以 PR 检查为准。未做原生验收。
- 远端：`origin/docs/parallel-checkpoints`；规则正文提交 `870f19a7154ddb00ab985b8cc310f9b0a1a2c93c` 已推送并回读远端 SHA 一致。草稿 PR：[SophiaData/AgentTerm#127](https://github.com/SophiaData/AgentTerm/pull/127)。后续当前提交、同步及 CI 状态以 Git/远端和 PR 检查回读为准。
- 共享资源：仅本 worktree 文件；原文件已备份到本 worktree 的 `backups/parallel-checkpoints-20261204/`；不占用应用、CLI 配置或原生测试环境。
- 未完成：授权集成；合并前须核对 PR 最新提交的质量门。其他活跃会话尚未应用这份规则，未合并主线。
- 唯一下一步：核对 PR #127 最新提交检查，取得合并授权后由集成负责人合入规则；随后已有会话在各自安全断点更新主线规则。
