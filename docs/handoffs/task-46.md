# 外部 Codex 活跃轮次显式中断（任务 46）

- 状态：已由 [PR #227](https://github.com/SophiaData/AgentTerm/pull/227) 合入 `main`（`2992fbb1de09af96204ad912565a5ab6c9206bf2`），主线 [Project quality `52615129988`](https://github.com/SophiaData/AgentTerm/actions/runs/52615129988) 通过。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、只读审查、CI 跟踪与合并。
- 分支与基线：`feat/codex-interrupt-20261230`，基线 `main` `2d9ebfa3346efeed19883324c4e787cf2bfc5969`。
- 已修改范围：`src-tauri/src/codex_sessions.rs`、`src-tauri/src/lib.rs`、`src/CodexSessions.tsx`、`src/WorkspaceStartView.test.tsx`、`scripts/check-native-codex.py`、`README.md`、`CHANGELOG.md`、`docs/tasks.md`、`docs/testing.md`、`docs/handoffs/task-45.md`、`docs/handoffs/task-46.md`、`docs/task-log/2026-12.md`。修改前文件备份到本工作树 `backups/task-46-before-2d9ebfa/`，`backups/` 不提交。
- 共享资源：无；不操作其他 worktree、全局配置、账号或生产环境。
- 验证方式：本机只做源码审查、编辑和文档核对，不运行测试、构建、lint、格式、检查、安装或打包；完整验证交由本 PR 的 GitHub Actions，macOS 保持暂停。

## 验收边界

1. 只有已登记项目内、已加载的非临时活跃 Codex 会话取得精确 `turnId` 后才显示“中断当前轮次”；空闲、等待输入/审批或轮次待核实时不提供该入口。
2. 点击后由 Rust 先连接 app-server 核对已加载会话、非临时线程、已登记项目、active 状态与精确当前轮次，再显示确认框；取消不发送。确认返回后重新核对项目登记，并在发送连接内再次核对同一精确轮次，确保确认前后均校验，避免确认期间轮次变化误中断后继轮次。
3. 仅调用 Codex 原生 `turn/interrupt`，携带协议规定的 `threadId` 与 `turnId`。确认期间会话、轮次或项目变化时不得误中断后继轮次。
4. 服务端错误、断线、超时或发送后的不确定回执统一显示“中断结果待核实”，保留原项目和轮次供只读核对，不自动重试、追加指令或启动新会话。
5. 成功回执只表述中断请求被接受；用户仍需只读核对原轮次是否进入中断状态。项目切换后到达的迟到响应不能更新当前页面。
6. 真实 Codex CLI 回环探针在可保持运行的模型请求上验证错误轮次被拒绝且当前轮次不中断，精确中断后状态为 `interrupted`，重启恢复后仍可只读核对原轮次与中断状态。该证据只代表隔离配置下的真实 CLI 与本地回环，不代表真实在线模型或账号验收。

## 当前状态

- 后端新增 `codex_interrupt_thread` 与 `Client::interrupt`，复用现有已登记项目、非临时线程、已加载列表和精确轮次校验；原生确认框弹出前读取核验一次，确认后发送前再次核验。结果映射测试确认成功回执与不确定失败分开处理。
- 前端为已确认活跃轮次增加“中断当前轮次”，处理取消、请求成功后继续核对、失联待核实和项目切换后的迟到响应；回归断言中断只调用一次且不会自动核对成停止。
- 扩展真实 Codex CLI 探针与本地回环 fixture：模型请求可保持到显式中断，错误 `turnId` 不中断当前轮次；精确中断进入 `interrupted` 并在重启恢复后回读。
- GitHub Actions 探针确认 `client.interrupt` 的不确定回执按产品语义保留“待核实”，只读核对随后确认原轮次进入 `interrupted`，未再次发送中断；重启恢复后仍可回读原会话、steered 输出与中断状态。
- README、CHANGELOG、任务台账、测试记录和任务日志已同步，并补正任务 45 的 PR #226、主线质量门与 Windows 构建验收状态。
- 提交与 PR：执行者已提交 `009b1028fabf0d1147fb7add981094c5b6813b9a` 并创建 [PR #227](https://github.com/SophiaData/AgentTerm/pull/227)。后续 CI 修正了格式、断言时机、确认前校验及原生协议字段 `turnId`；功能验证提交 `5108621512e4cb5f53438465c6c0270c8e1d808a` 的 [Project quality `52611101577`](https://github.com/SophiaData/AgentTerm/actions/runs/52611101577) 全部通过：Windows Rust workspace checks 成功，真实 Codex 0.180.0 CLI 回环通过 steer、精确中断及重启恢复核对，后续 HTTPS pairing、审批和远程流程也成功。文档状态同步后的当前 head `b478b0b112fa504b1be4699324635f2d1b16cd25` 的 [Project quality `52612239422`](https://github.com/SophiaData/AgentTerm/actions/runs/52612239422) 也全部通过；macOS 保持暂停。
- 合入结果：PR #227 已合入 main（`2992fbb1de09af96204ad912565a5ab6c9206bf2`）；主线 [Project quality `52615129988`](https://github.com/SophiaData/AgentTerm/actions/runs/52615129988) 通过，macOS 保持暂停。本轮不需要用户真实登录，回环模型结果不等于真实在线模型或账号验收。不发布、不部署，不运行本地测试、构建、lint、格式或打包。
