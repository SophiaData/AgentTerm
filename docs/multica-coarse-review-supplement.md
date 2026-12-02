# Multica 审核闭环补充分册

固定源码 HEAD：`35b54a3742bb51bdf5ffa688655367ec98044862`。源码根：`C:/Users/Administrator/.multica/server`。本批是有限关键段粗读，共 12 个关键文件（包括仅做符号定位的文件），不计入全文已读账本；没有新全文 ACK。所有结论只覆盖下列证据，不代表完成全仓安全审计。

独立证据位于 [evidence.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-review-supplement/evidence.json)，逐条记录实际显示的行号、读取级别、工作区 SHA-256 和机制笔记。附录按文件列读取段与双 SHA。工作区为 CRLF，Git blob 为 LF：reader 校验只允许 CRLF→LF 后与固定 HEAD 相等，不能把换行差异当版本漂移。

原 [后端分册](E:/AgentTerm/delivery-work/docs/multica-coarse-backend.md) 保持冻结，本批补其审核待办。未重读 `task.go`、未扩展其他 lane，也未运行测试、业务、数据库语句、浏览器或部署操作。源内命令和删除语句均为研究对象，没有执行。

## 1. 结论与状态含义

Multica 把 workflow handoff 建在普通 issue 状态更新之上。预览接口会算出接收人、已有运行和 brief，但不签发审批票据，正式更新不要求携带预览确认 token。工作流配置权与每次状态变更权是不同的检查；本批已读链没有把“人看过预览”作为运行前置条件。

run 完成、issue 状态变化、reviewer 任务去重、GitHub checks、PR 合并及人工批准必须分别解释。复用原分册精读结论：provider 完成与 task completed 不自动代表 issue done 或人工通过。本批核心 brief 又明确写出 run 结束不会推进状态；进入下一步是 agent/member 显式写状态，或另一条 PR 合并同步链所致。

| 事实                  | 已证实现                                                                          | 不应推导出的保证                                        |
| --------------------- | --------------------------------------------------------------------------------- | ------------------------------------------------------- |
| workflow 下一步/返工  | `NextStatusKey`、`BackStatusKey` 决定 brief 中推荐的状态指令，目标 handler 可变化 | 人工已批准、只能走这两条边、旧 run 已物理停止           |
| task completed        | 原分册的任务终态与回执链                                                          | issue 已验收、所有测试成功、获准合并/上线               |
| reviewer head         | SQL 选择一个当前 review head，已有精读证明其参与去重                              | 对全部 PR 的批准票据，或 reviewer 必为人类              |
| checks passed 展示    | 当前快照的聚合状态；`neutral/skipped` 也计入 passed                               | AgentTerm 所有必需校验都成功                            |
| 所有 linked PR merged | 满足额外配置/状态条件时直接更新 issue                                             | Multica 执行了外部合并审批、PR 必须先经某 reviewer 同意 |
| 人工确认              | 已读配置管理有角色门禁，普通状态写入有权限/状态/部分旧步骤检查                    | 每次开工或上线均有可追溯且不可绕过的审批                |

## 2. 谁能触发 handoff，强制检查在哪里

### 2.1 配置权

[issue_workflow.go](C:/Users/Administrator/.multica/server/server/internal/handler/issue_workflow.go:440) 的 workflow 编辑检查允许 workflow owner 或 workspace owner/admin。Default 没有独立 owner，因此由 workspace owner/admin 管理。项目 workflow 的设置允许 workspace owner/admin 或人类 project lead，并仍要求项目可见；管理角色不在该入口豁免项目可见性。

`SetIssueWorkflowHandoff`（1096–1190）在事务内锁状态目录、读 workflow、重新检查编辑权，再做 `ValidateHandoff` 和 handler 检查。agent/squad/member 走 assignee 校验；与现有 step 相同的 handler 可以跳过重复 handler 校验。这是在修改配置时检查接收方，不是为未来每次开工产生人工授权。

[核心定义](C:/Users/Administrator/.multica/server/server/internal/issueworkflow/issueworkflow.go:511) 校验 handler 类型、必要 ID、可 handoff 的状态、指令长度和 next/back 引用。next/back 不能指向自己且必须在 workflow 中。新配置禁止 `creator`，resolver 仍保留兼容；`project_lead` 动态取 lead 的类型/ID，resolver 本身没有把接收方限定为 human。配置为“交给负责人”不能据此当作人工审核门禁。

