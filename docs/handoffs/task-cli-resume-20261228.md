# CLI 接管和恢复

- 负责人为 Codex 主会话，分支 codex/task-cli-resume-20261228，基线 main（61f6f91）。
- 范围为本地 Codex 代理、终端会话身份和焦点、Claude/Codex 本机原生续接。原会话追加指令需核对登记项目、活动轮次、用户确认与容量锁。送达未知时提示核实原会话。
- 主 Agent 自检核对已加载线程查询、项目及轮次比较、会话标识绑定。[Windows Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52318601886) 的 Codex 追加指令与续接、Claude PTY 续接通过。#185 已合入 main（0610efa）。真实模型账户和 macOS 待补。
