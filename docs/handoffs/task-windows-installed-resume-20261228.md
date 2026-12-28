# Windows 退出后的 Claude 会话续接

- 负责人为 Codex 主会话，基线 `c7a4201`，分支 `codex/task-windows-installed-resume-20261228`。改动范围为现有安装态探针与台账。
- 同一 Windows runner 正常退出已安装程序并重启，由“最近会话”的原始记录打开接续会话。真实 Claude CLI 的下一轮模型请求须包含原文件引用、前一轮输入，且保持另一个会话的上下文隔离。
- 完整验证交给 GitHub Actions。隔离模型端点用于确认协议和历史，真实登录服务与 macOS 待单独验收。
