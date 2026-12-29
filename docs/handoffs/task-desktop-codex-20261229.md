# Windows 安装版 Codex 桌面输入验收

- 状态：根因已定位为验收探针隔离 `USERPROFILE` 后未创建 `%USERPROFILE%\AppData\Local\Temp`；最小修复已补建该目录，待正式 Windows Build packages 复验。
- 主会话负责规划、实现审查与合并决策；DeepSeek V4 Pro 为本轮唯一执行者，分支 `test/desktop-codex-20261229`，基线 `e85162472c1f04158c634f6e70d75574e731faa6`。
- 范围限于 Windows 安装态回环与探针脚本、Windows 打包工作流、README、更新日志、验收台账和本交接记录。不改应用生产逻辑，不扩展 macOS。
- 已按 D1 将修改前文件备份到工作树 `backups/desktop-codex-before-e851624/`。
- 已实现：Windows 打包工作流安装真实 Codex 0.180.0 并运行 `--desktop-codex`。安装版 AgentTerm 启动 Codex PTY 后，探针通过项目文件面板依次引用两份文件；回环模型按独立消息去外层空白与引号后精确核对路径，按完整文本核对首轮助手回复，并确认 Enter 前无请求、第二轮末条用户项是第二份路径且首轮助手回复位于两轮用户项之间。
- 阶段失败与修正：首次安装态 [Build packages 52514388257](https://github.com/SophiaData/AgentTerm/actions/runs/52514388257) 中 Claude 已通过；Codex 在 11:58:57 报 UIA 按钮名为空，未找到 `Codex`，`Close-Desktop` 随后超时，未进入 CLI。此处与旧运行 52441609310 的重复窗口空 UIA 树一致。现已将 Codex 验收移至独立 `windows-codex-reference` 作业，串行依赖 `desktop`，下载该次 `windows-x64-nsis` 并安装到独立临时目录再运行；`windows-data-workbench`、`publish-npm`、`publish-prerelease` 保持串行依赖，原 Claude、移动 HTTPS、发布和 platform 条件不变。
- 隔离 `CODEX_HOME`、`HOME`、`USERPROFILE` 和 WebView 数据目录；在临时项目的 `CODEX_HOME/config.toml` 中预置项目信任、自定义 Responses provider 与关闭自动更新检查，不使用真实账号，不记录凭据。探针只保留固定状态标记与失败点数，不输出原始请求或真实会话内容。
- 根因与证据：直接 ConPTY 对照 52522277543 证明同一 Codex 0.180.0、参数、cwd、隔离 `CODEX_HOME` 与 PATH 可启动并收到模型请求；环境来源对照 52527157056 的四组均通过。修正命令行并回应 `ESC[6n` 后，诊断运行 [52529644437](https://github.com/SophiaData/AgentTerm/actions/runs/52529644437) 在提交 `7cc8558` 上仅于隔离 `home` 下补建 `AppData/Local/Temp`，安装版即显示 `codexProcesses=1`、两轮 `before-enter`/`after-enter` 后均存活、`first-reference-received`、`second-reference-received`，最终输出 `Windows installed desktop sent two Codex file references through the real CLI` 且退出码 0。根因是 `portable-pty` 的 Windows 环境块会用注册表中的 `TEMP/TMP` 覆盖父进程值，而隔离 `USERPROFILE` 下的标准 Temp 目录未预先存在。
- 清理与修复范围：临时 raw/registry 诊断脚本、手动诊断 workflow 分支和临时文档均已移出，正式工作流恢复为既有 Windows 验收链。改动文件为 `scripts/check-native-codex.py`、`README.md`、`CHANGELOG.md`、`docs/tasks.md`、`docs/testing.md`、`docs/task-log/2026-12.md` 和本交接记录；未修改应用生产逻辑。清理前备份位于工作树 `backups/desktop-codex-before-cleanup-76728dd/`。
- 检查状态：本机只做源码阅读、Git 差异检查和静态自检，未运行 Python/PowerShell 语法解析、项目格式、测试、构建或打包。安装态证据来自 GitHub Actions 运行 52529644437；正式分支已重新触发 Windows Build packages 验收，尚未创建 PR。
- 下一步：等待本次正式 Windows Build packages 的 `windows-codex-reference` 及相邻 Windows 检查结果，再由主会话审查放行 PR；真实登录账号交互与 macOS 仍另行验收或保持暂停。
