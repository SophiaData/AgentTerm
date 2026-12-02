# Multica G03：持久 wakeup、child barrier 与自动化末端

固定源码：`C:/Users/Administrator/.multica/server`，HEAD `35b54a3742bb51bdf5ffa688655367ec98044862`。本批严格限 12 个关键文件，34 条关键段/符号证据，零全文 ACK。既有后端、审核分册与主清单保持冻结；不修改产品或主账本，不运行测试、业务、浏览器、数据库语句，不读取真实凭据，不提交。

## 1. 实际查看范围与 SHA

[wakeup-evidence.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/wakeup-evidence.json) 记录每次实际显示的行号、读取级别及具体机制笔记；[wakeup-coverage.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/wakeup-coverage.json) 记录每文件正文/符号段和未读正文补集。下面列正文段与工作区原始字节 SHA-256；固定 HEAD 的 Git blob SHA 单列，CRLF→LF 以外的任何差异均拒绝。所列段是粗读，不升级为全文件精读。

| 固定源码根下文件                                                                                                                                    | 已读正文行段 / 总行数                                                       | 工作区 SHA-256                                                     |
| --------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- | ------------------------------------------------------------------ |
| [server/internal/handler/webhook_delivery_worker.go](C:/Users/Administrator/.multica/server/server/internal/handler/webhook_delivery_worker.go:187) | 187–302 / 302                                                               | `ccb55a3c424366419e060d4b53da4b35fe0e92a52e9bd83552e05f9361f7009b` |
| [server/internal/scheduler/jobs_child_done.go](C:/Users/Administrator/.multica/server/server/internal/scheduler/jobs_child_done.go:1)               | 1–37 / 37                                                                   | `93a44f238cd0b817397e6941258c7cd68f9f351861c472d117d23983d7f809d3` |
| [server/internal/service/chat_wakeup.go](C:/Users/Administrator/.multica/server/server/internal/service/chat_wakeup.go:200)                         | 200–229, 252–336, 556–742, 754–963 / 1063                                   | `cb462d1214c914e85178d49c9c3efede5f8836843422946a1755f894572bdd40` |
| [server/internal/service/chat_wakeup_dispatch.go](C:/Users/Administrator/.multica/server/server/internal/service/chat_wakeup_dispatch.go:29)        | 29–191 / 194                                                                | `f956c850ab166c22f83b11b39c1ffaf8e8b279155c9ffe186929fca6dc8a62b3` |
| [server/internal/service/issue_wakeup.go](C:/Users/Administrator/.multica/server/server/internal/service/issue_wakeup.go:356)                       | 356–430, 500–672, 717–874, 988–1094, 1099–1225, 1255–1428, 1497–1546 / 1546 | `25e49fb01fa637fd3ac6f826a412e6b461c9f21678a409577be2ac797bfbfd94` |
| [server/internal/service/issue_wakeup_condition.go](C:/Users/Administrator/.multica/server/server/internal/service/issue_wakeup_condition.go:224)   | 224–285, 503–568, 608–763 / 763                                             | `27c714d6ae3c8c87c9bacac439c1ee37d652879f469cddb860190c88d4806bd9` |
| [server/internal/service/issue_wakeup_join.go](C:/Users/Administrator/.multica/server/server/internal/service/issue_wakeup_join.go:174)             | 174–391, 402–451 / 475                                                      | `b4687a13fff586ce167e9cf77497211d5c255814de8ea926ca4aa7f098b303b4` |
| [server/internal/service/issue_wakeup_system.go](C:/Users/Administrator/.multica/server/server/internal/service/issue_wakeup_system.go:83)          | 83–145, 162–275, 316–357, 400–786 / 895                                     | `8ee36d378cabff4cc386445c64dbde5b2b7037a0dc45138328390d9e738921f0` |
| [server/pkg/db/queries/chat_wakeup.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/chat_wakeup.sql:1)                             | 1–37, 82–139, 155–192 / 209                                                 | `6352b61392407ff77f6b8eeca49339c7656a6bd6f4f00efff4b07d509089804a` |
| [server/pkg/db/queries/system_wakeup.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/system_wakeup.sql:1)                         | 1–76 / 80                                                                   | `7a931af066c4425f86397ecf34d70c9e3c7027cdcc0c782f4645662ccc24c5d6` |
| [server/pkg/db/queries/wakeup.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/wakeup.sql:58)                                      | 58–99, 132–247, 296–332 / 334                                               | `bc9a27197dce01207f486e1fc6bcefe794243ac48513bed10d3ec9bf3ec56d0c` |
| [server/pkg/db/queries/webhook_delivery.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/webhook_delivery.sql:1)                   | 1–163 / 185                                                                 | `f2611a100fea9b729b7ac6777ffc92545d193d1713c8317af13fde177b7fa0f8` |

