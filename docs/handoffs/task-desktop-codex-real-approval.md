# 真实登录 Codex 审批、Abort 与继续输入实机验收交接

- 主会话负责规划、审查与合并决策；DeepSeek Flash 为本轮文档与实机验收记录执行者，分支 `task-desktop-codex-real-approval-20261229`，基线 `1374e426dc9e1022a0b233a4382cf7fe376e2310`。
- 文档范围：`docs/tasks.md`、`docs/testing.md`、`docs/task-log/2026-12.md` 和本交接记录。本次不修改产品代码、`.github/workflows` 或脚本，不运行本地测试、构建、打包、语法检查或格式化；文档质量门只由 GitHub Actions 执行，不触发 Windows Build packages。
- GitHub 回环基线：任务 41 的 PR #222 已合入 main，主线 [Project quality 52564820619](https://github.com/SophiaData/AgentTerm/actions/runs/52564820619) 的 `changes`、`frontend`、`rust-windows` 成功，macOS 按安排暂停；[Windows Build packages 52562447057](https://github.com/SophiaData/AgentTerm/actions/runs/52562447057) 的 `desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench` 成功。这些是隔离配置与本地回环证据，不计为真实登录账号通过。
- 当前状态：`PENDING_USER_WINDOWS_ACCEPTANCE`（待用户 Windows 实机验收）。任务 42 尚未通过，禁止把待填项写成已验证结果。

## 用户 Windows 实机证据（待填）

- 候选提交 SHA：待填，填写用户实际安装包对应的完整提交 SHA。
- 构建运行号：待填，填写产出该安装包的 Windows Build packages 运行号。
- artifact 名称：待填，填写实际下载的 Windows 安装包 artifact。
- artifact SHA-256：待填，填写实际下载 artifact 的 SHA-256。
- 可执行文件 SHA-256：待填，填写安装后用于实机操作的可执行文件摘要（如记录）。
- 手动登录：待填，记录用户是否在实机应用内完成 Codex 登录，以及已脱敏的登录结果；不保存账号、令牌、Cookie 或原始模型日志。
- `y` 批准：待填，记录真实账号工具审批按 `y` 后的结果与预期文件副作用。
- Esc Abort：待填，记录第二次审批按 Esc 后的 Abort/Cancel 结果与取消命令未执行证据。
- 同会话继续：待填，记录 Abort 后同一会话继续输入的上下文与取消命令未产生副作用结果。
- 脱敏证据：待填，填写截图、日志或结果文件的名称/位置与脱敏说明；不得包含凭据、账号、原始屏幕或个人隐私。
- 用户明确通过：待填，填写用户对上述实机结果的明确通过结论及其确认时间。

## 完成判定

- 只有在候选提交、运行号、artifact、SHA-256 均绑定到实际安装包，且手动登录、`y` 批准、Esc Abort、同会话继续、脱敏证据和用户明确通过全部据实补齐后，才可将任务 42 标记为完成。
- 在用户实机验收完成前，不宣称真实账号审批、Abort 或继续输入已通过，不编造截图、模型结果或安装包摘要。
