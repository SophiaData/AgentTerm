# Windows 安装态 Teambition 统一排障报告验收（任务 60）

- 状态：分支已同步任务58合入后的 `main`，验收脚本和文档已整理；独立 PR 待创建，等待 Project quality 与仅 Windows `Build packages` 验证。
- 负责人：DeepSeek Flash 为执行者；主代理负责规划、代码审核和合并决策。
- 分支与基线：`feat/task60-windows-report-20261230`，基线 `main` `f17524b04f07704734d4c942c252a8cb6edfc51a`（PR #241 合并提交）。
- 修改范围：`scripts/check-native-codex.py`、`scripts/check-native-file-reference.ps1` 与任务 60 协作文档；不修改生产代码、不增加打包作业或测试后门。
- 修改前备份：工作树 `backups/task60-before/`，`backups/` 不提交。
- 共享资源：不操作其他 worktree、全局配置、真实账号、会话、凭据、线上模型、外部系统、数据工具或生产环境。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包；完整验证只走 GitHub Actions，macOS 保持暂停。

## 交付范围

1. 复用任务58已合入的统一报告实现与任务57已合入的 `windows-data-workbench` 安装态路径：先完成合成 Teambition 来源预留、一次 MaxCompute 查询与按原作业号续查、六份建模草稿登记，再等待建模登记成功 UI 反馈后进入报告步骤。
2. 原生 UIA 经任务卡正常“生成排障报告”入口选择同一任务的 `RUNNING`/`SUCCESS` 两份查询 JSON 证据，填写合成人工结论、限制和待核实事项；`Set-FormText` 比较多行输入时兼容 UIA 的 CRLF 与 LF，并严格保持两行内容及顺序。提交后等待生成成功反馈，并从“统一排障报告”实际产物行进入预览，核对人工内容、固定待复核标记、原生查询创建/续查标签、结构化来源身份和来源原文未复制提示。
3. 退出后只读解析任务账本与任务文档，断言 `readonlyQueryEvidence` 含唯一 `query` 根和唯一 `refresh` 子项，父证据为 `RUNNING` 产物、续查为 `SUCCESS` 产物且作业号一致；`diagnosticReports` 仅一条固定 `pendingReview` 记录，记录与唯一“统一排障报告”产物互相对应，报告文件名为真实 SHA 且项目内只有一个报告文件。
4. 报告内容仅有一个合并后的 `SUCCESS` 查询组，保留两份证据路径及真实 SHA、人工结论/两条限制/两条待核实事项、来源身份、原标题和“来源原文：未复制到本报告”；来源原文不出现。生成报告前后任务账本保持同一活动预留，证明不会自动释放；报告命令只执行一次且无重复文件。保留已有普通计划、查询续查和建模断言。

## 验证状态

- 本机未运行测试、构建、lint、格式、检查、安装或打包；独立 PR、Project quality 和仅 Windows `Build packages`（`platform=windows`、`include_tui=false`、`publish_npm=false`、`publish_prerelease=false`）结果待回填。
- 验收使用合成 Teambition 响应、隔离本地网关、合成查询证据和人工字段，不访问真实 Teambition、业务数据、真实账号或凭据，不包含 macOS 真机、签名或公证证据。
