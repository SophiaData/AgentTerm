# 移动审批与远程运行

- 负责人为 Codex 主会话，分支 codex/task-remote-approval-20261228，基线 main（78a7c84）。
- 范围为移动审批、独立远程 HTTPS 控制面、配对和撤销。远程启动绑定经过本地核对的队列序号、Worktree 和 SHA，断连按原运行 ID 核实。
- 主 Agent 自检核对权限入口、队列绑定及未知结果路径。[Windows Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52326183948) 的真实 daemon 双进程验证通过。#188 已合入 main（3fc59cf）。macOS 及实际移动设备待验。