### 2.2 实际触发权与调用链

普通更新链为：

`UpdateIssue → loadIssueForUser → 解析状态/项目/assignee → resolveActor + agentRunOnIssue → applyIssueWorkflow → 校验 handoff 接收者及项目访问 → 状态写事务 → advanceRunStep → 复用原分册的 WillEnqueueRun/派发路径`。

证据：[issue.go](C:/Users/Administrator/.multica/server/server/internal/handler/issue.go:4077)、[issue_workflow_entry.go](C:/Users/Administrator/.multica/server/server/internal/handler/issue_workflow_entry.go:143)。普通 issue 更新入口沿用身份和资源可见性边界；原分册路由表只把部分 supplement/environment 写入口另标 Human。这里没有新增“只有 workflow owner 可移动状态”或“只有当前 reviewer 可批准”条件。**本批未重新打开路由、`loadIssueForUser`、`resolveActor` 底层，不能扩大成所有 guest/agent 均可写。** 对允许进入该更新入口的 member/agent，请求仍需通过本节检查。

| 更新情形                                            | workflow 行为                                                                           |
| --------------------------------------------------- | --------------------------------------------------------------------------------------- |
| 同项目显式改变状态                                  | 目标 step 有 handler 时可改负责人，随后满足派发条件则启动运行                           |
| 同请求显式改 assignee，或 triage 分支               | 跳过自动 handoff，保留该分支的语义；不应把所有状态更新当自动交接                        |
| 移动项目                                            | 可映射兼容状态；只有显式 `enter_workflow_step` 才进入 handoff，普通项目移动属于行政调整 |
| 沿用原状态                                          | 不因当前 workflow 后来不再列该状态就自动拒绝保存                                        |
| named workflow                                      | 新目标状态须在 workflow 中；Default 的兼容范围较宽                                      |
| 成功解析为同 issue 的旧 run，且其绑定 step 已被移走 | 适用 workflow 下的显式状态写返回 `workflow_step_moved` 409                              |

`agentRunOnIssue` 对非 agent、task ID 解析失败、查任务出错或任务不属于该 issue 返回 nil。旧步骤保护依赖成功识别 caller run；这不是所有异常都拒绝写入的实现。该 guard 在 apply 阶段运行；本批读到的后续 issue 行锁函数负责刷新未修改字段，没有重新计算该 guard。不能宣传它已消除所有“检查后状态又改变”的竞态。

`ExpectedRevision` 是可选指针（issue.go 3787、4148–4157），仅提供时检查正数、初始 revision 并传给 DB；冲突映射到 409。本批未读 `UpdateIssue` SQL，不能声称所有调用强制 revision CAS。普通状态路径在事务内锁行，更新 issue 与停止终态 wakeups 同事务；**停止 wakeups 不等于停止现有执行进程。**

`SuppressRun` 默认为 false；它只是这次写状态/负责人时暂不派发，不撤销该状态变化。`HandoffNote` 是兼容旧客户端的输入，仅起 run 时消费、不存 issue。`StopPreviousAssigneeRuns` 是显式选择；同 assignee 不取消，handoff 发起 agent 的自身 run 保留，逐个取消失败只记日志。不得把交接或取消状态当成已确认物理停止。

### 2.3 预览不是批准记录

[PreviewWorkflowHandoff](C:/Users/Administrator/.multica/server/server/internal/handler/issue_workflow.go:1400) 调用 `applyIssueWorkflow` 时传 `run=nil`，只计算 who、previous runs、brief。没有落库授权记录、revision/head 绑定、一次性确认凭据。正式更新请求字段也没有强制的 preview/approval token。

因此预览可供用户判断影响，但不能作为“已批准开工”的服务端证据。项目切换的行政 remap 与普通 handoff 不同；切换事务完整后段本批未读，不能凭注释提升为所有路径保证。

## 3. 返工、拒绝、重跑与 run 结束

