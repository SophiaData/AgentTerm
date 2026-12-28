# Windows 退出后的 Claude 会话续接

- 负责人为 Codex 主会话，基线 `c7a4201`，分支 `codex/task-windows-installed-resume-20261228`。改动范围为现有安装态探针与台账。
- 同一 Windows runner 带一个活动会话正常退出已安装程序并重启，等待自动恢复该会话。真实 Claude CLI 的下一轮模型请求须包含原文件引用、前一轮输入，且保持另一个会话的上下文隔离。
- [首次安装态运行](https://github.com/SophiaData/AgentTerm/actions/runs/52388738510) 在重启后等待历史入口超时。启动时已有适用恢复快照，前端自动调用续接，当前探针对应自动续接入口。
- 完整验证交给 GitHub Actions。隔离模型端点用于确认协议和历史，真实登录服务与 macOS 待单独验收。
