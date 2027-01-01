# Task 80：Windows 安装态多槽探针交互稳定性与诊断

- 负责人：高廷凯 / 任务 80 执行代理
- 工作树：任务 80 独立 worktree（文档不记录本机绝对路径）
- 分支：`fix/task80-windows-multislot-probe-20270101`
- PR：[PR #263](https://github.com/SophiaData/AgentTerm/pull/263)（未合并、未发布）
- 基线：`origin/main` `84b6868fc526c9dff21ac0cd4d42c755d9eaedd8`（PR #262 合并提交）
- 修改范围：`scripts/check-native-file-reference.ps1`、`docs/handoffs/task-80.md`、`docs/tasks.md`、`docs/task-log/2027-01.md`
- 边界：仅修复 Windows 安装态多槽探针交互稳定性与超时诊断；不修改产品实现、不放宽断言与超时、不吞异常、不合并、不发布。
- 验证状态：本机不执行测试、构建、安装、lint、格式、检查或打包（含 `git diff --check`）；完整验证只走独立 PR 当前精确 head 的 GitHub Actions。
- 证据权威：本文件是任务 80 根因、修改策略与验证边界的唯一仓库权威；当前精确 head、run 与 job 结果由 PR 描述记录；`docs/tasks.md` 与任务日志只保留摘要并链接本文件。

## 根因

- Windows 安装态多槽探针实际由 `.github/workflows/packages.yml` 的 `windows-data-workbench` 经 `scripts/check-native-codex.py --desktop-data` 调用 `scripts/check-native-file-reference.ps1`，不在 workflow 内嵌脚本中。
- 主审证据：`3bc8d75` 在容量设为 2 后首次选择项目成功；`a0b5cf3` 让只读容量文案等待触发 `Scroll-WorkbenchToTop` 后，同一步超时并停在“请选择项目”；`73f2597` 优先调用 `Expand()` 时抛出 WebView2 `ElementNotAvailableException`。
- 将工作台滚到顶部会把表单里的 HTML `select` 移出可视区，后续对屏幕外控件点击、展开或聚焦都可能失败。只读文案等待失败后不回滚，以及随后直接操作表单前显式滚顶，是交互不稳定的根因。

## 修改策略

1. `Wait-WorkbenchTextContaining` 在任何临时滚顶前记录当前纵向滚动位置；找到目标文案后立即恢复，超时诊断完成后也恢复原位置。移除 `Test-DataWorkbench` 在刷新后直接调用 `Scroll-WorkbenchToTop` 的调用。
2. `Select-ComboBoxOption` 在点击前确认目标控件完整位于 AgentTerm 客户区内且可点击：优先调用 `ScrollItemPattern.ScrollIntoView`，未进入视口时按目标与滚动容器 `BoundingRectangle` 计算并调整 `ScrollPattern`。保持“可见→点击展开→在 combo 子项优先查找精确选项→`SelectionItemPattern.Select`→10 秒回读”的顺序；只有点击和 `Expand()` 都未打开时才键盘回退，已打开分支不调用 `SetFocus`。
3. `Wait-WorkbenchTextContaining` 超时时只追加诊断后继续抛出原异常：输出去重后的当前窗口 UIA `Name` 中包含“占用”“排队”“容量”“请选择”“主任务”的文本，并按主账本 v3 或旧格式输出此刻 active 数、queue 数、capacity、revision。诊断读取失败只记录 `ledger=unavailable`，原超时断言仍失败。

## 保持不变

- 不修改产品代码、打包触发条件或 Windows 探针业务断言。
- 不放宽现有容量、队列、项目选择、会话、重启和最终释放相关的超时或断言。
- 不吞掉下拉选择、回读、滚动恢复或文案等待失败来制造成功。
- macOS 保持暂停；TUI、npm 与 prerelease 不在本次验证范围。

## 验证与收尾

- 分支已从 PR #262 合并提交 `84b6868fc526c9dff21ac0cd4d42c755d9eaedd8` 创建；本机仅做源码阅读、编辑和 diff 审查，未运行任何本地测试、构建、lint、格式或质量检查。
- 已创建独立 PR #263；先等待该 PR 当前精确 head 的 `Project quality` 全绿，再按仓库现有方式仅触发 Windows `Build packages`，跳过 TUI、npm、prerelease 与 macOS。若失败，按该 head 的 Actions 日志修复并重新验证新 head。
- 当前精确 head、run 与 job 结果以 PR 描述和 GitHub Actions 检查为准；未确认前不宣称通过，不合并、不发布。
