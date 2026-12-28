# 并行组和原生桌面验收

- 负责人为 Codex 主会话，分支 codex/task-parallel-worktrees-20261228，基线 main（3fc59cf）。
- 范围为两个同仓库独立 Worktree 的原子准入，沿用单主任务容量锁。子运行各执行验收并保留独立 SHA，终审确认两项提交后一起释放。失败和重启保留需核实状态。
- 主 Agent 自检核对了队列序号、依赖、事务、脚本证据及人工交付。完整检查和打包由 GitHub Actions 执行。Windows 原生验收记录资源、项目文件引用及退出清理。macOS 按要求暂停，签名及公证待配置。
- [#190](https://github.com/SophiaData/AgentTerm/pull/190) 修复桌面隔离目录并合入 main（c261521）。[真实 CLI 回环](https://github.com/SophiaData/AgentTerm/actions/runs/52331933745) 验证两个 Claude 进程重叠运行、两次 Codex 复核及双 SHA 放行。[Windows 打包](https://github.com/SophiaData/AgentTerm/actions/runs/52331950512) 的 NSIS、窗口启动、资源采样、退出清理、Claude 文件引用和随包移动 HTTPS 均通过。
