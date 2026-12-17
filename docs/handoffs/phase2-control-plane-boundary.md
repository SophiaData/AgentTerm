# Phase 2 控制面边界

本阶段的 `agenttermd` 负责 per-user 控制面元数据、会话快照、ACP 审批中继、Bearer 鉴权、移动端受限 RPC/CORS 和已登记远程 Host 的连接探测。桌面端与 TUI 通过 loopback 控制面发现 daemon；移动端使用用户明确配对的地址和 Token。

PTY 与 ACP 子进程仍由现有 `src-tauri` `SessionManager` 托管。当前 ACP 审批轮询把手机端的 `acp/permissionRespond` 响应送回 Tauri ACP 会话，daemon 不宣称已经接管 PTY/ACP 生命周期。真实进程托管迁移、完整会话/Worktree RPC 和断开桌面后的真实 PTY 无损接管放到后续 **Phase 2b** 切片。

本阶段不提供 Relay，也不提前引入 SQLite；LAN 监听必须显式开启，Tailscale 连接必须由用户登记并提供配对 Token。凭据不写入控制面状态快照。
