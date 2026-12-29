# Windows 安装版 Codex 重启续接验收

- 主会话负责规划、审查与合并决策；DeepSeek Flash 为本轮唯一执行者，分支 `test/desktop-codex-resume-20261229`，基线 `0ee154b9f7bb3e50dbf1c5b0d9c1d695d2ba53b3`。
- 已按 D1 将修改前文件备份到工作树 `backups/task-40-codex-resume-before-0ee154b/`。
- 改动范围：`scripts/check-native-codex.py`、`scripts/check-native-file-reference.ps1`、`README.md`、`CHANGELOG.md`、`docs/testing.md`、`docs/tasks.md`、`docs/task-log/2026-12.md` 和本交接记录。未修改生产 PTY 逻辑，不扩展 macOS，不修改既有工作流入口。
- 实现：首次安装态启动真实 Codex 0.180.0 并完成两轮文件引用；退出桌面后读取 `agentterm-update-recovery.json` 和 `CODEX_HOME/sessions` 的 `session_meta`，核对恢复会话包含明确且匹配的 `cliSessionId`。重启桌面后等待自动恢复，核对桌面子进程的 `codex.exe` 命令行包含 `resume <该 ID>` 且不含 `--last`，再发送第三份文件引用。
- 回环核对：第三轮 `/v1/responses` 请求必须按顺序携带首轮用户项、首轮助手回复、第二轮用户项、第二轮助手回复和第三轮用户项，且末条用户项精确为 `codex-third.md`。失败只保留安全标记和布尔诊断，不输出原始请求或会话内容。
- 检查状态：本机只做源码阅读、Git 差异检查和静态自检，未运行 Python/PowerShell 语法解析、格式、测试、构建或打包。验证交由 GitHub Actions，结果以 PR 与 Windows Build packages 记录为准。
- 正式验证：[Build packages 52544228834](https://github.com/SophiaData/AgentTerm/actions/runs/52544228834) 在 `69ba66c5c17728b9006a6f7848aea5511ab6bf09` 上通过，`desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench` 均为 success；日志包含 `phase=explicit-session-resumed`、`phase=third-reference-received` 和 `Windows installed desktop resumed an explicit Codex session and sent a third file reference through the real CLI`。
- 收口：[PR #221](https://github.com/SophiaData/AgentTerm/pull/221) 已合入 main（`9caef8986540bbbaaff6d3a3a2198bffa3b7c86f`），任务 40 状态已同步到 `docs/tasks.md`。