[Brief](C:/Users/Administrator/.multica/server/server/internal/issueworkflow/issueworkflow.go:794) 生成执行指引：`Step done` 指向配置 next 或按顺序找到下一状态，`Needs changes` 指向 `BackStatusKey`，不能继续时可设 blocked 并评论。它不是审批状态机的执行引擎；本批未见要求实际状态更新只能沿 next/back 的条件，已读校验主要是状态属于 workflow 与旧 run step 检查。

不同指令的硬度必须区分：

- `writeStepMovedIntro` 提示旧 run 不再改状态、不重试被拒写入、留评论并由 member 查看后显式 rerun；409 guard 是部分服务端强制，提示词中的“member 查看”不是票据校验。
- Observer brief 要求非 assignee 把状态留给负责人，除非被明确要求改变；这个 brief 函数没有强制读写隔离。
- handlerless span 在特定末端可提示 `done` 由 human 设置；终态 brief 提示只有 member 明确要求才重开。不能将这些提示扩展成全局“agent 永远不能写 done/重开”的后端保证。
- `advanceRunStep` 只在 agent 自己成功变更状态后更新该 task 的绑定 step；更新失败只日志。失败后 issue 与 run step 可能短时不一致，不能假定写状态与绑定步骤永远同事务。

run 结束不自动推进：核心 brief 911–917 明确声明此点；原 [后端分册 §4](E:/AgentTerm/delivery-work/docs/multica-coarse-backend.md:114) 已读的任务主干也区分 provider/task 终态与 issue 状态。本批不重读 `task.go`。

手动 rerun 复用旧证据：按历史 task 的 agent 与 invoke 权限，不默认改成当前 assignee；task-scoped 入口仍查 workspace/project 可见性。source-context quick-create 重跑要求原 requester 与来源上下文仍可用，失效 409，不能静默重建。停止/恢复、清理不确定时要求人工 rerun 的主干见原分册 106–114。这里只继承已读结论，不把它算作本批新源码覆盖。

## 4. PR 合并后同步 issue：另一条独立路径

[pr_auto_complete.go](C:/Users/Administrator/.multica/server/server/internal/handler/pr_auto_complete.go:158) 的决策使用 linked GitHub/VCS PR 状态、workspace 目标配置、issue opt-out、triage/terminal 和 workflow 可用状态。默认目标为 done；配置可选择符合条件的 started/done 类目标（排除 blocked）或 none。任何 open/draft 等待，closed 未合并阻止，只有所有关联项 merged 才进入更新。

**这条决策没有验证 checks 通过、reviewer 批准、人工确认或当前审批 head。** 它同步已经发生的 merge，不是 Multica 代替 Git 托管平台执行合并，也不能据此推断外部 branch protection 是否开启。

GitHub 调用链：

`HMAC 校验 webhook → PR mirror（head、状态、时间）→ 自动 link 集合变化，或首次状态变成 merged → maybeAutoCompleteIssue → MoveIssueFromPullRequests + StopClosedIssueWakeups → commit → issue/父子事件与活动`。

已读 [github.go 1763–1864](C:/Users/Administrator/.multica/server/server/internal/handler/github.go:1763) 对 mirror 保留更新前状态；只有首次 merged 才把所有关联 issue 纳入评估，手动 link 也包括在内。旧事件由 PR 更新时间防回退；GitHub 功能关闭或跨 workspace link 判定不确定时，不做关联/状态副作用。后续已 merged PR 的 label/edit 不因重复送达再次完成被人重开的 issue。

自托管 VCS 的 [mirrorVCSPullRequest](C:/Users/Administrator/.multica/server/server/internal/handler/vcs_webhook.go:244) 使用相同自动完成逻辑；连接本身就是自动关联 opt-in，连接只属于一个 workspace，不额外沿用 GitHub 总开关。旧事件还以 provider updatedAt 检查是否应跳过 link 副作用。缺事件时间时回退 now，不能称为严格外部顺序保证。

`MoveIssueFromPullRequests`（[pr_automation.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/pr_automation.sql:1)）在写入语句中核对：同 workspace/issue、当前 status 等于 expected status 且不等 target、至少一条 link、GitHub 与 VCS 都不存在非 merged PR；成功 revision+1。**它是 expected status 条件，不是 expected revision 条件；WHERE 不重核 opt-out、triage、workspace 目标或 workflow 目录。** 语句快照内重查 link 也不等于串行化所有 link/config 并发修改。

