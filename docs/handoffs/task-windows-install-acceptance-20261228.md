# Windows NSIS 安装态验收

- 负责人为 Codex 主会话，基线 `8c0071e`，分支 `codex/task-windows-install-acceptance-20261228`。改动范围为 Windows 包检查及对应记录。
- GitHub Windows runner 在临时目录静默安装当前提交生成的唯一 NSIS 包，核对桌面、daemon 和移动审批静态文件。用安装后的程序取得窗口出现时长和资源样本，核对正常退出和已知子进程清理。
- [首次安装检查](https://github.com/SophiaData/AgentTerm/actions/runs/52374416948) 发现安装包缺少 daemon。Windows 打包改为通过 Tauri CLI 的配置参数传入资源映射。
- 现有 Windows UI Automation 使用安装后的程序送出项目文件引用。真实 Claude CLI 连接隔离模型端点，在 Enter 后回执。已登录模型会话、原生审批、完整资源预算与签名仍待验。macOS 暂停。
- 主 Agent 对实际差异自检。打包和桌面检查由 `Build packages` workflow 执行。该任务不发布版本。