Git blob SHA-256 与未读正文补集（仅符号读取也不能填入正文覆盖）：

| 文件                                               | HEAD Git blob SHA-256                                              | 未读正文行段                                                      |
| -------------------------------------------------- | ------------------------------------------------------------------ | ----------------------------------------------------------------- |
| server/internal/handler/webhook_delivery_worker.go | `03083a2f9086c7693aa7f1408c6acf638483549158674b59be5e6dd042e72fda` | 1–186                                                             |
| server/internal/scheduler/jobs_child_done.go       | `8c8e526316ff2b976faa2d8edaf98c203b24013dcc55ca058f0a7fba7b28cb11` | 无                                                                |
| server/internal/service/chat_wakeup.go             | `f07354243ceef1a8b21ca602fd50d5cd206aca1592b81e8bbb4c0e79d3f48db6` | 1–199, 230–251, 337–555, 743–753, 964–1063                        |
| server/internal/service/chat_wakeup_dispatch.go    | `ee679e604aac033a1e7135059cecbc0c52e285bec616c992cce2afc1fe397dae` | 1–28, 192–194                                                     |
| server/internal/service/issue_wakeup.go            | `fafba3af05a3e126dd725e6280ce4e1d44092cb5c1a1cabf152ad6a7fd5aa5ac` | 1–355, 431–499, 673–716, 875–987, 1095–1098, 1226–1254, 1429–1496 |
| server/internal/service/issue_wakeup_condition.go  | `1f489707b3d3193cf287262a4fc8dd692ec566af0a5c257e9a9685a32e307220` | 1–223, 286–502, 569–607                                           |
| server/internal/service/issue_wakeup_join.go       | `ff7de0363c0f6f319298991e12225a8c82d5bcb95b2da7ea26c8743f3ebfafa4` | 1–173, 392–401, 452–475                                           |
| server/internal/service/issue_wakeup_system.go     | `2ca07798979adc34865e852105142c8b1e39ed37d1234562a52ba3997a0ff1ec` | 1–82, 146–161, 276–315, 358–399, 787–895                          |
| server/pkg/db/queries/chat_wakeup.sql              | `ffa480f74083db717d5d8d6a4931e1cb8b029ea8287dd00a3cd1389e005b599a` | 38–81, 140–154, 193–209                                           |
| server/pkg/db/queries/system_wakeup.sql            | `f108c69ffb4316b22cb984f89bf03a868c2ca5fc0d907f045615351d387ff145` | 77–80                                                             |
| server/pkg/db/queries/wakeup.sql                   | `b1b5c046b39c5a77f53bfefd0cb1f86b99be3282cddb7bfd3dd7f584ac78689b` | 1–57, 100–131, 248–295, 333–334                                   |
| server/pkg/db/queries/webhook_delivery.sql         | `843fccefd127d9f34963c05f9995faf98d0c74624dd66b648680a2e9980efbe8` | 164–185                                                           |

复用范围：[原后端分册](E:/AgentTerm/delivery-work/docs/multica-coarse-backend.md) 的任务 claim/start/终态、chat 输入与恢复、Autopilot admission/结算、scheduler lease，以及 webhook worker 1–195 的既读机制。精确匹配行与文档 SHA 记在 [wakeup-reused.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/wakeup-reused.json)。本批没有重读 `task.go`，复用内容不计新源码证据。