该更新直接写状态，不调用普通 workflow handoff、不启动对应 agent run，即使配置目标是带 handler 的 started 状态。配置变化、reopen issue、接受 triage 不单独触发自动完成；link/unlink 和 PR 事件会重新评估。

issue 自动完成开关（612–651）使用 `requireUserID + loadIssueForUser`，保存 `resolveActor` 的类型/ID并记 activity；此 handler 没有附加 human/admin-only 分支，也不会当场调用 `maybeAutoCompleteIssue`。link/unlink 入口同样先查身份和 issue 可见性。不能把 `requireUserID` 名称解释成人类审批；其身份底层沿用既有主干证据。

失败边界：PR mirror 与后续自动完成不是同一事务。若 PR 已持久为 merged，而后续自动完成失败，下一次相同 merged 事件不一定再次进入该分支；新的 link 变化仍可能触发。**本批没有证明存在针对所有此类漏同步的持久补偿队列**，不能把事件触发写成最终必达。该结论是由已读提交顺序与首次 merged 条件推导，未做故障注入。

## 5. review head、checks 快照和 reviewer 的边界

### 5.1 三种 head/结论不能混用

| 对象               | 真实绑定方式                                                                        | 局限                                                                    |
| ------------------ | ----------------------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| PR 镜像 head       | webhook 写入每 workspace 的 PR 行                                                   | 是本地已接收的 head，不能保证永远等于远端此刻最新提交                   |
| checks 快照 head   | 写时 SQL 以 PR id + 当前镜像 head CAS；读时响应要求 snapshot head 等于 current head | 不绑定审核人、base branch、部署目标或计划范围；同 head 下条件仍可能变化 |
| reviewer 去重 head | issue 的一条候选 PR head                                                            | 不覆盖全部 PR 集合，不是 approval 记录                                  |

[GetIssueReviewHeadSha](C:/Users/Administrator/.multica/server/server/pkg/db/queries/github.sql:235) 联合 GitHub/VCS，取非空 head，open/draft 优先，再按 `pr_updated_at DESC LIMIT 1`。没有活动 PR 时回退最新 closed/merged；没有带 head 的关联 PR 时返回无行。SQL 注释说明调用者退化为 `(issue_id, agent_id)` 去重；该 fallback 的调用实现本批未新读。相同更新时间未给额外排序键，选择的一条也不能当整组 PR 的版本标识。

原分册 32、118、166 复用精读：review SHA 参与任务入队/去重、会话/输入和 squad；本批补实了 SHA 的数据库来源。它使新 head 不被旧 pending review 当同一轮的设计成立，但不证明每个具体 reviewer 调用都覆盖、拒绝后必有新人工审批或 head 变化自动撤销批准票据。

### 5.2 旧 head 的检查结果如何失效

[UpsertGitHubPullRequest](C:/Users/Administrator/.multica/server/server/pkg/db/queries/github.sql:91) 更新 `head_sha`，但不会物理清空旧 snapshot/check rows。旧 `mergeable_state` 有 clear/preserve/set 三态。SQL 以 provider PR 更新时间 `>=` 防旧事件回退；它不是所有相同时间事件的严格排序。

`ListPullRequestsByIssue` 只聚合 check head 等于 **snapshot_head_sha** 的行，随后 [响应转换](C:/Users/Administrator/.multica/server/server/internal/handler/github.go:233) 再要求 feature enabled、snapshot 已取回且 snapshot head 与 PR 当前 head 相等，才展示 API mergeability/checks。两层合起来隐藏旧 head 快照；不能单独把聚合 SQL 说成已校 current head。

30 分钟 stale 阈值只给 open/draft 快照加显示标志，陈旧快照仍可展示。0 个 checks 不等于已通过。SQL 将 completed 的 success/neutral/skipped 都计 passed；失败包括 failure/cancelled/timed_out/action_required/startup_failure/stale/error，未完成或无 conclusion 计 running。展示统计不能直接充当 AgentTerm 必需检查白名单。

GitHub webhook 对 check_suite/check_run/status 只排入权威 API 快照刷新；无 PR 号时按 head SHA 反查 PR。已读 switch 没有 `pull_request_review` case，未知事件接受后忽略；这仅说明该 webhook 入口，不表示全仓没有 reviewer。自托管 CI 以 connection+SHA+context 写状态并通知当前 head 的关联 issue，该 handler 不推进 issue。VCS 底层 SQL 本批未读，不能平移 GitHub 的完整快照保证。

