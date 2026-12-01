# Multica G03/G04：事件持久写入、恢复入口与实时撤权补充

本批为有限粗读实现参考，源码固定在 `C:/Users/Administrator/.multica/server`，HEAD `35b54a3742bb51bdf5ffa688655367ec98044862`。12 个关键源码文件已达到上限，11 个有正文段、1 个仅符号定位；25 条独立记录，新增全文 ACK 为 0。入口、主状态和恢复调用已达到 R0 收束点，不继续追间接 helper。

结论均为**固定源码与冻结文档的静态推导**。没有连接数据库确认迁移应用，没有运行产品、测试或故障注入；“参考就绪”只表示可以据此设计和列验收项，不表示运行场景通过。

## 1. 实际阅读证据

行号从 1 开始；正文行段只计实际显示后记录的内容。文件短而碰巧全部覆盖仍属本批粗读，不转全文 ACK。符号定位不能替代正文。工作区 CRLF 与固定 Git blob LF 的差异分别记录双 SHA-256。

| 固定源码根下文件                                                                                                                                               | 等级；已读正文行段 / 总行数                                       | 工作区 SHA-256                                                     |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- | ------------------------------------------------------------------ |
| [server/internal/handler/issue_child_event.go](C:/Users/Administrator/.multica/server/server/internal/handler/issue_child_event.go:1)                          | 关键段粗读；1–16 / 16                                             | `2cdcba810082d70e0a93c2db23f4b4965bfd8ac991775ce8a306aba768515dc4` |
| [server/internal/realtime/hub.go](C:/Users/Administrator/.multica/server/server/internal/realtime/hub.go:229)                                                  | 关键段粗读；229–286, 522–555, 640–684, 798–1055, 1104–1140 / 1140 | `cb6d2ad635c9bab6e8b9d98915464c8b319244b79275c06a85551b289cb855cd` |
| [server/internal/realtime/membership.go](C:/Users/Administrator/.multica/server/server/internal/realtime/membership.go:1)                                      | 关键段粗读；1–103, 133–199 / 199                                  | `0d4ec6e6bcc3c648b19a46202c65aa707b6a632f4c495e9d93cf42dfe15be40e` |
| [server/internal/realtime/membership_batch.go](C:/Users/Administrator/.multica/server/server/internal/realtime/membership_batch.go:1)                          | 关键段粗读；1–150 / 150                                           | `382f9080ff5254251df09239a632cb8ddf4d7a1b911e95822693c67f470e7a15` |
| [server/internal/realtime/membership_removal.go](C:/Users/Administrator/.multica/server/server/internal/realtime/membership_removal.go:1)                      | 关键段粗读；1–72 / 72                                             | `7ef61f609203fb2214c465ba62ecd612ee49c95cb05e6db34f85297c53cac131` |
| [server/internal/scheduler/jobs_chat_wakeup.go](C:/Users/Administrator/.multica/server/server/internal/scheduler/jobs_chat_wakeup.go:1)                        | 关键段粗读；1–21 / 21                                             | `dbb5377bb7e7b74206eba92f153bc10331a72a6abfc5bda66adba5a7d721820c` |
| [server/internal/scheduler/jobs_issue_wakeup.go](C:/Users/Administrator/.multica/server/server/internal/scheduler/jobs_issue_wakeup.go:1)                      | 关键段粗读；1–21 / 21                                             | `cd62d4eb582eff790cfa975d4bcc17b17f2973bed567ba83d1f2ad2d79021c3a` |
| [server/migrations/520_collaboration_wakeup_events.up.sql](C:/Users/Administrator/.multica/server/server/migrations/520_collaboration_wakeup_events.up.sql:32) | 关键段粗读；32–96, 112–162, 187–211 / 211                         | `e9c5d2a9d410b7ac4a7bd4ed742bf6ddc8cf1545dab9da6abadb2cf2bb2f96ac` |
| [server/migrations/555_wakeup_system_rule.up.sql](C:/Users/Administrator/.multica/server/server/migrations/555_wakeup_system_rule.up.sql:16)                   | 仅符号/定位；无 / 28                                              | `f4a7b988487b0dbc5064b05eb26a2fc182b1696f2e53470241fa2232dfa077f8` |
| [server/migrations/558_issue_child_event.up.sql](C:/Users/Administrator/.multica/server/server/migrations/558_issue_child_event.up.sql:1)                      | 关键段粗读；1–66 / 66                                             | `98aafa612a5382cd5ae840ada3fcda4e6f11a0b0ea7181eb445e2bc473ea1570` |
| [server/migrations/579_wakeup_skip_handed_to_agent.up.sql](C:/Users/Administrator/.multica/server/server/migrations/579_wakeup_skip_handed_to_agent.up.sql:1)  | 关键段粗读；1–58 / 58                                             | `99772a0c5619143e8885f63b7e42f59a7470adfcac73dd29bfcc8d6bb7e90f05` |
| [server/migrations/746_issue_blocker_rules.up.sql](C:/Users/Administrator/.multica/server/server/migrations/746_issue_blocker_rules.up.sql:1)                  | 关键段粗读；1–42, 84–129 / 129                                    | `487ba647d5b6de6997196feb9a3f4bb5c72ec8becf55831ce2648d7557b9f926` |

