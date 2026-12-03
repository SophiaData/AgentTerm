# M1 宿主任务规格、文档与方案批准

日期：2026-12-03。分支 `codex/managed-task-foundation`，基础提交 `a36e36f`。这是 [SPEC-AT-001 v0.2](agentterm-v1.md) 的首个宿主实现切片，当前完整 CI 状态见 [测试记录](../testing.md)。

## 第一切片的入口

在 Tauri 宿主注册 `save_managed_task_spec(projectId, input)` 与 `read_managed_task_spec(projectId, requestId)`。项目须已在应用登记，使用核实后的本机目录；非 Git 项目也可保存。

`input` 包含 requestId、标题、目标、范围、验收条件表、工作项与脚本契约。工作项包含角色、依赖、允许文件、输出和验收条件 ID。保存前检查完整性、重复/未知依赖、依赖环、Windows 大小写冲突和路径边界。纯分析子项允许 writePaths 为空。

脚本契约包含 checkId、criterionIds、断言描述、脚本及依赖/fixture 的相对路径与 SHA-256、超时。每个条件须映射到脚本，重复/未知条件拒绝。这里只验证结构、引用和摘要，不能证明自然语言条件的语义覆盖，也不运行脚本。

宿主以固定应用数据目录为根，不接受客户端存储路径。同项目同 requestId 对应同 taskId，相同输入重试返回原记录；不同输入拒绝覆盖。外部来源去重、方案新修订、人工批准和队列领取尚未接入。

## 文件与恢复

```text
agentterm-managed-tasks/
  store.lock
  managed-<项目与请求的摘要>/
    spec.json
    task.md
    items/<itemId>.md
    acceptance-contract.json
    events.jsonl
    ready
```

spec.json 保存 schemaVersion 2、任务/项目身份、输入摘要和创建时间。task.md 与子项文档由宿主生成，回读时逐字节核对。events.jsonl 目前只有真实的 `specSaved` 宿主事件，含任务、方案、序号、前一摘要和当前摘要；它不是 Agent 执行日志。

最后写入 ready 标识完整快照。缺 ready 时普通读取报错；同请求重试只允许补齐尚未提交的缺失文件，已存在的冲突文件或截断尾部不覆盖。ready 存在后文档缺失/被改一律阻断，不能用保存操作悄悄修复。未知 schema、错误身份、日志损坏、锁缺失和路径链接均保留原件并报错。

最多保存 1,000 个任务目录，读取单文件上限 1 MiB，路径/工作项/验收项有独立上限。达到容量时停止新增，本切片不提供自动归档或删除。历史任务账本和已有 delivery 数据不改写。

## 第一切片的返回值与权限边界

返回任务规格、主/子项文档和事件，以及固定 `state=saved`、`acceptanceStatus=notRun`。`contractFilesCurrent` 表示当前脚本/依赖/基准是否仍与冻结引用匹配；读取失败或内容变化返回 false，不自动更新契约。

没有启动、批准、提交验收结果或标记交付通过的接口。前端注入未知 verdict/acceptanceStatus 字段被反序列化拒绝。现有模型 Review 交付链未改成脚本新链；旧功能也没有借此次修改获得更宽松的放行条件。

不可变摘要用于发现意外/越权变化，不是针对同一 OS 用户恶意替换程序和全部数据的安全边界。M2/M4 仍须实现脚本执行环境、权限与来源约束、实际 stdout/stderr/进程回执和确定性断言判定。

## 验证与未完成部分

Windows 本地定向测试 14 项通过：非 Git 重启读回、重复请求、跨项目隔离、竞争保存、文档缺失/修改、未完成保存接回、脚本/fixture 变化、依赖环与覆盖缺口、路径/大小写、日志/未知 schema、缺锁与前端伪造字段。Unix 另有链接回归，交由 GitHub CI。

固定产品提交 `cc78cfe` 的 [GitHub 质量门](https://github.com/SophiaData/AgentTerm/actions/runs/46923035551) 三端通过，Unix 链接回归也取得通过日志。草稿 [PR #122](https://github.com/SophiaData/AgentTerm/pull/122) 未合并；此后文档更新不改变产品代码。已有 ignored 的原生专项不因此通过。

故意跳过脚本摘要比较后，`changed_script_is_visible_without_running_or_reapproving_it` 失败；恢复原字节后 14 项重跑通过。首次原型的 5 条判定器用例不属于最终实现，未列入有效测试数。

## 第二切片：修订、历史回读和方案批准

- `revise_managed_task_spec(projectId, expected, input)` 接收原任务请求和所见方案版本。`expected` 包含 `taskId`、`revision` 和 `planDigest`。实质变更生成新修订，原版本及其确认记录仍可读取。相同版本的重复内容保持幂等。变更验收条件或脚本检查时，契约版本递增一次。
- `read_managed_task_spec(projectId, requestId, revision?)` 默认返回当前版本。指定旧版本时返回该版本的主/子项文档及确认记录，状态为 `superseded`。响应也包含当前最新版本号和任务事件。旧有版本 1 数据沿原目录读回。
- `confirm_managed_task_plan(projectId, requestId, expected)` 从主窗口发起，宿主在系统对话框显示项目目录、任务和方案版本。明确点选批准后，宿主重新核对任务/方案身份、项目登记和脚本文件摘要。确认记录来自本机对话框，代表本机用户操作。对话框取消返回空结果。同一版本重复确认返回原回执。
- 修订落为 `revisions/<revision>/` 下的完整快照。快照写完后才向 `events.jsonl` 追加 `specRevised`。中断时可以用相同输入补齐尚未提交的快照，冲突、日志截断和身份异常保留原件。每项任务最多保存 32 个方案版本。
- `planApproved` 事件绑定任务/方案版本、项目登记、验收契约版本与摘要。重新登记同路径的项目会使旧批准失效。脚本摘要偏离期间，读取状态为 `approvalStale`，恢复完全相同的冻结字节可重新匹配原契约。修订后必须重新确认。

方案批准后的 `acceptanceStatus` 仍为 `notRun`。受管执行、运行日志及验收脚本运行器继续按 [任务台账](../tasks.md) 推进。

## 第三切片：任务方案列表与详情

- 从「工作 → 任务方案」打开登记项目的本机方案列表。macOS 等使用本地任务工作台的环境从工作台标题栏进入。列表使用 `list_managed_task_specs`，重新启动后读回已提交方案，未提交快照不显示。打开一项后，宿主完整核对版本、文档、契约和日志。
- 表单可编辑目标、范围、工作项、依赖、允许写入的路径、预期产物和验收条件。脚本及依赖、基准文件使用相对项目目录的路径。宿主 `read_managed_task_file_digests` 按明确路径返回原始字节的 SHA-256。编辑时沿用已有摘要，勾选「重新读取验收文件摘要」后重新计算。
- 详情默认显示当前方案。切换历史版本可回看原目标、验收契约和本机批准，编辑与批准入口只在当前版本显示。取消原生对话框时仍显示待批准。验收文件变化后，重新读取当前方案会显示批准已失效，保存新的契约修订后重新确认。
