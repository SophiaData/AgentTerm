# 本地版本化 Playbook 与定时任务来源绑定（任务 67）

- 状态：实现、回归测试和文档已完成；PR #250 已创建；实现 head `a70f67f569d5cedbdceb759fea03c02955bc49eb` 的 Project quality `52768215401` 通过，等待主代理审核精确 head 后决定合并，本任务不自行合并。
- 负责人：执行代理负责本工作树开发与文档；主会话负责规划、代码审核和合并决策。
- 分支与基线：`feat/task67-playbooks-20261230`，基线 `main` `cb1ee5d`，独立工作树 `E:/AgentTerm-task67-playbooks-20261230-codex`。
- 修改范围：`src-tauri/src/scheduled_tasks/`、`src-tauri/src/schedule_mcp.rs`、`src-tauri/src/lib.rs`、`src-tauri/src/autopilot.rs`、`src/schedule/`、`src/playbooks/`、`src/AutoWorkspace.tsx`、`src/AutoWorkspace.test.tsx`、`src/styles.css`，以及 README、CHANGELOG、PRD、架构、测试、任务台账、12 月任务日志和本交接。
- 修改前备份：`backups/task67-playbooks-20261230/`，不提交。
- 共享资源：不操作其他工作树、全局配置、真实账号、Cookie、Token、生产数据或 macOS；不请求真实网络或模型列表。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。

## 已实现行为

1. 本地 Playbook 使用独立 `agentterm-playbooks.json` 追加快照日志，固定 schema、revision、SHA-256 与失败关闭校验。逻辑 Playbook 使用服务端生成的 ID；每个版本记录 `version`、`revision`、名称、说明、模板、参数定义和时间。创建得到 v1/r1，编辑必须携带当前 aggregate revision 且只追加新版本，既有版本内容不修改。
2. 每个版本最多声明 8 个 `text` 参数，每个参数限制 1–200 字符，参数名只允许 ASCII 标识符。模板长度不超过 2000 字符，占位符只接受 `{{name}}` 形式；未闭合/嵌套/未知/未使用参数、展开后超过任务 2000 字符上限、控制字符、隐藏/双向控制字符、凭据型参数名，以及名称、说明、模板、参数显示名、参数说明和值中的明显凭据样式均被后端拒绝。
3. 后端按模板与精确参数单遍渲染，参数文本中的 `{{other}}`、`${...}`、反引号、分号和命令样式只作为字面量写入，不重新展开，也不执行表达式、脚本或 shell。前端只展示后端 `playbook_preview` 结果，创建任务时后端仍会重新展开并拒绝伪造或过期的 prompt 预览。
4. 通用定时任务新增可选 `playbook` 绑定快照，保存 ID、版本、revision、规范化参数、参数摘要、模板摘要和展开指令摘要；现有 `prompt` 保存后端展开结果。每次运行在 `ScheduledRun.playbook` 复制同一绑定及实际 prompt，任务详情和运行历史只读展示版本、摘要、参数和内容。新 Playbook 版本不会回查或改写已有任务及在途运行。
5. 旧定时任务、旧运行和旧存储哈希因可选字段使用默认与省略序列化而保持兼容。Playbook 日志按需加载，损坏时拒绝 Playbook 新操作/绑定，但不阻断旧通用任务读取、调度或执行。
6. 自动化空间新增按需展开的 Playbook 工作台，支持保存、精确版本选择、基于旧版本编辑为新版本并保留或更新参数说明、参数填写、后端展开预览、从当前预览创建默认停用的定时任务、启用/暂停任务，以及只读查看任务和每次运行的 Playbook 来源。通用 Tauri `create_scheduled_task` 仅允许 Playbook 直建，后端拒绝自由文本并强制停用，清除审批与来源会话字段。Agent 的 `schedule_task` 支持传入精确 `playbook` 绑定并省略自由 prompt，任务仍以待确认状态创建。
7. Playbook 不改变 CLI、工具参数、数据、网络或审批权限，不提供凭据字段，并拒绝文本中的明显凭据样式（不声称能识别所有凭据），不自动批准审批。Autopilot 规则拒绝 Playbook 绑定；旧 CLI 参数与权限模式保持原路径。

## 回归范围

- `src-tauri/src/scheduled_tasks/tests.rs`：版本不可变与 update 新版本、revision 过期无写入、精确版本/revision/参数/类型/长度/隐藏字符校验、模板语法与引用校验、全部持久化自由文本的明显凭据样式拒绝、字面量注入、后端重算与伪造预览拒绝、Playbook UI 直建约束、任务/运行来源持久化、升版不影响旧排期和运行、旧 JSON 兼容、权限/审批不变、损坏存储失败关闭。
- `src-tauri/src/schedule_mcp.rs`：Agent `schedule_task` 使用精确 Playbook 绑定且省略 prompt 时由后端展开并保留待确认。
- `src/playbooks/PlaybookWorkspace.dom.test.tsx`：保存模板、版本编辑保留参数说明、参数预览、直建默认停用字段、启用任务和只读来源展示。
- `src/schedule/ScheduledTasks.dom.test.tsx`：任务卡与最近运行显示只读 Playbook 绑定及摘要/内容。
- `src/AutoWorkspace.test.tsx`：自动化空间按需打开 Playbook 工作台。

## 待验证

- PR #250 的实现 head `a70f67f569d5cedbdceb759fea03c02955bc49eb` 的 [Project quality `52768215401`](https://github.com/SophiaData/AgentTerm/actions/runs/52768215401) 已通过：`changes`、`frontend`（格式、ESLint、TypeScript、前端测试、构建与契约检查）和 `rust-windows`（Rust fmt、clippy、测试及既有真实 CLI/HTTPS 验收）成功；`quality (macos-latest)` 按暂停策略跳过。文档回填后的最终 head 以同一质量门再次核对。
- 主审提出的三项修正已提交到同一 PR，待新 head 的 Project quality 重新验证；本任务不自行合并。
- 当前未在本地运行任何测试、构建、lint、格式、检查、安装或打包，也未合并、发布或操作生产环境。
