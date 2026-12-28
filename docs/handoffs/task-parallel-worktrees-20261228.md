# 并行组和原生桌面验收

- 负责人为 Codex 主会话，分支 codex/task-parallel-worktrees-20261228，基线 main（3fc59cf）。
- 范围为两个同仓库独立 Worktree 的原子准入，沿用单主任务容量锁。子运行各执行验收并保留独立 SHA，终审确认两项提交后一起释放。失败和重启保留需核实状态。
- 主 Agent 自检核对了队列序号、依赖、事务、脚本证据及人工交付。完整检查和打包由 GitHub Actions 执行。Windows 原生验收记录资源、项目文件引用及退出清理。macOS 按要求暂停，签名及公证待配置。
- #189 已合入 main（2427bbf）。[Windows 打包](https://github.com/SophiaData/AgentTerm/actions/runs/52329503862) 已通过 NSIS 构建、窗口启动、资源采样与退出清理。文件引用探针发现隔离项目目录未接线。续验分支 codex/task-native-parallel-probe-20261228 修复隔离目录并增加真实并行 CLI 探针，待 Actions。
