# Windows 安装态运行中资源采样

- 负责人为 Codex 主会话，基线 `696a37d`，分支 `codex/task-windows-active-resources-20261229`。改动范围为现有 Windows 安装态 CLI 探针和台账。PR [#208](https://github.com/SophiaData/AgentTerm/pull/208) 已合入 `main`，合并提交为 `20e7e5e`。
- 使用真实 Claude CLI 的已知回环请求。模型 fixture 等待两次采样后返回工具请求，取证记录可复核的进程分类、RSS、累计 CPU 时长以及隔离目录中的日志字节数。
- 主 Agent 核对实际差异，由 [Project quality run 52425947061](https://github.com/SophiaData/AgentTerm/actions/runs/52425947061) 和 [Build packages run 52425946146](https://github.com/SophiaData/AgentTerm/actions/runs/52425946146) 验证。Windows 桌面、NSIS、npm 包、移动 HTTPS 和 data workbench 安装态均通过，macOS job 按当前安排跳过。
- 测量结果用于建立样本基线，不能替代真实登录账号、真实业务数据、实际移动设备或长时资源预算验收。签名、公证和 macOS 真机验收仍待完成。
