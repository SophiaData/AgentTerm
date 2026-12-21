# v2.5 第四批交接

## 基线与范围

- 基线 main `3859f71`，分支 `feat/v2.5-batch4-acp-task-commands-app`。
- 目标是收口 TaskWorkbench/task_relay 小债，并推进 ACP、task_commands、App 的后续模块化。

## 已实施

- `src/TaskWorkbench.tsx` 新增 `draftRef`，`queueActions` 依赖收窄到 `view?.ledger.revision` 与 `act`，`onPromote` 读取最新 draft。
- `cardActions` 依赖补入 `ticket`，避免闭包引用不完整。
- `src-tauri/src/task_relay/cli.rs` 将仅文件内使用的 `binaries` 收紧为私有函数。
- 核查 `assess_recovery` 与 `resume_recorded_after_recovery`，生产代码 `task_commands.rs` 仍直接调用 `assess_recovery`，因此保留 `pub(crate)` 导出和兼容行为。

## 未实施与后续排序

- `src-tauri/src/acp.rs`、`src-tauri/src/task_commands.rs`、`src/App.tsx` 本轮尚未做行为等价拆分。原因是当前时间与磁盘约束下未完成足够的边界核对，不能把未验证的机械移动写成已完成。
- `src/taskCard.memo.test.tsx` 尚未新增挂载 `TaskWorkbench` 的回归用例，现有测试仅覆盖 `TaskCard` 与已有 memo 子视图。
- 后续应先补护栏测试，再按 ACP 协议编解码、会话状态、传输生命周期边界拆分，随后处理 task_commands 与 App。

## 行数盘点

| 文件                             | 基线行数 |     本轮结果 |
| -------------------------------- | -------: | -----------: |
| `src-tauri/src/acp.rs`           |     2638 | 2638，未拆分 |
| `src-tauri/src/task_commands.rs` |     1967 | 1967，未拆分 |
| `src/App.tsx`                    |     1856 | 1856，未拆分 |
| `src/acp/AcpComposer.tsx`        |      797 |  797，未拆分 |

## 验证边界

本地只运行格式化与 `git diff --check`，没有运行全量测试、构建、clippy 或 typecheck。完整验证交给 GitHub Actions。收尾前会执行当前 worktree 的 `cargo clean`，释放本轮产生的 target 空间。
