# v2.5 第六批 Part 8 交接：workflow_runtime 测试按场景拆分 + 测试夹具防碰撞 + 项目文档同步

## 基线与 PR

- Base main: `3243139840ce4cc011acfeeae1aa2acd1a918b30`（PR #163 merge；main CI run 50795288535 attempt 2 四项 SUCCESS：attempt 1 的 `quality (macos-latest)` 被 cancelled，`gh run rerun --failed` 后成功）。
- Branch: `refactor/v2.5-batch6-workflow-tests`；Draft PR #164。
- 文档提交前源码验证 CI run：`50799658358`（源码 head `ccbf9a7442ce962e436a5301a4e895a52ae9e227`）：`changes` SUCCESS、`frontend` SUCCESS、`rust-windows` SUCCESS、`quality (macos-latest)` SUCCESS。最终 head 与最终 run 以 PR #164 body 为准。
- 改动范围：`crates/agenttermd/src/workflow_runtime/tests/`（新目录，取代原 `tests.rs`）、`src-tauri/src/autopilot.rs`、`src-tauri/src/worktree.rs`、`docs/tasks.md`、`docs/handoffs/task-34.md`。生产逻辑未改。
- 实施经过：`agentterm-dev` 完成测试拆分（4a78054）、夹具防碰撞（ccbf9a7）与 `docs/tasks.md` 修改并推送 Draft #164；会话中途被 Harness 重启中断，`docs/handoffs/task-34.md` 仅留占位。lead 接手补全本交接文档、提交并依据线上 CI 验收。

## 1. workflow_runtime 测试按场景拆分（4a78054）

原 `crates/agenttermd/src/workflow_runtime/tests.rs`（2475 行、21 个 `#[test]`、131 处 `assert`/`assert_eq`/`assert_ne`）改为 `crates/agenttermd/src/workflow_runtime/tests/` 目录：

| 文件                      | 行数 | 测试数 | 内容                                                                                                                                 |
| ------------------------- | ---: | -----: | ------------------------------------------------------------------------------------------------------------------------------------ |
| `tests/mod.rs`            |    8 |      0 | 声明 `common` / `parsing` / `rate_limit` / `review_loop` / `unattended` / `worker_control` 与 `#[cfg(windows)] mod batch_agent;`     |
| `tests/common.rs`         |  126 |      0 | 共享 helper：`backoff_fixture`、`backoff_context`、`restore_env`（3 个 helper，`pub(super)` 供子模块使用）                           |
| `tests/parsing.rs`        |   85 |      4 | retry-after 解析、review envelope 校验、有界输出尾部保留、approval gate 请求有界化与转义                                             |
| `tests/batch_agent.rs`    |  104 |      2 | `#[cfg(windows)]`：批处理 Agent 经 cmd 启动与 prompt 参数转义                                                                        |
| `tests/review_loop.rs`    |  411 |      2 | 真实 review loop 三轮回退暂停、无效 reviewer 输出耗尽修复预算后暂停                                                                  |
| `tests/rate_limit.rs`     |  583 |      3 | coder 速率限制退避计数与成功清零、等待退避的 deadline/租约/停止唤醒、首轮限流重试保持初始指令                                        |
| `tests/worker_control.rs` |  684 |      5 | wait_worker wall-clock 截止、interrupt/steer 终止并重启同一 run、高危写命令审批后恢复、中毒的子进程锁仍保留登记、关闭后返回 Stopping |
| `tests/unattended.rs`     |  513 |      5 | unattended 无审批门禁时 fail closed、coder/reviewer 环境剥离发布凭据、空 gate 目录清理、retained lease 暂停不记录迟到结果            |
| 合计                      | 2514 |     21 | 测试数与断言数与原 `tests.rs` 一致（21 tests / 131 asserts）                                                                         |

- 测试函数整体搬移：逐函数仅去掉模块限定/共享可见性差异后文本一致；断言未删减、未弱化；没有改生产逻辑。
- 拆分后 `workflow_runtime/mod.rs` 的 `#[cfg(test)] mod tests;` 挂载不变（Rust 自动解析到 `tests/mod.rs`）。
- 子模块通过 `use crate::workflow_runtime as runtime` 等显式路径引用运行时符号与 `common` helper。

## 2. 测试临时目录防碰撞（ccbf9a7）

- `src-tauri/src/autopilot.rs`（tests 模块）：新增 `static TEST_TEMP_SEQ: AtomicUsize` 与 `TempDir` 夹具（`pid + nanos + seq` 命名、`std::fs::create_dir` 独占创建、`Drop` 自动 `remove_dir_all`）。`temp_project` 改为返回 `(TempDir, ProjectStore, project)`；原 `other` 目录（仅 `process::id()`，并发碰撞风险）改为 `TempDir::new("unregistered")`；原 `root`（`process::id()+nanos`）改为 `TempDir::new("bound")`，并移除测试末尾的手工 `remove_dir_all`（由 Drop 负责）。
- `src-tauri/src/worktree.rs`（tests 模块）：test 模块新增 `AtomicUsize`/`Ordering` 与 `static TEST_TEMP_SEQ`，测试辅助 `TempDir::new` 的临时目录名在保留 `pid + nanos` 基础上追加递增序号。生产路径的 `METADATA_TEMP_SEQUENCE` + `create_new(true)`（`worktree.rs:19,627`）保持不动。

## 3. 文档同步

- 更新 `docs/tasks.md`：日期改为 2026-12-21；状态表补入 PR #144、v2.5 模块拆分（PR #153–#163）与 v2.5 第六批（复审前）行；Phase 3/4 的历史叙述更新为已合入能力；「唯一下一项」改为全仓 Rust 生产路径 `let _ =` 分级审计。
- 新增本文件 `docs/handoffs/task-34.md`。
- 已检查 `README.md` 与 `CLAUDE.md`：无 `workflow_runtime`、`v2.5` 或阶段状态引用（0 匹配），无需同步修改；其余 `docs/` 命中仅历史 handoff/task-log 记录，不改历史。

## CI 证据（线上 GitHub Actions）

- 源码验证 run https://github.com/SophiaData/AgentTerm/actions/runs/50799658358（head `ccbf9a7`，attempt 1）：`changes` SUCCESS、`frontend` SUCCESS、`rust-windows` SUCCESS、`quality (macos-latest)` SUCCESS。该 run 已包含 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` 与 `cargo test --workspace`（`pnpm check:rust`）。
- 最终文档提交会触发新的 run；最终 head 与四项结果以 PR #164 body 为准（本 PR 触及 `crates/` 与 `src-tauri/`，四项 job 均实际运行，无 skipped 门控）。

## 验证边界与未完成项

- 本地仅源码/文档阅读与编辑、git/gh 与只读统计；未在本机运行任何 cargo/rustfmt/clippy/test/build 或依赖安装，未生成 `target/`、`node_modules/`、`dist/`。所有编译、格式、lint、测试均只依据线上 GitHub Actions CI 日志。
- 未做真实桌面手工验证；未进行 React Profiler 真实桌面基准；未做全仓 Rust 生产路径 `let _ =` 分级审计（约 127 处，src-tauri 58 / crates 58 / agentterm-tui 11）与对应修复；未改任何生产逻辑或行为。
- 本 PR 不宣告 v2.5 或整个项目已完成。
