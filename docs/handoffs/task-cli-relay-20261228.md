# 受管 Codex/Claude 角色绑定与接力

- 负责人为 Codex 主会话。分支为 `codex/task-cli-relay-20261228`，合并基线为 `main`（65b3e35），对应 [PR #182](https://github.com/SophiaData/AgentTerm/pull/182)。
- 范围为 SQLite 角色持久化、受管 CLI 参数和输出协议、基于 Git 快照的脚本与复核证据、看板接线与回归。使用当前专用工作树，完整检查在 GitHub Actions 执行。
- 主 Agent 自检从 Windows 失败日志定位到多行补丁与脱敏文本直接比较，已修复并沿用原回归。Windows CI 增加固定版本的 Claude 和 Codex，以及隔离回环模型的接力测试。该测试核对文件工具、退出码和 SHA、复核和人工放行。
- macOS 质量作业按用户指示暂缓。仓库变量 `PAUSE_MACOS_QUALITY=true` 时跳过作业，恢复后需取得实际成功结果。正式发布继续检查 macOS 成功证据。
- [Actions 52312804059](https://github.com/SophiaData/AgentTerm/actions/runs/52312804059) 的前端、Windows Rust 及双 CLI 回环接力通过。#182 已合入 main（938117b）。真实模型会话与 macOS 待验。
