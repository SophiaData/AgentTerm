# 统一只读排障报告（任务 58）

- 状态：PR #241 已创建并已同步任务 57 合入后的 `main`；`71ba0008` 的 Project quality 已通过，最终文档 head 的 Project quality 与仅 Windows Build packages 待验证；合并需主代理明确批准精确 head。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划复核、只读审查、CI 跟踪、冲突处理和合并决策。
- 分支、PR 与基线：`feat/task58-diagnostic-report-20261230`，PR [#241](https://github.com/SophiaData/AgentTerm/pull/241)，已同步 `origin/main` `7e2c1be1f3de3619640b0896d589daf8efe6e7ed`（任务 56 PR #239 与任务 57 PR #240 均已合入）。
- 修改范围：任务文档可选查询来源与报告记录、严格查询证据解析、原生查询落盘安全追加、单文档锁报告原子生成、只读报告核验命令、任务卡与工作台前端入口、Rust/前端回归，以及 README、CHANGELOG、架构、测试、任务台账、任务日志和本交接。
- 修改前备份：工作树 `backups/task58-before/`，`backups/` 不提交。
- 共享资源：不操作其他 worktree、全局配置、真实账号、会话、凭据、线上模型、外部系统、数据工具或生产环境；不修改 `task_relay`、`task_team` 运行逻辑或 `packages/Windows` 原生脚本（`task_team.rs` 仅同步测试文档结构字面量）。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包；完整验证只走 GitHub Actions，macOS 保持暂停。

## 已实现行为

1. 任务卡增加“生成排障报告”正常入口，用户从当前任务已登记且文件未变化的查询 JSON 证据中选择 1–16 条，填写人工结论、限制和待核实事项；`busy`、`dispatchActive`、待核实状态或任务/文档版本变化时禁用或清空旧草稿。
2. 任务文档新增可选 `readonlyQueryEvidence` 与 `diagnosticReports`，空字段省略序列化以保持旧日志哈希兼容，历史只允许追加。原生 `run_readonly_data_query` 与 `refresh_readonly_query_evidence` 在文档锁内登记来源和父证据；同一原生查询根、同作业号、真实文件一致的多跳续查复用到已有完成证据时幂等成功且保持旧 lineage；普通 `reference_task_artifact`、旧版或手工同名 JSON 保持来源未核实，可显式按原作业号核实但续查结果不生成可信登记，不能追认原生来源，不同原生根或作业号拒绝覆盖。
3. 查询证据解析严格校验十个固定字段、MaxCompute、RFC3339 时间、范围、作业号、64 位摘要、状态与规范文件名/内容摘要；`SUCCESS` 必须同时具备行数、字符数和结果哈希，不完整成功拒绝，未成功状态不信任残留指标。旧版 `ERROR`（含缺少错误原因）仍可刷新和落档续查结果，十六进制摘要大小写兼容并统一为小写；诊断报告与只读报告仍按严格模式拒绝缺少错误原因的 `ERROR`。
4. 报告按查询时间、范围、SQL 哈希和作业号合并 `RUNNING → SUCCESS`，保留每个版本的全部查证线索；仅来源已登记且字段完整的 `SUCCESS` 标记为已核实，其余明确标为未核实。人工结论、限制、待核实事项独立保存和引用块隔离，不据行数/哈希自动编造业务结论。
5. `generate_diagnostic_report` 在 `runtime → 账本 → 文档` 锁内核对 owner、任务/代次、账本与文档 revision 和 runtime 忙态；报告文件与任务文档记录在同一个 `DocumentStore` 锁边界提交，断电遗留相同内容可安全幂等复用，不同内容拒绝覆盖，安装前检查 32 个产物上限并拒绝路径穿越/链接/非普通文件。
6. 报告保存在现有输出目录根下 `agentterm-diagnostic-report-<sha256>.md`，包含本地目标范围、可选 Teambition 结构化来源身份（不复制原文）、时间/范围/引擎、作业/行数/字符数/SQL 与结果哈希/证据路径、结论、限制、待核实与固定待复核标记；同内容幂等，不自动完成、解锁、回写或重发查询。
7. 新增 `read_diagnostic_report`：不要求当前 owner 写租约，但核验当前任务/代次、文档 revision、报告记录、产物登记版本与真实文件 SHA、证据归属和真实证据文件，返回有界结构化事实供下一项独立 reviewer 复用；任何失效或篡改失败关闭。
8. 查询命令在远端返回作业号后，普通文档改版不再因初始文档 revision 过期而丢失回执；落盘时在 ownership 与任务代次核验后按当前文档 revision 安全追加并核实父证据。发生不可登记时返回已有非敏感有效作业号、失败原因和禁止重放提示。

## 回归范围

- Rust 文档/命令：严格字段、不完整成功、大小写兼容、旧版 `ERROR`（含缺少错误原因）续查且报告严格解析拒绝、规范文件名/摘要、篡改/跨任务/过期/冲突、原生来源锚定与禁止洗来源、`RUNNING → SUCCESS` 合并且保留线索、多跳续查同结果幂等且旧 lineage 不变、不同原生根/作业号/手工旧证据拒绝、单文档锁原子生成/幂等/32 上限/路径防护、runtime 忙态/owner/账本/文档 revision、只读报告核验与失效证据拒绝、普通文档改版后保留作业号。
- 前端：任务卡报告入口与表单、证据来源提示、提交携带账本与文档 revision、`dispatchActive` 禁用、版本变化清空草稿，以及旧版证据刷新提示续查来源保持未核实。
- 测试只使用隔离临时文档与合成证据，不访问真实登录、账号、凭据或生产系统。

## 验证状态与下一步

- 初始提交及后续修复已解决 Prettier、rustfmt、前端测试类型与元素定位、Rust clippy、测试借用与诊断测试计划契约问题。
- `71ba0008f45d86d0b0d270cd7afa227442155694` 的 Project quality `52705353261` 已通过（`changes`、`frontend`、`rust-windows` 成功，macOS 跳过）。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；完整验证只走 GitHub Actions 的 `Project quality` 与仅 Windows 的 `Build packages`（`platform=windows`、`include_tui=false`、`publish_npm=false`、`publish_prerelease=false`），macOS 保持暂停。
- 最终文档 head 继续跟踪 Project quality 与仅 Windows 的 Build packages `windows-data-workbench`，失败则继续修复。
- 已同步任务 57 合并后的 `main`，保留 #240 的桌面验收脚本与文档，移除 `docs/tasks.md` 的临时编号注释，并将任务 56/57 更新为已合入状态。
- 只有主代理明确批准精确 head 后才可合并 PR #241；合并后继续核实 `main` 的 CI 状态。
