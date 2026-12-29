# Windows 安装版 Codex 桌面输入验收

- 状态：独立 `windows-codex-reference` 已可启动窗口，但 Codex 进程在启动阶段退出；当前分支已加入临时只读诊断作业，待主会话审查后手动触发。
- 主会话负责规划、实现审查与合并决策；DeepSeek V4 Pro 为本轮唯一执行者，分支 `test/desktop-codex-20261229`，基线 `e85162472c1f04158c634f6e70d75574e731faa6`。
- 范围限于 Windows 安装态回环与探针脚本、Windows 打包工作流、README、更新日志、验收台账和本交接记录。不改应用生产逻辑，不扩展 macOS。
- 已按 D1 将修改前文件备份到工作树 `backups/desktop-codex-before-e851624/`。
- 已实现：Windows 打包工作流安装真实 Codex 0.180.0 并运行 `--desktop-codex`。安装版 AgentTerm 启动 Codex PTY 后，探针通过项目文件面板依次引用两份文件；回环模型按独立消息去外层空白与引号后精确核对路径，按完整文本核对首轮助手回复，并确认 Enter 前无请求、第二轮末条用户项是第二份路径且首轮助手回复位于两轮用户项之间。
- 阶段失败与修正：首次安装态 [Build packages 52514388257](https://github.com/SophiaData/AgentTerm/actions/runs/52514388257) 中 Claude 已通过；Codex 在 11:58:57 报 UIA 按钮名为空，未找到 `Codex`，`Close-Desktop` 随后超时，未进入 CLI。此处与旧运行 52441609310 的重复窗口空 UIA 树一致。现已将 Codex 验收移至独立 `windows-codex-reference` 作业，串行依赖 `desktop`，下载该次 `windows-x64-nsis` 并安装到独立临时目录再运行；`windows-data-workbench`、`publish-npm`、`publish-prerelease` 保持串行依赖，原 Claude、移动 HTTPS、发布和 platform 条件不变。
- 第二次安装态 [Build packages 52516566724](https://github.com/SophiaData/AgentTerm/actions/runs/52516566724) 中 desktop、Claude 与 HTTPS 已通过；独立 Codex 作业 12:13:38 显示 `codexProcesses=1`，12:14:26 变为 `codexProcesses=0`、`sessionFile=False`、`responsesFirst/Second=False`，报 `Missing model receipt for codex-first`。Codex 已启动窗口但进程在发送模型请求前退出。
- 临时诊断方案：正常 `packages.yml` 已备份到 `backups/desktop-codex-before-diagnostic-76728dd/`。手动触发本分支时传 `diagnose_codex=true`，其它构建、发布和移动 HTTPS 作业跳过，仅运行只读 `windows-codex-diagnostic`；该作业使用内置 `github.token` 下载固定 run `52516566724` 的 `windows-x64-nsis`，安装到独立临时目录，再安装真实 Codex 0.180.0 与临时 `pywinpty`。先以相同隔离配置在 ConPTY 中按顺序运行精确双信任键、单信任键、无信任键、无 scheduler 参数、app-server 基线五个变体，再用现有 `--desktop-codex` 安装态检查复核。输出只在内存中映射固定错误标签、异常类型、布尔值和数字，不落盘、不输出终端原文、截图、环境、请求或凭据。临时作业不新增产品逻辑、不绕过权限、不发布；最终 PR 前恢复完整正常流程并移除诊断入口。
- 隔离 `CODEX_HOME`、`HOME`、`USERPROFILE` 和 WebView 数据目录；在临时项目的 `CODEX_HOME/config.toml` 中预置项目信任、自定义 Responses provider 与关闭自动更新检查，不使用真实账号，不记录凭据。探针只保留固定状态标记与失败点数，不输出原始请求或真实会话内容。
- 改动文件：`scripts/check-native-codex.py`、`scripts/check-native-file-reference.ps1`、`scripts/diagnose-desktop-codex.py`（临时诊断）、`.github/workflows/packages.yml`、`README.md`、`CHANGELOG.md`、`docs/tasks.md`、`docs/testing.md`、`docs/task-log/2026-12.md` 和本交接记录。
- 检查状态：本机只做源码阅读、Git 差异检查和静态自检，未运行 Python/PowerShell 语法解析、项目格式、测试、构建或打包。失败诊断只输出固定标签、`codex.exe` 进程数、临时会话文件是否存在和各回环阶段是否收到请求，不输出原始日志、屏幕数据或请求正文。修正后尚未创建 PR、尚未触发 GitHub Actions。
- 下一步：主会话审查诊断差异后批准手动触发本次只读诊断；根据固定标签再决定修复或恢复并重跑完整验收。真实登录账号交互与 macOS 仍另行验收或保持暂停。
