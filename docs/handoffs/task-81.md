# Task 81：排队任务仅携带目标项目的来源会话

- 负责人：高廷凯 / 任务 81 执行代理
- 工作树：任务 81 独立 worktree（文档不记录本机绝对路径）
- 分支：`fix/task81-queued-source-session-20270101`
- 基线：`origin/main` `cc83cbc95924bf53334261842a795c2027dca19d`（PR #263 合并提交）
- 状态：PR #264 已合入 `main`；最终 head `8722824eea39d2bb9d50ded888dc3a4996f30652`，合并提交 `f609a58adc0e8e5811bdf85aac3a59404372f325`，未发布。
- 修改范围：`src/TaskWorkbench.tsx`、`src/taskWorkbench.test.tsx`、`src-tauri/src/task_commands/commands.rs`、`src-tauri/src/task_commands/tests.rs`、任务 79/81 文档、任务清单与任务日志。
- 边界：不删除或放宽后端项目归属校验，不做路径归一化，不改其他排队、派发或来源任务功能；已合入、未发布。
- 验证状态：本机不执行测试、构建、lint、格式、检查或打包（含 `git diff --check`）；完整验证只走独立 PR 最终精确 head 的 GitHub Actions，macOS 保持暂停。
- 证据权威：本文件是任务 81 缺陷、修改策略、回归覆盖、验证边界与最终 CI 证据的唯一仓库权威；`docs/tasks.md` 与任务日志只保留摘要并链接本文件。

## 问题

`TaskWorkbench` 在任务槽已满或队列非空时，会把当前会话 ID 无条件传给 `enqueue_workbench_task`。用户选择另一个项目排队时，该会话属于原项目，后端按既有产品约束拒绝整次排队。工作台应把来源会话视为可选审计字段：只有当前会话与排队目标项目精确一致时才携带。

## 修改策略

1. 前端排队提交仅在 `currentSession.projectPath === input.projectId` 时传 `currentSession.id`，否则传 `null`；使用精确比较，不做路径归一化。
2. 后端保留 `SessionManager::session_info` 的存活会话查找和 `SessionInfo.project_path` 项目归属拒绝；将来源会话校验与入队组合提取为内部函数，使真实校验链可直接回归测试。
3. 前端回归覆盖满槽排队时无会话、跨项目会话传 `null`、同项目会话传真实 ID。后端回归覆盖跨项目会话被拒绝且账本 revision/队列不变，以及同项目会话 ID 被保留在队列项。

## 保持不变

- 显式提供的来源会话必须存在且属于目标项目；后端拒绝条件不放宽。
- 排队仍不会自动预留或派发，其他项目、任务和来源计划逻辑不变。
- 不记录本机绝对路径或凭据；已合入、未发布。

## 验证与收尾

- 最终代码 head `8722824eea39d2bb9d50ded888dc3a4996f30652` 的 [Project quality run `53152016443`](https://github.com/SophiaData/AgentTerm/actions/runs/53152016443) 通过：`changes`、`frontend`、`rust-windows` 成功，`quality (macos-latest)` 跳过。
- 同 head 的仅 Windows [Build packages run `53153101566`](https://github.com/SophiaData/AgentTerm/actions/runs/53153101566) 通过：`desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench (claude)`、`windows-data-workbench (codex)` 成功；`tui`、`publish-npm`、`publish-prerelease` 与 macOS 作业跳过。
- PR #264 已合入 `main`（合并提交 `f609a58adc0e8e5811bdf85aac3a59404372f325`），保持未发布。