Git blob SHA-256 与未读正文补集（仅索引仍计入未读正文）：

| 文件                                                     | HEAD Git blob SHA-256                                              | 未读正文行段                                |
| -------------------------------------------------------- | ------------------------------------------------------------------ | ------------------------------------------- |
| server/internal/handler/issue_child_event.go             | `e09adbeba2c96e085fc6808757fbcc9225dec0fb180b61ed593d8ca9f40c2add` | 无                                          |
| server/internal/realtime/hub.go                          | `422cd32533b8151b244e889579a743f0d9978438c32d6e0a0efed3742f8656ff` | 1–228, 287–521, 556–639, 685–797, 1056–1103 |
| server/internal/realtime/membership.go                   | `85c4d5cdc15250efcf393f9be919bbc6dd1655b790af684f1824169bff09c10e` | 104–132                                     |
| server/internal/realtime/membership_batch.go             | `852a46e90c09b684de0e198786b4241f3b7f80b1ae70cb8635b673bdfe7c33ad` | 无                                          |
| server/internal/realtime/membership_removal.go           | `199fbc4fb837f4cf2d4acce70548dda7b611cdc1e0ba79ae4c982a7520f46e0d` | 无                                          |
| server/internal/scheduler/jobs_chat_wakeup.go            | `f487dce58f5cf635de0a7f9d347023c686332830f1f2fa57088dd0108c096af3` | 无                                          |
| server/internal/scheduler/jobs_issue_wakeup.go           | `a6096e15d61d50cbf682093531fabd414b81f4a42b8689e76989271919696a82` | 无                                          |
| server/migrations/520_collaboration_wakeup_events.up.sql | `966f79c941a4896d4378800e3f89602923e47c3a27b90c7731280310dd34b6a3` | 1–31, 97–111, 163–186                       |
| server/migrations/555_wakeup_system_rule.up.sql          | `065bb6ec058c1d563b6778d7033e986cb73322a80d32a2905d367a96effdd8f0` | 1–28                                        |
| server/migrations/558_issue_child_event.up.sql           | `4f6adb802cac52a6960fbba8eb24e6e5dda683d4894e7cc39f5c0de83ca3d199` | 无                                          |
| server/migrations/579_wakeup_skip_handed_to_agent.up.sql | `ae95c44850975ba3adcde9d21705a20e0eeb6557e68f418429b6bc63e8953bb7` | 无                                          |
| server/migrations/746_issue_blocker_rules.up.sql         | `a6040388f4f3793d8692b2f3335b4898ee3272141d143ebf0780ab4ef972ec77` | 43–83                                       |

实际正文去重 1235 行；符号定位的精确行段及 Git blob OID 另见 coverage。

证据：[event-recovery-evidence.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/event-recovery-evidence.json)；行段与未读补集：[event-recovery-coverage.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/event-recovery-coverage.json)。`membership_batch.go` 一次整段输出遭截断，已 discard，改为 1–75、76–150 两段完整显示后记录；冻结时 pending 为 null。开场旧分册检索的截断输出不算完整复用证据，随后只计重新完整显示的明确行段。

