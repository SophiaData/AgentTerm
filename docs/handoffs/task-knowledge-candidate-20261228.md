# 知识候选送审

- 负责人为 Codex 主会话，分支 codex/task-knowledge-candidate-20261228，基线 main（5fa35c8）。
- 范围为一个已登记的 Markdown 产物和现有 agent-memory 审核库。使用 AGENTTERM_KNOWLEDGE_ROOT 配置现有库，核对收件箱路径和任务授权，原生确认后调用 propose。回执只认收件箱内的普通文件。
- 主 Agent 自检核对实际 propose 契约、参数传递和已有回执门禁。GitHub Actions 在隔离审核库验收，真实库送审需指定草案及范围。
- [PR #194](https://github.com/SophiaData/AgentTerm/pull/194) 的前端和 Windows 检查通过，已合入 main（0a77878）。[GitHub Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52341110645)。macOS 按用户指示暂停。
