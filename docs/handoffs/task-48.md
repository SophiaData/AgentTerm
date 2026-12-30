# 外部 Codex 操作后可恢复的只读核对（任务 48）

- 状态：PR #229 已合入 `main`（`4313cf0842da637d09651b4d4fe64954ae928559`）；最终源码提交 `8956985125572a029bbb8245ed552d8f41c1cc2c` 的 Project quality `52637256400` 与主线 Project quality `52638496144` 全部启用项通过，独立复审为 `APPROVE`。在途锁、共享持久化预算与可核实状态门禁修复位于当前独立分支，等待 PR #232 的 GitHub Actions 验证；macOS 保持暂停。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、只读审查与 CI 跟踪。
- 分支与基线：当前在途容量修复分支 `fix/codex-verification-capacity-20261230`，基线 `main` `4313cf0842da637d09651b4d4fe64954ae928559`；原始恢复分支已由 PR #229 合入。
- 修改范围：新增 `src/codexVerifications.ts`，更新 `src/CodexSessions.tsx`、`src/WorkspaceStartView.test.tsx`、`README.md`、`CHANGELOG.md`、`docs/tasks.md`、`docs/testing.md`、`docs/task-log/2026-12.md`、`docs/handoffs/task-47.md` 与本交接。不修改 Rust 后端。
- 修改前备份：工作树 `backups/task-48-before-d76050d/`，`backups/` 不提交。
- 共享资源：无；不操作其他 worktree、全局配置、账号、真实会话或生产环境。
- 验证方式：本机只做源码审查、编辑和文档核对，不运行测试、构建、lint、格式、检查、安装或打包；完整验证交由本 PR 的 GitHub Actions，macOS 保持暂停。

## 验收边界

1. 待核对目标按已登记项目分别保存，存储键使用 `agentterm-codex-verification-targets` 前缀；每条仅持久化 `action`、`threadId`、`turnId`。载入时校验版本、结构、UUID、长度与重复项，每项目最多持久化 20 条。
2. 本地存储损坏、无效或不可读时不覆盖原值，只在当前会话内存保留可用列表；存储写失败后切为内存模式并显示固定说明，不把异常原文回显到界面。
3. 页面重载、重新进入项目或切换后恢复已持久化目标，只显示待核对列表，不自动调用 `codex_verify_turn` 或其他 CLI；只有用户点击「只读核对」才按原项目、会话和轮次查询有限状态。查询不重发指令、不读原文或日志，不启动新会话或任务。
4. 多个目标可分别核对；同一会话与轮次的不同动作共享只读结果。恢复后页面内旧核对结果不保留，必须由用户再次核对。
5. 候选提交按唯一请求身份管理；提交前先持久化在途锁，切项目、重挂载或重新载入后同一目标仍显示「发送结果待核实」并阻止重复提交。只有后端明确返回 `running`、`completed`、`failed` 或 `interrupted` 且会话、轮次均匹配时，人工只读核对才解锁；`unverified`、未知或缺失状态显示待核实并继续保留锁，用户明确移除后才解除。明确取消只回滚本次候选并保留原有目标；移除记录不向 CLI 发指令，当前窗口内在途记录仍保留提交锁，迟到回执不会重建已移除目标。
6. 当前窗口最多核对 40 条，记录与在途锁共享 20 条持久化预算并优先保留在途锁。已有 20 条在途锁时，第 21 条在调用 CLI 前明确显示容量阻断。旧格式恢复时只把 20 条视为逻辑持久化项，未被保留的当前窗口记录明确标为未持久化；第 41 条确认前不提前裁掉旧记录，取消保留原有 40 条，提交成功后整理为前 20 条持久化项与最近 20 条窗口项。

## 当前状态

- 存储与并发：`src/codexVerifications.ts` 提供模块级共享状态、项目订阅、受校验持久化和按请求身份管理的待提交候选；不依赖 React。
- 界面：`src/CodexSessions.tsx` 显示动作、原项目、会话、轮次、待核实或当前页面核对结果，并提供只读核对与移除记录；保留原有追加指令和中断当前轮次行为。
- 回归：`src/WorkspaceStartView.test.tsx` 补齐上述恢复、去重、溢出、裁剪、取消、移除、迟到回执与异常存储路径，旧测试改用合规 UUID 并隔离每个用例的项目路径。
- 文档与验证：已同步 README、CHANGELOG、任务台账、测试记录和任务 47 合入证据。本机未运行测试、构建、lint、格式、检查或打包，完整验证等待 PR 的 GitHub Actions；macOS 保持暂停。
- 提交与 PR：本轮改动提交至当前分支并推送，PR 信息以 GitHub 页面为准。
- 下一步：当前容量修复分支 `fix/codex-verification-capacity-20261230` 已创建 PR #232，并合入任务 49 文档后的最新 `main`；仅跟踪 GitHub Actions，失败时按 CI 输出做最小修复，不运行本地检查，不合并、不发布、不部署。
- 全局外部事项：npm Trusted Publisher 与 macOS 暂停保持原状态。
