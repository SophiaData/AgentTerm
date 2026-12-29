# Windows 安装版长时活跃任务待核实与显式续接（任务 47）

- 状态：启动前 Job 绑定、Windows 后代回归、60 秒连接保持探针与确定性恢复断言已完成；最新 head 的 Project quality 与 Windows Build packages 待主代理串行验证。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、只读审查、CI 跟踪与合并。
- 分支与基线：`feat/long-running-recovery-20261230`，基线 `main` `2992fbb1de09af96204ad912565a5ab6c9206bf2`。
- 已修改范围：`src-tauri/src/session_history.rs`、`src-tauri/src/sessions/mod.rs`、`src-tauri/src/sessions/pty_process.rs`、`src-tauri/src/sessions/native_claude_tests.rs`、`src-tauri/src/updates.rs`、`src/terminal/types.ts`、`src/terminal/sessionHistory.ts`、`src/terminal/sessionHistory.test.ts`、`src/terminal/useLauncher.test.ts`、`src/terminal/useSessionHistory.test.tsx`、`src/WorkspaceStartView.tsx`、`src/WorkspaceStartView.test.tsx`、`src/App.test.tsx`、`scripts/check-native-codex.py`、`scripts/check-native-file-reference.ps1`、`.github/workflows/packages.yml`、`Cargo.toml`、`Cargo.lock`、`vendor/portable-pty`、`README.md`、`CHANGELOG.md`、`docs/tasks.md`、`docs/testing.md`、`docs/architecture.md`、`docs/handoffs/task-46.md`、`docs/handoffs/task-47.md`、`docs/task-log/2026-12.md`。修改前基线备份为工作树 `backups/task-47-before-2992fbb.tar` 与 `backups/task-47-job-fix-before-fef8bd9.tar`，`backups/` 不提交。
- 共享资源：无；不操作其他 worktree、全局配置、账号或生产环境。
- 验证方式：本机只做源码审查、编辑和文档核对，不运行测试、构建、lint、格式、检查、安装或打包；完整验证交由本 PR 的 GitHub Actions，macOS 保持暂停。

## 验收边界

