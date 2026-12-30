# Daemon 后台 PTY 契约扩展（任务 71）

- 状态：独立 PR 待创建，精确 head 的 Project quality 结果待回填；本任务不自行合并。
- 负责人：执行代理负责当前工作树开发与文档；主会话负责规划、审核和合并决策。
- 分支与基线：`feat/task71-background-pty-contract-20261230`，基于 `origin/main` `1daa900cddaa3c9e363d36337d77c9ac3374ddbd`（任务 70 / PR #251）。
- 修改前备份：`backups/task71-background-pty-contract-20261230/`，不提交。
- 修改范围：`crates/agentterm-core/src/protocol.rs`、`crates/agenttermd/src/background_pty.rs`、`crates/agenttermd/src/rpc/{background_pty,dispatch,mod,tests}.rs`、`crates/agenttermd/src/daemon.rs`、`crates/agenttermd/tests/daemon_process_e2e.rs`，以及 `README.md`、`docs/{PRD,architecture,testing}.md`、`CHANGELOG.md`、`docs/tasks.md`、`docs/task-log/2026-12.md` 和本交接。
- 共享资源：不操作其他工作树、全局配置、真实账号、Cookie、Token、生产数据或 macOS；不读取或落盘真实凭据。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。

## 已实现行为

1. `pty/start` 支持可选 `sessionId`，沿用 ASCII 字母数字、`-`、`_` 且不超过 80 字节的校验；省略时继续生成 `pty-*`。重复 ID 在容量淘汰和受管进程启动前返回 `SESSION_EXISTS`，插入锁内再次核对。watcher 创建位于淘汰旧会话之前，启动失败保留既有 `Exited` 会话。
2. 新增 `pty/blockInput`，设置会话写入端的持久封锁状态；重复调用幂等，跨客户端和 WebSocket 断开保持，后续输入返回 `INPUT_BLOCKED`。
3. 新增 `pty/forget`，只删除 `Exited` 会话并清理订阅；运行中返回 `SESSION_RUNNING`，`StopFailed` 返回 `STOP_UNCONFIRMED`，不存在返回 `NOT_FOUND`，删除后旧快照返回 `NOT_FOUND` 并释放会话容量。
4. 新增 WebSocket 独占的 `pty/subscribe`/`pty/unsubscribe`。订阅响应返回 `subscriptionId`、当前会话快照、有界回放、`requestedOffset`、`outputStartOffset`、`outputEndOffset` 和 `resetRequired`；`pty/output` 按最多 8 KiB 原始字节块 base64 发送并携带连续 `startOffset`/`endOffset`，保留任意原始字节，多字节 UTF-8 可以跨事件拆分。
5. 每会话最多 8 个订阅，每连接最多 16 个订阅，每订阅最多缓存 256 KiB 原始输出；连续小分块合并为一个有界字节缓冲，消费时再切为最多 8 KiB 的 `pty/output` 事件，退出快照作为独立尾项保留。超过字节预算或订阅偏移不连续时设置显式溢出标志并移除订阅，不阻塞 PTY reader，也不静默丢字节；连接循环随后以 WebSocket `1013` 和原因 `PTY stream queue full` 关闭。输出入队与溢出会唤醒连接级 Condvar，活跃订阅期间 WebSocket 以非阻塞读取尽快排空队列；连接断开时 Drop 取消该连接持有的全部订阅。
6. 自然退出和已确认停止在状态转为 `Exited` 的同一状态锁临界区内发送一次 `pty/exit`，附带最终会话快照，保证位于已产生的全部输出之后；`forget`、容量淘汰和 daemon shutdown 清理对应订阅。

## 安全与范围边界

- `pty/*` 仍只允许本机回环管理员 Bearer token。移动配对和远程白名单不新增任何 `pty/*` 方法；`pty/subscribe`/`pty/unsubscribe` 经 HTTP 返回 `INVALID_REQUEST`。`pty/output` 与 `pty/exit` 是 WebSocket 事件，不发布为 RPC 能力方法。
- `AGENTTERM_BACKGROUND_PTY` 默认关闭语义不变；不切换桌面默认 PTY 路径，不迁移 Scheduler 或 ACP 状态、审批与权限语义，不接管外部终端，不宣称完成 Phase 2b 跨端无损接管。
- 订阅只属于创建它的 WebSocket 连接，跨连接取消返回 `NOT_FOUND`；队列背压采用显式失败关闭，不静默重置或跳过输出。

## 回归范围

- `crates/agenttermd/src/background_pty.rs`：客户端 ID 校验、重复不淘汰不 spawn、容量淘汰、watcher/启动失败保留原会话、持久 `blockInput`、`forget` 状态与容量释放、订阅上限与取消、已退出会话拒绝订阅、128 KiB 回放裁剪、跨事件 UTF-8 字节完整性、8 KiB 事件上限、连续偏移、队列溢出与单次 `pty/exit` 顺序。
- `crates/agenttermd/src/rpc/tests.rs`：启用后的新增能力发布，HTTP 调用 `pty/subscribe`/`pty/unsubscribe` 的 `INVALID_REQUEST`。
- `crates/agenttermd/tests/daemon_process_e2e.rs`：显式 ID、重复与非法 ID、WebSocket 订阅和初始回放、150000 字节突发流、128 KiB 回放窗口、额外订阅取消、重复取消与跨连接隔离、输出和退出顺序、`blockInput` 跨连接持久化、`forget` 运行态拒绝与停止后移除，以及默认关闭、移动 403 和远程白名单回归。

## 设计与文档关联

- 行为边界见[架构](../architecture.md)的“Daemon 后台直接 PTY 契约扩展”和 [PRD](../PRD.md)。
- 测试范围见[测试记录](../testing.md)，用户可见摘要见 [README](../../README.md) 与[更新日志](../../CHANGELOG.md)。
- 验证由独立 PR 的精确 head GitHub Actions 完成；本机未运行测试、构建、lint、格式、检查、安装或打包，也未合并、发布或操作生产环境。
