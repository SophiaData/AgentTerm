# v2.5 收尾准备 Part 13：PR #168 合入同步、测试清理守卫与真实桌面 React Profiler 采样 / 桌面验收清单

负责人 `lead`（派发时 `agentterm-dev` 为 QUOTA/HTTP 429、`agentterm-dev-ds` 为 NO_ADAPTER，由 lead 直接实施）。分支 `docs/v2.5-ci-closure-and-profiler-checklist`；基线 `main` `d06b4bb25920ff7dc1e27c2e065930a3d559353a`（PR #168 的 merge；main CI run 50861720376 四项 SUCCESS）。PR #169 已合入 `main`：merge `6a59c340af233d14cb5146298479a5f8d1660fff`（main CI run 50884255807 四项 SUCCESS）。

## 本批改动

- `src-tauri/src/sessions/mod.rs`：新增 `AcpBindingGuard`（`release()` 从 `acp_sessions` 取出句柄并 `terminate()`，`Drop` 自动调用）。`session_binding_covers_acp_sessions_under_the_registry_lock` 在插入句柄后立即创建守卫，断言 panic 时也会清理 hold fixture 子进程；用 `assert!(guard.release(), ...)` 代替原先的手工 remove + terminate。
- `src-tauri/src/task_commands/tests.rs`：`configured()` 改用 `std::fs::create_dir(&directory)` 独占创建夹具目录，与 autopilot / worktree 夹具对齐；重复目录会立即可见失败，而非复用既有 ledger。
- `src-tauri/src/acp/tests.rs`：`failed_acp_terminate_rolls_back_the_stop_reason` 在已有 `"已停止"` 时再次调用 `terminate_with_reason("应用退出")`（仍因 poisoned child 失败），断言 `!marked` 分支不会清掉先前写入的原因。
- `docs/handoffs/task-38.md`：校正历史 run 50841935766 的表述（rust-windows 编译失败、quality (macos-latest) 为 cancelled）、路径转义示例与两处行号区间。
- `docs/tasks.md`：第十批标为已合入（PR #168，`d06b4bb`），新增收尾准备行；唯一下一项保持真实桌面 React Profiler 性能基准。
- 核查 `README.md`、`CLAUDE.md`、`docs/architecture.md`、`docs/workflow.md`、`docs/testing.md`、`docs/tech-debt.md`：无冲突，未改（`docs/tech-debt.md` 的 TD-1 签名公证、TD-2 SIGKILL 守护维持既有台账）。

- 复审后修订（`cd933db`）：`AcpBindingGuard::release()` 改用 `PoisonError::into_inner` 恢复被毒化的 `acp_sessions` 锁，移除句柄后 `drop(sessions)` 再 `terminate()`；第 5 节记录模板补「口径 / 最长帧与操作 / 附件时间戳」列，S2 补固定 20,000 行命令示例。独立复核结论：可合并（0 高 / 0 中 / 2 低）。

## 人工真实桌面 React Profiler 采样与桌面验收清单（未执行）

> 以下全部是**人工真机待办**，本轮没有做、没有采集任何 Profiler 数据。不得用 CI、jsdom 或浏览器预览结果替代；没有真实数据前不做前端性能优化 PR。

### 1. 采样前准备（逐项填写）

- 被测提交：`git rev-parse HEAD`（记录完整 SHA）；构建来源（源码开发构建路径如 `src-tauri/target/debug/agentterm.exe`，或安装版版本号）。
- 环境：操作系统与版本、CPU、内存、GPU、显示器分辨率与缩放比例、窗口尺寸（先 1100×720，再 720×520 最小窗口）、系统负载（是否有其它编译/下载）。
- 会话与 CLI：工具（Claude Code / Codex / DSH ACP / 终端 PTY）、CLI 版本、会话数量；使用独立测试项目与测试目录，不指向真实业务仓库或凭据。
- 采样方式：真实 Tauri 桌面窗口；若开发构建中 React DevTools Profiler 可用，则用其录制与导出；不可用时记录原因，并把该项标为「未采样」，不要拿模拟环境的结果充数。
- 一次只跑一个场景，记录开始/结束时间、操作序列与录屏或截图路径。

