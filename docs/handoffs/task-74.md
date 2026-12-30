# 桌面 daemon 会话重附着（任务 74）

- 状态：独立 PR 待创建，精确 head 的 Project quality 与仅 Windows `Build packages` 结果待回填；本任务不自行合并。
- 负责人：执行代理负责当前工作树开发与文档；主会话负责规划、审核和合并决策。
- 分支与基线：`feat/task74-daemon-session-reattach-20261230`，基于 `origin/main` `d61fca6b4e9bdbf83903f4c1437bc44cf111dfbd`（任务 73 / PR #256 已合入）。
- 修改前备份：`backups/task74-daemon-session-reattach-20261230/`，不提交。
- 共享资源：不操作其他工作树、全局配置、真实账号、Cookie、Token、生产数据或 macOS；不读取或落盘真实凭据。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。精确 head 还需额外运行仅 Windows `Build packages`（`platform=windows`、`include_tui=false`、`publish_prerelease=false`、`publish_npm=false`）。

## 已实现行为

1. 新增 `src-tauri/src/sessions/daemon_checkpoint.rs` 与 `agentterm-daemon-sessions.json`。schema 1 文件包含 revision、会话列表和 SHA-256，逐项字段白名单只保留会话 ID、daemon ID、标题、工具 ID/名称、项目路径、Worktree ID、CLI 会话 ID、daemon PID、创建时间、原始输出偏移、生命周期起止/状态和脱敏错误摘要。不保存终端输出、输入、argv、环境、模型覆盖、MCP/Scheduler 令牌或 Cookie。
2. checkpoint 采用伴随 `.lock` 文件锁、revision CAS、大小/数量上限（4 MiB/128 条）、临时文件刷盘和原子替换；未知字段、重复 ID、无效路径、摘要损坏、缺锁、非普通文件和符号链接均失败关闭，不能覆盖原文件或自动重置。
3. `WorktreeManager::reattach_path` 在桌面重启后只验证当前项目已登记且未归档的 Worktree 元数据、原始路径逐段无符号链接/Windows 重解析点、`git worktree list` 归属和当前分支一致；不会创建、启动或迁移 Worktree。
4. Tauri 启动在历史、项目、Worktree 和 checkpoint 配置完成后配置 daemon 事件/历史通道，并通过 `SessionManager` 的互斥状态机只执行一次重附着。失败不会把检查点损坏静默修复，也不会重复订阅。
5. `DaemonPtySessions::reattach` 先确认 `pty/direct`，读取 `pty/list`，核对 daemon 会话 ID、PID、createdAtMs、checkpoint 偏移与订阅响应身份/窗口。运行会话以 `replayStartOffset` 为 `afterOffset` 订阅，恢复新终端尾部画面并继续输入、输出、缩放、停止和移除；`resetRequired`、窗口裁剪或旧偏移落后时标记 `replayGap` 并提示非连续 epoch/前缀丢失。
6. 生命周期收敛为：`Running` 重新安装订阅线程；`Exited` 不进入 live 列表并收敛历史；`StopFailed` 保留输入封锁、本地已有画面和待核实提示；daemon 缺失、能力不可用、PID/createdAtMs/偏移或窗口不匹配落为 `Unknown`，不伪造运行或退出。`forget` 先停止并 join 观察线程，再移除会话和 checkpoint，防止迟到线程回写。
7. daemon 会话在新订阅线程启动前写 `SessionHistory` Start，在自然退出、确认停止或重附着发现退出时补 End；`list_history` 将仍存活的 daemon 会话纳入 live。旧本地 PTY 与 ACP 会话不迁移。
8. `SessionInfo` 与快照增加可选 `reattached`、`replayGap`、`reattachNotice`；会话栏增加“已重附着”“尾部回放缺口”“后台状态待核实”，终端顶部显示恢复尾部画面的状态或回放缺口/未知状态告警。

## 安全与范围边界

- 只恢复由桌面 daemon 适配层登记的会话；旧本地 PTY、ACP、外部终端和 `session/register` 进程不迁移。
- 默认 PTY、`stop_all`、托盘退出、Scheduler、ACP 审批、远程和移动权限边界保持不变。
- 不读取或落盘真实凭据；测试只使用临时目录、合成 helper、回环端口和合成前端数据。
- checkpoint 不保存输出/输入/argv/环境/模型覆盖/令牌/Cookie；错误摘要经过控制字符清理、长度限制与凭据标记脱敏。

## 回归范围

- `src-tauri/src/sessions/daemon_checkpoint.rs`：schema 1 roundtrip、revision CAS、未知字段/损坏/校验/大小/revision 0 失败关闭、锁冲突、缺锁、Unix 符号链接与摘要脱敏；损坏文件替换尝试后原文件不变。
- `src-tauri/src/sessions/daemon_adapter.rs`：新建会话区分 checkpoint 项目根与 Worktree launch path；双适配层实例重附着 running 会话、`pty/list` 与 `afterOffset=replayStartOffset`、尾部恢复、继续输出/输入、checkpoint 偏移更新与 `forget`；回放裁剪/resetRequired 缺口；缺失、PID、createdAtMs、偏移和窗口错配；已退出历史收敛；`StopFailed` 本地快照/输入封锁；能力缺失不再调用 `pty/list`；既有启动清理、UTF-8、溢出与事件顺序回归。
- `src-tauri/src/worktree.rs`：真实 Git 项目和 managed Worktree 的重启校验、分支变化、元数据损坏和归档拒绝。
- `crates/agenttermd/tests/daemon_process_e2e.rs`：新桌面 WebSocket 从 `replayStartOffset` 重新附着、恢复尾部、继续输入；150 KiB 突发触发 128 KiB 裁剪后以旧偏移订阅得到 `resetRequired=true`，并核对退出与 `forget`。
- 前端：`SessionPanel` 状态徽标、`sessionTransport` 重附着元数据回调、`TerminalView` 状态/告警与未知态不伪造运行。

## 设计与文档关联

- 行为边界见[架构](../architecture.md)的“桌面 daemon 会话重附着”和 [PRD](../PRD.md)。
- 测试范围见[测试记录](../testing.md)，用户可见摘要见 [README](../../README.md) 与[更新日志](../../CHANGELOG.md)。
- 任务记录见[任务台账](../tasks.md)和[2026-12 任务日志](../task-log/2026-12.md)。
- 验证由独立 PR 的精确 head GitHub Actions 完成；本机未运行测试、构建、lint、格式、检查、安装或打包，也未合并、发布或操作生产环境。