1. Windows 启动 PTY 时先挂起创建 CLI 根进程，在 `AssignProcessToJobObject` 并用 `IsProcessInJob` 与 Job 活动进程计数核对成功后，再恢复线程；Job 仅启用 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`，不开放 breakaway，使 `cmd.exe`/`.cmd` 的后代在 CLI 开始前即纳入 Job。任一 Job 步骤失败时回退普通启动且不写隔离证明。只有完整合法的根进程 PID/启动 token 才写入历史；旧记录不含这些字段时仍可读取。
2. 异常未结束记录显示「结果待核实」。只有存在合法 CLI 会话 ID、无同工具同 CLI 的活跃会话、旧根进程可核实为已退出或 PID 已复用且具备 Windows Job 隔离证明时，后端才返回 `recoveryAllowed=true`；缺少隔离证明、身份未知或旧进程仍存活时继续阻断。
3. 前端仅在异常记录的 `recoveryAllowed === true` 且 CLI 会话 ID 非空时启用「确认接续」；字段缺失或旧响应按拒绝处理，并显示固定安全原因。
4. 强制终止后不得自动续接或自动重发原请求；只有用户显式确认且后端门禁通过后才可用明确 `resume <id>` 续接，禁止退回 `--last`。
5. 启动失败保持原「结果待核实」记录，不创建成功标签；只有显式续接成功启动新 PTY 后才把原异常记录写为「已确认续接」。历史读取失败保留待核实记录，较早的迟到响应不能覆盖较新的历史结果。
6. Windows 回归等待真实 `.cmd` 根进程派生的 PowerShell 后代 PID，核对后代位于 Job 内后显式只终止根 `cmd.exe`，确认根消失时后代仍存活且留在 Job 内，最后关闭 Job 句柄核对后代退出；并覆盖旧根进程已消失但 `process_tree_isolated=false` 时恢复门禁继续拒绝。Windows 安装版真实 Codex 0.180.0 回环探针覆盖：长时请求保持模型连接活跃至少 60 秒，保持循环内和 60 秒结束点都明确断言 `recovery-disconnected` 与 `recovery-long-timeout` 不存在；随后等待旧 Codex 退出且模型连接断开、重启后显示结果待核实和确认接续、确认前核对没有自动启动或自动重发、点击确认后出现明确 `resume <id>`、新引用等待 `recovery-after` 且必须发生在 `codex-recovery-after-submit` 之后，并验证原上下文只出现一次。任何第二次仅含 before 的请求即使在确认后也标记 `recovery-auto-retry`。该证据使用隔离配置与本地回环，不需要真实登录、真实账号或凭据，不代表真实在线模型或账号验收。

## 当前状态

- 后端：`SessionRecord` 增加可选根进程身份与隔离证明；`session_history` 返回带后端门禁的记录视图；`reserve_start` 和启动入口统一校验恢复条件；显式续接成功后才结束原异常记录。
- 前端：异常记录操作改为「确认接续」，使用 fail-closed 的 `recoveryAllowed === true` 门禁；补启动失败不创建标签、历史读取失败保留记录与迟到响应丢弃回归。
- 进程树隔离：`portable-pty` 的 Windows 启动路径增加挂起创建、Job 绑定核验和恢复；`src-tauri/src/sessions/pty_process.rs` 仅在隔离启动成功时持有 Job 并写入证明，失败回退非隔离启动且 `process_tree_isolated=false`，恢复门禁 fail-closed。`PtySession` 移除、会话表销毁或桌面进程退出时，最后一个 Job 句柄关闭即由内核终止同 Job 后代，不只依赖根 PID 检查。`portable-pty` 只带仓库内必要源码与许可证，不携带构建缓存、凭据或额外依赖；根工作区显式排除该 vendor 目录，避免被 `cargo clippy/test --workspace` 当成独立成员扫描。
- 探针与 CI：新增 `--desktop-codex-recovery`，接入 Windows `Build packages` 的 `windows-codex-reference` 作业；作业超时调整为 20 分钟、检查步骤调整为 16 分钟；fixture 可等待 120 秒，探针在 60 秒循环和结束点都核对 `recovery-disconnected`、`recovery-long-timeout` 不存在，确认模型连接持续活跃，不只检查 CLI 进程存活。重启后在确认前只读核对 `Get-CodexChildCount` 为 0，杜绝自动启动，且不以 PID 操作干扰按需 app-server。
- 文档：同步 README、CHANGELOG、任务台账、测试记录、架构边界、任务 46 已合入信息与本交接记录。任务 46 已由 PR #227 合入 main（`2992fbb`），主线 Project quality `52615129988` 通过。`frontend` 测试补回原有历史说明并保留独立的待核实说明，避免状态行与说明段重名导致查询冲突。
- 提交与 PR：已提交并推送，创建 [PR #228](https://github.com/SophiaData/AgentTerm/pull/228)；初始提交 `7a2613a4554b2a47d4593bbc194f55d28616f522`。启动前 Job 绑定、Windows 后代回归与 60 秒探针提交为 `4fa33975158db4a42d0cd1f4f90b29492ea64ce5`。后续 `bfa0e62` 的 [Project quality `52620947964`](https://github.com/SophiaData/AgentTerm/actions/runs/52620947964) 中前端与格式通过，Windows 测试仅失败两处：恢复门禁断言文案写错，以及 `.cmd` 测试等待根进程立即退出；当前提交已修正文案，改为显式终止根并验证后代留 Job，同时修正恢复探针的 after 回执、提交标记和确认前无自动启动断言。
- 完成状态：以 PR #228 最新 head 的 Project quality 与 Windows Build packages 为准；当前 head 的完整验证仍在 GitHub Actions 进行，macOS 保持暂停。
- 下一步：等待 GitHub Actions 完整验证；失败时只按 CI 输出最小修复，不运行本地测试、构建、lint、格式或打包，不合并、不发布、不部署。
