# v2.5 第四批 Part4 交接：project_files 测试夹具碰撞 + Rust let _= 首批审计

## 基线与 PR

- Base main: `0f4951728850f66b8d46edf5c87d226ee0113b62`（PR #159 合并；main CI run `50765213500` 四项 SUCCESS）。
- Branch: `feat/v2.5-batch4-runtime-hardening`；Draft PR: #160。
- 源码/测试 head: `d8eb000090c8f12efdf13fd26a3a88d930c83008`；该 head 的线上 CI run `50766620250` 四项 SUCCESS（changes / frontend / rust-windows / quality (macos-latest)）。frontend 日志：Test Files 49 passed、Tests 462 passed；rust-windows 各 crate test result ok（含 project_files::tests 与 workflow_runtime::tests）。
- 前一 run `50766197973`（head 54b33c0）的 rust-windows 与 quality 仅因 `clippy::collapsible_if` 在 worker.rs 报错；d8eb000 按线上建议折叠为 `&& let Err(error) = ...` 后全绿。
- 此 handoff 文档单独提交；最终 head 与对应 CI run 以 PR #160 body 为准。
- 过程：agentterm-dev 因 QUOTA(HTTP 429)、agentterm-dev-ds 因 NO_ADAPTER 未产出任何改动；由 lead 接手实现、提交并仅通过线上 CI 验证。

## P0：project_files 测试临时目录碰撞

文件：`src-tauri/src/project_files.rs:290-312`（tests 模块）。

- 原 `Fixture::new()` 用 pid + SystemTime nanos 拼成 `agentterm-files-{pid}-{nanos}`，随后 `fs::create_dir(&path).unwrap()`；Windows 并发测试下时钟粒度不足会触发 `AlreadyExists` panic（PR #159 首轮 CI run 50758168727 的 rust-windows 曾出现）。
- 现 tests 模块增加 `static NEXT_FIXTURE_ID: AtomicUsize = AtomicUsize::new(0);`，`Fixture::new()` 先取 `let sequence = NEXT_FIXTURE_ID.fetch_add(1, Ordering::Relaxed);`，目录名改为 `agentterm-files-{pid}-{nanos}-{seq}`。
- `fs::create_dir(&path).unwrap()` 与 Drop 的删除保持，生产逻辑未改。
- 验证边界：仅线上编译与既有测试通过覆盖；偶发并发碰撞无法本地复现，未加专门构造碰撞的回归单测。

## P1：Rust let _= 首批审计与收口

范围（合计 72 处）：`crates/agenttermd/src/workflow_runtime/` 30 处（driver.rs 10、approval_gate.rs 8、mod.rs 5、worker.rs 2、tests.rs 5）；`src-tauri/src/schedule_mcp.rs` 18 处；`src-tauri/src/sessions/mod.rs` 14 处；`src-tauri/src/task_process.rs` 10 处。

方法：只读源码逐条看上下文，分为“有意忽略”（临时文件/目录/shim 的 best-effort 清理、socket/事件/通道通知、进程收尾、测试辅助等，保持 `let _ =`）与“真实吞错”（状态转换/运行时记录失败被静默丢弃，补最小告警）。只改 workflow_runtime 生产代码中 6 处真实吞错：把 `let _ =` 改为 `if let Err(error)` 并用 `eprintln!` 记录 `error.code`；不改变返回值、调用参数、pause 的尝试逻辑或状态机。

### 每文件统计

| 文件                                                      | 原 let _= | 收口 | 保留 | 保留行号（d8eb000）                                                                       |
| --------------------------------------------------------- | --------: | ---: | ---: | ----------------------------------------------------------------------------------------- |
| `crates/agenttermd/src/workflow_runtime/driver.rs`        |        10 |    2 |    8 | 19, 21, 63, 67, 72, 86, 95, 300                                                           |
| `crates/agenttermd/src/workflow_runtime/approval_gate.rs` |         8 |    0 |    8 | 220, 222, 226, 230, 247, 248, 249, 250                                                    |
| `crates/agenttermd/src/workflow_runtime/mod.rs`           |         5 |    3 |    2 | 145, 199                                                                                  |
| `crates/agenttermd/src/workflow_runtime/worker.rs`        |         2 |    1 |    1 | 125                                                                                       |
| `crates/agenttermd/src/workflow_runtime/tests.rs`         |         5 |    0 |    5 | 64, 88, 89, 2208, 2229                                                                    |
| `src-tauri/src/schedule_mcp.rs`                           |        18 |    0 |   18 | 150, 250, 251, 255, 260, 268, 274, 282, 288, 297, 306, 311, 318, 502, 857, 938, 982, 1221 |
| `src-tauri/src/sessions/mod.rs`                           |        14 |    0 |   14 | 234, 721, 768, 983, 1864, 2011, 2368, 2400, 2401, 2482, 2644, 2876, 3083, 3315            |
| `src-tauri/src/task_process.rs`                           |        10 |    0 |   10 | 155, 174, 235, 330, 368, 391, 432, 435, 942, 959                                          |
| 合计                                                      |        72 |    6 |   66 | —                                                                                         |

