# Windows 安装态 Claude 审批

- 负责人为 Codex 主会话，分支 `codex/task-windows-native-approval-20261228`，基线 `b428af9`。范围为已安装 Windows 工作区的测试脚本与验收记录。
- 无业务数据的 Claude 回环模型先核对文件引用，再请求写入临时项目。Windows runner 验证文件在终端确认前不存在，确认后检查文件内容与 CLI 的工具回执。
- 主 Agent 审核实际差异。GitHub Actions 运行常规回归和 Windows 安装态检查。已登录 CLI、Codex 原生审批和 macOS 仍待验。