## 2. G03 调用边与结论

| 链                     | writer → 持久状态                                                                     | claim/执行 → ack/恢复                                                                                                         | 覆盖限度                                                                                   |
| ---------------------- | ------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| issue wakeup           | `save` 写规则/revision；已终态具体 task 注册快照、时间到点、条件成立写 receipt        | `Tick → dispatch` 锁规则；创建或合并 queued task，与消费 receipt/推进规则同事务；commit 后通知。领取再 `CheckClaim`           | 普通事件 listener 到 receipt 的 writer 未新读；主任务执行复用                              |
| issue 输入并入现有 run | `reserveForRun` 把 receipt.task_id 指向待启动 run，processed 仍空                     | `JoinWaitingWakeups` 用 dispatched_at 写 claimed task context；`takenReceipts` 见 started 才消费，未开始就结束则释放          | 接入主 claim 的完整 caller 不重读，复用旧主干；不是执行成功 ACK                            |
| child barrier          | 子项状态/parent/stage 写入事件的机制只复用旧概述；本批从 `issue_child_event` 开始核实 | `ClaimChildEvents → EnsureChildDoneRule → 各规则 hint → FinishChildEvents` 同事务；之后 dispatch，失败由扫描补；条件读当前 DB | 最初事件 writer/触发器与主更新的原子性未新证实，不能称全链已闭合                           |
| chat wakeup            | `Create` 在 session 锁下写 `chat_wakeup`；`decide` 保存条件观察与下次评估             | `fire` 锁 rule 比较 UpdatedAt；任务、hidden input、RecordFire 同事务；claim 重授权；执行与终态复用 chat 主干                  | 条件解释 helper/HTTP 身份入口未新读；fired/expired 指规则已交付，不指任务成功              |
| webhook 自动化         | `CreateWebhookDelivery` 保存 delivery；HTTP ack 元数据是另一次更新                    | queued 行按两分钟 token claim；`DispatchAutopilotForWebhookDelivery(...delivery.ID)`；token CAS complete/retry；超时可再领    | ingress 签名、唯一索引 DDL、quota/自动暂停未读；旧 admission 机制复用，不声称 exactly-once |

本批最重要的区分：**持久事件、输入被任务接收、任务开始、任务终态、业务验收是五种事实。** 成功派发路径的原子入队能避免“规则已标为交付却没有任务”，不能保证任务成功、评论必达或人工审批完成。G02 的审批约束仍须独立保留。

## 3. Issue wakeup：规则、输入与任务的事务边界

### 3.1 写规则与捕获输入

[issue_wakeup.go](C:/Users/Administrator/.multica/server/server/internal/service/issue_wakeup.go:356) 的 `save` 先锁 workspace/issue，拒绝已关闭 issue，取 DB now。启用已有规则须传 revision，旧 revision 冲突；已消费的一次性规则要求显式 rearm。编辑已有非系统规则要求 creator 或 workspace owner/admin；旧 pending receipts 被丢弃，未开始的 queued/deferred wakeup tasks 被取消，再写配置并 revision+1。这不等于取消 running/dispatched 的真实执行。

对具体 `filterTask`，`LockWakeupSourceTask` 以同 issue 的任务 `FOR UPDATE NOWAIT` 锁定；若注册时已经 completed/failed/cancelled，且订阅该事件，就在同一事务内记录 `taskID:status` receipt，避免“订阅刚建立却错过已发生终态”的窗口。它只证明此具体任务注册快照路径；普通实时 task/comment/PR 事件的 producer 不能自动继承该保证。

时间与条件触发的 writer 已读到正文：