### 5.3 刷新、失败与恢复

[refresh.go](C:/Users/Administrator/.multica/server/server/internal/integrations/ghsnapshot/refresh.go:410) 的 `applySnapshot` 在每个 PR 独立事务里先执行 [head CAS](C:/Users/Administrator/.multica/server/server/pkg/db/queries/github_snapshot.sql:19)，0 行就整份丢弃；成功才全量替换该 PR 的 check rows并 commit，然后调用 onApplied。相同 installation 地址可以映射多个 workspace，逐行应用，不是所有 workspace 一起原子提交。已读 callback 发布 PR 更新事件，没有调用 issue 自动完成。

进程内 Manager 按 PR address 保持一个 in-flight、合并一个 trailing 请求，head 切换期间的新事件可触发后继刷新。此去重不等于跨进程分布式锁；SQL只比较 head，没有 fetched_at 单调条件，因此不能据此承诺同 head 的跨实例响应永不后写旧信息。

默认源码参数：12 个刷新 worker、2048 队列、页面 TTL 60 秒、未决 TTL/sweep 间隔 10 分钟、每批 200、冲突 watch TTL 5 分钟。有界 chase 按 30 秒/1 分钟/2 分钟/5 分钟退避，最多 12 次；repo 合并后冲突 watch 另在 30 秒/3 分钟刷新。**这些是被研究软件的常量，本任务未运行，也未改变本任务三路并发上限。**

队列满会丢 enqueue/trailing，依赖后续事件、页面或周期 sweep 补偿；fetch/应用失败保留原快照；限流按 installation 延后，避免无限即时重试。已决快照退出普通 undecided sweep，冲突 watch 另补 base branch 改变；关闭 PR 不在普通 sweep 中。不能说“所有丢失刷新均保证在一个 TTL 内恢复”。GraphQL 客户端、分页完整性、`PRSnapshot.Decided()` 与远端 reviewer reviewDecision 本批未读，均列未验。

## 6. AgentTerm 实施时应保留的硬规则

以下是本次阅读导出的实现要求，不表示 Multica 或 AgentTerm 现有产品已经全部满足。开工和上线必须分别授权，普通 issue/status、run completed、PR merged、checks 展示不能代替这些授权。

| 实施面        | 服务端必须强制的规则                                                                                                                   | 页面需要表达的事实                                                |
| ------------- | -------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- |
| 开工确认      | 由有权的人类主体形成可追溯授权，绑定 workspace/issue revision、计划与允许改动范围、执行主体；在真正派发/开始时校验，不只在预览时检查   | 展示本次要做什么、交给谁、影响范围；预览与已批准是不同状态        |
| 审批身份      | human 身份来自可信认证，不依据自报 actor、普通 user ID 或 prompt；agent/reviewer/squad 的建议不能自授执行与上线权                      | 显示真实批准人、批准时间和批准对象，不把 agent 评语显示成人工通过 |
| 状态与并发    | 需要审批的状态写入在事务/条件写内重验授权、revision 与当前 step；来源或权限解析失败阻止动作。可选 expected_revision 不能用作审批强约束 | 冲突时重新展示当前版本；不能无提示覆盖或自动沿用旧确认            |
| 上线确认      | 独立批准具体待交付 artifact/commit，绑定仓库、PR 集合、head、目标环境、发布范围和验证结果；执行时再次核对                              | 显示批准的版本与目标；明确“已合并”与“已获准上线”                  |
| head/范围变化 | 审核对象、计划、head、PR 集合或关键权限变化后使旧确认失效；不要只用 issue 上最近一个 PR 的 head                                        | 标出哪项改变导致需要重审；旧报告保留历史但不可继续放行            |
| 必需校验      | 明确哪些检查必须成功、对应哪个版本；unknown/stale/缺失/无 checks 不自动通过，neutral/skipped 只按显式策略接受                          | 区分成功、跳过、未运行、过期和失败；不把聚合 passed 冒充验证完毕  |
| 拒绝与返工    | 持久记录拒绝理由和审核对象；回退状态不隐式批准新开工或上线。新结果重审，重跑保留来源与前次关系                                         | 分开展示拒绝、返工任务、重新提交和再次批准                        |
| 停止/恢复     | 交接、cancelled、停止 wakeup 和进程已停止分别记证据；需要停止旧执行时先拿物理清理确认，不确定则禁止有冲突的新动作                      | 显示停止请求与已停止；不能在未确认清理时显示安全接管              |
| 回执与恢复    | 持久任务终态与后续评论/事件/状态同步分别记结果；副作用失败应有有界重试或显式人工恢复，不只依赖下次同事件                               | 展示已执行但同步失败，禁止把缺回执冒充验收通过                    |

