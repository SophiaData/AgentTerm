# 外部操作与任务释放/取消/恢复竞争修复（任务 54）

- 状态：已完成并由 PR #237 合入 `main`；最终源码与主线 GitHub Actions 均已通过。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、只读审查、GitHub Actions 跟踪与后续集成。
- 分支与基线：`feat/task54-external-20261230`，基线 `main` `df556074be58fbe6606f2d883f749e7c9a15e56f`。
- 修改范围：`crates/agentterm-core/src/task_ledger/mod.rs`、`src-tauri/src/task_document/mod.rs`、`src-tauri/src/task_commands/mod.rs`、`src-tauri/src/task_commands/state.rs`、`src-tauri/src/task_commands/commands.rs`、`src-tauri/src/task_commands/tests.rs`、`src-tauri/src/task_board.rs`、`src/taskCardModel.ts`、`src/taskCardModel.test.ts`、`src/TaskCard.tsx`、`src/TaskWorkbench.tsx`、`src/taskWorkbench.test.tsx`，以及 README、CHANGELOG、PRD、架构、任务台账、测试记录和任务日志。
- 修改前备份：工作树 `backups/task54-baseline/`，`backups/` 不提交。
- 共享资源：未操作其他 worktree、全局配置、真实账号、会话、凭据、线上模型、数据工具或生产环境。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包；格式补丁与完整验证只走 GitHub Actions，macOS 保持暂停。

## 交付范围

1. 账本新增带锁校验入口：`with_owned_active_task`、`cancel_reservation_checked` 与 `recover_reservation_checked` 在执行写入前于同一账本锁内调用文档校验；旧公开 API 保留并委托到新入口。
2. 受控外部操作确认后在 `runtime → 账本 → 文档` 锁内重新匹配任务、项目、owner、代次、账本与文档 revision、授权对象、动作、有效期、产物绑定和幂等键，先登记 `UNKNOWN`/`awaiting_result=true` 意图再释放锁执行外部系统。取消或恢复先发生时不会执行外部操作；重复请求幂等且不重复执行；冲突对象、过期授权和锁竞争均无外部副作用；网络与确认对话框不持有账本锁。
3. 取消预留、预留恢复/释放、确认完成、人工结束、手工外部回执与看板交接均在锁内复核文档。存在执行事件的任务不能通过取消或未派发恢复释放捷径；`awaiting_result` 或 `UNKNOWN` 回执阻断取消、释放、恢复和完成；文档缺失的确实未执行预留仍可取消；`RecoveredReserved` 已有执行记录时保留真正接回与全部退出后人工结束，`Reserved` 已有执行记录继续失败关闭。
4. 通知改为在全锁释放后按真实 `changed` 发送，文档与账本锁内写入不再提前触发工作台刷新。`recover`、`resume_after_recovery`、释放、取消、外部意图、完成回执和手工回执保持既有 owner、代次与 revision 保护；未知外部回执的解决入口不在本切片内，单列任务 55。
5. 前端统一派生取消、未派发恢复释放、真正接回和人工结束的 `dispatchActive`/执行事件/未决回执门禁与原因；看板交接入口在运行中、执行记录或未决回执时隐藏；`RecoveredReserved + events` 保留真正接回与人工结束，`Reserved + events` 保持失败关闭。

## 回归范围

- Rust：账本持锁与通知延后；取消先于意图；意图先于取消与恢复；外部执行中未决回执阻断；跨重启 `awaiting_result` 与 `UNKNOWN` 阻断；重复与冲突请求；过期授权；账本锁竞争；运行中派发和已有执行事件阻断；手工回执 revision 与取消后迟到请求拒绝；`RecoveredReserved` 二次重启后的合法接回、人工结束及未决回执阻断。
- 前端：取消与恢复释放的执行记录/未决回执/运行中门禁；真正接回与人工结束的未决回执/运行中门禁；`RecoveredReserved + events` 保留接回与人工结束；看板交接入口在运行中、执行记录和未决回执下隐藏。
- 验证使用隔离文档、合成外部执行回执和已退出/当前本地进程身份，不访问真实外部系统、真实会话、日志、Cookie 或 Token；`Reserved + events` 继续 fail-closed。

## 验证状态

- 本机未运行测试、构建、lint、格式、检查、安装或打包；最终源码提交 `6236a23135f2f2b150a6a071021b3a0926bf0959` 的 [Project quality 52681996831](https://github.com/SophiaData/AgentTerm/actions/runs/52681996831) 通过，[PR #237](https://github.com/SophiaData/AgentTerm/pull/237) 已合入 `main`（`1c023484c6cfc30ea56540ccc6481a5f3a1d04aa`）。
- 主线 [Project quality 52682975830](https://github.com/SophiaData/AgentTerm/actions/runs/52682975830) 的 `changes`、`frontend`、`rust-windows`（含 CLI 与 HTTPS）全部通过，macOS 保持暂停。
- 真实业务数据、真实外部写入、实际移动设备、真实在线模型/账号证据、签名、公证与 macOS 真机不属于本任务验收范围，macOS 保持暂停。