旧证据复用：[backend 分册](E:/AgentTerm/delivery-work/docs/multica-coarse-backend.md:48) 的 48–53、186–200、208–214、306–310；[wakeup 分册](E:/AgentTerm/delivery-work/docs/multica-coarse-wakeup-supplement.md:97) 的 97–120、188–197。路径、哈希、复用范围见 [event-recovery-reused.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/event-recovery-reused.json)。旧分册仍保持冻结，本补充只在以下明确覆盖处更新其“待读”判断。

## 2. G03 普通事件：业务写入直接产生持久 receipt

### 2.1 producer 的真实入口

[520 迁移](C:/Users/Administrator/.multica/server/server/migrations/520_collaboration_wakeup_events.up.sql:32) 的实际触发器调用 `capture_issue_wakeup`，不是仅通过实时 bus listener 留一条易失提示。已读入口包括：

| 业务变化                           | 实际 producer 与边界                                                                                                                                                                                                               |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| issue 关联 task 插入或 status 更新 | AFTER trigger；running 映射 task.started。queued/dispatched/running/deferred/waiting_local_directory/completed/failed/cancelled 均有路径。终态 key 为 taskID:status，非终态过渡使用随机 key。稳定终态 key 可与注册时终态快照去重。 |
| comment 插入、更新、删除           | 区分 created/updated/deleted/resolved/unresolved；已 tombstone 的物理清理不再次产生 delete。actor 与 author 分开；thread root 限同 issue/workspace，上溯最多 256 层。                                                              |
| issue 字段更新                     | 比较受跟踪字段，产生 issue.updated 及 status/assignee/parent/project/properties/metadata 的专用事件。                                                                                                                              |
| label、attachment 关联变化         | label I/D 捕获；attachment 目标变化可对旧目标 detached、新目标 attached。排除 chat 与 source-context 附件。reaction 只做过符号定位，本批不描述内部语义。                                                                           |

[579 迁移](C:/Users/Administrator/.multica/server/server/migrations/579_wakeup_skip_handed_to_agent.up.sql:1) 中 `capture_issue_wakeup` 的正文是本批采用的 receipt writer。限定 migration 的同名函数检索定位到更早定义和 579，未发现更晚的同名覆盖；这只是源码定位，不证明某个运行库已经应用这些迁移。

该函数在触发业务写入的数据库事务内 INSERT receipt：只处理仍活动的 issue 与 enabled event 规则，排除 done/cancelled 及自定义 done/closed 类；actor、source task/agent 来自事务上下文，按订阅过滤，跳过来源 task 自己注册的规则及同 wakeup 来源 task，减少自激循环。`issue.*` 还跳过本事务 `multica.handed_to_agent` 指向的目标 agent 订阅，避免同次 handoff 重复唤醒；其他 agent/system 规则和 task/comment 事件不由此一概屏蔽。

### 2.2 持久状态、合并与失败

同 `(wakeup_id, revision, coalesce_key=event_type)` 的 pending 输入会合并。保留首次 event_key/first_occurred_at，更新最新 payload 与 coalesced_count；重复 key 或已见 payload.event_id 不重复合并。合并时轮换 receipt id，使持有旧 receipt id 的 dispatcher 不能把尚未观察到的新输入当成原输入消费。

因此它保存的是可接续的最新通知状态，不能据此重建全部中间历史。函数只吞指定 `issue_wakeup_receipt_key_idx` 的唯一键冲突，其他错误继续抛出，可能令业务写入一起回滚。事务提交前崩溃不会形成“业务已提交、receipt 只在内存”的窗口；提交后 dispatcher 未运行则留下持久输入。这是从触发器与写入语句推导的事务边界，未做崩溃测试。

后段复用 [wakeup 分册的闭合范围](E:/AgentTerm/delivery-work/docs/multica-coarse-wakeup-supplement.md:188)：receipt→task 事务、join reservation、旧 claim CAS、claim 重授权和结果消费。本批未重读 task.go，也没有把 scheduler lease 当成外部副作用恰好一次的保证。

调用边：**业务 DML → AFTER trigger → capture_issue_wakeup → pending receipt → issue dispatcher Tick / join → task 持久创建与输入消费 → 原任务 claim/执行/回执主链**。手动 wake-now 的独立 writer、完整因果规则仍是实施时核项，不影响该普通事件 producer 的参考就绪状态。

