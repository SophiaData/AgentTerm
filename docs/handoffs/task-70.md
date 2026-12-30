# Daemon 后台直接 PTY 第一阶段（任务 70）

- 状态：[PR #251](https://github.com/SophiaData/AgentTerm/pull/251) 已创建。基础实现 head `4de44fce6261bba56a1f6d5072945da0a1aa5b7a` 与最终代码 head `949b16ad760fc7a0d48faf1038b0a9acdfd90092` 的 Project quality 均已通过。文档回填提交后的精确 head 等待新的 PR CI 与主审，本任务不自行合并。
- 负责人：执行代理负责当前工作树开发与文档；主会话负责规划、审核和合并决策。
- 分支与基线：`feat/task70-background-pty-20261230`，已同步 `origin/main` `dc8c2a11c419ecf122699794a63b8b51e1323953`（PR #253）。
- 修改前备份：`backups/task70-background-pty-20261230/`，不提交。
- 修改范围：`crates/agentterm-core/src/protocol.rs`、`crates/agenttermd/src/background_pty.rs`、`crates/agenttermd/src/rpc/background_pty.rs`、`crates/agenttermd/src/rpc/{mod,dispatch,tests}.rs`、`crates/agenttermd/src/{daemon,lib}.rs`、`crates/agenttermd/tests/daemon_process_e2e.rs`、`vendor/portable-pty/src/{lib.rs,win/psuedocon.rs}`、`Cargo.lock`、`crates/agenttermd/Cargo.toml`，以及 README、PRD、架构、控制面 RFC、决策索引、测试、更新日志、任务台账、12 月任务日志和本交接。
- 共享资源：不操作任务 62、任务 68/69、其他工作树、全局配置、真实账号、Cookie、Token、生产数据或 macOS；不读取或落盘真实凭据。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。

## 已实现行为

1. `agenttermd` 新增内存态 `BackgroundPtyService`。默认关闭；只有 `AGENTTERM_BACKGROUND_PTY=1`/`true` 才发布 `pty/direct` 能力，空值、`0`、`false` 保持关闭，非法值令 daemon 启动失败。`/healthz`、`/capabilities` 和 RPC `capabilities` 使用同一动态能力集合。
2. 新增 `pty/start`、`pty/list`、`pty/snapshot`、`pty/attach`、`pty/input`、`pty/resize`、`pty/stop`。JSON-RPC 参数使用 camelCase 并拒绝未知字段；输出通过 base64 字段传输，保留任意 PTY 字节而不按 UTF-8 截断。
3. daemon 独占每个受管 PTY master、子进程和整树终止句柄：Windows 使用禁止逃逸的 Job Object，Unix 使用独立进程组。服务只列出自己创建的会话；`session/register` 和真实外部进程不进入 `pty/list`。
4. 最多保存 16 个后台会话。容量满时，初始检查只确认是否存在可淘汰的 `Exited` 会话，不修改会话表。受管进程与 reader/writer 准备成功后，`pty/start` 才在最终插入的同一会话表锁内按 `created_at_ms`/`session_id` 稳定淘汰最早的 `Exited` 会话，再执行重复 ID 插入校验。启动失败保留原会话，`Running` 与 `StopFailed` 不淘汰，没有可淘汰会话时返回 `LIMIT_EXCEEDED`。被淘汰会话从内存表移除，其旧快照返回 `NOT_FOUND`。`start_gate` 串行化启动请求，避免并发启动绕过上限或进行无谓启动。每会话只保留最近 128 KiB 输出。`offset` 是累计输出字节且单调递增，`replayStartOffset` 与 `replayBytes` 描述当前窗口。`pty/snapshot` 返回当前窗口，`pty/attach` 带 `afterOffset` 时在窗口内返回其后字节，落在窗口之前要求 reset 并返回当前窗口，超过当前偏移返回 `OFFSET_OUT_OF_RANGE`。
5. 每个会话只允许一个在途输入请求；单请求上限 16 KiB，按 4 KiB 分块写入，写队列预留上限 1 MiB，总超时 5 秒。超时、写入未结束、刷新失败、通道断开或部分失败后，输入对该会话持续封锁，后续返回 `INPUT_BLOCKED`/`INPUT_TIMEOUT`，不会自动重试原输入。
6. 显式停止先封锁输入并确认整棵受管进程树退出：Windows 查询 Job 活动进程计数，Unix 检查进程组存活，确认时限 10 秒。成功转为 `exited` 并记录停止原因；无法确认返回 `STOP_UNCONFIRMED`，保留 `stopFailed` 会话与错误，并禁止重复停止、输入和缩放，快照仍可读。自然退出也只在根和全部受管子进程退出后转为 `exited`。
7. 会话、输出和进程控制只在 daemon 内存中存在。daemon 重启后，既有 `session/list` 对持久化 `Running` 元数据的兼容显示不变，但 `pty/list` 为空且旧 `pty/*` 会话返回 `NOT_FOUND`，不会把元数据恢复成活进程。

## 安全与范围边界

- `pty/*` 只能经本机回环管理员 Bearer token 调用。移动配对仍只允许 `mobile/status`、`acp/permissionList` 和 `acp/permissionRespond`；远程配对仍只允许 `remote/status` 和 `remote/start`。本切片没有扩大远程、移动、WebView 或外部终端权限。
- 不切换桌面默认 `SessionManager`/PTY 路径，不修改 `stop_all`，不迁移 ACP 状态、审批或权限语义，不接管外部终端，也不宣称完成 Phase 2b 的跨端无损接管。
- `vendor/portable-pty` 的 Windows `JobControl` 只新增活动进程计数查询，用于证明整棵树退出；没有改变现有启动、恢复或容器路径。
- 输入失败后的封锁以安全为先：一旦出现未确认送达或部分写入，只允许读快照和显式停止会话，不能通过重试猜测。

## 回归范围

- `crates/agenttermd/src/background_pty.rs`：回放裁剪与单调偏移、窗口内/缺口/越界 `attach`、4 KiB 输入分块、16 KiB 上限、超时后持续封锁、单在途输入闸门、失败停止保留及禁止重复操作。容量满时第 17 次启动淘汰最早 `Exited` 会话，旧快照返回 `NOT_FOUND`，`Running` 与 `StopFailed` 不淘汰，spawn 失败时原可淘汰会话仍保留。
- `crates/agenttermd/src/rpc/tests.rs`：默认关闭隐藏能力且 `pty/*` 返回 `METHOD_NOT_FOUND`；启用后发布完整能力并允许空列表调用。
- `crates/agenttermd/tests/daemon_process_e2e.rs`：默认关闭、环境启用、健康/能力一致、无令牌/错令牌 401、移动配对 403；外部 `session/register` 与进程不进入后台列表；以测试二进制内原生 helper 驱动 PTY 并应答 ConPTY 查询，覆盖输入、回显、缩放、150000 字节突发后的 128 KiB 回放、精确续读、根及后代停止确认；重复停止/输入/缩放拒绝；重启后持久化 `Running` 元数据仍可见但不会复活为存活 PTY。

## 设计与文档关联

- 控制面第一阶段定位见[控制面演进 RFC](../decisions/agentterm-control-plane-evolution-rfc.md)；具体模块、传输和状态边界见[架构](../architecture.md) 的“Daemon 后台直接 PTY 第一阶段”。
- 测试证据与 CI 结果见[测试记录](../testing.md)，用户可见摘要见 [README](../../README.md) 与[更新日志](../../CHANGELOG.md)。

## 验证与主审

- PR #251 的基础实现 head `4de44fce6261bba56a1f6d5072945da0a1aa5b7a` 的 [Project quality `52803470430`](https://github.com/SophiaData/AgentTerm/actions/runs/52803470430) 与最终代码 head `949b16ad760fc7a0d48faf1038b0a9acdfd90092` 的 [Project quality `52808072539`](https://github.com/SophiaData/AgentTerm/actions/runs/52808072539) 均已通过：`changes`、`frontend` 与 `rust-windows` 成功，最终代码 head 的 `rust-windows` 用时 8 分 39 秒，包含完整 Rust workspace 检查、真实 CLI 验收、HTTPS pairing/审批/远程工作流及前端构建，`quality (macos-latest)` 按暂停策略跳过。两轮容量淘汰修复、启动失败保留回归和最新 `main` 同步均包含在最终代码 head；文档回填提交后的精确 head 等待新的 PR CI。
- 主审需重点核对跨平台 Job/进程组停止证明、输入超时后的封锁语义、快照/附着的嵌套返回结构和能力开关默认关闭兼容性。
- 当前未在本地运行任何测试、构建、lint、格式、检查、安装或打包，也未合并、发布或操作生产环境。
