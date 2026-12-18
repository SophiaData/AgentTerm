# Phase 3b Daemon 看板控制面交接

- 基线：`origin/main` `d567d74c4b272ad1d6e8cb58b41663cc41c6bcf5`
- 分支：`codex/phase3b-daemon-board-rpc`
- 范围：将 SQLite 看板持有权、迁移和 Board RPC 统一收口到 `agenttermd`。
- 明确不含：Phase 2b 的 PTY/ACP 子进程托管迁移、公网 Relay、移动端真机联调。

## 实现

- `agenttermd` 仅在取得 `InstanceLock` 后打开并迁移 `AgentTerm/agentterm-board.sqlite3`；`--stop` 继续在开库前返回。
- `agenttermd` 通过现有 Bearer 鉴权的 HTTP `/rpc` 和 WS `/ws` 提供看板快照、任务、Worktree、租约、Attempt、Steer、批注、Reviewer 决定、人工终审、事件追加、显式导出和显式迁移方法。
- `board_revision` 在成功变更的同一 SQLite 事务中递增持久化。daemon 通过 WS 推送 `board/changed { revision }`；事件队列有界，慢客户端可以丢通知，恢复时必须以 `board/snapshot` 为准。
- Tauri `board_*` IPC 不再持有或打开 repository。它保留已登记项目、Worktree 相对路径、symlink/Windows reparse point 与导出入口校验，再经 loopback RPC 调用 daemon；daemon 未运行时复用现有自动拉起逻辑，连接失败不回退本地文件。
- `daemon_client` 与 daemon 统一 Windows、macOS、Linux 用户数据目录解析；两端均支持 `AGENTTERM_DAEMON_DATA_DIR`。
- `task_relay` 在构造角色 Prompt 时只读加载项目根 `SOUL.md` / `MEMORY.md`。文件越界、非普通文件、超限或非 UTF-8 时拒绝本次接力，内容以 JSON 字符串作为不可信材料注入。
- 无新增 Cargo/npm 依赖；继续使用同步 `std::net`、`tungstenite` 和 `rusqlite 0.32.1 bundled`。

## 验证

- daemon 测试覆盖 HTTP 缺失/错误 Bearer 拒绝、单实例锁内开库、Board RPC 完整状态机、稳定错误码与 stale revision、成功变更事件、真实 WS `board/changed` 推送和异常路径拒绝。
- Tauri 测试覆盖登记项目、Worktree 相对路径越界、跨登记项目绝对路径与 symlink/reparse 规则；`task_relay` 测试覆盖角色上下文加载和非普通文件拒绝。
- 仓库纪律要求完整测试只在 GitHub Actions 执行。当前提交 `81f126b` 的 `windows-frontend`（run `50274004107`）已通过完整 `pnpm check`：20 项检查全部通过，包含 Python 契约 15 项、Vitest 292 项、Tauri Rust 320 项通过/4 项忽略、TUI 18 项、`agenttermd` 14 项和 `agentterm-core` 18 项。
- macOS 本轮按用户要求暂缓；已取消排队中的 `quality (macos-latest)`，未将 macOS 结果作为当前验收证据。

## 未包含

真实桌面/远端 Host/移动端联调、PTY/ACP 托管迁入 daemon、公网 Relay、主线旧账本/项目/定时任务 JSON 的全量迁移、Git 事件监听器运行期接线仍不在本切片。`GitEvent` 通用触发入口继续保持预留能力。
