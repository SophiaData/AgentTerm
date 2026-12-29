# 复核输出完整性

- Codex 主会话负责，基线 6912a82，分支 fix/reviewer-output-integrity-20261229。范围为 daemon 的 Reviewer 输出收集、复核判定、进程与工作流回归、看板提示和交付文档。
- 非结构化 Reviewer stdout 改为从本次进程的管道收集。完整读到 EOF、未超过 64 KiB 且为有效 UTF-8 时才参与复核决定。超限输出继续排空，避免子进程堵塞。超限、读取失败或未取得回执时沿既有无效复核流程处理。
- 原有工作树快照校验与人工交付授权继续适用。主会话自审，GitHub Actions 运行回归和受管交付验收。本机未运行测试、构建或打包。
- [运行 52464845524](https://github.com/SophiaData/AgentTerm/actions/runs/52464845524) 通过输出完整性回归和单任务交付，双 Worktree 验收出现 Windows 错误 183。两个 Reviewer 可同时请求创建共享父目录，现遇到已存在时重新核对目录类型和链接属性，再由双任务验收复测。
