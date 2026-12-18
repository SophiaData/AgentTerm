# Phase 3 SQLite 看板与 Bot 评审闭环交接

- 基线：`origin/main` `4cab4d9c3ad289949dc0bb7470b309ae1beb8816`
- 分支：`codex/phase3-board-bots-sqlite`
- 范围：RFC 第 6–7 节的 SQLite WAL 任务域、多 Worktree 看板、单写者租约、Steer、结构化评审和人工终审。
- 明确不含：Phase 2b 的 PTY/ACP 子进程托管迁入 `agenttermd`，以及 Relay、真实移动端/远程 Host 联调。

## 已完成

- `agentterm-core` 新增共享 `SqliteBoardRepository`，启用 WAL、`foreign_keys=ON`、`busy_timeout`，覆盖 `tasks`、`worktrees`、`attempts`、`task_events`、`review_comments`。
- 旧 JSON 在一次事务中迁移，记录五类实体并做回读数量校验；原文件与只读归档保留，旧版路径不再写回；显式导出使用 `create_new`。
- 单 Worktree 写者租约、Coder Steer、Reviewer/Planner 结构化批注、事件有界上限、`maxReviewRounds` 熔断、`Blocked` 人工放行 `Done` 均在 core 约束。
- Tauri IPC 接入 SQLite 看板；React 看板展示五列、Worktree/lease/Attempt/事件/批注，提供挂载、评审、Steer、人工放行和有界轮询。
- 项目根 `SOUL.md` / `MEMORY.md` 仅以只读、普通文件、大小上限和根目录边界读取；不自动改写或读取项目外路径。
- 既有调度器增加受限 Cron 与 Git/事件触发，仍复用审批、并发、输出和超时限额。
- 仅新增 Rust 依赖 `rusqlite = 0.32.1`（`bundled`），已登记 `docs/architecture.md`；无新增 npm 依赖。

## 已验证

- `cargo check -p agentterm-core`：通过。
- `cargo clippy -p agentterm-core -- -D warnings`：通过。
- `cargo test -p agentterm-core`：11 项通过，含 WAL、迁移空/正常/损坏回滚、五类实体回读、重复写入、租约冲突、Steer、评审熔断和人工 Done。
- `cargo check -p agentterm`：通过。
- `pnpm typecheck`、`pnpm lint`：通过。
- `pnpm exec vitest run src/board/BoardPanel.test.tsx`：1 项通过。
- `cargo fmt --all`、`git diff --check`：通过。

GitHub Actions 已完成完整质量门：macOS `quality` 通过（run `50221631752`，7m31s），Windows `windows-frontend` 通过（同 run，10m10s）。该门包含项目契约、Prettier、ESLint、TypeScript、Vitest、Tauri/TUI/daemon Rust fmt/clippy/test/build；未执行真实 CLI 账号、移动端/远程联调或 Phase 2b PTY/ACP 托管迁移。

## 下一步

Draft PR [#132](https://github.com/SophiaData/AgentTerm/pull/132) 已指向 `main`，双平台质量门通过。审阅时重点检查迁移输入 JSON 的实际历史形态、看板 IPC 的人工权限边界和调度 Git 事件的产品接入方。
