# 持久任务队列

- 负责人为 Codex 主会话，分支 codex/task-workflow-queue-20261228，基线 main（938117b）。仅占用当前任务工作树。
- 范围为 SQLite 队列迁移、RPC 与桌面工作流页。入队保存已绑定参数，显式派发队首沿用单主任务容量锁。取消或派发需匹配入队序号。旧数据库通过增量建表升级。
- 主 Agent 自检核对了 SQLite 事务、全局占用与前端 RPC。回归覆盖重复入队、数据库重开后顺序、越序和参数变更拒绝、占用中拒绝，以及取消再入队时旧请求失效。
- [Actions 52314940876](https://github.com/SophiaData/AgentTerm/actions/runs/52314940876) 的 Windows Rust、前端和真实 CLI 回环回归通过。#183 已合入 main（970c61a），macOS 待验。