- 时间规则由 dispatch 按 `next_fire_at` 写 `time.due` receipt；every 推至最近计划点并计算下一次，cron 从 now 算下次，未处理旧 time.due 被合并为最新项。它不是逐个补跑所有错过的时间点。
- event 规则 deadline 可写稳定 `timeout:deadline` 输入；超时置 enabled=false，但 `disabled_at` 保持空，允许同事务创建的超时任务被领取。人工关闭与到期消费是不同状态。
- 条件 hint 只促使重新读取当前状态，`pollCondition` 用 fingerprint 判断新满足，再写 `condition:纳秒时间` receipt。防重复满足靠 rule 锁与持久 `condition_state`，不能把这个时间 key 当外部事件稳定 ID。普通条件下一次评估间隔常量为 30 秒，不是延迟上限。

[wakeup.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/wakeup.sql:145) 的唯一冲突键是 `(wakeup_id, revision, event_key)`，冲突只自赋 key，保留原 payload。pending 输入不会按保留期过期；已处理 receipt 每批至多 1000、SKIP LOCKED 清理。业务代码里的删除仅阅读，没有执行。

### 3.2 派发与领取

Tick 交替扫描有 pending 输入和到期规则两个队列，每规则每轮至多一次，受时间/规则数上限约束；输入队列的时间预算防止挤占 due 工作。扫描并不等于持有独占 lease；真正逐规则串行靠数据库锁。失败会尝试写 `last_error`、更新扫描顺序，两者都是短时限尽力写，失败不能被解读为“没有积压”。

`dispatch` 给每规则两秒预算、50ms lock timeout，先调用 owner 锁函数，再锁 issue/rule，重新校 revision、目标 runtime、issue 活跃性、creator 成员/invoke/项目访问。特定 Forbidden 错误会禁用规则、丢 receipts、取消未启动任务；其他错误返回等待后续处理，不应一概称为永久禁用。

派发分两路：已有 queued task 只替换 handoff/evidence；没有则 `CreateWakeupTask`。原 SQL 确实执行 `lock_task_owner_rows` 并锁 agent，再 INSERT queued；该 SQL 函数内部与迁移不在本批范围。task context 带 `wakeup_id/revision/evidence/chain`，保留 originator/accountable，workflow step 优先继承同 issue 的来源 run，否则取当前 issue 状态。

创建/合并 task、消费 receipt、推进规则和相关活动同事务。提交后再 broadcast/Notify；这些通知是延迟提示，不能当 durable ack。**独立 wakeup task 的 receipt 在入队时便 processed；它不等待该 task 执行成功。** 后续重试/claim 恢复走原任务主干。

对已 dispatched 的 task，prompt 不再改；新 receipts 保留，普通 claim/prepare lease 负责旧任务恢复，wakeup 不再另起独立超时任务。`FindPendingWakeupTask` 查询只列 queued/dispatched，不能泛化到 deferred/running；其他状态的控制需结合主任务实现。

`CheckClaim` 对普通规则重查 revision、issue、agent、creator/originator，随后重做权限；系统规则要求 enabled、未 disabled、revision/issue 一致和任务目标 agent 仍未归档且有 runtime。坏 JSON 或没有 wakeup_id 时直接返回 nil，不能宣传任意异常上下文均失败关闭；主 claim 的身份与其它准入仍依赖旧精读。

### 3.3 并入 run 的 reservation 与 ack

[issue_wakeup_join.go](C:/Users/Administrator/.multica/server/server/internal/service/issue_wakeup_join.go:174) 只对有 issue/originator 的 dispatched task 工作。每规则 try-lock，busy 时保留之前 reservation；普通规则要求相同 agent、相同 originator 和仍可 invoke，系统规则要求当前 target 与派生 runAs 一致。规则自己的 pending run 优先，self/loop 检查不通过时不并入。

receipt 仅被 `ReserveWakeupReceipts` 标记 task_id，processed_at 保持空；claimed context 写入严格要求 task id、status=dispatched、dispatched_at 相等。旧 claim 0 行时事务不提交，其 reservation 一起回滚，避免迟到 claim 污染新 owner。