多步骤实施清单可据此分为：确认页/审批记录 → 派发与开始校验 → 运行回执 → 交付审核页 → 上线审批与执行校验 → 返工和恢复页。本批只提供约束与证据，不改页面或产品。

## 7. 已闭合、待读与未验

本批已闭合到关键段级别：workflow 配置权与状态触发权的区别；预览无审批票据；run 完成不自动推进；next/back 与拒绝提示；可选 revision 与旧 run step 限制；PR merge 自动同步的真实条件及不经 handoff 的边界；GitHub/VCS review head 选择；GitHub checks head 失效、事务替换和有界恢复；AgentTerm 开工/上线硬规则。

仍需后续专门分配、**本批不继续扩读**：

- reviewer-loop 的全部调用方及无 SHA fallback：旧 task/agent.sql 精读可由主线程整合，本批只复用原分册，不重读 `task.go`。
- `server/internal/integrations/ghsnapshot/snapshot.go`、`client.go`：GraphQL checks 分页、Decided、reviewDecision/required reviewer 与 branch protection；本批只有路径定位，不当正文证据。
- `server/pkg/db/queries/vcs.sql`、`issue.sql`、`issue_workflow.sql`：自托管状态写、issue update CAS、workflow remap 等 SQL 的完整事务边界。本批没打开这些文件；具体路径需后续定位核实。
- handler 路由与 `loadIssueForUser`/`resolveActor` 的全部 guest、task token、originator 检查：沿用原主干授权分册；本批不重新扩大读取。
- workflow copy-for-project、完整 remap 后段、squad evaluation 落库后段，以及跨实例 snapshot 并发/提交后补偿。这里只指出未证范围。
- 外部 Git 托管审批、部署系统授权、真实配置和运行状态：完全未访问，不给上线可用结论。

本批没有新读测试正文，没有运行任何测试；文中的竞态与失败推导未经集成测试或故障注入。静态自检只验证证据行段、固定 HEAD/哈希、文件额度、文档引用及冻结产物，不等于产品测试通过。

## 8. 来源复用与产物自检

复用原后端文档读取范围和哈希单列在 [reused-evidence.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-review-supplement/reused-evidence.json)，不加入本批 12 个关键源码文件，也不新记全文 ACK。旧分册中的“PR/head/reviewer 待补”由本分册部分闭合；对未读事项仍保留上节缺口。旧分册原文不回写。

本批已知上次截断的 `issueworkflow.go` 大段已 discard；拆成完整输出的记录 10–12 后才记证据。SQL 请求 1–151 超过实际 148 行时，reader 在输出/入账前拒绝，后用 1–148 重新显示并记录。没有以失败调用或截断内容补覆盖。

最终状态与 SHA 见 [delivery-status.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-review-supplement/delivery-status.json)，独立校验细项见 [self-check.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-review-supplement/self-check.json)。冻结意为停止本批写入、可供主线程整合；未修改主账本、原后端分册或产品，也不提交 git。

## 9. 文件证据附录

下表由独立证据生成。“正文”仅指所列实际行段，不升级为全文件精读；“仅定位”指看到的符号行。未查看范围以正文补集记录，包括尚只看到符号而未看上下文的行。两个短 SQL 即便全行显示，仍保持本批粗读等级和零全文 ACK。

