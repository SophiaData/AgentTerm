# v2.5 第十批 Part 12 交接：task_commands 测试夹具 LockUnavailable 碰撞根治、ACP stop_reason 失败回滚与 ACP 分支回归

负责人 `lead`（派发时 `agentterm-dev` 为 QUOTA/HTTP 429、`agentterm-dev-ds` 为 NO_ADAPTER，由 lead 直接实施）。分支 `fix/v2.5-batch10-ci-flake-and-acp-stop-rollback`。

## 基线与线上证据

- 前置：PR #167 已合入 `main`（merge `53c82a745a12b5f05d1569d2a25fe1c38c1f346b`）；main CI run 50838747771 attempt 1 四项 SUCCESS。
- Draft PR [#168](https://github.com/SophiaData/AgentTerm/pull/168)。
- 源码提交：`8ef4d1e` fix(tests): isolate task_commands fixtures and roll back failed ACP stops（5 files，+245/-31）；`5cb9b0a` fix(tests): use a raw path literal in the rollback fixture；`9c07e22` style: apply rustfmt to the rollback fixture。
- 源码验证：run [50843634450](https://github.com/SophiaData/AgentTerm/actions/runs/50843634450)（head `9c07e22`）attempt 1：changes / frontend / rust-windows SUCCESS，quality (macos-latest) 排队被 cancelled → `gh run rerun --failed` → attempt 2 四项 SUCCESS，0 skipped。
- CI 历史：50841935766（`8ef4d1e`）changes / frontend SUCCESS，rust-windows 编译失败（新测试的路径字面量是无效转义 `E:\AgentTerm`）、quality (macos-latest) 为 cancelled（非编译失败）→ `5cb9b0a` 改 raw string `r"E:\AgentTerm"`；50843157679（`5cb9b0a`）changes / frontend SUCCESS，rust-windows 与 quality (macos-latest) 在 `cargo fmt --all -- --check` 失败（`dummy_child` 链式调用应合并起行）→ `9c07e22`。
- 计数（`9c07e22`）：Windows 548 passed / 6 ignored、macOS 554 passed / 6 ignored（均较 PR #167 基线 +2 passed，ignored 不变）；frontend 57 files / 549 tests（+1）。
- 文档提交单独一次；最终 head 与最终 run 见 PR #168。

## LockUnavailable flake 根因与修复

- 根因：`TaskLedgerState::default()`（`src-tauri/src/task_commands/state.rs:19-35`）的 `owner_id` 是 `{pid}-{SystemTime nanos}`；`task_commands/tests.rs` 的 `configured()` 曾用 `workbench-command-{owner_id}` 作目录名，两个测试在同一时钟刻度创建 state 时会得到同一目录和同一 `ledger.log`。`Ledger::initialize()` 经 `operation_guard(true)` → `lock(&guard)` → `codec.rs:26` 的 `file.try_lock()`（无重试），重叠时立即返回 `LedgerError::LockUnavailable`；main run 50827668572 attempt 1 的 quality job 当时在 `task_commands/tests.rs:58` 的 `initialize().unwrap()` 以此失败。
- 修复：`src-tauri/src/task_commands/tests.rs:52-86` 新增进程级 `WORKBENCH_FIXTURE_SEQUENCE: AtomicUsize` 与 `WorkbenchFixture(PathBuf)`（`Drop` 做 `remove_dir_all`）；`configured()` 的目录名改为 `workbench-command-{pid}-{nanos}-{seq}` 并返回 `(WorkbenchFixture, TaskLedgerState, ProjectStore, String)`。19 个调用点绑定为 `_workdir`。没有用 sleep 或重试掩盖。
- 同模块其他临时路径已排查：`agentterm-config-test-{owner_id}.log` 只用于 `configure()` 的路径校验（不创建、不加锁）；`agentterm-missing-{owner_id}` 只有 `assert!(!root.exists())`；`controlled_dispatch_fixture` 的 `temp_dir()` 仅作为项目路径字符串。均不写文件，无同类锁碰撞。

## ACP stop_reason 失败回滚对称性（PR #167 复审中危）

- `src-tauri/src/acp/session.rs:195-228`：`request_stop(&self, reason) -> bool` 返回本次是否写入；新增 `clear_stop_reason()` 与 `terminate_with_reason(reason)`（先 request_stop → terminate；terminate 失败且本次写入时 clear 后返回 Err），与 PTY 分支的 marked_stop 回滚（sessions/mod.rs:1325-1349）对称。
- `src-tauri/src/sessions/mod.rs:1306`：`stop_with_reason` 的 ACP 分支改为 `acp_session.terminate_with_reason(reason)?`。

## 新增 / 调整测试

- `acp::tests::failed_acp_terminate_rolls_back_the_stop_reason`（acp/tests.rs:940）：构造 handle 后让线程持 child 锁并 panic 使 mutex poisoned，`terminate_with_reason("已停止")` 返回 Err → `stop_reason` 为 None；并断言 request_stop 首次 true、二次 false、clear 后可再次写入。
- `sessions::tests::session_binding_covers_acp_sessions_under_the_registry_lock`（sessions/mod.rs:3390）：用 `AGENTTERM_ACP_TEST_MODE=hold` 启动 fixture 并插入 `acp_sessions`；闭包内断言 `acp_sessions.try_lock().is_err()`；移除后 `with_live_session` 返回 Err。
- `acp/tests.rs:846`：`AcpStopGuard` 让 `explicit_stop_reason_survives_the_acp_exit_watcher` 在 panic 时 terminate 句柄。
- `src/files/ProjectFiles.dom.test.tsx:47`：空白查询（`"   "`）仍显示 README.md，不出现「已加载范围无匹配」或「搜索仅覆盖已加载目录」提示。

## 文档同步

- `docs/tasks.md`：第九批已合入（PR #167，`53c82a7`）；新增「v2.5 第十批 复审前」；唯一下一项仍为真实桌面 React Profiler 性能基准。
- `docs/tech-debt.md`：本轮无新债务条目，TD-4 / TD-5 保持已清，未改。
- `docs/handoffs/task-38.md` 即本文件。已核对 README.md、CLAUDE.md、docs/architecture.md、docs/workflow.md、docs/testing.md、docs/tech-debt.md：无冲突，无需改写。

## 验证边界与后续

- 本地只做源码/文档阅读编辑、git/gh 与已有 Prettier；未运行 cargo/rustc/rustfmt/clippy/pnpm/npm/test/build 或依赖安装；无 target/node_modules/dist。全部验证依据线上 GitHub Actions CI。
- flake 的根因判断来自代码路径与已观察到的 `LockUnavailable`：`owner_id` 粒度是时钟刻度且夹具路径直接复用它，`try_lock` 单次失败即报错；未在本机复现（本地不运行测试）。修复后由 CI 证明新夹具可用。
- 未做真实桌面手工验证；未采集 React Profiler 真实桌面性能基准。不宣称 v2.5 或整个项目完成。