## 3. G03 child：初始 writer、barrier 输入和 rearm

### 3.1 业务变化与 child event 同事务

[558 迁移](C:/Users/Administrator/.multica/server/server/migrations/558_issue_child_event.up.sql:1) 建立 `issue_child_event` 持久表，包含 closed/reopened/attached/detached/restaged、source_task_id、claimed/processed 状态。实际 AFTER 触发器负责：

- 有 parent 的 child INSERT 写 attached。
- parent 改变先向旧 parent 写 detached、向新 parent 写 attached，然后 return；同一次更新不另写 status/stage 事件，下游依据当前事实评估。
- status 跨 done/closed 类别边界才写 closed/reopened；stage 改变写 restaged。
- source_task_id 取事务 setting `multica.source_task_id`。

[746 迁移的后续入口](C:/Users/Administrator/.multica/server/server/migrations/746_issue_blocker_rules.up.sql:84) 补充 child DELETE：parent 尚存在时写 detached，并 arm 相关 staged siblings。表的 INSERT 与业务变更同事务，不要求 WebSocket 或进程内通知先成功。

[handler helper](C:/Users/Administrator/.multica/server/server/internal/handler/issue_child_event.go:1) 直接用同一 TaskService 调 `ProcessChildEvents`，忽略返回错误。它提供及时处理机会；HTTP 写入不以即时处理成功为必要条件，可靠补偿落在持久事件和 sweep。该 helper 的所有调用者本批未展开。

### 3.2 child_done 与 blockers_done 分开说明

[746 的 blocker 视图与 arm 函数](C:/Users/Administrator/.multica/server/server/migrations/746_issue_blocker_rules.up.sql:1) 将手工依赖与同 parent 较低 stage 的隐式依赖合并，避免已有 manual 边重复。open blocker 排除 done/cancelled/custom done/closed。`arm_issue_blocker_wakeup` 的真实分支为：

| 当前事实          | 持久 rearm 动作                                                                                           |
| ----------------- | --------------------------------------------------------------------------------------------------------- |
| 已无 open blocker | 将已存在的 blockers_done 规则 next_fire_at 置当前时间，返回。                                             |
| 仍有 open blocker | upsert enabled 系统 blockers_done 规则，condition 保存事实，清 condition_state，next_fire_at 置当前时间。 |

blocker I/U/D trigger 实际调用图校验与 arm；issue INSERT 或 status/parent/stage 更新 rearm 自身、手工依赖者及旧/新 parent 下的 staged siblings。图校验函数内部 43–83 未读，不能声称其所有环路/并发边界已验证。

**746 闭合的是 blocker rearm 与删除 child writer，不能用它代替所有 children_done rearm。** children_done 通过 [上批已读 service/sweep](E:/AgentTerm/delivery-work/docs/multica-coarse-wakeup-supplement.md:97) 接续：在一个事务内 claim child events → EnsureChildDoneRule → 写 durable hint → finish events → commit；提交后立即 dispatch 失败，hint 仍可由规则扫描处理。claim、hint、finish 事务内行锁保护，不是独立提交的 token lease。stale sweep 与 backfill 参数、rule baseline 已在旧分册记录，本批未重跑。

barrier 依据当前 children 状态和 stage 判断，取消可计入 Closed，因此“等待结束”不等于“全部成功”，也不等于 G02 审批通过。parent 关闭可丢弃 pending；无接收人或权限被拒可消费输入并记录 none，不能承诺重新授权后自动重放。parent 从 backlog/triage 等状态恢复时的所有额外 rearm caller，留实施时沿具体页面动作核对，本批不声称全闭合。

调用边：**child 业务写 → child event → helper 或 child sweep → hint/finish 同事务 → rule 扫描 → 接收对象选择 → task/inbox 或 none 消费**；**dependency/issue 结构写 → blocker trigger → arm → due rule → dispatcher**。旧分册“没有核实最初 writer/trigger”这一缺口，在上述限定入口内已补齐。

## 4. G03 issue/chat scheduler 装配与恢复责任

