# UI v2.0 设计系统与五区壳层交接

- 负责人：Codex（当前会话）
- 分支：`feat/ui-v2-design-system-shell`
- 基准：`main` / `0bcd87570448c9f5bad4aa5d8a33d34b6ab43b22`
- 修改范围：`docs/design-system.md`、`src/theme.ts`、`src/styles.css`、前端应用壳层与直接相关的前端测试。
- 明确不做：Rust 后端、数据库 Schema、Rust 依赖、生产发布与合并。

## 已完成

- 已将 `docs/design-system.md` 升级为 v2.0，固化审美、五区、固定尺寸、3 档断点、5 套 Token、字体、滚动条和非快乐路径。
- 已完成 Obsidian / Paper Light / Warm Gray / Nord / Forest 主题，并保持 `ThemeId` 与 `THEME_STORAGE_KEY` 兼容。
- 已新增五区 `AppShell`、Command Palette、IME 守卫、Runtime 状态栏、离线重连条、响应式右侧抽屉与 3-Scope 骨架。
- Inbox / Auto 使用说明型空态；Board / Workflow 挂载现有看板与工作流图；Threads 保留会话、文件与 Worktree Diff。
- 旧多胶囊顶栏和右栏 `TaskWorkbench` 已移除。

## 验证

- 前端：`pnpm format:check`、`pnpm typecheck`、`pnpm lint`、`pnpm exec vitest run --maxWorkers=1`（33 文件 / 321 项）、`pnpm build` 均通过。
- Rust：`cargo check -j 1` 通过；`cargo test --workspace -j 1` 通过（324 + 23 + 18 + 18，4 个本地子进程夹具 ignored）。
- EgoLite 独立任务空间：1280 / 1440 / 1920 均无页面横向溢出，`rail=56px`、`topbar=40px`、`statusbar=30px`；5 套主题几何一致，`layout-shift` 累计值 `0`。
- 已知问题：完整并发 `pnpm test` 与 Rust 默认 debug 测试会触发 Windows 页面文件/LLVM 内存不足，已用单 worker / 关闭 test debuginfo 成功复验；`cargo clippy -D warnings` 命中未改动 `crates/agenttermd/src/cli.rs:219` 的既有 `chunks_exact_to_as_chunks` 风格 lint。

## 边界

- 未修改 Rust 后端、数据库 Schema、`Cargo.toml` / `Cargo.lock`、`package.json` / `pnpm-lock.yaml`，未新增依赖。
- 未执行合并、发布或生产写入；PR 仅创建为 Draft。
