# Phase 1 控制面与单机研发闭环

- 负责人：主 Agent
- 分支：`codex/phase1-control-plane`
- 基准：`c6487c8`
- worktree：本机现场查询；不写入共享文档中的私有路径
- 范围：Phase 0 RFC 定稿；单机 Git Worktree 隔离、Diff/行批注、受控 Git 操作、统一 Session 视图、Small Handoff
- 不在范围：`agenttermd` 守护进程、SQLite 迁移、移动端、LAN/Tailscale、Relay、自动合并/发布、生产系统写入
- 共享资源：仅源码 worktree；不启动共享浏览器、DataWorks、外部业务作业或长期服务
- 已完成：基准与 worktree 核对；RFC 3 项架构决策已按用户确认更新；重要文件已备份到本任务 worktree 的 `backups/phase1-control-plane-20261216/`；Rust Worktree 服务、React 审阅面板、Session 视图切换和 Small Handoff 已实现；Worktree 支持安全归档，保留目录和 Git 分支；PR #130 后续审阅整改已补入当前分支
- 验收证据：Worktree 创建只由显式按钮触发；Diff 使用 3 行上下文并列出未跟踪新增文件；已保存行批注可查看、删除；原子元数据覆盖在 Windows 使用 ReplaceFileW/MoveFileExW，在 Unix 使用 rename；新 CLI Handoff 由后端校验并在目标 Worktree cwd 启动，发送成功后把写者租约移交给目标会话；ACP Raw 是同一 ACP 进程的协议快照与输入视图，不是独立 PTY shell；完整质量门结果以本次 PR #130 最新提交为准
- 未在本轮完成：真实桌面原生手动验收、daemon、SQLite 迁移、移动端、LAN/Tailscale、Relay、自动合并/发布、生产系统写入
- 状态：Phase 1 单机研发闭环代码与文档已完成，PR #130 整改已通过完整质量门并准备推送；Worktree 归档只修改元数据并清除租约，不删除目录或分支；未读取或落盘任何凭据

## 桌面端手动验收 Checklist

- [ ] 在已登记的 Git 项目中打开会话，进入 `Worktree` 面板并创建任务 Worktree，确认分支为 `agent/<task-id>` 且路径位于应用数据目录。
- [ ] 修改 Worktree 文件，刷新 Diff，点击新增/删除行并保存批注；通过 `Chat` 或 `Terminal` 发送 Small Handoff，确认原会话继续运行。
- [ ] 修改任务标识时确认不会自动创建 Worktree；点击“打开/创建 Worktree”或“刷新 Diff”后检查操作结果，核对未跟踪新增文件列表，并删除一条已保存批注。
- [ ] 使用当前写者会话执行 `Commit`、`Push`、`Create Draft PR`，确认每一步的回执和失败提示可见。
- [ ] 在同一会话面板切换 `ACP Chat`/`Raw Terminal` 可用视图，确认切换只改变显示，不结束会话或重启 CLI；ACP Raw 的协议快照可见并可发送 prompt。
- [ ] 新开 CLI 接力后确认 CLI 位于目标 Worktree，并可继续加批注、Commit、Push 和创建 Draft PR。
- [ ] 关闭并重新打开面板，确认会话输出和 Worktree 元数据仍可读取；用第二个运行会话尝试写入同一 Worktree，确认唯一写者限制生效。
- [ ] 二次点击“安全归档 Worktree”，确认状态变为“已归档”，目录和 `agent/<task-id>` 分支仍存在，后续写操作被拒绝。
