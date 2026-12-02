# M1 第一切片：任务规格、文档与脚本契约存储

日期：2026-12-03。分支 `codex/managed-task-foundation`，基础提交 `a36e36f`。这是 [SPEC-AT-001 v0.2](agentterm-v1.md) 的首个宿主实现切片，当前完整 CI 状态见 [测试记录](../testing.md)。

## 已实现入口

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

## 返回值与权限边界

返回任务规格、主/子项文档和事件，以及固定 `state=saved`、`acceptanceStatus=notRun`。`contractFilesCurrent` 表示当前脚本/依赖/基准是否仍与冻结引用匹配；读取失败或内容变化返回 false，不自动更新契约。

没有启动、批准、提交验收结果或标记交付通过的接口。前端注入未知 verdict/acceptanceStatus 字段被反序列化拒绝。现有模型 Review 交付链未改成脚本新链；旧功能也没有借此次修改获得更宽松的放行条件。

不可变摘要用于发现意外/越权变化，不是针对同一 OS 用户恶意替换程序和全部数据的安全边界。M2/M4 仍须实现脚本执行环境、权限与来源约束、实际 stdout/stderr/进程回执和确定性断言判定。

## 验证与未完成部分

Windows 本地定向测试 14 项通过：非 Git 重启读回、重复请求、跨项目隔离、竞争保存、文档缺失/修改、未完成保存接回、脚本/fixture 变化、依赖环与覆盖缺口、路径/大小写、日志/未知 schema、缺锁与前端伪造字段。Unix 另有链接回归，交由 GitHub CI。

固定产品提交 `cc78cfe` 的 [GitHub 质量门](https://github.com/SophiaData/AgentTerm/actions/runs/46923035551) 三端通过，Unix 链接回归也取得通过日志。草稿 [PR #122](https://github.com/SophiaData/AgentTerm/pull/122) 未合并；此后文档更新不改变产品代码。已有 ignored 的原生专项不因此通过。

故意跳过脚本摘要比较后，`changed_script_is_visible_without_running_or_reapproving_it` 失败；恢复原字节后 14 项重跑通过。首次原型的 5 条判定器用例不属于最终实现，未列入有效测试数。

当前还没有 UI 编辑/列表入口、受管执行、原始执行日志、真正验收运行器或并行调度。M1 的请求/存储和依赖验证部分取得代码证据，整个 M1 及 A01–A27 均不能据此标为全部完成。下一切片接通任务编辑/读取与批准身份，再按计划推进执行。