`takenReceipts` 的 ack 判据是 StartedAt 有效或 status=running。活跃但未开始的任务继续占住输入；任务缺失或已终态但从未开始则释放；**已开始之后再失败也算接收过，不自动重放同输入**。幂等业务执行、失败后人工/自动重跑需要另行定义策略。`acknowledgedBySelf` 的详细因果判定和循环上限实现仅见调用，不能把自抑制准确性写成已完全证明。

## 4. Child barrier：当前事实、阶段推进和丢事件恢复

### 4.1 事件到持久 hint

[issue_wakeup_system.go](C:/Users/Administrator/.multica/server/server/internal/service/issue_wakeup_system.go:162) 在一个事务内 ClaimChildEvents，收集各事件 kind 与可用来源 task，补规则，向所有 children_done 条件写 durable hint，FinishChildEvents，再 commit。parent 缺失或已关闭会直接 finish。事件先转存为 hint，随后立即 dispatch 即使失败也不回滚事件完成，而由 rule 扫描继续处理；这不是把失败事实仅留在内存。

[system_wakeup.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/system_wakeup.sql:53) 的 claim 是更新 claimed_at，五分钟后可重领；Finish 仅按 id，没有 token fence。不过当前 service 将 claim、hint、finish 放同一事务，未完成便 rollback，行锁保护这次消费。不能把这个 claimed_at 与 webhook 已提交的两分钟 lease 当成同一种协议。

stale parent 查询处理未 claim 且超过 30 秒、或 claimed 超过五分钟的未处理事件，LIMIT 50，无顺序保证。job 实现每 30 秒触发 sweep；45 秒 run timeout、1 分钟 stale、10 秒 heartbeat、允许 stale reentry、一次 attempt。每次先 backfill 最多 200，直到返回 0 用进程内 atomic 标记完成；失败日志后仍 sweep。已处理事件七天后清理的 service 调用已读，SQL 清理 CTE 后段未完整读，不推导具体锁策略。

EnsureChildDoneRule 按 `(issue_id, system_rule)` 唯一插入，竞争失败读已有规则；初始 baseline 把存在未处理 closed 事件的孩子当 open，避免新建规则时吞掉尚未处理的关闭事实。系统规则等待时会清 next_fire_at，依赖 issue/dependency 写端重新唤醒；该写端原子性目前只有注释与旧概述，**没有在本批验证，属于 G03 缺口**。

### 4.2 barrier 不是“全部成功”

[issue_wakeup_condition.go](C:/Users/Administrator/.multica/server/server/internal/service/issue_wakeup_condition.go:616) 读取同 workspace 的直接 children，由 CategoryWithError 解析状态：done 或 closed 类都算 Closed，closed 类另记 Cancelled。目录读取失败会返回错误，而不是猜为已完成。

- 无 stage：至少有一个孩子，全部 Closed 才满足。
- 指定 stage：仅考虑有 stage 且 `stage<=指定值` 的孩子，全部 Closed，且目标 stage 必须有孩子；未分阶段的孩子不计入这条条件。
- 系统 eachStage：顺序检查连续已关阶段；只有后续第一个未关阶段仍有 backlog 孩子需要推进时才发 `stage:N`。最终 all 则必须所有孩子（含未分阶段）都关闭。
- 取消计入 barrier 的 Closed；这表示结束等待，不是成功交付，更不是 G02 审批通过。

新增/重开孩子而造成 fingerprint 变化，不应重发已经处理过的关闭通知：system dispatch 会查看 onlyAdded 和仍未处理的 closing change 决定是否只更新已见状态。条件是当前 DB 观察，不是历史事件逐条复演；短暂状态变化若从未留下/处理持久事件，不能由轮询保证重建全过程。

### 4.3 谁接续、何时丢弃

system dispatch 先解析当前 assignee，锁后再次比较 target；变化则保留 receipts 留下轮。agent 由当前 agent 接续，squad 取当前 leader，member 写事务内 inbox；无负责人、agent 不可运行时记录 none 并消费输入。项目权限被拒也可记录 none 并消费，不能承诺“恢复权限之后会自动重放这些输入”。member 通知持久写与 receipt 消费同事务，提交后 flush 事件；是否真正送达界面仍依赖 inbox 链。