| 文件（相对固定源码根）                                                                                                                             | 级别/总行数       | 已读正文行段                                                   | 仅符号行（不含已读正文）                                                                                                                                               |
| -------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------- | -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [server/internal/handler/github.go](C:/Users/Administrator/.multica/server/server/internal/handler/github.go:1)                                    | 关键段粗读 / 2179 | 1–40, 193–323, 1250–1350, 1699–1888                            | 无                                                                                                                                                                     |
| [server/internal/handler/issue.go](C:/Users/Administrator/.multica/server/server/internal/handler/issue.go:289)                                    | 关键段粗读 / 5580 | 289–341, 3787–3893, 4077–4120, 4135–4245, 4290–4475, 4720–4756 | 无                                                                                                                                                                     |
| [server/internal/handler/issue_workflow.go](C:/Users/Administrator/.multica/server/server/internal/handler/issue_workflow.go:25)                   | 关键段粗读 / 1490 | 25–58, 440–469, 914–954, 1096–1190, 1400–1490                  | 无                                                                                                                                                                     |
| [server/internal/handler/issue_workflow_entry.go](C:/Users/Administrator/.multica/server/server/internal/handler/issue_workflow_entry.go:1)        | 关键段粗读 / 435  | 1–237, 309–435                                                 | 无                                                                                                                                                                     |
| [server/internal/handler/pr_auto_complete.go](C:/Users/Administrator/.multica/server/server/internal/handler/pr_auto_complete.go:1)                | 关键段粗读 / 697  | 1–57, 89–123, 158–327, 475–508, 537–560, 612–665               | 无                                                                                                                                                                     |
| [server/internal/handler/vcs.go](C:/Users/Administrator/.multica/server/server/internal/handler/vcs.go:110)                                        | 仅符号/定位 / 366 | 无                                                             | 110, 160, 278, 304                                                                                                                                                     |
| [server/internal/handler/vcs_webhook.go](C:/Users/Administrator/.multica/server/server/internal/handler/vcs_webhook.go:244)                        | 关键段粗读 / 388  | 244–388                                                        | 无                                                                                                                                                                     |
| [server/internal/integrations/ghsnapshot/refresh.go](C:/Users/Administrator/.multica/server/server/internal/integrations/ghsnapshot/refresh.go:32) | 关键段粗读 / 636  | 32–56, 167–212, 236–309, 368–403, 405–462, 464–492             | 17–18, 25, 59, 66–68, 71, 87, 104, 111–116, 134, 141, 143, 145, 158, 214, 311–312, 314, 326, 341, 344, 353, 494, 507, 516, 522, 552, 558, 583, 600, 607, 615, 622, 627 |
| [server/internal/issueworkflow/issueworkflow.go](C:/Users/Administrator/.multica/server/server/internal/issueworkflow/issueworkflow.go:149)        | 关键段粗读 / 1017 | 149–178, 300–330, 511–546, 622–646, 794–961                    | 无                                                                                                                                                                     |
| [server/pkg/db/queries/github.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/github.sql:91)                                     | 关键段粗读 / 320  | 91–205, 235–261                                                | 5, 10, 19, 27, 31, 45, 48, 55, 67, 80, 83, 206, 263, 271, 284, 298, 305, 309, 313, 319                                                                                 |
| [server/pkg/db/queries/github_snapshot.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/github_snapshot.sql:1)                    | 关键段粗读 / 148  | 1–148                                                          | 无                                                                                                                                                                     |
| [server/pkg/db/queries/pr_automation.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/pr_automation.sql:1)                        | 关键段粗读 / 96   | 1–96                                                           | 无                                                                                                                                                                     |

各文件未读正文补集（精确范围亦见 coverage.json）：

| 文件                                               | 未读正文行段                                                           |
| -------------------------------------------------- | ---------------------------------------------------------------------- |
| server/internal/handler/github.go                  | 41–192, 324–1249, 1351–1698, 1889–2179                                 |
| server/internal/handler/issue.go                   | 1–288, 342–3786, 3894–4076, 4121–4134, 4246–4289, 4476–4719, 4757–5580 |
| server/internal/handler/issue_workflow.go          | 1–24, 59–439, 470–913, 955–1095, 1191–1399                             |
| server/internal/handler/issue_workflow_entry.go    | 238–308                                                                |
| server/internal/handler/pr_auto_complete.go        | 58–88, 124–157, 328–474, 509–536, 561–611, 666–697                     |
| server/internal/handler/vcs.go                     | 1–366                                                                  |
| server/internal/handler/vcs_webhook.go             | 1–243                                                                  |
| server/internal/integrations/ghsnapshot/refresh.go | 1–31, 57–166, 213–235, 310–367, 404, 463, 493–636                      |
| server/internal/issueworkflow/issueworkflow.go     | 1–148, 179–299, 331–510, 547–621, 647–793, 962–1017                    |
| server/pkg/db/queries/github.sql                   | 1–90, 206–234, 262–320                                                 |
| server/pkg/db/queries/github_snapshot.sql          | 无                                                                     |
| server/pkg/db/queries/pr_automation.sql            | 无                                                                     |

