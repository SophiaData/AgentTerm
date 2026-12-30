# Windows 安装态 Claude Code 与 Codex 自动团队验收（任务 62）

- 状态：[PR #246](https://github.com/SophiaData/AgentTerm/pull/246) 已合入 `main`（`4e05ab7cbfcf5cff54850605b5bcef8e357c2131`）；最终 head `002afa0a214058feefccd4a3d4e834b91030ce3c` 的 Project quality `52795011976` 与仅 Windows 完整 Build packages `52795071996` 均通过。
- 负责人：DeepSeek Flash 为执行者；主代理负责审核、PR 安排和合并决策。
- 分支与基线：`feat/task62-windows-team-e2e-20261230`，基线 `main` `42055d8d944b79c25e2650c28896700bb9d2cbd0`（包含任务 59 / PR #243、任务 61 / PR #244、任务 63 / PR #245 与任务 64 / PR #247）。
- 工作树：独立 `E:\AgentTerm-task62-windows-team-e2e-20261230-codex`。
- 修改前备份：`backups/task62-before/`，`backups/` 不提交。
- 最终修改范围：`.github/workflows/packages.yml`、`scripts/check-native-codex.py`、`scripts/check-native-file-reference.ps1`、任务 62 文档，以及验收收敛的 `src-tauri/src/task_commands/commands.rs`、`task_dispatch.rs`、`task_relay/mod.rs`、`task_relay/model.rs`、`task_relay/tests.rs` 与 `task_team.rs`。
- 共享资源：不操作其他 worktree、全局配置、真实账号、凭据、线上模型、业务数据、生产环境或 npm 发布；macOS 保持暂停。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包；完整验收只走 GitHub Actions。

## 交付范围

1. 复用现有 `windows-data-workbench`，在作业临时目录安装并校验官方 `@anthropic-ai/claude-code@2.1.358` 与 `@openai/codex@0.180.0`，通过 `AGENTTERM_TEAM_CLAUDE_BIN`、`AGENTTERM_TEAM_CODEX_BIN` 注入安装态验收。只调整该作业超时，不新增打包作业、不发布 npm、不恢复 macOS。
2. `check-native-codex.py --desktop-data` 依次运行 Claude 与 Codex 两个隔离场景。每个场景建立独立的 `HOME`、配置目录、`PATH`、回环模型服务和项目目录，启动官方 CLI 会话，保留任务 57/58/60 的来源导入、显式预留、只读查询续查、建模和待核实报告流程。
3. 验收通过正常 UIA 按钮关联当前会话并触发自动拆解。回环模型解析真实 `materials` 与 `response_contract`，回报 planner 与单个有序分工；首轮最终审查收到两条待核实事项、`backendGate.canPass=false` 与非空阻塞原因后故意返回 `pass`，验证后端仍强制持久化为可重试 `blocked`。
4. 阻塞态通过正常报告表单提交待核实为空的新报告并回复，断言只重试 `team-reviewer`。核对四次调用顺序、两轮不同的 reviewer 输入摘要、四个不同会话哈希、首轮和重试轮的 `reportIndex` / 历史摘要 / 问答计数、后端阻塞文案、新报告完整替代旧待核实事项，以及最终 `team-evidence-v1` 证据。
5. 重试通过后核对任务仍是 `waitingInput` 占用，人工点击确认完成后账本只释放一次。退出后解析账本和任务文档，校验两份报告、十二份产物、完整团队事件链、人工完成决定的精确任务/代次/项目/文档与账本 revision、当前证据、完整产物前缀 ID/长度/摘要，并重新计算决定 ID；最后打开“查看历史”，核对人工决定、人工确认完成、人工已确认本地验收与证据已核验。
6. 同步 README、CHANGELOG、架构、测试策略、任务台账、12 月任务日志和本交接。验收只使用合成 Teambition 响应、回环模型、隔离本地网关和临时目录，不访问真实账号、凭据、线上模型或业务数据。

## 验证状态

- 本机未运行测试、构建、lint、格式、检查、安装或打包。
- Project quality 在 `e2874860de6a3fa90e691749a500c0db11caaaab` 上的 attempt 2 已通过，其中 `changes`、`frontend`、`rust-windows` 成功，首轮唯一失败为既有 Windows Job 超时用例且重跑通过；同步最新 `main` 后需对最终 head 再跑。
- 首次 Build packages 已进入 `windows-data-workbench`，Claude 场景完成来源、查询、建模、待核实报告和自动团队规划/分工/最终审查回报，首轮 reviewer 被后端正确强制阻塞；随后脚本误等禁用的空回复提交按钮。已改为等待“回复当前步骤”表单，修复提交为 `e287486`。
- 修复后的 Build packages attempt 1、2 均未进入任务 62 作业：先因既有桌面退出清理断言 `Windows desktop process tree survived normal exit` 失败，重跑后在既有参考验收的 `Missing model receipt for session-a-continued` 超时，均与本分支代码无关；待同步最新 `main` 后重新触发完整 Windows 链路。
- `d71bd553dce82dd8e51e2ac6a29bec4eeb6c7682` 的 Project quality 在 attempt 2 全绿；Build packages 前置 Windows 作业均通过，`windows-data-workbench` 中 Claude 场景完整通过。Codex 场景经空树重启后，在“关联当前会话”按钮处等待 30 秒；结合既有 Windows 安装版 Codex 桌面输入验收的已确认根因，团队隔离 `USERPROFILE` 未补建 `AppData/Local/Temp`，`portable-pty` 用注册表 `TEMP/TMP` 覆盖父进程值，导致 Codex PTY 启动后退出、当前会话不为运行态。已在 `prepare_desktop_team_env` 补建标准 Temp 目录，并撤回无效的 UIA 按钮回退，待重新验证。
- Project quality `52750821970` 与前置 Windows 作业全绿；补建标准 Temp 后，Codex 场景可完成来源、会话关联、查询、建模、排障报告并触发自动团队派发。官方 `codex exec` 在非 Git 临时项目中于发出模型请求前因 `--skip-git-repo-check` 退出；按任务范围不改生产代码，已在 Codex 隔离临时项目内执行本地 `git init`，不访问真实仓库、网络或凭据，待重新验证。
- `ff7ba72c222c4025358e703f8330876b05d629cb` 的 Project quality 全绿，Build packages 前置作业均通过；Codex 场景完成本地 `git init`、会话关联、查询、建模、排障报告并触发自动派发，但 180 秒内未出现后端阻塞文案。已增加 Codex fixture 对称响应日志与失败时安全团队事件诊断，待重新验证。
- `522fa169f264b43a8505da8b07bbb9bacd429bf8` 对“自动拆解并派发”使用 UIA `InvokePattern` 后返回成功，但 WebView 未进入 busy、无 actionError，ledger 保持 `reserved`、团队事件数为 0、fixture 调用为空；确认该自动化调用未触发 WebView `onClick`，不是后端派发失败。改为关键按钮一次坐标单击（ScrollIntoView、等待布局稳定、重新取可点击点，点击成功后不补点），保留 20 秒受理/actionError 核验与合成日志，待与最新 `main` 一次同步后验证。
- 最终结果：Project quality `52795011976` 与仅 Windows 的完整 `Build packages`（`platform=windows`、`include_tui=false`、`publish_npm=false`、`publish_prerelease=false`）`52795071996` 均成功；Project quality 的 `changes`、`frontend`、`rust-windows` 通过，Build packages 的 `desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench` 全部通过，TUI、发布与 macOS 作业按当前配置跳过。[PR #246](https://github.com/SophiaData/AgentTerm/pull/246) 已合入 `main`（`4e05ab7cbfcf5cff54850605b5bcef8e357c2131`），macOS 保持暂停。