parent 关闭或系统规则关闭时丢 pending，但保留 system rule 状态；triage/backlog 暂不接续；blocked 交 dependency completion，相关旧输入可被丢弃。已有 dispatched prompt 不改，新事实待下一轮；有可接收的 queued run 时保留供 JoinWaitingWakeups。系统 task 的创建/receipt 消费/记录 outcome 与普通 wakeup 一样是事务写，再发通知，**不会直接把下一阶段所有孩子改为执行中**。

## 5. Chat wakeup：持久规则与 immutable turn 输入

### 5.1 writer 与派发原子性

[chat_wakeup.go](C:/Users/Administrator/.multica/server/server/internal/service/chat_wakeup.go:252) 的 Create 只接受 chat turn，requester 优先取 initiator、originator，最后 session creator，避免群聊把所有自动后续都算在建会话者头上。创建事务锁 session 并重查 active、检查限额，保存 source task/message、条件或计划、next_eval/expiry。HTTP caller 身份和各种条件验证 helper 本批未重读，不以 helper 名称代实现。

Tick 先按数据库 now 找 due active IDs，逐个锁 rule 决策。check 类若上一轮仍非终态先延后；condition 重新检查 requester 与 agent owner 对所看对象的访问，再算当前条件。条件满足时不先把 fingerprint 更新成已消费，留给成功 fire，避免 enqueue 失败吃掉变化。错误只记日志并尽力 Defer，Defer 写失败不会抛成整批失败。

fire 在事务外重新确认 membership/invoke 并 prepare，在事务内锁 rule 比较 UpdatedAt；更新/取消/并发 fire 改了快照则本轮不入队。随后 [enqueueChatWakeupTaskTx](C:/Users/Administrator/.multica/server/server/internal/service/chat_wakeup_dispatch.go:29) 锁 session、重查 agent runtime/归档，创建 chat task、把输入 owner 设为自己、插入 `message_kind=wakeup` 的 hidden user message，再 RecordChatWakeupFire/Retry，同一事务提交。channel delivery 沿源任务复制，context revision 取当前 session binding/generation，提交后 finalize 只 broadcast 和 Notify，不是下游平台的送达回执。

一次性/条件 wakeup 记 fired，到期末轮记 expired，check 则保 active 并算下次评估；**这些状态发生在 enqueue，不是执行完成**。原 SQL Fire/Retry 只按 id，安全性依赖上层锁与快照比较；不能拿独立 SQL 调用宣称自带版本 CAS。

### 5.2 claim、静默 check 与恢复

CheckClaim 经输入 owner 找 wakeup hidden message，重查 requester 成员/invoke，条件 wakeup 再查观察对象权限；自动 retry 共用原 immutable input，因此也能落到同一检查。规则不存在拒绝；没有找到 wakeup 输入时按非 wakeup 返回，不能宣传此 helper 能识别一切损坏来源。

check-in 要求同 session、check 类型、当前 last task 或其 input owner，expired 的最终轮不得静默 check-in而应告知结果。终态辅助函数把空输出或已 check-in 的 wakeup turn 判静默并删除其 hidden input；这里只读 helper 主体，实际 Complete 调用和事务主干复用旧精读。用户看不到普通回复不代表没有执行；相反一条“已唤醒”也不代表已完成。

Retry 只允许 fired/expired 且 last task failed/cancelled，或任务已不存在；按 session/input owner 查询最新 retry 的状态，运行中的 retry 不应再重开。Retry 保留规则 ended 状态，只换 last_task_id，再核权限。failed 状态规则不在该 Retry 接口允许范围，不能称它为通用复活按钮。

归档 EndActive 失败只日志；后续 fire 会重查 session active。已经排入的 task 是否因取消/归档立即物理停止不由这些规则 SQL 保证，仍须主任务 cancel/cleanup 链。