SHA-256（工作区原始字节 / 固定 HEAD Git blob）：

| 文件                                               | 工作区 SHA-256                                                     | HEAD 内容 SHA-256                                                  |
| -------------------------------------------------- | ------------------------------------------------------------------ | ------------------------------------------------------------------ |
| server/internal/handler/github.go                  | `452fb410f474175558d227ada63b149cfb4a023edf2013872b45f9486e148df2` | `43d5c35e7b39853aee0129c4883af130ae6da87a8e4cf6c6fd8c17ebab56cc74` |
| server/internal/handler/issue.go                   | `fe27913a167f13ae16937d11a6e939f409589f3345f8ed7e7ab1df997d77ac90` | `f670af917b50c21b6a99a6c4fdb263328c17f70f12e085401aef7ce7c91d72d6` |
| server/internal/handler/issue_workflow.go          | `33aa7e3a039cb9c00fee5302d8d1abc4c8fd0156022bd5b0b139c9fbff0b87de` | `7d0fb007988d894602cd611749b3cf56f8de6fad42b8f4b39cb445b6215fb2c9` |
| server/internal/handler/issue_workflow_entry.go    | `7f4db365e3559d3bea6f7e3cc847a734c6eac682b9bf803939d9de60b5c0ef03` | `394a663758a727858e94c91b389655d1149cf0ca8a8f4eafdc67b3b2d477f049` |
| server/internal/handler/pr_auto_complete.go        | `7fc52e2f4c7a258afd4175bc0437cbe399926ec4559e523a5f729dd830c9cc25` | `a87fad76b4e4a8d277a0ff7a6985a492725f49fe7e24c04dc99c91a5736a1d5a` |
| server/internal/handler/vcs.go                     | `302cbe582e1700de58ebf37db3685b49711cfdee9465a296ed0be08c8fae706a` | `f1465ff5715183b581b2d4bf6d8cae2c931f8b8e34e58f01f96c0ed2dbb2ed54` |
| server/internal/handler/vcs_webhook.go             | `c4e4a4f69091f8dcfd0ca77b05abfb216e7a52de7187b1c987609f0e4047d4d5` | `d5d5b8f6e6c4ce552e53db66df2928db3da72820e4dad4ca419ea6b22d76fa17` |
| server/internal/integrations/ghsnapshot/refresh.go | `b2472151b91124a2b80a1671638155d042dd919fe57a1cd56efffa5a0c8ec059` | `72a71462380315a3b414ccda9a06e72b7f6b9610c38cd0fe84972903d9edc018` |
| server/internal/issueworkflow/issueworkflow.go     | `61d08a7907b9a1c268d82de8df597c93061682e167ed3691ed5ca64d10ec6a8f` | `c195794906f6c2ef340717adf599d23af997200f5a8fbc22626178ac6801a703` |
| server/pkg/db/queries/github.sql                   | `7238d0f79143ebd9374546cdbe8d97cc8f853c991a988ce343f8fe1df29e32e9` | `cff16737564e7b18414d10c2693220c8b6658ddec92ba7ded3aed88cc412fbf1` |
| server/pkg/db/queries/github_snapshot.sql          | `7829dbf2a5fc406f5e9d8c248bb528db2b46958cd098b74efe591f488877fbdf` | `477a4f2fe18635cedb29532cf7b0aa2d7857d1ea207295ff3a0f7dec2add4330` |
| server/pkg/db/queries/pr_automation.sql            | `381ad771f2073802af549e676fa9fbe2697c03d9c01883b583245bb379e674b9` | `abaff8a45a22c0d7841cee77684a7f1d2f7c2d2b3b2cfb05ab4a2a71a6947947` |