[issue job](C:/Users/Administrator/.multica/server/server/internal/scheduler/jobs_issue_wakeup.go:1) 和 [chat job](C:/Users/Administrator/.multica/server/server/internal/scheduler/jobs_chat_wakeup.go:1) 的实际构造参数一致：global scope；每 30 秒；latest-only、catchup window 1 小时；RunTimeout 45 秒、stale 1 分钟、heartbeat 10 秒；允许 stale reentry；maxAttempts 1。名称分别为 `issue_wakeup_dispatch` 与 `chat_wakeup_dispatch`，handler 直接调用对应 dispatcher.Tick(ctx)。

启动注册复用 [backend 48–53](E:/AgentTerm/delivery-work/docs/multica-coarse-backend.md:48)：main 将 issue/chat wakeup、child sweep 等注册到 DB scheduler；TaskService 与 HTTP/daemon 主链共享。实际注册失败仅记录日志后继续 Run，不能把静态装配写成运行环境已启用。此处已补两条 job 的具体策略，不再从 child job 类推参数。

恢复输入在持久 rule/due/receipt 中，漏过某个 scheduler bucket 不等于删除输入，但不提供“30 秒内完成”的承诺。stale reentry 可让旧、新 handler 重叠；复用 [backend 212](E:/AgentTerm/delivery-work/docs/multica-coarse-backend.md:212)，heartbeat 丢 lease 只停止续租 goroutine，不取消正在执行的 handler。下游事务、CAS、claim fencing 与业务幂等仍必须成立。chat rule→task/hidden input 原子链、claim 重授权沿用上批证据，未将其推导成所有 chat 条件与外部副作用已验证。

## 5. G04 realtime：实时提示与断线补查的界面

[hub 握手与读写主段](C:/Users/Administrator/.multica/server/server/internal/realtime/hub.go:798) 解析 workspace、认证连接并核 membership，lookup 失败拒绝。仅研究认证逻辑，没有读取真实凭据。每连接 send buffer 为 256，最近 128 个 event id 在内存去重；fanout 先 markSeen 再尝试入队，满则计 drop/slow 指标并剔除连接、清 rooms、关闭发送。

已读入站协议只处理 subscribe/unsubscribe/ping；没有客户端 resume cursor、业务事件 ACK 或断线历史重放请求。subscribe_ack 只确认加入，未知帧忽略。task/chat scope 的 authorizer 报错或拒绝会返回 subscribe_error；nil authorizer 分支会跳过，该依赖在旧启动装配中已设置。workspace/user 隐式 scope 必须匹配连接身份。

由此可作设计判断：断线或慢连接恢复后，客户端需要按当前权限重新拉持久状态，并协调订阅与补查期间的更新；不能把重新 subscribe 成功当成历史补齐。Redis relay 的内部重放即使存在，也不能自动等同客户端补查协议，本批没有读其保留与恢复实现。

复用 [backend 索引/权限证据](E:/AgentTerm/delivery-work/docs/multica-coarse-backend.md:190)：search index 有持久 xid 变更记录、删除可发现、旧 cursor 超过保留边界返回 410 重建，以及权限变化 marker。它是**搜索本地索引专用契约**，不可扩成 task/chat/inbox 全业务事件日志或通用补查 cursor。具体页面快照/分页/增量接口由实施清单按资源映射，当前参考不假造统一后端 endpoint。

## 6. G04 撤权：通知可丢，发送前再核成员

[membership removal](C:/Users/Administrator/.multica/server/server/internal/realtime/membership_removal.go:1) 收到移除信号时冻结当前目标 clients，向其他 workspace peers 发失效提示；后来新建的连接不继承旧 signal。处理队列容量 64、2 个 worker，满则丢 job 并记指标，不阻塞 Redis reader。因此踢人提示本身不是唯一权限边界。

[membership.go](C:/Users/Administrator/.multica/server/server/internal/realtime/membership.go:1) 在 disconnectMember 中重新查当前 membership：已重新加入则忽略旧 signal；查询错误关闭连接，但不发“已移除”的导航；确定移除时通知共用 100ms 期限，慢 writer 直接关闭。stopClient 标记 stopped、关 transport、移除并清队列。

[writeBatch](C:/Users/Administrator/.multica/server/server/internal/realtime/membership.go:133) 先截取最多 32 个已排队帧，再调用 authorizeWrites；查询过程中后来到达的帧不复用该批授权。写前再次检查 stopped，写操作串行化。

