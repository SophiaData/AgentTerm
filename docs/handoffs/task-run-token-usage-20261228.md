# 受管 CLI 用量统计

- 负责人为 Codex 主会话，分支 codex/task-run-token-usage-20261228，基线 main（e6e4e4d）。
- 明确绑定的 Codex 通过 JSONL turn.completed、Claude 通过 JSON result 报告计数。保留已有角色权限和 Reviewer 决策验证。CLI 的模型文本不进入用量记录。
- 用量尝试关联 SQLite 中的运行、角色、循环、租约和启动身份。回执按尝试幂等保存，迟到回执不推进工作流。界面展示实际取得的输入、输出和缓存读取计数，缺失回执显式显示。历史或未绑定的 CLI 不估算用量。
- 主 Agent 实施及顺序自检。GitHub Actions 须验证真实 CLI 回环模型回执、前端和账本回归。真实账户实际用量与 macOS 待验。
