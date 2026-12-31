# daemon 会话定时任务能力生命周期（任务 76）

- 状态：独立 [PR #259](https://github.com/SophiaData/AgentTerm/pull/259) 已创建；实现提交 `809398020135a45063aefa553554d7edfb730833`，文档回填后的精确 head GitHub Actions 结果待回填。本任务不自行合并。
- 负责人：执行代理负责隔离工作树开发、提交、推送与创建 PR；主会话负责规划、审查和合并决策。
- 分支与基线：`feat/task76-daemon-schedule-mcp-20261231`，基于 `origin/main` `7a4c07832766608b64270ba751b034ca475e5752`（任务 75 已合入）。
- 修改前备份：`backups/task76-daemon-schedule-mcp-20261231/`，不提交。
- 验证方式：本机未运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。

## 已实现行为

1. `start_session` 的 daemon 路径对 `claude`、`codex`、`agy` 在调用 daemon 前签发既有 `ScheduleMcp` 会话能力，并复用 `SessionBridge::command_args`。Claude/Codex 的 endpoint 参数继续只引用 `${AGENTTERM_SCHEDULE_TOKEN}` 环境变量，令牌值不进入 argv；Agy 沿用现有共享配置和会话表引用计数。
2. 后台 PTY 开启时 daemon 在 `pty/direct` 之外发布 `pty/scheduleToken`，关闭时两者都不发布。桌面携带调度令牌的新建请求在 `pty/start` 前必须核对该能力，缺失时直接失败且不调用启动，无令牌的旧式启动仍只要求 `pty/direct`。
3. `pty/start` 增加向后兼容的可选 `scheduleToken`，缺失解析为 `None`，合法值必须严格为 64 位 ASCII 十六进制，非法值返回 `INVALID_PARAMS`。daemon 拒绝任意环境变量映射，不继承父进程的调度令牌，只在固定字段存在时设置子进程 `AGENTTERM_SCHEDULE_TOKEN`；该值不进入启动响应。
4. `SessionInfo.scheduleTaskAvailable` 只在当前桌面进程内成功签发且仍存活的 daemon 会话为 `Some(true)`；未签发、启动失败、停止未确认、`StopFailed`、`Unknown`、`Exited` 与桌面重启重附着均为 `Some(false)`。本地 PTY/ACP 会话继续省略该可选字段。
5. 桌面适配器用单个私有 `DaemonScheduleBinding` 同时保存令牌与 `Arc<ScheduleSessionGuard>`，`scheduleTaskAvailable` 从同一绑定是否存在推导；绑定在未成功交付的请求对象销毁时自动撤销，成功后只把同一守卫移交给 `DaemonSession`。`ScheduleSessionGuard` 用原子状态保证重复撤销幂等。启动失败与清理、显式停止/`stop_all`（RPC 发出前，即使后端不确认）、自然退出、daemon 报告退出、流失败、`StopFailed`/`Unknown`、`forget` 和订阅线程结束都会立即撤销令牌。
6. 正常移除仍由现有 daemon 规则约束，只有确认停止后的 `Exited` 会话可 `forget`。停止未确认而保留的 `Unconfirmed`/`Failed` 会话继续可列表、后续停止或移除，同时显示 `scheduleTaskAvailable=false` 与既有 `daemonFailureReason` 提示。
7. 多 Agy 会话共享配置继续由 `ScheduleMcp.sessions` 管理引用；同一会话重复撤销不会重复减计数，只有最后一路 Agy 撤销时才移除共享 MCP 配置。
8. 调度令牌不持久化、不迁移进 checkpoint。桌面重启后的重附着会话固定标为不可用，不会伪造或恢复旧令牌，用户需新建会话才能重新签发。本地 PTY/ACP、Scheduler 派发、远程/移动白名单和 ACP 审批语义保持不变。
9. 前端重附着会话继续显示“定时任务不可用”，说明改为桌面重启不会恢复定时任务凭据并提示新建会话；停止失败会话继续显示“后台状态待核实”。

## 回归范围

- `crates/agenttermd/src/background_pty.rs`：缺省、合法与非法 `scheduleToken` 校验；daemon 只清除并设置固定调度环境变量。
- `crates/agenttermd/src/rpc/background_pty.rs`、`crates/agenttermd/src/rpc/tests.rs`：后台 PTY 关闭时 `pty/direct` 与 `pty/scheduleToken` 都不发布、启用时都发布；缺省字段向后兼容、非法令牌与任意 `env` 映射返回 `INVALID_PARAMS`。
- `crates/agenttermd/tests/daemon_process_e2e.rs`：真实 daemon 子进程默认能力发布 `pty/direct` 与 `pty/scheduleToken`、显式关闭时都不发布；schedule env fixture 使用非 ignored 入口，仅当 `std::env::args()` 同时包含 `--exact`、`background_pty_schedule_env_fixture`、`--nocapture` 时继续，普通全量测试立即早退；等待超时附带最终快照状态和解码文本，验证缺省不继承真实令牌、合法字段只注入子进程环境、argv 与响应/快照/列表均不含令牌。
- `src-tauri/src/schedule_mcp.rs`：Claude/Codex/Agy 启动配置、守卫重复撤销幂等、多 Agy 共享配置只在最后一路撤销时清理。
- `src-tauri/src/sessions/daemon_adapter.rs`：缺 `pty/scheduleToken` 时在 `pty/start` 前失败且刚签发令牌已撤销、旧式无令牌启动仍可继续、不可拆分绑定的 live 可用与未签发/快速退出/启动失败/停止未确认/`stop_all`/自然退出/`forget`/重附着不可用、所有生命周期撤销、checkpoint 不含令牌。
- `src/terminal/SessionPanel.test.tsx`：重附着会话不可用说明。

## 设计与文档关联

- 行为与安全边界见[架构](../architecture.md)的“daemon 会话定时任务能力”和 [PRD](../PRD.md)。
- 测试范围见[测试记录](../testing.md)，用户可见摘要见 [README](../../README.md) 与[更新日志](../../CHANGELOG.md)。
- 任务记录见[任务台账](../tasks.md)和[2026-12 任务日志](../task-log/2026-12.md)。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；未合并、发布或操作生产环境。
