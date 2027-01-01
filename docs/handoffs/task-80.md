# Task 80：Windows 安装态多槽探针交互稳定性与诊断

- 负责人：高廷凯 / 任务 80 执行代理
- 工作树：任务 80 独立 worktree（文档不记录本机绝对路径）
- 分支：`fix/task80-windows-multislot-probe-20270101`
- PR：[PR #263](https://github.com/SophiaData/AgentTerm/pull/263)（已合入、未发布；最终 head `76be3ea7c86d81a909219c4d9e1baf4b9c4244cd`，合并提交 `cc83cbc95924bf53334261842a795c2027dca19d`）
- 基线：`origin/main` `84b6868fc526c9dff21ac0cd4d42c755d9eaedd8`（PR #262 合并提交）
- 修改范围：`scripts/check-native-file-reference.ps1`、`docs/handoffs/task-80.md`、`docs/tasks.md`、`docs/task-log/2027-01.md`
- 边界：仅修复 Windows 安装态多槽探针交互稳定性与超时诊断；不修改产品实现、不放宽断言与超时、不吞异常、不合并、不发布。
- 验证状态：本机不执行测试、构建、安装、lint、格式、检查或打包（含 `git diff --check`）；完整验证只走独立 PR 当前精确 head 的 GitHub Actions。
- 证据权威：本文件是任务 80 根因、修改策略与验证边界的唯一仓库权威；当前精确 head、run 与 job 结果由 PR 描述记录；`docs/tasks.md` 与任务日志只保留摘要并链接本文件。

## 根因

- Windows 安装态多槽探针实际由 `.github/workflows/packages.yml` 的 `windows-data-workbench` 经 `scripts/check-native-codex.py --desktop-data` 调用 `scripts/check-native-file-reference.ps1`，不在 workflow 内嵌脚本中。
- 主审证据：`3bc8d75` 在容量设为 2 后首次选择项目成功；`a0b5cf3` 让只读容量文案等待触发 `Scroll-WorkbenchToTop` 后，同一步超时并停在“请选择项目”；`73f2597` 优先调用 `Expand()` 时抛出 WebView2 `ElementNotAvailableException`。
- `Wait-WorkbenchTextContaining` 已通过 `TextPattern` 全文命中，额外在约 2 秒后滚到顶部对命中没有帮助，反而把表单里的 HTML `select` 移出可视区，导致后续点击、展开或聚焦失败。
- `Test-ActiveTaskConfirmed` 原正则允许“当前任务”与目标在全文任意位置仅以空白分隔，缺少 TaskCard 标题边界；`Select-ProjectByKeyboard` 原通过 `Set-FormText '任务目标' ''` 清空输入框来取得焦点，会实际修改控件值。

## 修改策略

1. 删除 `Wait-WorkbenchTextContaining` 的定时滚顶分支及仅为其服务的 `Scroll-WorkbenchToTop`、`Get-WorkbenchScrollState`、`Restore-WorkbenchScroll`；保留 `TextPattern` 全文命中、无 `TextPattern` 时的 UIA 文本回退、超时诊断与原断言。
2. `Select-ComboBoxOption` 在点击前确认目标控件完整位于 AgentTerm 客户区内且可点击：优先调用 `ScrollItemPattern.ScrollIntoView`，未进入视口时按目标与滚动容器 `BoundingRectangle` 计算并调整 `ScrollPattern`。保持“可见→点击展开→在 combo 子项优先查找精确选项→`SelectionItemPattern.Select`→10 秒回读”的顺序；只有点击和 `Expand()` 都未打开时才键盘回退，已打开分支不调用 `SetFocus`。
3. `Test-ActiveTaskConfirmed` 依据 TaskCard 源码的块级 `<p>当前任务</p><h2>{goal}</h2>` 结构，在不引入未经实测的 UIA 祖先层级假设的前提下收紧 `TextPattern` 判据：要求“当前任务”位于行首，后必须跨越换行终止符再紧跟精确转义目标，目标后只允许水平空白并到达行尾；不接受同行匹配或旧正则的任意后缀匹配。
4. 新增最小 `Focus-FormField`，复用既有点击入视口与 UIA focused-element 校验模式，但不发送按键、不写入 `ValuePattern`；`Select-ProjectByKeyboard` 改用该 helper 聚焦“任务目标”后继续现有两次 `Shift+Tab`、键盘选择及 10 秒精确回读。`Set-FormText` 与其他输入操作保持原样。
5. `Wait-WorkbenchTextContaining` 超时时只追加诊断后继续抛出原异常：输出去重后的当前窗口 UIA `Name` 中包含“占用”“排队”“容量”“请选择”“主任务”的文本，并按主账本 v3 或旧格式输出此刻 active 数、queue 数、capacity、revision。诊断读取失败只记录 `ledger=unavailable`，原超时断言仍失败。

## 保持不变

- 不修改产品代码、打包触发条件或 Windows 探针业务断言。
- 不放宽现有容量、队列、项目选择、会话、重启和最终释放相关的超时或断言。
- 不吞掉下拉选择、回读、字段聚焦或文案等待失败来制造成功。
- macOS 保持暂停；TUI、npm 与 prerelease 不在本次验证范围。

## 验证与收尾

- 分支从 PR #262 合并提交 `84b6868fc526c9dff21ac0cd4d42c755d9eaedd8` 创建，并在同一 PR #263 继续修订；本机仅做源码阅读、编辑和 diff 审查，未运行任何本地测试、构建、lint、格式或质量检查。
- 每轮提交推送后均以该轮精确 head 先等待 `Project quality` 全绿，再按仓库现有方式仅触发 Windows `Build packages`，跳过 TUI、npm、prerelease 与 macOS；若失败，按该 head 的 Actions 日志修复并重新验证新 head。
- 当前精确 head、run 与 job 结果以 PR 描述和 GitHub Actions 检查为准；PR #263 已合入 `main`，保持未发布。