### 2. 采样场景

| 编号 | 场景                   | 操作步骤（示例）                                                                                                                                                                                                                                                                    | 要看的点                                                              |
| ---- | ---------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| S1   | 多会话标签切换         | 打开 3 个以上会话（至少一个 PTY、一个 ACP），在 A/B/C 间切换 10 次，再关闭一个后台会话                                                                                                                                                                                              | 每次切换的 commit 次数与最大/P95 render duration，主线程长帧次数      |
| S2   | 高频 PTY/ACP 输出流    | 在真实会话里运行固定输出量的命令并同时观察终端滚动与输入响应：Windows PowerShell `1..20000 \| ForEach-Object { "line $_"; Start-Sleep -Milliseconds 1 }`；macOS zsh/bash `for i in $(seq 1 20000); do echo "line $i"; sleep 0.001; done`（20,000 行、约 1 ms 间隔，按实际耗时记录） | commit 次数、最大/P95 render duration、长帧与卡顿点，切换标签是否延迟 |
| S3   | 文件面板搜索/切换      | 在已加载目录反复输入关键词、清空、输入纯空白，切换文件面板与任务面板                                                                                                                                                                                                                | 每次输入触发的 commit 次数与耗时，是否存在全树重渲                    |
| S4   | 看板抽屉与工作流图展开 | 打开 BoardPanel 抽屉，展开工作流图并切换节点、关闭抽屉                                                                                                                                                                                                                              | 展开/收起一次的 commit 次数与最大耗时，长帧发生在哪个操作             |

### 3. 每个场景要记录的指标字段

- React Profiler commit 次数（录制期间合计）；
- 最大 render duration 与 P95 render duration（毫秒，注明口径：取自哪个 React 版本/DevTools 的 Profiler 面板或导出的 JSON）；
- 主线程长帧次数（>50 ms）与最长帧毫秒数、对应操作；
- 操作耗时与用户可感知的卡顿点（如切换标签、输入回显）；
- 环境信息：提交 SHA、构建来源、OS/CPU/内存/GPU、缩放、窗口尺寸、CLI 版本、系统负载；
- 附件路径：Profiler 导出 JSON、截图/录屏路径、时间戳。

### 4. 桌面验收未完成项（与 docs/tasks.md 对应）

- **最小窗口 720×520**：历史上受 Windows 窗口层级/屏幕采集干扰，截图不可信，未记为通过；需在真实桌面重新取得可信画面并记录通过/失败。
- **真实输入 / 审批与任务端到端**：发送真实提示词 → 输出 → 审批门禁 → 任务流转到结束的完整主路径未验。
- **P-05 多会话标签页与状态**：已交付，待用户实机确认标签状态与切换。
- **1100×720 首屏**：历史截图已确认；可在本轮采样时顺带复核。
- 不在本清单范围：TD-1 Windows/macOS 签名与公证（需外部证书）、TD-2 SIGKILL 后子进程守护（架构专项）。

### 5. 记录模板

| 场景 | 操作序列 | commit 次数 | 最大/P95 ms（含口径） | 长帧（>50 ms，含最长帧与操作） | 环境摘要 | 附件/时间戳 | 结论/备注 |
| ---- | -------- | ----------- | --------------------- | ------------------------------ | -------- | ----------- | --------- |
| S1   |          |             |                       |                                |          |             |           |
| S2   |          |             |                       |                                |          |             |           |
| S3   |          |             |                       |                                |          |             |           |
| S4   |          |             |                       |                                |          |             |           |

### 6. 收尾

- 采样完成后把原始 Profiler 导出文件、截图/录屏路径与上表结果写入 `docs/testing.md` 对应条目，并更新 `docs/tasks.md` 的唯一下一项。
- 未采集到真实数据前：不做前端性能优化 PR，不宣称 v2.5 或整个项目完成。
- 人工在真实桌面操作；本仓库的代理只做源码/文档编辑与 `git` / `gh`，不在本地安装依赖、构建或跑测试。
