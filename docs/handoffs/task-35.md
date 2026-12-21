# v2.5 第七批 Part 9 交接

负责人 `agentterm-dev`，分支 `fix/v2.5-batch7-let-ignore-audit`，基线 `3e90093e57a171a67e6d125b98a74c537493bddf`。范围为四个 Rust 成员生产路径的 `let _ =`、Worktree 测试目录独占创建与项目进度同步。

## 版本与线上证据

- [PR #164](https://github.com/SophiaData/AgentTerm/pull/164) 合入后的 [main 检查 50804777133](https://github.com/SophiaData/AgentTerm/actions/runs/50804777133) 四项通过。
- [50806698294](https://github.com/SophiaData/AgentTerm/actions/runs/50806698294)（`69970ff`）的 changes、frontend 通过。Windows 和 macOS 均在 `schedule_mcp.rs` 的告警换行处未通过格式检查。按线上日志手工调整为 `c016b1d`。
- 文档提交前源码 `c016b1df4fab90a4e46ca84dcb8b16a7e4061635` 的 [GitHub Actions 50807094232](https://github.com/SophiaData/AgentTerm/actions/runs/50807094232) 四项实际执行并通过。
- 文档单独提交。包含本文的最终 head 与对应运行号见 [Draft PR #165](https://github.com/SophiaData/AgentTerm/pull/165) 和 [检查页](https://github.com/SophiaData/AgentTerm/pull/165/checks)。

| 检查                                                                                                        | 状态    |
| ----------------------------------------------------------------------------------------------------------- | ------- |
| [changes](https://github.com/SophiaData/AgentTerm/actions/runs/50807094232/job/156795512776)                | SUCCESS |
| [frontend](https://github.com/SophiaData/AgentTerm/actions/runs/50807094232/job/156795513149)               | SUCCESS |
| [rust-windows](https://github.com/SophiaData/AgentTerm/actions/runs/50807094232/job/156795513604)           | SUCCESS |
| [quality (macos-latest)](https://github.com/SophiaData/AgentTerm/actions/runs/50807094232/job/156795605101) | SUCCESS |

前端 57 个文件、547 个用例通过。按各 Rust 测试套件汇总，Windows 535 个通过、4 个忽略，macOS 541 个通过、4 个忽略。两端各有 7 个新增用例通过。

本地只读写文本并使用 Git 与 GitHub CLI。未运行依赖安装、编译、格式化、检查或测试，工作树未生成 `target`、`src-tauri/target`、`node_modules` 或 `dist`。

## 审计口径

按根 `Cargo.toml` 的四个成员检索 Rust 源文件，核对每个命中所在模块及调用链。按基线中的语句位置计数，同一个清理分支中的 kill 与 wait 分开计数。排除独立测试文件、集成测试和内联 `#[cfg(test)]`。另排除 [PR #160](https://github.com/SophiaData/AgentTerm/pull/160) 已审的 `workflow_runtime` 生产路径 19 处，其他文件即使曾抽查也纳入本轮。

高危涉及持久化、协议、进程或状态转换失败。中危影响诊断、通知或耐久性确认。低危包括已有 `?` 传播、单次接收端退出、参数占位或有独立收尾机制。处理包括传播、显式降级或告警，不代表底层故障已经消除。

| 成员                    | 基线 | 测试 | 已审 | 本批 |  高 |  中 |  低 | 已处理 | 中危待办 |
| ----------------------- | ---: | ---: | ---: | ---: | --: | --: | --: | -----: | -------: |
| `src-tauri`             |  101 |   29 |    0 |   72 |  12 |  14 |  46 |     23 |        3 |
| `crates/agenttermd`     |   80 |   36 |   19 |   25 |  12 |   2 |  11 |     14 |        0 |
| `crates/agentterm-core` |    2 |    0 |    0 |    2 |   0 |   1 |   1 |      0 |        1 |
| `agentterm-tui`         |   11 |    5 |    0 |    6 |   3 |   0 |   3 |      3 |        0 |
| 合计                    |  194 |   70 |   19 |  105 |  27 |  17 |  61 |     40 |        4 |

基线 194 处扣除测试 70 处和已审 19 处，剩余 105 处。按文件与行号展开后与生产清单逐项比对，无缺漏或重复。处理 40 处，保留 61 处，另有 4 处中危待办。下表按成员列出相对路径，基线与源码提交分别对应两列行号。

### `src-tauri`

| 成员内路径                      | 基线行号                                | 级别 | 处理 | 修复后行号  | 依据                                                                             |
| ------------------------------- | --------------------------------------- | ---- | ---- | ----------- | -------------------------------------------------------------------------------- |
| `src/acp/process.rs`            | 250                                     | 高   | 修复 | 4–27        | 协议回复入队失败写入版本化快照并告警，连接阶段清除等待请求并转到 Error。         |
| `src/acp/process.rs`            | 275                                     | 低   | 保留 | —           | 进程已退出，清空权限队列后无需再写取消回复。                                     |
| `src/acp/session.rs`            | 169                                     | 低   | 保留 | —           | 关闭消息是尽力通知，之后仍执行进程终止并传播结果。                               |
| `src/acp/session.rs`            | 206                                     | 中   | 待办 | —           | 状态通知失败时仍可读取快照，需结合高频通知节流处理。                             |
| `src/daemon_client.rs`          | 99                                      | 中   | 待办 | —           | 关闭订阅线程时未报告 panic，后续与订阅重连诊断一起处理。                         |
| `src/daemon_client.rs`          | 614                                     | 低   | 保留 | —           | 停止请求写入已检查，仅忽略连接关闭结果。                                         |
| `src/daemon_client.rs`          | 647,665,679                             | 低   | 保留 | —           | 注册、权限同步与清除 RPC 均有 `?`，只丢弃成功载荷。                              |
| `src/journal.rs`                | 14                                      | 低   | 保留 | —           | 日志锁随句柄析构释放。                                                           |
| `src/journal.rs`                | 135,136,137                             | 高   | 修复 | 135,154     | 归档恢复并同步后才移除标记，再次同步。回滚出错时返回复合错误并中止后续候选清理。 |
| `src/journal.rs`                | 139                                     | 低   | 保留 | —           | 原始安装错误向上传递，仅在无需回滚或回滚成功后尽力移除临时文件。                 |
| `src/journal.rs`                | 234                                     | 低   | 保留 | —           | 非 Unix 平台的未使用参数占位。                                                   |
| `src/lib.rs`                    | 49,50,51                                | 低   | 保留 | —           | 重复启动时尽力显示、取消最小化和聚焦，不改变任务状态。                           |
| `src/lib.rs`                    | 206                                     | 中   | 修复 | 207         | 已提交的定时任务变更通知失败告警，不自动重复写入。                               |
| `src/project_files.rs`          | 241,247                                 | 低   | 保留 | —           | 等待系统资源管理器退出和不支持平台的参数占位。                                   |
| `src/schedule_mcp.rs`           | 150,255,260,268,274,282,288,297,306,311 | 低   | 保留 | —           | 限流、请求拒绝、通知确认和重复调用响应，断开后无可用接收者，不重发。             |
| `src/schedule_mcp.rs`           | 250,251,938,982                         | 中   | 修复 | 251,949,995 | 连接读写超时设置失败则拒绝继续处理，请求头和请求体的剩余超时设置失败返回错误。   |
| `src/schedule_mcp.rs`           | 318,502                                 | 中   | 修复 | 323,511     | 记录实际 RPC 响应或变更通知失败，避免重复调度。                                  |
| `src/schedule_mcp.rs`           | 857                                     | 低   | 保留 | —           | 临时配置清理不掩盖已返回的配置写入失败。                                         |
| `src/sessions/cli_history.rs`   | 406                                     | 中   | 修复 | 406         | 退出时补录的 CLI 绑定失败告警，后续可从记录源重新解析。                          |
| `src/sessions/mod.rs`           | 234                                     | 低   | 保留 | —           | 单次回复时等待方已离开。                                                         |
| `src/sessions/mod.rs`           | 721                                     | 中   | 待办 | —           | ACP 状态推送频繁，保留快照重读，后续统一节流告警。                               |
| `src/sessions/mod.rs`           | 768,983                                 | 中   | 修复 | 778,998     | ACP 与 PTY 退出事件投递失败告警，仍撤销调度授权。                                |
| `src/sessions/pty_process.rs`   | 321                                     | 低   | 保留 | —           | EOF 尾字符已写入缓冲区，回调返回值不会再控制下一轮读取。                         |
| `src/task_commands/commands.rs` | 322                                     | 低   | 保留 | —           | 只为校验生成提示，错误已映射并用 `?` 上抛。                                      |
| `src/task_dispatch.rs`          | 167,222                                 | 高   | 修复 | 172,231     | 受控与团队派发线程不再静默丢弃错误，提示核对账本，不记录任务正文。               |
| `src/task_ledger/mod.rs`        | 206,212                                 | 低   | 保留 | —           | 操作锁与数据锁在析构时显式尽力解锁，关闭文件兜底。                               |
| `src/task_ledger/mod.rs`        | 753                                     | 低   | 保留 | —           | 读取只用于状态校验，已有 `?`。                                                   |
| `src/task_process.rs`           | 155,174,330                             | 低   | 保留 | —           | 挂接失败依据 reap 结果返回错误，查询失败保守返回 StopUnconfirmed。               |
| `src/task_process.rs`           | 235,368,391,432,435                     | 低   | 保留 | —           | 一次性通道超时后接收方可离开，收到结果才 join，缺失结果已阻止交接。              |
| `src/task_relay/runner.rs`      | 339                                     | 高   | 修复 | 340         | 单任务执行失败后另报恢复写入失败，保留最初派发错误。                             |
| `src/task_relay/team.rs`        | 53,229                                  | 高   | 修复 | 54,232      | 团队恢复和启动事件失败后的状态迁移均报告异常，保留原错误。                       |
| `src/task_relay/team.rs`        | 244,262,315,320                         | 低   | 保留 | —           | 四处相位变更失败已有 `?`，只忽略成功快照。                                       |
| `src/tools.rs`                  | 407,408,414                             | 高   | 修复 | 372,413,419 | 版本探测与 TUI 同步处理，轮询失败也回收子进程。                                  |
| `src/updates.rs`                | 182,232                                 | 低   | 保留 | —           | 恢复快照已提交后尽力清理旧归档，首次写入可能没有归档。                           |
| `src/worktree.rs`               | 655                                     | 低   | 保留 | —           | 元数据安装错误已返回，只清理临时文件。                                           |
| `src/worktree.rs`               | 667                                     | 中   | 修复 | 668         | Unix 重命名已生效，目录打开或同步失败告警，避免重复安装。                        |

### `crates/agenttermd`

| 成员内路径             | 基线行号            | 级别 | 处理 | 修复后行号  | 依据                                                                               |
| ---------------------- | ------------------- | ---- | ---- | ----------- | ---------------------------------------------------------------------------------- |
| `src/approval_gate.rs` | 12                  | 低   | 保留 | —           | Git 推送门禁已有 `?`，拒绝与错误继续向上传播。                                     |
| `src/daemon.rs`        | 168,324,540         | 低   | 保留 | —           | 超限拒绝响应、WebSocket 关闭和停止请求写完后的连接收尾，不重复发送。               |
| `src/lock.rs`          | 24                  | 低   | 保留 | —           | 实例锁析构，句柄随即关闭。                                                         |
| `src/process.rs`       | 36,37,43,44         | 高   | 修复 | 19,49,55    | Windows 挂接或恢复失败时先杀后收，记录清理失败并保留启动错误。                     |
| `src/process.rs`       | 56                  | 高   | 修复 | 14,73       | 异步标准输入写失败记录错误种类，不输出指令或输入内容。                             |
| `src/process.rs`       | 59,60               | 高   | 修复 | 58–78       | 在取输入管道和启动写线程前就建立进程守卫，失败通过 Drop 收尾。                     |
| `src/process.rs`       | 135,136             | 高   | 修复 | 148–157     | 进程组停止失败告警并尝试结束直接子进程，两次均失败时跳过无界等待，回收失败另告警。 |
| `src/process.rs`       | 288                 | 低   | 保留 | —           | Windows 孤儿回收以随后限时轮询的进程存活状态为准。                                 |
| `src/rpc/board.rs`     | 144,155,164,184,323 | 低   | 保留 | —           | 单次应答通道接收者已离开，重投不能恢复接收者，写操作不可重放。                     |
| `src/rpc/board.rs`     | 241                 | 高   | 修复 | 243         | 关闭时记录工作进程终止失败并继续处理其他进程。                                     |
| `src/rpc/board.rs`     | 251,262             | 中   | 修复 | 254,266     | 心跳或写线程 join 发现 panic 时标明线程职责。                                      |
| `src/rpc/tasks.rs`     | 149,197             | 高   | 修复 | 142,184,188 | 异步线程启动失败与工作流派发失败共用事件写入，记录写者错误码，不重放已提交任务。   |

### `crates/agentterm-core`

| 成员内路径                       | 基线行号 | 级别 | 处理 | 修复后行号 | 依据                                                                                       |
| -------------------------------- | -------- | ---- | ---- | ---------- | ------------------------------------------------------------------------------------------ |
| `src/automation_store/leases.rs` | 317      | 低   | 保留 | —          | 事务中断任务的失败已由 `?` 上抛，仅忽略成功计数。                                          |
| `src/automation_store/leases.rs` | 654      | 中   | 待办 | —          | 回收遗留 Git 索引锁失败会影响后续 Git 操作。需区分锁刚被释放和真实权限失败，后续单独处理。 |

### `agentterm-tui`

| 成员内路径     | 基线行号    | 级别 | 处理 | 修复后行号  | 依据                                                                   |
| -------------- | ----------- | ---- | ---- | ----------- | ---------------------------------------------------------------------- |
| `src/main.rs`  | 36,120,121  | 低   | 保留 | —           | 退出时尽力恢复 raw mode 和屏幕，单步失败也要继续其余恢复。             |
| `src/tools.rs` | 142,143,148 | 高   | 修复 | 128,148,153 | 版本探测超时或轮询失败后终止并回收，终止失败告警，不再无条件阻塞等待。 |

## 测试与边界

新增 7 个 Rust 用例，以下定位取自文档提交前的源码。

| 源码位置                                                       | 用例                                                                        | 观察点                                       |
| -------------------------------------------------------------- | --------------------------------------------------------------------------- | -------------------------------------------- |
| `crates/agenttermd/src/process.rs:568`                         | `incomplete_worker_input_reports_write_failure`                             | 有限缓冲区无法写完时返回 WriteZero           |
| `crates/agenttermd/src/rpc/tests.rs:102`                       | `dispatch_failure_reports_closed_board_writer`                              | 关闭写者后追加派发失败事件返回 INTERNAL      |
| `src-tauri/src/journal.rs:269`                                 | `failed_rollback_keeps_recovery_marker_and_candidate`                       | 回滚失败保留标记与候选，恢复时可安装候选     |
| `src-tauri/src/acp/tests.rs:82`                                | `disconnected_writer_exposes_failed_setup_in_the_emitted_snapshot`          | 写端断开后，协商状态和发送的快照都能看到错误 |
| `src-tauri/src/task_relay/tests.rs:982`                        | `recovery_reports_an_uninitialized_ledger_without_releasing_the_active_one` | 缺失账本上报恢复失败，已有账本保持原值       |
| `src-tauri/src/tools.rs:541`、`agentterm-tui/src/tools.rs:190` | `stopping_a_version_probe_reaps_the_child`（两个成员各一项）                | 终止真实子进程后可读取退出状态               |

`src-tauri/src/worktree.rs:1415` 的测试目录使用 `create_dir` 独占创建，保留进程号、纳秒和原子序号。已有进程作用域清理、大输入异步发送、存储失败阻止交接和 Worktree 元数据重复写用例继续覆盖相邻行为。

未注入每一种系统调用失败、采集全部 stderr 或做真实桌面手测。异步输入写失败、后台派发失败和通知失败只报告，不自动重试或替代人工核实。会话绑定、权限、任务正文和输入字节不写入新增告警。

## 进度与后续

已同步 [项目状态](../tasks.md)。核对 `README.md`、`CLAUDE.md`、`docs/architecture.md`、`docs/workflow.md` 和 `docs/testing.md`，未发现与本批冲突的现行协议、阶段或测试布局说明，无需改写。

剩余 4 处中危包括遗留 Git 索引锁清理、看板订阅线程退出和两处高频 ACP 快照通知。后续区分文件已消失与权限错误，评估订阅重连和告警节流。React Profiler 桌面基准待采集。实施者已自审，独立线上复审待安排。未合并或发布。
