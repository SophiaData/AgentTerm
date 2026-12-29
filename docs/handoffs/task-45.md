# Windows 安装版 Claude 待批期间跨会话输入隔离（任务 45）

- 状态：已完成并通过 [PR #226](https://github.com/SophiaData/AgentTerm/pull/226) 合入 `main`（`2d9ebfa3346efeed19883324c4e787cf2bfc5969`）。
- 负责人：DeepSeek Flash 为本轮唯一执行者；主会话负责规划、只读审查与合并，不授权自动合并或发布。
- 分支与基线：`test/desktop-pending-isolation-20261230`，基线 `main` `9ecc0a6ae52ae01c708fb133053578b11ba3ca6b`（PR #225 已合入，PR 质量门 `52581602144` 与主线 [Project quality `52582859566`](https://github.com/SophiaData/AgentTerm/actions/runs/52582859566) 均通过）。
- 已确认修改范围：`scripts/check-native-file-reference.ps1`、`scripts/check-native-codex.py`、`README.md`、`CHANGELOG.md`、`docs/tasks.md`、`docs/testing.md`、`docs/handoffs/task-45.md`、`docs/task-log/2026-12.md`。修改前文件已备份到本工作树 `backups/task-45-desktop-pending-before-9ecc0a6/`、`backups/task-45-focus-ci-fix-before-cd5e9e4/`、`backups/task-45-marker-retry-before-516232e/`、`backups/task-45-aux-requests-before-f500d6c/`、`backups/task-45-aux-first-before-1d2fbf0/`、`backups/task-45-codex-cleanup-before-82bb053/`、`backups/task-45-codex-cleanup-review-before-509967d/` 与 `backups/task-45-cleanup-exception-before-0d1b61b/`，`backups/` 不提交。
- 共享资源：无。只在任务专用 worktree 操作，不改其它 worktree、全局配置、通用工作流或生产环境。
- 验证方式：本机以源码阅读、编辑和文档核对为主，不运行测试、构建、lint、格式、安装或打包；本任务早前一次无输出 `git diff --check` 的偏差已记录在月志。完整验证由 GitHub Actions 完成：PR 质量门 `52603136250`、Windows Build packages `52604370817` 与主线 Project quality `52606947929` 均通过，macOS 保持暂停。

## 验收边界

1. 沿用现有 Windows 安装态 Claude 真实 UI 探针：批准第一次 Write，在第一会话第二次 Write 待批后先不按 Esc。
2. 在该待批窗口内，通过真实 UI 新建并启动第二会话，提交独立的 `session-b-pending` 文件引用；只有第二会话收到该 Enter，并携带自身上下文收到回执。
3. 第二会话回执前后，第一会话的第二次 Write 仍未被批准或拒绝，未写入目标文件，未提前出现继续输入或错误回执。
4. 明确切回第一会话，核对选中会话与 CLI 输入焦点后按 Esc，拒绝原 `tool_call_id`；随后继续输入并验证同一会话同时保留第一次 Write 成功回执和第二次拒绝回执。
5. 保留既有第二会话 `session-b` 收到后 A→B→A 的切换路径，以及关闭第二会话后第一会话继续输入和桌面重启续接证据，不弱化原有断言。
6. `DesktopReferenceFixture` 按固定安全标记核对严格时序、会话上下文和工具回执隔离，不以单看文件存在或固定延时替代证据，不记录凭据、原始模型请求或会话正文。

## 当前状态

- 已扩展 Windows 安装态真实 Claude UI 探针：在第一会话第二次 Write 待批后真实新建并输入第二会话 `session-b-pending`，核对唯一选中标签与 CLI 输入焦点后发送 Enter；随后切回第一会话再次核对选中与焦点后按 Esc，继续输入时核对原工具 ID 的拒绝回执。
- 修复 Windows 安装版焦点失败：点击当前已选标签会让焦点停在标签按钮，而文件引用会由前端 `pasteText` 聚焦 xterm；因此文件引用前仅等待目标标签唯一选中，引用完成并确认唯一可见 `Terminal input` 编辑框的 CLI 焦点与前台窗口后再发送 Enter。直接按 Esc 前优先复用已有真实 CLI 焦点，否则用 UIA 点击已选中会话的唯一可见终端，核对焦点归属该终端后再发送 Esc；每个 SendWait 前均保留唯一选中、CLI 焦点与前台窗口核对。
- 按顺序表和共用校验精简 `DesktopReferenceFixture` 的标记分支，保留每个安全标记的严格前驱、跨会话上下文、工具回执和关闭重启断言。
- 修复辅助请求分流：无 `Write` 请求在 `do_POST` 最前按整组已出现标记的 A/B 归属、引用、提交文件和工具回执做独立安全校验，返回固定无副作用文本，不调用单 marker 解析、不写阶段文件或触发 Write；允许同一会话多个历史标记被合并或重复，拒绝 A/B 混用、B 携带 A 引用或工具回执、未提交标记、越序/错配回执和拒绝文件。带 `Write` 主流程仍按当前 marker、独立用户消息计数、阶段前置、顺序、回执和所属会话严格校验；同会话同上下文同轮主请求只回放成功文本且不重复发工具或推进。
- 修复 Windows 安装版 Codex 验收收尾：Windows Build packages `52599349811` 的 `windows-codex-reference` job `162766413721` 在真实 Codex 三次文件引用、显式会话续接均成功后，因 `Windows Codex desktop temp directory was not removed` 退出。`agenttermd --stop` 是异步 RPC，已断开的连接处理线程仍可通过 `storage::save_state()` 调用 `runtime_dir()` 重建 `<root>/daemon`；上一提交 `509967d` 仅以单次 `root.exists()` 结果为循环退出条件，可能漏掉目录暂时消失后的晚到重建，已被只读 review 阻断。当前补强先等待隔离 `agenttermd.lock` 释放作为 daemon 退出证据，再保留 `WinError 32/33` 重试，并要求目录连续 1 秒不存在，期间重建则重新清理，超时明确失败。该补强尚未经过 GitHub Actions 验证。
- `DesktopReferenceFixture` 已增加会话标记归属、提交次数、工具回执和阶段顺序断言：第二会话必须保持自己的 `session-b-pending` 与 `session-b` 上下文；第一会话继续输入必须同时保留第一次 Write 成功回执和第二次 Write 原 `tool_call_id` 的拒绝回执；第二会话标签关闭确认后才允许 `session-a-after-close`，重启后续接仍核对完整第一会话上下文。
- 已同步 README、CHANGELOG、`docs/tasks.md`、`docs/testing.md`、月志和本交接中的 #225 合入事实及本项待验状态。完整验证交由 PR 的正常 GitHub Actions，macOS 保持暂停。
- 前置主线 [Project quality 52582859566](https://github.com/SophiaData/AgentTerm/actions/runs/52582859566) 已在 `9ecc0a6` 上通过，满足提交与开 PR 条件。
- 远端/PR：任务分支已推送至 `origin/test/desktop-pending-isolation-20261230`，初始实现提交 `a0622ba8f6087dc12e083b519da22aa749762a0c`，[PR #226](https://github.com/SophiaData/AgentTerm/pull/226) 已创建。`cd5e9e4` 的常规 Project quality `52584301749` 全部启用项成功；`1d2fbf0` 的常规 Project quality `52595294683` 与 `82bb053` 的 `52598087715` 通过。Windows Build packages `52596616594` 的 `desktop (windows-latest)` job `162751530351` 证明 A/B 主交互成功到 `session-a-switch`，失败因无 Write 辅助请求合并同一会话多个历史 marker 被当成 `marker=invalid`；`52599349811` 的 `windows-codex-reference` job `162766413721` 已确认真实 Codex 三次文件引用与显式会话续接成功，唯一失败是临时目录收尾。
- 最终结果：[PR #226](https://github.com/SophiaData/AgentTerm/pull/226) 已合入 `main`（`2d9ebfa3346efeed19883324c4e787cf2bfc5969`）；[Windows Build packages `52604370817`](https://github.com/SophiaData/AgentTerm/actions/runs/52604370817) 的 `desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench` 成功，主线 [Project quality `52606947929`](https://github.com/SophiaData/AgentTerm/actions/runs/52606947929) 的 `changes`、`frontend`、`rust-windows` 成功，macOS 保持暂停。未发布。
