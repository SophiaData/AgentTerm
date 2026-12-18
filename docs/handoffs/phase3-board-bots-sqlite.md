# Phase 3 SQLite 看板与 Bot 评审闭环交接

- 本文记录 PR #132 合入时的历史切片；SQLite 后续已由 Phase 3b 迁入 `agenttermd`，当前状态见 [Phase 3b handoff](phase3b-daemon-board-rpc.md)。
- 基线：`origin/main` `4cab4d9c3ad289949dc0bb7470b309ae1beb8816`
- 分支：`codex/phase3-board-bots-sqlite`
- 范围：RFC 第 6–7 节的 SQLite WAL 任务域、多 Worktree 看板、单写者租约、Steer、结构化评审和人工终审。
- 明确不含：Phase 2b 的 PTY/ACP 子进程托管迁入 `agenttermd`，以及 Relay、真实移动端/远程 Host 联调。

## 实现状态

- `agentterm-core` 新增共享 `SqliteBoardRepository`，启用 WAL、`foreign_keys=ON`、`busy_timeout`，覆盖 `tasks`、`worktrees`、`attempts`、`task_events`、`review_comments`。
- 看板 SQLite 与 daemon 统一使用用户数据目录下的 `AgentTerm/agentterm-board.sqlite3`。PR #132 当时由 Tauri 持有看板连接，`agenttermd` 不提供看板 RPC；后续 Phase 3b 已把数据库持有权与 Board RPC 迁入 daemon。
- 迁移输入契约是显式看板快照 `agentterm-board-snapshot.json`（`tasks`、`worktrees`、`attempts`、`taskEvents`、`reviewComments`）。单事务迁移并回读数量，原文件与只读归档保留，旧版路径不再回写，显式导出使用 `create_new`。本轮不声称兼容或完整迁移主线旧账本、项目列表或定时任务文件。
- `worktrees.writer_lease_id` 是单 Worktree 写者的权威源，任务上的聚合字段保持为空。租约获取/释放、Steer 与事件上限写入在事务内完成；Coder 必须持有匹配租约，Planner/Reviewer 不能携租约启动或写工作区。
- 任务状态受服务端约束：创建固定从 `Todo` 开始；Coder 从 `Todo/InProgress` 启动，Reviewer 只能从 `InProgress` 启动并进入 `InReview`；只有 `InReview` 能提交 Reviewer 决定，`maxReviewRounds` 到达后转 `Blocked`，只有人工终审进入 `Done`。
- Tauri IPC 接入 SQLite 看板；React 看板展示五列、多 Worktree、租约、Attempt、事件和批注，提供挂载、获取/释放租约、启动 Coder/Reviewer、结构化批注、Reviewer 决定、Steer、人工放行、显式导出和有界轮询。
- `SOUL.md` / `MEMORY.md` 当时已有只读、普通文件、有界读取和项目根边界约束，但尚未接入运行期 Prompt 构造调用方；后续 Phase 3b 已接入 `task_relay`。调度器已有受限 Cron 和通用 `trigger_event` 入口；Git 监听器仍无运行期调用方，`GitEvent` 仍是预留能力。
- 仅新增 Rust 依赖 `rusqlite = 0.32.1`（`bundled`），已登记 `docs/architecture.md`；无新增 npm 依赖。

## 验证状态

本轮 Code Review 整改提交 `42f1980` 的 GitHub Actions run `50250303653` 已通过 macOS `quality` 与 Windows `windows-frontend` 两个 job。仓库纪律要求自动化测试、构建和完整质量检查只在 GitHub Actions 执行；历史通过不覆盖后续提交，最终文档提交仍以 PR #132 当前 SHA 的 workflow 结果为准。

## 下一步

Draft PR [#132](https://github.com/SophiaData/AgentTerm/pull/132) 等待当前整改提交的 GitHub Actions 结果和人工复查。后续若要迁移主线旧数据，需为真实账本、项目和定时任务格式单独定义并验证 adapter；若要启用 Git 自动触发与角色上下文注入，还需补运行期调用方和端到端证据。
