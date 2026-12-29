# Windows 安装态最小窗口验收

- 负责人为 Codex 主会话，基线 `64413c9`，分支 `codex/task-windows-min-window-20261229`。改动范围为 Windows 安装态 UIAutomation 探针、打包 workflow 和相关台账。
- 新增 `--desktop-min-window` 探针。它在隔离 Windows runner 中启动已安装程序，将窗口调整到 720×520，读取实际矩形并确认 Claude Code 入口仍可访问后退出。
- 未在本机运行测试、构建或打包。完整验证交给该分支的 GitHub Actions `Build packages` Windows job，macOS 仍按当前安排跳过。
- 真实登录账号输入、审批、真实业务数据、实际移动设备、长时资源预算、签名、公证和 macOS 真机不在本切片的证据范围内。
- 唯一下一步是等待 GitHub Actions。通过后合入并回读 `main`，失败则按云端日志修正同一 PR。
