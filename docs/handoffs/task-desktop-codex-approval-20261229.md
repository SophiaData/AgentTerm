# Windows 安装版 Codex 原生审批验收

- 主会话负责规划、审查与合并决策；DeepSeek Flash 为本轮唯一执行者，分支 `test/desktop-codex-approval-20261229`，基线 `9caef8986540bbbaaff6d3a3a2198bffa3b7c86f`。
- 改动范围：`scripts/check-native-codex.py`、`scripts/check-native-file-reference.ps1`、`.github/workflows/packages.yml`、`README.md`、`CHANGELOG.md`、`docs/testing.md`、`docs/tasks.md`、`docs/task-log/2026-12.md` 和本交接记录。未修改生产 PTY 逻辑，不扩展 macOS。
- 实现：新增 `--desktop-codex-approval`，复用真实 Codex 0.180.0、隔离环境、临时项目和本地 Responses 回环。回环以 `require_escalated` 的 `exec_command` 工具调用触发原生审批，按键 `y` 批准首项并在按键前确认文件未生成；第二项使用独立 call ID，按 Esc 选择 Abort/Cancel 并确认文件未生成；第三轮继续输入核对批准回执、第二个工具的 `aborted by user` 输出、`<turn_aborted>` 标记和会话上下文顺序。
- 检查状态：本机未运行 Python/PowerShell 语法解析、格式、测试、构建或打包。完整验证交由 PR 质量门和 Windows `Build packages` 执行。