[membership_batch](C:/Users/Administrator/.multica/server/server/internal/realtime/membership_batch.go:30) 给每批请求独立期限，入队/等待超时返回 false；collector 最多收 256 个请求、等待窗口 1ms，再把固定 cohort 交给 4 个 worker。实际 [checkWriteMembership](C:/Users/Administrator/.multica/server/server/internal/realtime/membership_batch.go:96) 清过期请求、按身份去重，调用当下配置的 `checker.Members`；不缓存前一批授权结果。nil checker、查询错误、查询超时或单请求过期均拒绝授权。查询预算受 lookup timeout 与仍活动请求期限限制。

这里闭合到发送前重新调用 membership checker 的控制流；**具体 Members 数据库查询/隔离语义未在本批展开**，也不声称数据库撤权与 socket 写之间具有零竞态窗口。workspace membership 和 private project 内容受众是两层判断：旧分册证明项目受众失效/TTL、查询失败 drop，以及当前 task/chat 资源 scope 路由未启用、workspace fanout 仍为主。发送前 member 批查不能替代项目 ACL；旧分册还记录 project remove 后 touch 索引失败只日志，不能声称即时原子清缓存。

## 7. AgentTerm 实施时保留的规则与验收

以下是对齐要求及**待执行验收**，没有测试通过声明：

| 规则                             | 实施时必须观测的场景                                                                                                        |
| -------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| 业务状态与恢复输入同事务         | writer 提交前失败两者均回滚；提交后 dispatcher 停止，重启仍能从持久 receipt/event/hint 接续。                               |
| 明确合并通知和完整事件历史的用途 | 同类连续变化、重复终态、旧 receipt id 与新合并输入竞争；不能消费未见输入，不能把合并数冒充全部历史。                        |
| child 结束不代表成功或审批通过   | attached/detached、关闭/重开、改父同时改 status、stage 调整、删除、cancelled、parent 暂不接续后恢复；barrier/审批分别验收。 |
| 调度重入需下游 fencing/幂等      | 漏 bucket、注册失败、旧 lease handler 尚未退出、新 handler 已启动；核事务/CAS结果及外部副作用去重。                         |
| 断线后按权限补查持久状态         | 发送队列满、断网、进程重启、补查与订阅之间并发更新；核页面最终收敛、分页连续性与搜索 410 重建。                             |
| 撤权通知不作为唯一安全依赖       | removal 队列满、lookup 错误/超时、离开后重新加入、新帧晚于授权查询、private project 撤权；失败时不继续发送受保护正文。      |
| 把消费 none 与重试分开           | 当前无接收对象或权限不足后恢复，明确哪些输入已消费、哪些要新事件/人工重新触发；不许 UI 暗示自动重放所有历史。               |

## 8. 冻结交接点

| 主链                                                  | 参考状态                                                           | 仍需实施时核项                                                                               |
| ----------------------------------------------------- | ------------------------------------------------------------------ | -------------------------------------------------------------------------------------------- |
| 普通 issue/task/comment 等事件 → receipt              | 参考就绪；关键 producer 和事务持久边已补                           | 手动 wake-now、reaction 内部、所有 filter/loop 组合。                                        |
| child 初始 writer → event → hint/sweep；blocker rearm | 参考就绪；与上批 barrier/消费证据可整合                            | parent 从暂不接续状态恢复的所有 caller、图校验内部、业务动作覆盖。                           |
| issue/chat scheduler → Tick → 原持久主链              | 参考就绪；两 job 参数及旧装配可对齐                                | 运行环境注册、旧 lease 重叠、claim/start 主 caller由主线程既有精读整合。                     |
| realtime 断线恢复与撤权                               | 参考就绪；无客户端 resume 的边界、发送前 member checker 调用已明确 | Redis relay retention、具体 Members 查询、资源补查字段/分页、private ACL竞态与运行故障验收。 |

**没有新增阻碍 R0 架构设计的缺口。** 上表未验内容约束实施验收，不能据静态参考直接宣布上线条件满足。本批到此停止；不扩为漏洞审计，不新增源码文件，不运行测试，不合并主账本，不修改旧分册或主实施清单。自检和冻结状态见 [event-recovery-self-check.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/event-recovery-self-check.json) 与 [event-recovery-status.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/event-recovery-status.json)。
