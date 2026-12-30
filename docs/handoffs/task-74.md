# 桌面 daemon 会话重附着（任务 74）

- 状态：[PR #257](https://github.com/SophiaData/AgentTerm/pull/257) 已创建，新 head 的 Project quality 与仅 Windows `Build packages` 结果待回填；本任务不自行合并。
- 负责人：执行代理负责当前工作树开发与文档；主会话负责规划、审核和合并决策。
- 分支与基线：`feat/task74-daemon-session-reattach-20261230`，基于 `origin/main` `d61fca6b4e9bdbf83903f4c1437bc44cf111dfbd`（任务 73 / PR #256 已合入）。
- 修改前备份：`backups/task74-daemon-session-reattach-20261230/`，不提交。
- 共享资源：不操作其他工作树、全局配置、真实账号、Cookie、Token、生产数据或 macOS；不读取或落盘真实凭据。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。精确 head 还需额外运行仅 Windows `Build packages`（`platform=windows`、`include_tui=false`、`publish_prerelease=false`、`publish_npm=false`）。

## 已实现行为

1. 新增 `src-tauri/src/sessions/daemon_checkpoint.rs` 与 `agentterm-daemon-sessions.json`。schema 1 文件包含 revision、会话列表和 SHA-256，逐项字段白名单只保留会话 ID、daemon ID、标题、工具 ID/名称、项目路径、Worktree ID、CLI 会话 ID、daemon PID、创建时间、原始输出偏移、生命周期起止/状态和固定分类白名单错误摘要。任意后端错误原文、终端输出、输入、argv、环境、模型覆盖、MCP/Scheduler 令牌与 Cookie 都不写盘。
2. checkpoint 采用伴随 `.lock` 文件锁、revision CAS、大小/数量上限（4 MiB/128 条）、临时文件刷盘和原子替换，首次写入通过临时文件刷盘后原子无覆盖安装，未知字段、重复 ID、无效路径、摘要损坏、缺锁、非空孤立锁、非普通文件和符号链接均失败关闭，不能覆盖原文件或自动重置。空 store 上 `remove` 不创建任何文件；首次写入在创建锁后失败或崩溃留下的空伴随锁且无数据文件按可恢复未初始化状态处理，snapshot、重新配置和后续首次写入仍可用。输出偏移由单一 writer 每 250 ms 合并写入，退出、确认停止和 `forget` 前同步落盘，spawn 失败回滚运行位并同步兜底。
3. `WorktreeManager::reattach_path` 在桌面重启后先逐段验证当前项目已登记且未归档的 Worktree 数据目录自身及现有祖先不是符号链接/Windows 重解析点，再统一使用 canonical base 读取元数据根、目录和普通文件，并校验 Worktree 路径、`git worktree list` 归属和当前分支一致；不会创建、启动或迁移 Worktree。
4. 重附着继续受默认关闭的 `AGENTTERM_DESKTOP_DAEMON_PTY` 门禁控制。关闭或未设置时，Tauri 不配置 checkpoint、不注册 daemon 事件通道，也不联系 daemon 或改动已有 checkpoint。只有门禁显式为 `1`/`true` 时，才在历史、项目、Worktree 和 checkpoint 配置完成后配置 daemon 事件/历史通道，并通过 `SessionManager` 的互斥状态机只执行一次重附着。失败不会把检查点损坏静默修复，也不会重复订阅。
5. `DaemonPtySessions::reattach` 先确认 `pty/direct` 并取得当前 daemonId，再读取 `pty/list`，只允许 `claude`、`codex`、`agy` 工具白名单，`dsh` 或未知工具即使处于 `Exited` checkpoint 也直接落为 `Unknown` 且不订阅。随后核对 daemonId、daemon 会话 ID、PID、createdAtMs、checkpoint 偏移与订阅响应身份/窗口。运行会话以 `replayStartOffset` 为 `afterOffset` 订阅，初始回放不重复发送输出事件，并恢复新终端尾部画面。原始 daemon 偏移与本地 UTF-8 显示偏移分开维护，窗口开头跳过 continuation byte，末尾未完整字符与下一输出拼接。`resetRequired`、窗口裁剪或旧偏移落后时标记 `replayGap` 并提示非连续 epoch/前缀丢失。
6. 新建会话、订阅和快速退出都会复核当前 daemonId。快速退出在 subscribe 前发生时会传入 `started` 与请求 daemonId，读取最终快照后重新确认 daemon 实例，并逐项核对 `sessionId`、PID、createdAtMs 与刚启动响应一致。任一错配都走清理，不安装会话，不写历史，也不写 `Exited` checkpoint。
7. 生命周期收敛为：`Running` 重新安装订阅线程。daemon 报告 `Exited` 时先读取并校验最终 `pty/snapshot`，成功才以最终原始偏移收敛历史和 checkpoint，快照不可用或不一致落为 `Unknown`。`StopFailed` 保留输入封锁、本地已有画面和待核实提示。daemon 缺失、能力不可用、daemonId/PID/createdAtMs/偏移或窗口不匹配落为 `Unknown`，不伪造运行或退出。`forget` 先停止并 join 观察线程，再移除会话和 checkpoint，防止迟到线程回写。
8. `pty/stop` RPC 成功后只封锁输入，保持 `Running` 以继续接收已排队的尾部输出；适配层用条件变量有界等待订阅线程读完 `pty/output`、应用最终 `pty/exit`、执行 `decoder.finish()` 并结束，之后才同步写 `Exited` checkpoint。等待超时或线程失败返回错误，不伪造退出；`pty/stop` 未确认分支仍立即封锁输入。
9. daemon 会话在新订阅线程启动前写 `SessionHistory` Start，在自然退出、确认停止或重附着发现退出时补 End，结束原因只保留固定文本或纯数字 `exit code: N`。`list_history` 将仍存活的 daemon 会话纳入 live，旧本地 PTY 与 ACP 会话不迁移。
10. `SessionInfo` 与快照增加可选 `reattached`、`replayGap`、`reattachNotice`；会话栏增加“已重附着”“尾部回放缺口”“后台状态待核实”，终端顶部显示恢复尾部画面的状态或回放缺口/未知状态告警。

## 安全与范围边界

- 只恢复由桌面 daemon 适配层登记的会话；旧本地 PTY、ACP、外部终端和 `session/register` 进程不迁移。
- 默认 PTY、`stop_all`、托盘退出、Scheduler、ACP 审批、远程和移动权限边界保持不变。
- 不读取或落盘真实凭据；测试只使用临时目录、合成 helper、回环端口和合成前端数据。
- checkpoint 不保存任意后端错误原文、输出、输入、argv、环境、模型覆盖、令牌或 Cookie；错误摘要只能是固定分类白名单值。

## 回归范围

- `src-tauri/src/sessions/daemon_checkpoint.rs`：schema 1 roundtrip、revision CAS、未知字段/损坏/校验/大小/revision 0 失败关闭、锁冲突、缺锁、Unix 符号链接、`empty_store_remove_creates_no_files_and_reopens_cleanly`、`failed_first_replace_and_empty_lock_remain_recoverable`、`orphan_lock_is_rejected_by_remove_and_nonempty_lock_fails_closed` 与 `lock_conflict_and_fixed_error_summary_whitelist` 固定分类白名单幂等测试；损坏文件替换尝试后原文件不变。
- `src-tauri/src/sessions/daemon_adapter.rs`：新建会话区分 checkpoint 项目根与 Worktree launch path，`subscription_daemon_id_mismatch_cleans_up_the_started_session`、`fast_exit_rechecks_daemon_id_after_snapshot_and_cleans_up` 与 `fast_exit_rejects_mismatched_snapshot_identity` 覆盖 daemonId/身份错配清理；`stop_waits_for_queued_tail_output_and_exit_before_checkpointing_exited` 与 `stop_reports_subscription_failure_without_writing_exited_checkpoint` 覆盖停止等待尾部排空和失败不伪造退出；双适配层实例重附着 running 会话、`pty/list` 与 `afterOffset=replayStartOffset`、尾部恢复、继续输出/输入、checkpoint 偏移更新与 `forget`；`coalesces_burst_output_checkpoints_and_flushes_exact_exit_offset` 覆盖 250 ms 合并与退出精确偏移；`reattach_preserves_split_utf8_and_keeps_local_and_raw_offsets_separate`、`reattach_reset_window_skips_leading_continuation_and_tracks_raw_offset` 覆盖 UTF-8 与双偏移；`reattach_marks_replay_gap_for_trimmed_prefix_or_reset_required`、`reattach_rejects_identity_and_window_mismatches_as_unknown`、`reattach_converges_exited_history_without_installing_a_fake_live_session`、`reattach_rejects_inconsistent_exited_snapshot_as_unknown`、`reattach_rejects_unsupported_tool_without_subscribing`、`reattach_preserves_stop_failed_session_with_local_snapshot_and_blocked_input` 与 `reattach_capability_failure_skips_list_and_does_not_fake_exit` 覆盖其余生命周期分支；既有启动清理、UTF-8、溢出与事件顺序回归保持。
- `src-tauri/src/sessions/mod.rs` 与 `src-tauri/src/daemon_client.rs`：`daemon_reattach_gate_preserves_checkpoint_and_skips_daemon_when_disabled`、`daemon_reattach_gate_runs_reconciliation_only_when_explicitly_enabled`、`daemon_history_reason_only_keeps_allowlisted_values` 与 `daemon_id_validation_rejects_empty_oversized_and_path_like_values` 覆盖默认关闭门禁、历史原因白名单和 daemonId 字符集/长度边界。
- `src-tauri/src/worktree.rs`：真实 Git 项目和 managed Worktree 的重启校验、分支变化、元数据损坏和归档拒绝；`reattach_rejects_linked_worktree_base_and_ancestor` 在 Unix 用目录符号链接、在 Windows 用 `mklink /J` junction 注入受管 base 和父目录链接，确认 canonical base 与祖先校验拒绝重附着。
- `crates/agenttermd/tests/daemon_process_e2e.rs`：新桌面 WebSocket 从 `replayStartOffset` 重新附着、恢复尾部、继续输入；150 KiB 突发触发 128 KiB 裁剪后以旧偏移订阅得到 `resetRequired=true`，核对退出、`forget` 与 Exited 最终快照字段/偏移一致性。
- 前端：`SessionPanel` 状态徽标、`sessionTransport` 重附着元数据回调、`TerminalView` 状态/告警与未知态不伪造运行。

## 设计与文档关联

- 行为边界见[架构](../architecture.md)的“桌面 daemon 会话重附着”和 [PRD](../PRD.md)。
- 测试范围见[测试记录](../testing.md)，用户可见摘要见 [README](../../README.md) 与[更新日志](../../CHANGELOG.md)。
- 任务记录见[任务台账](../tasks.md)和[2026-12 任务日志](../task-log/2026-12.md)。
- 验证由独立 PR 的精确 head GitHub Actions 完成；本机未运行测试、构建、lint、格式、检查、安装或打包，也未合并、发布或操作生产环境。