静态竞态待验：`fail` 使用 EndChatWakeup，仅 WHERE active、无 UpdatedAt；旧评估的失败可能结束后来更新但仍 active 的规则。check-in 先读 lastTask、后 SQL 只核 kind=check，没有同语句 lastTask CAS。上述为所见边界推导，未经复现，不写成已发生故障。

## 6. 自动化末端：webhook lease 与终态

复用原分册 worker 前段：Postgres 队列是恢复来源，notify 只是提示；已 admission 的 run 恢复不因后续暂停就丢弃，pre-admission 恢复才重看规则 active/过滤。新增正文从调用点接上：

`ClaimQueuedWebhookDelivery → DispatchAutopilotForWebhookDelivery(delivery.ID) → complete / retryOrFail → CompleteClaimedWebhookDelivery / RetryClaimedWebhookDelivery`。

[webhook_delivery.sql](C:/Users/Administrator/.multica/server/server/pkg/db/queries/webhook_delivery.sql:71) 真正按 queued、available_at、lease_expires_at 选择，FOR UPDATE SKIP LOCKED 后写随机 lease token、两分钟期限。token mutation 全要求同 id、token、status=queued：新 owner 抢后旧 owner 不能完成/延期/重试，ErrNoRows 被 worker 当 lease 已变而安静退出，不记录完成 metrics。

期限与所有权需分开：complete/retry 不额外要求 lease 尚未过期，**过期但未被别人重新 claim 时旧 token 仍能完成**。token 防旧写不取消仍在运行的下游 dispatch；慢旧 worker 可能与新 worker 同时执行，真正下游幂等依赖 delivery ID admission。SQL 注释提到唯一索引 `uq_autopilot_run_webhook_delivery`，该 DDL 本批没读，不能只据注释宣布端到端 exactly-once。原分册还证明 scheduler heartbeat 丢 lease 不 cancel handler，业务副作用必须自带幂等/条件写。

worker 末端分支：quota 拒绝记 ignored；dispatch 返回错误且已有 run 则 delivery failed，不再走无 run 重试；没有 run 才 retryOrFail。run 已 failed 则 delivery failed；其他成功 dispatch 记 dispatched。TouchTriggerFiredAt 失败只日志。dispatched 不是自动化任务成功，更不是 issue 验收。

retryOrFail 使用有界 attempt 数和 `2^attempt` 秒、最多 64 秒退避；原 SQL在 retry/complete 时增加 dispatch_attempts，claim 不增加。因此反复崩溃在 mutation 前的尝试不会自动耗尽该计数，不能把最大 attempts 解释为所有进程崩溃的总次数上限。错误重试不改已返回 provider 的 HTTP ack 字段。

CreateWebhookDelivery 是持久 writer；dedupe 查询排序优先选择非 rejected/failed 的结果，记录重放来源与幂等 key。唯一部分索引、ingress 捕获/签名/保留策略、replay HTTP 授权未读。另有 UpdateWebhookDeliveryDispatched/Terminal 只按 id、不带 token，调用者未展开；**worker 的 token fence 不推广到这些旧/其他入口。**

自动化最终结算复用旧 service 精读：run_only 随 task completed/failed/cancelled；create_issue 追自己的 dispatch/retry 链，不能被别的 mention 任务或过早 issue done 替代；活动 task 未结束就不能宣布完成。本批新增的是 delivery 的派发终态边，不是重做 Autopilot 全生命周期审计。

## 7. 后续实施验收清单（未执行）

