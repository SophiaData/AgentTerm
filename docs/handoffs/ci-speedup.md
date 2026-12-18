# CI 质量门提速交接

- 分支：`chore/ci-speedup`
- 基线：`origin/main` `9b72495260c6059a314c939617c4269c25ee25ca`
- 范围：缩短 PR 质量门墙钟时间；保持全部测试、安全边界和 Windows/macOS 平台覆盖语义。

## 改动

- `Swatinem/rust-cache` 改为缓存根 Cargo workspace `. -> target`。
- 质量工作流拆成 `frontend`（Ubuntu）、`rust-windows`（Windows）和按路径触发的 `quality (macos-latest)`；`changes` job 识别 Rust、Cargo 与质量工作流变更，`push main` / `workflow_dispatch` 始终运行 macOS。
- `project-policy.json` 将四个 crate 的 12 个 Cargo 调用合并为 workspace 级 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` 和 `cargo test --workspace`；TUI release 构建只留在 `packages.yml`。
- `pnpm check:frontend` 只执行 Python/JS 契约、格式化、lint、typecheck、Vitest 与构建；`pnpm check:rust` 只执行 workspace Cargo 检查；无参数的 `pnpm check` 继续执行全部质量门。
- Vitest 恢复默认文件隔离并行，Rust 移除全局 `RUST_TEST_THREADS=1`；两处修改进程环境变量的测试各自使用测试内互斥锁。

## 验证边界

完整执行以 GitHub Actions 当前 PR 结果为准，不在本地运行测试、typecheck、lint、Clippy 或构建。PR 描述需记录改动前后各 job 实际耗时；未完成的 job 不计作通过。

## 实测结果

- 最终代码候选 `f5c24ec` 的 run `50283670429` 全绿：`frontend` 53 秒、`rust-windows` 2 分 16 秒、`quality (macos-latest)` 2 分 34 秒；整条 run 2 分 49 秒。
- 同一仓库合并基线 `9b72495` 的 run `50279068800` 全绿：`windows-frontend` 8 分 58 秒、`quality (macos-latest)` 7 分 42 秒；整条 run 17 分 47 秒。串行并发隔离测试在移除全局线程限制后暴露并修复了 TUI 临时路径碰撞。
- Vitest 292 项通过；Rust workspace 检查覆盖 Tauri 324 项通过/4 项忽略、TUI 20 项、`agenttermd` 15 项、`agentterm-core` 19 项。Windows 同时恢复构建并上传前端 artifact。
