# Windows 安装态运行中资源采样

- 负责人为 Codex 主会话，基线 `696a37d`，分支 `codex/task-windows-active-resources-20261229`。改动范围为现有 Windows 安装态 CLI 探针和台账。
- 使用真实 Claude CLI 的已知回环请求。模型 fixture 等待两次采样后返回工具请求，取证记录可复核的进程分类、RSS、累计 CPU 时长以及隔离目录中的日志字节数。
- 主 Agent 核对实际差异，由 GitHub Actions 验证。测量用来建立样本基线，长时资源预算及 macOS 仍待验收。
