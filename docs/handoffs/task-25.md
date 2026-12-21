# v2.5 第三批：repository / task_relay 模块化与 TaskWorkbench 视图拆分（task-25）

- Base `main` `497fe04c00e7eec2d87e5045326814954e2a5f2a`（PR #154 合并提交）；分支 `feat/v2.5-batch3-repository-task-relay`；Draft PR #155。
- 行数口径：`split("\n").length - 1`（含末尾换行），与 `docs/handoffs/task-22.md` 一致。
- 本批范围：PR #154 复审 2 处极小留债 + `repository.rs` 按表域拆分 + `task_relay.rs` 按职责拆分 + `TaskWorkbench.tsx` 拆纯模型/子视图/回复 hook 与测试。
- 提交（`git log --oneline 497fe04..HEAD`）：`6ac2846` repository 拆分、`b9bc79c` task_relay 拆分、`a151fc7` togglePolicy 留债、`5518c3e` TaskWorkbench 拆分、`799d931` TaskCard 模型/渲染测试；文档提交见 PR。
- 断点说明：工作子代理在本地完成上述 5 个提交后以 `UNKNOWN` 退出；lead 核对工作树干净、HEAD `799d931`，恢复 push 分支、开 Draft PR 并等待 CI。`task-25` 的 handoff 与 PR body 由 lead 在断点后续完。

## 1. togglePolicy 留债收口（`a151fc7`）

- `src/board/useWorkflowWorkspace.ts`（573 行）：`const key = ...` 移到 `if (policyBusyRef.current || policyBusy) return;` 之后，同帧被拦截的点击不再分配 key。
- `if (pendingPolicyRef.current === optimistic) pendingPolicyRef.current = null;` 移入 `finally`，与 `policyBusyRef.current = false` 对称；成功/失败 settle 的 `guard.active` 路径不再负责 ref 清理。

## 2. `repository.rs` 按表域拆分（`6ac2846`）

`crates/agentterm-core/src/repository.rs` 2909 行 → `repository/` 下 8 个文件（合计 3018 行，含新增模块边界/导入/测试文件头）：

| 文件                      | 行数 | 职责                                                                                                 |
| ------------------------- | ---: | ---------------------------------------------------------------------------------------------------- |
| `repository/mod.rs`       |  357 | SQLite repository 公共契约（错误、记录类型、trait、handle）、共享事务 helper、状态 codec、子模块声明 |
| `repository/store.rs`     |  108 | 连接/connection guard、schema、角色上下文                                                            |
| `repository/board.rs`     |  187 | task / worktree / lease / attempt 写入                                                               |
| `repository/review.rs`    |  200 | events / comments 与 review / human decisions                                                        |
| `repository/snapshot.rs`  |  138 | read model 与 export                                                                                 |
| `repository/workflow.rs`  |  751 | workflow graph 持久化与 codecs                                                                       |
| `repository/migration.rs` |  449 | legacy JSON import/migration                                                                         |
| `repository/tests.rs`     |  828 | 既有测试（随模块移动）                                                                               |

- 提交说明称函数体不变、仅按表域搬移并保持 helpers module-private；保留 SQLite 事务边界与锁语义。工作子代理在 `UNKNOWN` 前未留下逐行归一化证明；等价性以独立复审为准。

## 3. `task_relay.rs` 按职责拆分（`b9bc79c`）

`src-tauri/src/task_relay.rs` 2781 行 → `task_relay/` 下 8 个文件（合计 2871 行，含新增模块边界/导入/测试文件头）：

| 文件                     | 行数 | 职责                                                          |
| ------------------------ | ---: | ------------------------------------------------------------- |
| `task_relay/mod.rs`      |   35 | 模块声明与总览（声明原生 relay 仍为受控/未启用前端 dispatch） |
| `task_relay/model.rs`    |  108 | wire / record contract                                        |
| `task_relay/protocol.rs` |  115 | prompt / report validation                                    |
| `task_relay/cli.rs`      |   92 | adapter resolution 与 process specs                           |
| `task_relay/recovery.rs` |  221 | recovery assessment 与 ledger phases                          |
| `task_relay/team.rs`     |  325 | planner / agent / reviewer flow                               |
| `task_relay/runner.rs`   |  342 | single-dispatch execution                                     |
| `task_relay/tests.rs`    | 1633 | 既有测试（随模块移动）                                        |

- 提交说明称按职责搬移到子模块、显式导入、helper `pub(super)`，item bodies unchanged。同类风险：真实子进程/恢复路径；未新增 handler 行为。

## 4. `TaskWorkbench.tsx` 视图/模型拆分（`5518c3e`）与测试（`799d931`）

`src/TaskWorkbench.tsx` 1892 → 566 行；新增：

| 文件                         | 行数 | 职责                                                                                                                                                                 |
| ---------------------------- | ---: | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `src/TaskCard.tsx`           |  786 | 任务卡视图（memo 边界）及任务卡操作                                                                                                                                  |
| `src/taskCardModel.ts`       |  174 | 任务卡纯派生模型（`taskCardModel` 等）与能力/回复门控                                                                                                                |
| `src/PlanForm.tsx`           |  180 | 计划表单子视图                                                                                                                                                       |
| `src/QueueList.tsx`          |  187 | 队列列表子视图                                                                                                                                                       |
| `src/TeamReplyForm.tsx`      |   90 | 团队回复表单边界                                                                                                                                                     |
| `src/useTeamReply.ts`        |   82 | 回复状态/操作 hook                                                                                                                                                   |
| `src/taskCardModel.test.ts`  |  208 | 新增 5 条模型单测（无 active task 返回 null、reservation-only 能力不编造 plan、待验证只读、team assignment/order/reply gate、bound Claude session 不匹配时禁止回复） |
| `src/taskCard.memo.test.tsx` |  190 | 新增 3 条 memo/渲染测试（草稿/提交回复不触发 TaskCard commit 渲染、props 未变跳过 TaskCardView 但 busy 变化会渲染、热子视图导出 React.memo 边界）                    |

- `TaskWorkbench.tsx` 保留工作台协调入口，复用抽出的模型/表单/队列/任务卡/hook。
- 渲染计数测试通过计数 committed TaskCardView 检查 memo 边界；未做 React Profiler 基准，不量化 fps。

## 5. 验证记录

- GitHub Actions Project quality run `50713054424`，head `799d931125a9c4f24be02c2db6c8889db60888b6`：`changes`、`frontend`、`rust-windows`、`quality (macos-latest)` 四项均 success。
- 本轮 lead 恢复时 E 盘空间紧张，未在本地重新跑全量 `cargo test --workspace` / `pnpm test` / `pnpm build`；本地全量由 CI 承担。已清理第三批 worktree 的 `target` 构建缓存（非源码）。
- 本 handoff 为断点续写，未伪造本地测试数或逐行等价数字；后续复审若发现缺陷会以追加修复提交和更新记录。

## 6. 未做 / 后续排序

- 未实施：`acp.rs`、`task_commands.rs`、`App.tsx` hooks、`AcpComposer.tsx`、`workflow_runtime` 其余子模块、全仓 `let _ =` 129 处逐条审计、真实 React Profiler 基准；`repository`/`task_relay` 的结构搬移仍需独立复审做逐行等价核验。
- 先前复审记录的低危留债仍在：`retained_lease_pause` 测试的 sleep 窗口、`restore_env` 缺 RAII、临时目录清理、`<WorktreeOverview>` 的 `?? []` 等（不属于本批新增）。
- 下一批候选：排序 #7 `acp.rs` 或 #8 `task_commands.rs`、排序 #10 `App.tsx`，再收其余热路径与性能基准。
