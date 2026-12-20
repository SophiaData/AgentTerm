# v2.1 Autopilot foundation 交接

- 负责人：agentterm-dev-ds
- 分支 `feat/v2.1-autopilot-foundation`，基线 `2b30b853`（PR #146 head，叠在 #144/#145 上）；PR #147 保持 Draft，不合并、不发布、不 force push
- 编辑范围：`workflow_runtime` 测试拆分、handoff 项目隔离、RuntimeInspector / ThreadHandoffPanel 尾项、`scheduled_tasks` → `workflow.dispatch` 的受控 Autopilot 桥接、Auto 空间规则台

## 变更范围

### v2.0 尾项

- `workflow_runtime/mod.rs` 2443 → 1083 行，测试抽到 `workflow_runtime/tests.rs`（1260 行）；12 个 `#[test]` 保留。
- `thread_handoff_list`：`query.run_id` 非空时保持单条 `ensure_run_project` 校验；`run_id` 为空时按 `ProjectStore` 已登记项目逐项调用 `ensure_run_project` 过滤历史 Handoff，未登记项目的 Run 不返回。
- `RuntimeInspector` 清除限流按钮在任一条清除中禁用全部清除按钮（`disabled={clearing !== null}`）；`ThreadHandoffPanel.copyHandoff` 在异步完成后先检查组件仍在挂载再写入状态（effect 每次挂载重置 `mountedRef`，兼容 StrictMode 二次挂载）。

### v2.1 受控 Autopilot

- `src-tauri/src/autopilot.rs`：`autopilot_list` / `autopilot_create` / `autopilot_update` / `autopilot_set_enabled` / `autopilot_dry_run`；规则复用 `scheduled_tasks` 的单写者 JSON journal（`tool_id = "autopilot"`），payload 存 `projectId`、`prompt`、`maxLoops`、`maxWallSecs`、`concurrencyLimit`。创建 / 更新校验已登记项目、单写者并发上限 1、`max_loops` 1..=8、`max_wall_secs` 60..=10800；更新、启停、Dry-Run 只接受 `autopilot` 规则。
- `scheduled_tasks.rs`：`update` 对外开放；`run_autopilot` 通过 `workflow.dispatch` 进入既有有界运行（`issueId = autopilot:{ruleId}:{nextRunAtMs}`、`budgets.maxLoops/maxWallSecs`），随后 `workflow.interject`（`INTERRUPT_AND_STEER`，`idempotencyKey = …:prompt`）送达规则提示词；需命中同项目既有 Board 任务与其未归档 Worktree，否则失败并记录原因，不绕过 Worktree / lease / 审批门禁。
- 调度沿用既有 tick：启动前先持久化推进 `next_run_at_ms`，重启后不补跑错过的窗口；默认规则关闭，Dry-Run 只返回摘要不触发 `workflow.dispatch`。
- `src/AutoWorkspace.tsx`：规则列表、启用 / 停用、新建 / 编辑、Dry-Run、下次触发与最近运行状态；监听 Tauri `workflow:changed`（daemon `/ws` 事件桥接）并 15s 轮询，卸载时释放监听；样式补在 `src/styles.css`。

## 验证

- 本地按约束只做源码 / diff review、`cargo fmt --all -- --check` 与 Prettier，不运行自动测试 / 类型检查 / lint / 构建。
- GitHub Actions `Project quality`：`changes` / `frontend` / `rust-windows` / `quality (macos-latest)` 全绿（PR #147 最终 head 见 PR 描述）。
- 修复的 CI 失败：`src/App.dom.test.tsx` 仍断言旧 Auto 占位文案，且 `autopilot_list` 未 mock 时落到工作台快照导致 `rules.map is not a function`；已更新 mock 与新 Auto 空态断言。
- 新增测试：`autopilot.rs` 5 个单测（草稿边界与单写者、payload 往返、最近运行 / 幂等键、非 autopilot 规则拒绝、非法 payload / 非单写者在 dispatch 前拒绝）；`ThreadHandoffPanel` 复制用例改为 StrictMode 下渲染。

## 已知边界

- Autopilot 触发要求项目内已有 Board 任务与未归档 Worktree；没有时该次运行失败并写入最近运行输出。
- `autopilot_update` 保存后规则 `enabled` 为表单默认关闭值，编辑已启用规则需重新启用。
- Auto 空间实时刷新依赖 daemon 的 `workflow:changed` 事件与 15s 轮询；其它入口单独改 scheduled_tasks journal 不会主动推送。
- 不含 Webhook、浏览器 Preview Diff、Tokio/Axum。
