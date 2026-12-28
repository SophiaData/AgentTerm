# Windows 安装态双会话隔离

- 负责人为 Codex 主会话，分支 `codex/task-windows-session-isolation-20261228`，基线 `d6254de`。改动限定在既有安装态验收脚本及记录。
- 同一个 Windows 原生窗口创建两个真实 Claude CLI 会话。回环模型核对第二个会话没有第一个会话的文件引用历史，切回第一个会话后历史仍在。第二个会话结束并移除标签后，第一个会话仍接收输入。
- 主 Agent 检查实际差异，完整回归和测试包由 GitHub Actions 验证。真实登录账号、外部会话续接和 macOS 分别验收。
