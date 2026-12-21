# v2.5 第九批 Part 11 交接：TD-4 会话停止/退出与绑定竞态、TD-5 面板冗余拷贝与 PR #166 复审遗留

负责人 `lead`（派发时 `agentterm-dev` 为 QUOTA/HTTP 429、`agentterm-dev-ds` 为 NO_ADAPTER，由 lead 直接实施）。分支 `fix/v2.5-batch9-td4-td5-hardening`。

## 基线与线上证据

- 前置：PR #166 已合入 `main`（merge `dfbae353f6103e7ab1f0edc9a361b647832b0ddf`）；main CI run 50827668572 attempt 2 四项 SUCCESS（attempt 1 的 quality (macos-latest) 在既有 `task_commands::tests::live_owner_unknown_identity_and_dispatched_tasks_stay_occupied` 的 `LockUnavailable` 失败，`gh run rerun --failed` 后通过）。
- Draft PR [#167](https://github.com/SophiaData/AgentTerm/pull/167)。
- 源码提交：`0b2e6f7` fix(sessions): serialize task binding with exit and keep explicit ACP stop reasons（10 files，+344/-82）；`1a1e66f` style: wrap the exited-session binding regression call（仅 fmt）。
- 源码验证：run [50833327526](https://github.com/SophiaData/AgentTerm/actions/runs/50833327526)（head `1a1e66f`）—— changes / frontend / rust-windows / quality (macos-latest) 四项 SUCCESS；0 skipped。
- CI 历史：50832074854（`0b2e6f7`）changes/frontend SUCCESS，rust-windows 与 quality 在 `cargo fmt --all -- --check` 失败（`src-tauri/src/sessions/mod.rs:3372` 一处调用需断行）→ `1a1e66f`。
- 计数（`1a1e66f`）：Windows 546 passed / 6 ignored、macOS 552 passed / 6 ignored（均较 PR #166 基线 +4 passed，ignored 不变）；frontend 57 files / 548 tests（较基线 +1）。
- 文档提交单独一次；最终 head 与最终 run 见 PR #167。

## 改动

### TD-4：显式停止原因不再被退出监听覆盖（ACP）

- `src-tauri/src/acp/session.rs:46,193-203`：`AcpSessionHandle` 新增 `stop_reason: Arc<Mutex<Option<String>>>` 与 `request_stop(reason)`（保留第一条显式原因）。
- `src-tauri/src/acp/process.rs:208,258,291`：reader 线程在子进程退出后先用 `stop_reason` 槽中的显式原因替换由退出状态得到的自然原因，再写入 `snapshot.exit_reason` 并交给 on_exit。`src-tauri/src/sessions/mod.rs:1306` 的 `stop_with_reason` 在 `terminate()` 前调用 `request_stop(reason)`。
- 结果：ACP 显式停止 / 应用退出时，即使 reader 的 on_exit 先写历史 End，记录原因仍是「已停止」/「应用退出」；历史 End 的首次胜出与输出字节统计逻辑不变。PTY 路径原本已有 `stop_reason` 共享。

### TD-4：任务绑定与会话退出原子化

- `src-tauri/src/sessions/mod.rs:1058`：`SessionManager::with_live_session(session_id, write)` 在会话注册表锁（PTY `sessions` 或 ACP `acp_sessions`）内执行 `write`。退出回调在同一边注册表锁下移除会话（PTY watcher 的 `sessions_guard.remove`；ACP on_exit 的 `acp_sessions_exit.lock().remove`），所以存活复核与持久化绑定之间无法插入退出。
- `src-tauri/src/task_commands/commands.rs:201,238`：`associate_task_session` 与 `reassociate_task_session_after_recovery` 的复核 + 写入改用 `with_live_session` 闭包；外部 IPC 参数与返回不变。

### TD-5

- 定时面板：核实已使用单个 `scheduled_tasks_snapshot` IPC（`src/schedule/ScheduledTasks.tsx:54`）和后端 `Scheduler::snapshot_generic` 的单锁快照（`src-tauri/src/scheduled_tasks/mod.rs:209`）。
- 文件面板：`src/files/ProjectFiles.tsx:110` 抽出 `filterFileBrowserState(state, normalizedQuery)`；空查询立即 `return state`（不建 Set、不建过滤副本），有查询时才匹配与过滤。`ProjectFilesView`（`:159`）调用它。

### PR #166 复审遗留

- `crates/agentterm-core/src/automation_store/tests.rs:2172`：`GitIndexLockWorktree` 守卫。Drop 在 Unix 先恢复 `.git` 目录 `0o755` 权限，再 `remove_dir_all` 清理临时目录；3 个测试改用 `fixture.worktree` / `fixture.lock`，Unix 测试删除手工恢复语句。
- `src-tauri/src/acp/session.rs:266`：`warn_acp_emit_failure` 改用 `throttle.lock().unwrap_or_else(std::sync::PoisonError::into_inner)`，poison 后不再永久静默。
- `src-tauri/src/tools.rs:542` 与 `agentterm-tui/src/tools.rs:191`：`ProbeChildGuard` 在断言失败时 kill/wait 阻塞 fixture 子进程；正常路径下析构无副作用。

### 新增 / 调整测试

- `sessions::tests::session_binding_holds_the_registry_lock_across_the_write`（闭包内 `try_lock` 失败，证明注册表锁在写入期间被持有）、`session_binding_refuses_a_session_that_already_exited`（会话移除后返回错误且闭包未执行）。
- `acp::tests::explicit_stop_reason_survives_the_acp_exit_watcher`：新增 `hold` fixture 模式（握手后保持运行直到被杀）；`request_stop("已停止")` + `terminate()` 后从 on_exit 通道收到「已停止」。
- `acp::tests::emit_warning_recovers_a_poisoned_throttle_lock`。
- `src/files/ProjectFiles.test.tsx:79` 的 Vitest：`filterFileBrowserState(state, "")` 与 `state` 为同一引用（`toBe`），有查询时才返回新对象。
- 既有 `stale_git_index_lock_*` 与两处 `stopping_a_version_probe_reaps_the_child` 在 CI 两端通过。

## 文档同步

- `docs/tasks.md`：第八批改为已合入（PR #166，`dfbae35`）；新增「v2.5 第九批 复审前」；唯一下一项仍为真实桌面采集 React Profiler 性能基准（需手工采样）。
- `docs/tech-debt.md`：TD-4、TD-5 状态改为「已清」并写明当前保护措施。
- `docs/handoffs/task-37.md` 即本文件。已核对 README.md、CLAUDE.md、docs/architecture.md、docs/workflow.md、docs/testing.md：未发现与本轮改动冲突，无需改写。

## 验证边界与后续

- 本地只做源码/文档阅读编辑、git/gh 与已有 Prettier；未运行 cargo/rustc/rustfmt/clippy/pnpm/npm/test/build 或依赖安装；未生成 target/node_modules/dist。全部验证依据线上 GitHub Actions CI。
- 未做真实桌面手工验证；未采集 React Profiler 真实桌面性能基准；未穷举所有并发调度时序。`with_live_session` 的锁内写入包含一次有界的小 JSON 文件追加。
- TD-4 / TD-5 已清；TD-1 / TD-2 仍需外部条件（未变）。不宣称 v2.5 或整个项目完成。