### 收口明细（6 处）

1. `driver.rs:209-214`：coder 成功且 `rate_limit_attempts > 0` 时清 provider 限流记录，原 `let _ = clear_provider_rate_limit(provider_label("coder"))`；现 Err 时 `eprintln!("AgentTerm coder rate-limit clear failed: {}", error.code)`。理由：运行时持久化的冷却记录清除失败此前无可观测性，可能残留旧限流状态影响后续重试。
2. `driver.rs:400-405`：reviewer 同路径，`eprintln!("AgentTerm reviewer rate-limit clear failed: {}", error.code)`。
3. `mod.rs:144`：`attach_lease_child` 失败后的暂停，原 `let _ = service.pause_running_workflow(... "LEASE_ATTACH_FAILED")`；现调用已有 `pause(&context, context.lease_epoch, "LEASE_ATTACH_FAILED")` helper（driver.rs:484），其失败会 `eprintln!("AgentTerm internal pause skipped (LEASE_ATTACH_FAILED): {}", error.code)`，调用参数一致。理由：租约附加失败后的暂停写失败不应完全静默。
4. `mod.rs:200-209`：`handle_thread_start_failure` 在确认子进程已停后 `pause_running_workflow(... "CODER_THREAD_START_FAILED")`；Err 时 `eprintln!("AgentTerm internal pause skipped (CODER_THREAD_START_FAILED): {}", error.code)`。
5. `mod.rs:287-294`：`fail_start` 的暂停 `pause_running_workflow(run.id, lease_epoch, "CODER_START_FAILED")`；Err 时 `eprintln!("AgentTerm internal pause skipped (CODER_START_FAILED): {}", error.code)`。
6. `worker.rs:331-354`：approval gate 请求创建失败时暂停，`pause_running_workflow(... "APPROVAL_REQUEST_FAILED")` 的 Err 现在 `eprintln!("AgentTerm internal pause skipped (APPROVAL_REQUEST_FAILED): {}", error.code)`；按 clippy 建议与前一条件合并为 `&& let Err(error) = ...`。

### 保留理由（66 处）

- 临时文件/目录/shim 的 best-effort 清理：driver.rs 8 处（19/21 为 Drop 中删 stderr 与 git 临时 worktree；63/67/72/86/95/300 为删临时 stderr 文件）；approval_gate.rs 8 处（shim/pre-push/request 文件/use 文件与空目录）；mod.rs 145/199 与 worker.rs 125（stderr 文件）；workflow_runtime/tests.rs 64/88/89；schedule_mcp.rs 857；sessions/mod.rs 2368/2400/2401/2644/3083/3315；task_process.rs 942/959（测试夹具 stdout 写入）。
- 网络/事件/通道的 best-effort 通知：schedule_mcp.rs 12 处 HTTP 回包 write_response/write_json_response（客户端可能已断开）、250/251/938/982 socket 超时设置、502 app.emit；sessions/mod.rs 234 reply.send、721/768/983 Tauri app.emit；task_process.rs 235 sender.send、368 input_tx.send、391 output_tx.send。
- 进程收尾/结果已由后续状态覆盖：task_process.rs 155/330 在 attach 失败后 child.kill（随后 reap 的返回值决定 Start 或 StopUnconfirmed）；174 scope.stop 丢弃后立即返回 StopUnconfirmed；432/435 thread join（receive 超时/断连已用 is_err 判定失败）。
- 测试辅助：workflow_runtime/tests.rs 2208/2229（spawn 结果与 terminate 返回值）、sessions/mod.rs 1864（drop 时 send）、2011 child.kill、2482 Utf8Stream.push 的返回值（测试刻意只看 finish 的截断尾）、2876 stop_all；schedule_mcp.rs 1221；task_process.rs 942/959。

## 验证边界

- 本地仅源码阅读/编辑、已有 rustfmt 格式化、git/gh 与只读文本统计（Node/read）；未本地安装依赖、运行构建、类型检查、测试或 clippy；未做真实桌面手测；无 target/node_modules/dist 等缓存。
- 全部验证走线上 GitHub Actions：run 50766620250（d8eb000）四项 SUCCESS；run 50766197973（54b33c0）失败后仅按线上 --log-failed 的 clippy 建议修复再推。
- 6 处告警日志是纯可观测性增补（不改控制流/返回值），未新增专门的 stderr 断言单测；由 CI 既有测试与编译覆盖。

## 未完成项（留待后续）

- 其余 Rust let _= 模块（全仓其余约 116 处；本批仅审 72 处）。
- `src/App.tsx`（1,856 行，分 2–3 个小 PR 等价拆解：先抽更新流程 L301-515 与抽屉/侧栏状态 hook，再拆大块 JSX）。
- `crates/agenttermd/src/workflow_runtime/tests.rs`（2,475 行，按场景拆分）。
- React Profiler 真实桌面性能基准。
- 本批不宣称 v2.5 或整个项目已完成。
