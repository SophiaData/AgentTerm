# Teambition 串行交付

AgentTerm 在 Windows 托盘运行。提单人可以使用钉钉、GPT、DSH、Claude Code 或 WorkBuddy，统一把需求登记为指定 Teambition 项目中分配给接单人的子任务。AgentTerm 按子任务 ID 在配置的 GitHub 仓库中关联 Issue。

## 运行约定

- 北京时间 08:00–22:00 每小时整点独立读取 Teambition，长任务执行期间也会读取。读取结果保存到本机，核对 Issue、登记与领取继续由工作台串行处理。断线或错过整点时，在允许时段补查全量。23:00 停止新扫描、派发及正在执行的受管进程，恢复后查证原尝试再接回。
- 第一次启用前，使用 `onlyTaskIds` 限定联测子单。日常接单面继续使用同一账本。Issue 的状态变更留给原有流程，AgentTerm 只登记、复用和回写交付证据。
- 方案包含接口约定、顺序工作项、每项可改文件和验收条件。确认绑定方案摘要；开发或复核退回只重跑相关工作项和所需后续验证。每步最多三次执行，包含首次。
- Git 产物保存在隔离工作树。自动化测试和集成测试从具体 SHA 创建独立检出，记录实际退出码和输出摘要。上线确认绑定通过两次测试和复核的同一 SHA。两次审批均在 Windows 主窗口的原生对话框完成，默认按钮为取消。DataWorks 由用户手动发布。
- Claude Code、Codex、DSH 各自用独立进程交接结构化回执。示例由 Claude Code 制定方案，并在另一进程独立复核。两次均使用已可用的本机模型配置，禁用工具和 MCP，使用安全模式停用用户自定义钩子和插件。角色可通过配置切换，继续使用已保存的方案、工作项、提交和尝试次数。
- 开发 Agent 提交获准文件的文本改动，AgentTerm 校验范围后写入独立工作树并记录提交。复核使用独立会话读取测试证据和实际 Git 差异。涉及改动的复核意见按工作项退回，修复后重新跑受影响的后续门禁。

## 日常接单

1. 从 Windows 主窗口左侧打开「任务与接单」。首次点「配置接单」，填写 Teambition 项目 ID、当前登录用户姓名和目标 GitHub 仓库，再点「保存并预览」。系统复用本机 CLI 登录，只读核对 Teambition 和 GitHub。工作时段可点「立即扫描」。
2. 首屏显示接单状态、当前占用和队列。点任务行查看关联 Issue、钉钉原单、处理原因及已有执行记录。宽窗口同时保留列表，窄窗口用「返回队列」切回。通过「查单」粘贴原单链接或任务 ID，可核对父任务、改派、完结或接单范围。看到「查看本地任务」时，可直接前往处理占用执行位的本地任务。
3. 确认来源及范围后，从「接单设置」选择自动登记和派工。选择已登记的本地 Git 根目录，填写已同步的完整基线 ref、可改范围及单独的两个 Python 测试脚本，选择各阶段的 Agent。测试脚本从指定基线读取并在对应提交的独立检出运行。Windows 确认框会显示账户、仓库和范围。
4. 每小时自动扫描一次，工作时段内可手动立即扫描。接单按子任务 ID 复用原 Issue，单执行位置空闲后才领取。等待审批、旧任务占用和无法登记的原因均在工作台显示。

## 既有本机配置

本机配置位于 `%LOCALAPPDATA%/agentterm-delivery-config.json`。既有配置可以继续使用，旧格式缺少 `previewOnly` 时按原自动接单行为解释。下例仅展示格式。测试使用本机受信任的命令，命令字段须为程序绝对路径，参数按数组填写。

配置字段示例。项目 ID、目录、执行命令和联测子单按实际环境填写。

```json
{
  "enabled": false,
  "previewOnly": false,
  "sourceProject": "000000000000000000000001",
  "sourceExecutor": "Teambition 登录用户名称",
  "githubRepo": "owner/repository",
  "projectDir": "E:/projects/repository",
  "dataDir": "E:/AgentTerm/delivery-data",
  "baseRef": "refs/remotes/origin/main",
  "writableRoots": ["src", "tests"],
  "agents": {
    "planner": "claude",
    "frontend": "dsh",
    "backend": "codex",
    "reviewer": "claude"
  },
  "unit": {
    "program": "C:/Python312/python.exe",
    "args": ["scripts/check_unit.py"]
  },
  "integration": {
    "program": "C:/Python312/python.exe",
    "args": ["scripts/check_integration.py"]
  },
  "onlyTaskIds": ["000000000000000000000002"],
  "timeoutSeconds": 900
}
```

测试命令可在失败时输出独占一行 `AGENTTERM_REPAIR_ITEM=<已确认的工作项 ID>`，把问题退给对应开发步骤。未标注工作项时，问题留在原测试步骤。三轮用尽会保留当前占用，工作台显示挂起原因并请求 Windows 任务栏提醒。人工核实旧进程和产物后可选择重试剩余轮次或结束任务。

## 审批与恢复

- 审批弹窗展示任务和完整版本。开工前重新核对 Teambition 任务、对应 Issue、方案和干净的工作树。发布前再核对已通过测试的最终 SHA。审批回执来自本机对话框，信任边界是交互中的 Windows 桌面。GitHub 和 Teambition 评论没有审批入口。
- 到 23:00 时停止受管进程并记录停止状态。已确认停止的夜间中断单独记录，次日接续原步骤。进程身份未知或结果缺失时保留占用，以旧进程和回执核实结果为准。当前提交已用受控北京时间边界的真实 Windows 子进程复跑该路径，记录了 23:00 停止和次日 08:00 同提交接回。自然过夜值守与整机长期断网仍需单独验收。
- 首次建 Issue 前保存创建意图，后续重查含全部状态。已有唯一 Issue 会在保留原正文后追加 AgentTerm 归属标记和原子任务链接，关闭状态保持原样。已有重复项或回执不明时挂起，看到唯一有效匹配后接回。`gtk96/dw-modeling-template` 的旧同步版本应使用配套隔离补丁，以便同一批本人子任务只有 AgentTerm 负责登记。旧脚本的补丁在配套草稿 [PR #98](https://github.com/gtk96/dw-modeling-template/pull/98)。
- 日常运行需要 Windows 登录并保持 AgentTerm 托盘进程存活。应用重启或错过时间时会补查当前仍合格的子单。点击「打开交付目录」可直接查看工作树，人工发布后在工作台记录 SHA 和发布回执，释放占用。
- 将 `enabled` 改成 `false` 可暂停接单，所留阶段、工作树、Issue 与占用支持重新启用后继续核实。

## 验收表面

| 能力 | 要求的证据                                                       |
| ---- | ---------------------------------------------------------------- |
| 接单 | 实际 Teambition 响应、GitHub 新建和复用、分页及夜间补查回归      |
| 防重 | 两单竞争、重启、丢失 Issue 回执、未确认旧进程和迟到审批回归      |
| 交付 | 独立角色的真实 CLI 回执、同 SHA 的测试和复核、失败三次后停留原因 |
| 审批 | 实际 Windows 确认与取消，旧方案和旧 SHA 的放行失败               |
