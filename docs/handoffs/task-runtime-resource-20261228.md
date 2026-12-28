# 运行态资源采样

- 负责人为 Codex 主会话，分支 codex/task-runtime-resource-20261228，基线 main（5f3f66d）。
- 范围为既有运行态面板、会话注册、非交互子进程和 daemon Worker 身份。Windows 使用进程快照与系统计数器，macOS 使用 libproc。按启动时间核实 PID，归集活跃后代而不重复计量；CPU 为采样窗口内单逻辑核心百分比，内存为各进程驻留内存之和。
- 只在运行态面板打开期间按三秒间隔采样，无法核实的进程或变化的进程集合显示不完整。无模型费用或真实 Token 用量推算。
- 主 Agent 顺序自检。GitHub Actions 验证真实进程采样和退出、分组去重、PID 复用及前端轮询。macOS 暂停，完整桌面资源预算和实际模型验收待补。
