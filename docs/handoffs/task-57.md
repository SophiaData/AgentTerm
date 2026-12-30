# Windows 安装态 Teambition 只读数据任务验收（任务 57）

- 状态：[PR #240](https://github.com/SophiaData/AgentTerm/pull/240) 已合入 `main`（`7e2c1be1f3de3619640b0896d589daf8efe6e7ed`）；PR 质量门和仅 Windows 的 `Build packages` 已通过。
- 负责人：DeepSeek Flash 为执行者；主代理负责规划、代码审核和合并决策。
- 分支与基线：`feat/task57-windows-teambition-20261230`，基线 `main` `1ca84a782436ebeb767443f647b923d428f87258`（PR #239 合并提交）。
- 修改范围：`scripts/check-native-codex.py`、`scripts/check-native-file-reference.ps1` 与任务 57 协作文档；不改生产代码、不改工作流作业结构。
- 修改前备份：工作树 `backups/task57-baseline/`，`backups/` 不提交。
- 共享资源：不操作其他 worktree、全局配置、真实账号、会话、凭据、线上模型、外部系统、数据工具或生产环境。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包；完整验证只走 GitHub Actions，macOS 保持暂停。

## 交付范围

1. 在现有 GitHub hosted Windows runner 临时目录中用 C# 编译器编译原生 `teambition-cli.exe`，只通过 `PATH` 注入。该 fixture 只接受 `project query --project-id=tbProject01 --json` 与 `project task-query --project-id=tbProject01 --unfinished --page-size=5 --json`，记录调用次数和参数，其他调用直接失败；不访问真实网络、账号或凭据。
2. `check-native-codex.py --desktop-data` 继续使用既有 NSIS 安装态应用、本地隔离 `data-mcp` 网关和临时项目，不新增打包作业，也不在生产代码增加测试后门。退出后解析任务账本与任务文档，断言普通计划入口、取消后的空闲状态、来源专用预留、固定哈希任务 ID 与来源身份一致。
3. 原生 UIA 先走普通计划入口保存并取消，确认原有路径仍可用；再经看板打开导入表单，选择本地项目和合成 Teambition 来源任务，核对项目锁定、标题、原文和 `org/project/task` 身份。修改本地目标与范围后断言原文未进入范围，勾选人工确认前断言预留按钮禁用且任务账本无写入，勾选后再断言提交前也未预留。
4. 来源计划确认后沿用同一隔离网关：只提交一次 MaxCompute `SELECT 1`，12 次轮询保留 `RUNNING` 证据，按原作业号续查取得 `SUCCESS`；随后生成设计、字段、调度、DDL、DML 与词根回执六份建模草稿。最终同一来源任务文档必须同时保留两份 JSON/Markdown 查询证据和六份建模产物，文件哈希与文档登记一致。

## 验证状态

- 本机未运行测试、构建、lint、格式、检查、安装或打包。
- 代码 head `268f170bd458fc2abfbc0185452c5a526430ac99` 的 PR 质量门 `52698612407` 通过（`changes`、`frontend`、`rust-windows` 成功，macOS 跳过）；仅 Windows、关闭 TUI/npm/prerelease 的 `Build packages` `52698625349` 通过，其中 `windows-data-workbench` 日志确认普通计划入口、来源导入与显式确认、单次查询与续查、同一任务文档两份证据与六份建模产物断言全部通过，`publish-npm` 与 `publish-prerelease` 跳过。
- 最终文档随 [PR #240](https://github.com/SophiaData/AgentTerm/pull/240) 合入 `main`（`7e2c1be1f3de3619640b0896d589daf8efe6e7ed`），macOS 保持暂停。
- 验收使用合成 Teambition 响应、合成建模字段和本地回环网关，不访问真实 Teambition、业务数据、真实账号或凭据，不包含 macOS 真机、签名或公证证据。
