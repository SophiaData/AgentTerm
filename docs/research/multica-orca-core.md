# Multica、Orca 核心研究与 AgentTerm 取舍

研究日期：2026-12-02。结论用于 [AgentTerm 首版规格](../specs/agentterm-v1.md)，不代表参考产品实机验收或全仓审计。

## 1. 研究问题与证据范围

研究只回答五个问题：任务如何进入执行；多个 Agent 如何分工交接；CLI 与会话怎样管理；故障后如何避免重复执行；什么事实支持验收和交付。

| 对象      | 固定基线                                   | 本轮范围                                                                                                |
| --------- | ------------------------------------------ | ------------------------------------------------------------------------------------------------------- |
| Multica   | `35b54a3742bb51bdf5ffa688655367ec98044862` | 官方 README；Agent 接口、任务领取、终态补投、状态推导、工作流交接源码关键段；复用既有审核研究并标明来源 |
| Orca      | `33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0` | 官方编排、工作树、聊天、恢复、差异审查文档；启动回执丢失、完成回执核对源码和一个测试文件                |
| AgentTerm | `a36e36f5778f4a2337475f39e304427dc70160a0` | 现有交付模型/引擎/适配器/工作树、CLI/ACP、主任务账本、本地小队，以及已有验收记录                        |

Multica 本机上述直接读取文件在研究时没有未提交改动。Orca 按固定提交读取，不能用后续 `main` 变动替代本表基线。本轮没有安装或运行两款参考产品，没有执行其测试。此前 Multica 浏览器操作属于历史证据，详见 [旧实机对照](../multica-parity.md)。

## 2. Multica：任务是协作的中心

### M1：任务、运行和交接保持关联

