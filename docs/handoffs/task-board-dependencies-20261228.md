# 看板任务分配与依赖

- 负责人为 Codex 主会话，分支 codex/task-board-dependencies-20261228，基线 main（06c1a3a）。
- 范围为 SQLite 增量迁移、看板详情、排序和派发门禁。分配保存检查看板 revision，前置依赖限制同项目且不可形成循环。派发和队列提升核对前置人工终审，执行中的下游阻止前置重跑。
- 主 Agent 自检核对迁移、队列兼容、RPC 与界面接线。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52323872377) 的前端和 Windows 回归通过。#187 已合入 main（78a7c84），macOS 待验。