| 验收点                             | 必须验证的可见结果                                                                                |
| ---------------------------------- | ------------------------------------------------------------------------------------------------- |
| 具体 task 已终态后再订阅           | 注册同事务生成一个稳定 receipt；重投不产生第二份业务输入；source task 锁失败清晰重试              |
| 创建 task 后、提交前崩溃           | task/receipt processed/rule cursor 一起回滚；不能只消费没有任务                                   |
| 提交后通知丢失                     | DB 中任务仍可由正常 claim 得到；状态页展示持久事实，不能只看广播                                  |
| 旧 claim 返回迟到                  | dispatched_at 不符不改 context，reservation 不泄漏；新 owner 输入不被覆盖                         |
| join 未开始就失败/取消             | receipt 释放；已开始后失败不误当未交付重放，后续重跑由独立策略决定                                |
| 更新/关闭/到期/rearm               | revision隔离旧输入；关闭不隐式物理停止；到期任务仍可领取；consumed once 必须显式 rearm            |
| child 关闭、取消、移父、stage 变化 | 在真实 writer 事务里验证事件落库；仅 hint/finish 原子还不够。取消显示“关闭”而不是“成功”           |
| stage/unstaged                     | next stage 仅有 backlog 待推进才触发；all 包括 unstaged；空孩子集不完成；新增/重开不重复旧完成    |
| child 接收人变化/无接收人          | 锁后变化保留输入；none、不可运行、权限丢失的消费 outcome可审计，不能伪装成等待后自动恢复          |
| chat 取消/改期与两个 tick并发      | UpdatedAt过期决策不得入队；task+hidden input+规则结束同事务，fired不显示为执行成功                |
| chat 旧 fail/check-in 与新配置竞争 | 验证 EndChatWakeup、CheckInChatWakeup 的上述缺少版本条件，明确拒旧写或接受规则                    |
| 离线很久后 claim / auto-retry      | requester/invoke/项目权限重新检查；旧授权不能永久保留；来源隐藏输入仍可追溯                       |
| webhook lease 过期并重领           | 新 token 后旧 complete/retry无效；旧下游执行的副作用通过 durable idempotency抵御，不能只依赖lease |
| webhook dispatch 后回执丢失/崩溃   | 同 delivery 恢复到原 admitted run；明确 unique DDL与恢复事务；max attempts不掩盖未计数崩溃        |
| G02 与 G03连接                     | 自动唤醒/child完成/检查结束只提供待执行事实，不能自动授予超出原批准范围的开工、上线或改动权限     |

所有验收项都是后续待执行要求。本批没读测试正文、没运行测试，也没有把函数名、测试名、注释或源码断言当成通过证据。

## 8. 已闭合与明确缺口

已闭合到关键段级：issue规则/revision和三类输入写入、receipt→task事务、join reservation及旧claim CAS、child事件→hint→finish、stageProgress真实算法、系统接收对象与none消费、chat rule→task/input原子链和claim重授权、webhook派发终态及lease SQL。记录含行段和双 SHA，正文未读补集见 coverage。

本批停止在有限覆盖点，以下留给主线程安排，不继续扩读：

1. 普通 issue event listener/manual wake now 到 RecordWakeupReceipt 的 writer、bus断线丢事件能否重建；本批仅核具体task注册快照、timer和condition writer。
2. `issue_child_event` 最初 insert 的迁移/trigger/调用方、issue/dependency 更新与系统 rule rearm 的真实原子边；原型/注释不够。主分册曾说明关系，本批没有复核写端实现。
3. `jobs_issue_wakeup.go`、`jobs_chat_wakeup.go` 具体 cadence/装配；这里只复用已读启动装配，不套用child job参数。两条 CheckClaim/JoinWaitingWakeups 的主 claim caller、start后消费触发点仍需主 task 已读证据整合。
4. chat_wakeup_condition 的对象访问与完整条件语义、issue 自确认/loop因果细节、容量与owner锁SQL函数、squad归档与其他准入；已见调用不代实现。
5. webhook ingress/replay身份/签名、唯一索引DDL、非token终态SQL caller、Autopilot quota/failure monitor；原admission/结算精读可复用，不能虚称本批已读。
6. 运行级并发/崩溃/网络断线/时钟偏差、业务幂等及外部副作用，没有测试或故障注入证据。

最终 [wakeup-status.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/wakeup-status.json) 为冻结交接状态；[wakeup-self-check.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/wakeup-self-check.json) 只做固定HEAD、SHA、行段、文件额度、产物引用自检。所有新证据与辅助脚本仅在现有备份目录使用 wakeup- 前缀，无新建目录。主线程可整合G03参考，但不得把本批粗读合并成全文ACK或上线验收。