[README](https://github.com/multica-ai/multica/blob/35b54a3742bb51bdf5ffa688655367ec98044862/README.md#what-is-multica) 将需求、执行、决定和差异关联到同一 Issue。AgentTerm 应采用这种连续任务体验：从任务看到当前执行者、阻塞、历史尝试和交付物；讨论不能成为另一份任务状态。

### M2：Agent 接口统一，能力按执行器声明

[agent.go:19](https://github.com/multica-ai/multica/blob/35b54a3742bb51bdf5ffa688655367ec98044862/server/pkg/agent/agent.go#L19) 定义 `Backend.Execute`，通过 Session 交付消息流与结果；`ExecOptions` 包含目录、模型、恢复身份和可选补充消息能力。部分选项只由对应 backend 实现。可借鉴统一接口与能力协商，不能推导所有 CLI 都支持同一种恢复、取消和实时输入。

### M3：领取身份与开始执行分别核对

[task.go:4712](https://github.com/multica-ai/multica/blob/35b54a3742bb51bdf5ffa688655367ec98044862/server/internal/service/task.go#L4712) 的 `StartTaskForClaim` 校验任务、runtime 和 dispatchedAt，事务内锁领取记录；重复开始可以读回原运行。这支持我们的 `taskId + generation + dispatchId` 身份要求，不能只凭“有个进程”认领任务。

### M4：终态补投有价值，但持久化失败策略须自行决定

[daemon.go:6818](https://github.com/multica-ai/multica/blob/35b54a3742bb51bdf5ffa688655367ec98044862/server/internal/daemon/daemon.go#L6818) 集中处理终态回调：先尝试持久化，再发送，确认后清理；本地保存失败仍尝试直接发送。AgentTerm 借鉴同身份补投，但对创建/启动意图采取更保守策略：持久化失败禁止新副作用，已有执行进入待核实。不能把参考端的可用性取舍当成我们的授权规则。

### M5：能否连接与是否忙碌是两个维度

[derive-presence.ts:1](https://github.com/multica-ai/multica/blob/35b54a3742bb51bdf5ffa688655367ec98044862/packages/core/agents/derive-presence.ts#L1) 将 availability 与 workload 分开推导。AgentTerm 的 CLI 存在、登录未知、执行器可达、排队、运行中必须分别表示；检测到可执行文件不能显示“正在工作”。

### M6：工作流状态不代替绑定版本的批准

[issue_workflow.go:1400](https://github.com/multica-ai/multica/blob/35b54a3742bb51bdf5ffa688655367ec98044862/server/internal/handler/issue_workflow.go#L1400) 的 handoff preview 只读计算影响；[issueworkflow.go:880](https://github.com/multica-ai/multica/blob/35b54a3742bb51bdf5ffa688655367ec98044862/server/internal/issueworkflow/issueworkflow.go#L880) 生成下一步和返工指引，相关分支明确 run 结束不自动推进状态。既有 [审核链研究](../multica-coarse-review-supplement.md) 进一步区分 PR 合并同步、检查聚合和人工批准；这些深层结论属于历史研究，本轮未重新审完整调用链。

**采用**任务详情、角色分配、阻塞提示、执行记录与产物关联。**简化**组织/成员层级、复杂视图、邀请/计费、跨组织权限和大型自动化平台。AgentTerm 的开工与交付批准仍由宿主强制检查具体版本。

## 3. Orca：会话与工作区构成多 Agent 执行基础

### O1：Run、Task、Dispatch 不是同一件事

[orchestration.mdx:27](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/docs/site/content/docs/cli/orchestration.mdx#L27) 定义持久 Run、带依赖的 Task、单次 Dispatch、消息和 decision gate。Run 本身不负责调度或放置 worker。AgentTerm 要借鉴身份拆分，自行实现单主任务和子项调度策略；不能声称套用 Run 就有调度器。

### O2：派发、观察、回报、释放形成完整生命周期

[编排文档:39](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/docs/site/content/docs/cli/orchestration.mdx#L39) 描述 `worker-start → worker_done → worker-read/release`，完成回报绑定 task 和 dispatch；协调者可被消息唤醒。第 72 行规定：检查工作完成但发现缺陷，也可以回报 `succeeded`。因此该字段不是“验收通过”。本项目另设执行结果、检查结论和交付批准。

### O3：未知回执不能触发重复启动

[worker-start-timeout.ts:12](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/src/cli/orchestration/workers/worker-start-timeout.ts#L12) 在超时后按原 requestId 查询回执，已接受但未确认启动时返回检查动作，不推断 worker 已死。[对应测试:13](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/src/cli/orchestration/workers/worker-start-timeout.test.ts#L13) 断言请求序列只有一次 workerStart，随后 requestShow。本轮阅读了测试，未运行。

[orchestration-worker-settlement.ts:4](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/src/cli/orchestration/workers/orchestration-worker-settlement.ts#L4) 对缺少生命周期判定的完成回执进一步核对 task、dispatch 和报告身份；无法确认则 `operation_unknown`。这是客户端特定核对路径，不证明服务端全部路径已审计。

### O4：结束一轮、会话休眠、进程退出分别处理

[编排文档:201](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/docs/site/content/docs/cli/orchestration.mdx#L201) 区分 settled、ended、destroyed。静默和超时不是退出证据，worker-stop 未确认时返回未知。我们采用这种证据分层，主任务释放还要核对所有后代执行和外部作业。

### O5：Worktree 隔离文件，不能替代完整安全边界

[worktrees.mdx:8](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/docs/site/content/docs/model/worktrees.mdx#L8) 将分支、文件和 Agent 终端放在独立工作树。第 38 行以后也描述共享目录和复制忽略文件。AgentTerm 采用每个写入工作项独立目录，首版不自动共享可写构建目录、不复制凭据、不自动删除工作树。Git 元数据、外部系统仍可能共享，需要独立资源锁和授权。

### O6：Chat/CLI 延续存在能力与身份边界

[native-chat.mdx:18](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/docs/site/content/docs/agents/native-chat.mdx#L18) 明确：部分跨形态延续会创建带对话副本的新会话，并非原地切换同一进程；已有 terminal-backed chat 则可能只是同一会话换视图。支持范围依赖 provider 和 host。因此修正此前仅按 README 得出的笼统“无损切换”描述：AgentTerm 首版不承诺所有 CLI 双向转换。

### O7：守护进程保活与机器重启恢复不同

[session-restore.mdx:10](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/docs/site/content/docs/model/session-restore.mdx#L10) 描述 daemon 持有 PTY，桌面退出后可重连原进程；机器重启或 daemon 崩溃仍会结束进程。AgentTerm 当前采用应用托盘进程，先保证受控退出与明确 ID 恢复，不为首版引入独立守护服务。

### O8：审查反馈应一次成批交回

[annotate-ai-diff.mdx:14](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/docs/site/content/docs/review/annotate-ai-diff.mdx#L14) 将行级意见汇总后发给指定 Agent。首版借鉴“意见绑定产物版本并成批退回”，差异展示可沿用本机或 GitHub 链接，不要求先重做完整编辑器。

Orca 的编排文档在此基线仍标为 Experimental。参考机制不代表其接口可直接成为 AgentTerm 的稳定依赖。

## 4. AgentTerm 的真实起点

| 范围           | 固定基线证据                                                                                                                                                   | 当前结论与差距                                                                      |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| 单主任务       | [task_ledger.rs](../../src-tauri/src/task_ledger.rs)；[delivery/engine.rs](../../src-tauri/src/delivery/engine.rs) `progress/verify_reservation`               | 有全局占用及代次；新调度器须复用，不能再开第二个主任务锁                            |
| 角色配置       | [delivery/model.rs](../../src-tauri/src/delivery/model.rs) `Agent/Agents/Item/Plan`                                                                            | 支持 Claude、Codex、DSH，工作项目前是前端/后端枚举；没有通用依赖图                  |
| 执行方式       | [delivery/agents.rs](../../src-tauri/src/delivery/agents.rs) `command/BuildReport`；[workspace.rs](../../src-tauri/src/delivery/workspace.rs) `validate_edits` | 现有受管路径主要让 Agent 返回文本改动，宿主验证后写入；不能称为通用原生工作区 Agent |
| 顺序推进       | [engine.rs](../../src-tauri/src/delivery/engine.rs) `advance/agent_result/reconcile_processing`                                                                | 使用当前 item、最后一次未决尝试和单工作树；首版内部并行属于新设计                   |
| 测试与复核     | [agents.rs](../../src-tauri/src/delivery/agents.rs) `ReviewReport.check`；[历史测试记录](../testing.md)                                                        | 有 SHA 核对及历史真实串行交付证据；未证明新的并行整合版本已通过                     |
| 手动 CLI/ACP   | [sessions.rs](../../src-tauri/src/sessions.rs)、[tools.rs](../../src-tauri/src/tools.rs)、[acp.rs](../../src-tauri/src/acp.rs)                                 | 保留 PTY 和 DSH ACP；手动会话不自动纳入受管任务                                     |
| 本地小队       | [local_squads.rs](../../src-tauri/src/local_squads.rs) `Squad/SquadRoster`                                                                                     | 有本机工具成员和队长配置；配置存在不能证明委派调度已实现                            |
| 原生界面与打包 | [testing.md](../testing.md) 各固定提交记录                                                                                                                     | 有项目/视图等专项证据；本轮文档不新增功能验收结论                                   |

## 5. 我们自己的选择

2026-12-02 用户新增硬要求：每项任务必须有文档和日志，验收只能由脚本判定。下表采用此最新要求；上文参考产品和旧 AgentTerm 的模型复核机制仅是已观察事实。

| 决策     | 采用                                                     | 收敛或延期                                                 |
| -------- | -------------------------------------------------------- | ---------------------------------------------------------- |
| 产品中心 | Multica 的任务上下文与交接；Orca 的执行身份与工作区      | 不按两者页面数量定义完成度                                 |
| 多 Agent | 用户已确认：一个主任务，内部独立子项可并行               | 多主任务并发、递归无限扩队延期                             |
| CLI      | 统一能力接口、原生登录、明确恢复身份；DSH 是执行端之一   | 不把业务调度塞进 DSH 内核；不做首版账号托管或 CLI 自动升级 |
| 验收     | 受信脚本真实执行、文档日志与版本绑定、人工确认交付       | 模型复核仅为辅助意见，不签发通过；退出码 0 单独不足以验收  |
| 轻量     | Tauri 现有应用、三类主入口、可选外部来源、有限记录与容量 | 不要求服务器/容器/外部数据库；手机端、云 VM、插件市场延期  |

首版规格是自主设计；本轮未复制参考产品实现。Multica 的 [LICENSE](https://github.com/multica-ai/multica/blob/35b54a3742bb51bdf5ffa688655367ec98044862/LICENSE) 含额外条件及企业目录例外，不能按纯 Apache 许可处理；Orca 的 [LICENSE](https://github.com/stablyai/orca/blob/33e2c0cc6d6c18625b5bd40ad09b5bb02ededea0/LICENSE) 为 MIT。以后若引入实际代码，按具体文件登记来源与许可；当前采用机制研究与自有实现。

## 6. 研究停止点

本轮已足以确定产品边界、关键身份、故障原则和首版验收项。未读部分包括两项目完整服务端持久化链、全部 provider、云端/移动端和商业功能；不声称完成全仓理解。下一步按 [实现与验收计划](../specs/agentterm-v1-acceptance.md) 验证我们自己的状态机，而非继续扩大参考阅读。
