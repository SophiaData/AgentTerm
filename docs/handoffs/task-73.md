# Desktop daemon PTY 适配层（任务 73）

- 状态：独立 PR #256 已创建，精确 head 的 Project quality 与仅 Windows `Build packages` 结果待回填；本任务不自行合并。
- 负责人：执行代理负责当前工作树开发与文档；主会话负责规划、审核和合并决策。
- 分支与基线：`feat/task73-daemon-pty-adapter-20261230`，基于 `origin/main` `d1d626ad3a4def69e6a442c2d691b854ffd4ec36`（任务 71 / PR #254 已合入）。
- 修改前备份：`backups/task73-daemon-pty-adapter-20261230/`，不提交。
- 共享资源：不操作其他工作树、全局配置、真实账号、Cookie、Token、生产数据或 macOS；不读取或落盘真实凭据。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。精确 head 还需额外运行仅 Windows `Build packages`（`platform=windows`、`include_tui=false`、`publish_prerelease=false`、`publish_npm=false`）。

## 已实现行为

1. 新增默认关闭的隐藏开关 `AGENTTERM_DESKTOP_DAEMON_PTY`，只接受显式 `0/1/false/true`；仅在显式启用且工具为 `claude`、`codex`、`agy` 等非 ACP 直接手动会话时路由到 daemon。`dsh` ACP、未知工具、开关未启用和所有既有本地会话保持原路径。
2. daemon 分支在任何本地启动或 `ScheduleMcp::issue_session` 之前分流；启动前检查 daemon `/healthz` 的 `pty/direct` 能力，WebSocket `hello` 再次校验能力。能力缺失、订阅失败或初始回放校验失败时直接返回错误，不回退到本地启动。启动响应 `sessionId` 与请求不一致时清理 daemon 实际返回的会话；其他初始化失败先调用 `pty/blockInput`，再调用 `pty/stop`。停止成功不保留适配层记录；停止失败或未确认时保留 `LocalStatus::Failed` 记录，使 `list_sessions` 可发现并显示“后台状态待核实”，后续 `stop_session`/`forget_session` 可继续操作，`session_snapshot` 明确返回“快照不可信”，启动错误同时说明启动失败与清理未确认。
3. 现有桌面命令兼容映射：`start_session` → `pty/start` + `pty/subscribe`，`list_sessions` 合并 `pty/list`，`session_snapshot` → `pty/snapshot` 并返回本地 UTF-8 快照，`write_session_input` → 顺序 `pty/input`（按 UTF-8 字符边界切到 16 KiB 内），`resize_session`、`stop_session`、`block_session_input`、`forget_session` 分别映射到同名 `pty/*`。`rename_session` 仅更新适配层元数据。
4. 适配层维护本地增量 `Utf8Stream` 和 UTF-8 字节偏移，对订阅初始回放与 `pty/output` 的 base64 原始字节做增量解码；前端继续接收 `session-output-{id}` 的 `{ data, endOffset }` 和 `session-exit-{id}`，快照与实时事件通过同一偏移无缝拼接，多字节 UTF-8 不截断、不出现替换字符。
5. `pty/exit` 到达前校验原始偏移连续，先排空增量解码尾部并发送剩余输出，再只发送一次退出事件；会话结束后保留输出到 `forget_session`。正常停止的 `stopped` 映射为“已停止”，自然退出映射退出码。
6. 初始 `resetRequired`、非零初始偏移、`pty/output` 偏移缺口、事件长度/标识/base64 畸形及 WebSocket `1013`（`PTY stream queue full`）都显式失败：标记会话失败、尽力 `pty/blockInput`、发送带明确原因的退出事件，后续快照返回错误；不自动重置、重订阅或跳过字节。
7. daemon 会话不签发或注入 `schedule_task` MCP 参数、令牌、环境变量或 Agy 配置，也不调用 `ScheduleMcp::revoke_session`；`SessionInfo` 增加可选 `scheduleTaskAvailable` 与 `daemonFailureReason` 字段，本地和 ACP 会话继续省略这些字段以保持响应兼容。会话栏在 `scheduleTaskAvailable === false` 时显示“定时任务不可用”，存在 `daemonFailureReason` 时显示“后台状态待核实”。
8. 默认桌面 PTY 路径、`stop_all`/托盘退出、Scheduler、ACP 审批、远程/移动权限边界和外部终端接管均未改动。
9. 本适配层只支持当前桌面进程内会话，不包含桌面进程重启后的 daemon 会话重新附着；桌面重启 reattach 留给下一独立 PR。

## 安全与范围边界

- 隐藏开关默认关闭；未启用时现有启动和会话管理行为不变。
- 不改变 daemon 默认关闭的 `AGENTTERM_BACKGROUND_PTY`；不向移动端或远程端开放任何 `pty/*` 方法。
- 不复用或读取用户日常 Chrome、真实 Cookie、Token 或生产凭据；测试只使用临时目录、合成 helper 进程与回环端口。
- 流式失败采用显式失败关闭，不静默 reset、重订阅、跳过或丢弃字节；错误消息不包含令牌、Authorization 头或原始凭据。

## 回归范围

- `src-tauri/src/sessions/daemon_adapter.rs`：开关解析与默认关闭、ACP/未知工具排除、能力缺失不启动不回退、启动 ID 错配时清理实际会话、初始化失败成功清理与未确认清理两条路径（失败记录可发现、快照不可信、可停止与移除）、UTF-8 跨事件增量解码与快照偏移拼接、偏移缺口和 `1013` 溢出不重订阅、输入 UTF-8 分块顺序、退出尾部输出顺序、快速退出快照回退、`scheduleTaskAvailable=false` 与 `daemonFailureReason` 序列化。
- `src-tauri/src/daemon_client.rs`：`pty/direct` 能力检查与 WebSocket `1013` → Overflow 错误映射，不包含凭据。
- `crates/agenttermd/tests/daemon_process_e2e.rs`：真实 daemon 子进程启用 `pty/direct`、显式桌面会话 ID、`afterOffset=0` 初始订阅、12000 字节中文负载经真实 PTY 后保持完整 UTF-8、包含全部中文字符且无替换字符、连续偏移、`pty/exit` 最终偏移与顺序及 `pty/forget`；跨事件多字节拆分由 daemon 流缓冲单测和适配层受控事件回归确定性覆盖。
- `src/terminal/SessionPanel.test.tsx` 与 `src/terminal/types.ts`：最小可选类型与“定时任务不可用”“后台状态待核实”显示。

## 设计与文档关联

- 行为边界见[架构](../architecture.md)的“桌面 daemon PTY 适配层”和 [PRD](../PRD.md)。
- 测试范围见[测试记录](../testing.md)，用户可见摘要见 [README](../../README.md) 与[更新日志](../../CHANGELOG.md)。
- 任务记录见[任务台账](../tasks.md)和[2026-12 任务日志](../task-log/2026-12.md)。
- 验证由独立 PR 的精确 head GitHub Actions 完成；本机未运行测试、构建、lint、格式、检查、安装或打包，也未合并、发布或操作生产环境。
