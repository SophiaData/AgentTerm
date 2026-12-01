# Multica 服务端功能地图（粗读批次交接）

基线 C:/Users/Administrator/.multica/server，HEAD 35b54a3742bb51bdf5ffa688655367ec98044862。范围仅 server/。本阶段按模块与调用链粗读，不以函数名/索引当全文阅读；不执行产品或测试、不读取真实配置凭据、不修改全文主账本。

独立证据：[coarse-backend/evidence.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-backend/evidence.json)。实际显示的源码行段和原始 SHA 在该文件记录；精读复用主账本，关键段粗读另列，只有文件目录或符号的记录是仅索引，尚未获得正文机制的为待读。

前组 [workspace-permissions](E:/AgentTerm/delivery-work/docs/multica-source-workspace-permissions.md) 已冻结：36文件/167172字符/9批完整确认，文档 SHA-256 14cc0dfd32c40a433194479a59c7c9d1b5d9aef95cec79c09ff1e060ac95a8d4。前组全文证据不受后续粗读调整影响。

## 本批状态与证据口径

本批已经收敛到可整合点：server/ 全部4680个跟踪文件均纳入家族目录；按目录归并为87个家族/根文件组。126个文件复用开始时主账本的全文确认身份；40个文件有本代理关键段粗读证据；其余4514个保持仅索引/待读。实际查看记录74条，其中67条正文段、7条符号定位。数字只说明证据分级，不是实现覆盖率，更不是4680文件全部读完。

阅读已停止。固定HEAD、跟踪集合、74条记录的原始SHA与行号、记录连续编号、pending=null均已自检；已记录源码相对HEAD无diff。未运行测试/产品/业务CLI、未读取真实配置凭据、未提交、未更新任何共享账本。SHA校验读取字节不计阅读正文。交接冻结状态由本lane的delivery-status.json记录。

主线程后续可整合：本批文档；[完整家族索引](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-backend/family-index.md)；[实际查看段与SHA索引](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-backend/evidence-index.md)；[机器证据](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-backend/evidence.json)；[自检](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-backend/coarse-self-check.json)。旧workspace-permissions lane继续冻结，不在本批重写或并入主账本。

首轮目录统计输出过长被截断，已重新输出按模块归并的完整统计；该截断输出未计正文阅读。

## 已知模块分布（仅索引）

cmd/server 122、cmd/multica 147、cmd/migrate 31、其余 backfill/maintenance/qoder-runtime 命令；internal/handler 706、service 202、daemon 378、integrations 478、realtime 21、scheduler 24、middleware 28、auth 17；pkg/agent 361、pkg/db 200；migrations 1558。以上数量含测试、生成及子目录，不能作为实现覆盖率。

其余 internal 家族含 database/dbstartup/dbreader/migrations、issueworkflow/issuestatus/issueguard/issueproperty/issueposition、projectaccess、inbox/inboxread、daemonws/qoderruntime/cloudruntime、connectedapps/runtimeapps、storage/thumbnail/attachmentpreview/collab、entitlement/seatcapacity/featureflags、analytics/selfhosttelemetry/metrics、若干 backfill/util/cli。pkg 包含 protocol/taskfailure/featureflag/plugincontract/publicapi/remotemcp/composio/skillbundle/awakeclock/llm/httptransport/redact 等，ee 扩展另列。§11给全家族职责定位与调用边界；仅索引项的职责来自名称与已读上层装配，未独立证明底层实现。

## 1. 已有精读复用：任务主干与权限

复用来源：[总审计](E:/AgentTerm/delivery-work/docs/multica-source-audit.md) 124–148、162–192、197–232、249–302、466–498 行（本阶段已阅读这些记录）。126份原始SHA与已有全文阅读字符数保存在独立evidence的sha256_from_full_manifest/full_read_by_prior_reader字段；原始连续偏移与ack仍以主账本为准，没有复制或重写。该分级不把别人精读标作本代理新读。

| 链路          | 已有精读机制                                                                                                                                     | 不可扩大为保证                                                   |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------- |
| 创建/修改触发 | service/issue_trigger.go 的 WillEnqueueRun 共用于预览与写入；状态、负责人、backlog、triage、依赖共同判断；返回 queued/coalesced/deferred/blocked | 保存 issue 不等于已经开始运行；blocked 不总有完整 reason         |
| 入队          | service/task.go 保存评论输入、目标、优先级、review SHA/来源/责任人；先使 EmptyClaim 缓存版本失效再唤醒                                           | 不把唤醒消息当任务正文或运行确认                                 |
| claim         | agent.sql 行锁/容量/绑定/prepare lease；runtime_id+dispatched_at 绑定 claim receipt；丢响应 reclaim 原行                                         | 不是端到端 exactly-once 实测                                     |
| 本地执行      | daemon.go 先本地槽后批领；waiting_local_directory 可放本地槽却保租约；StartTask旧claim拒绝后不发破坏新owner的fail                                | 服务端占容量与本地provider忙闲是两个状态                         |
| adapter       | Backend.Execute 返回消息/结果，可选 supplement/cleanup/terminal 能力；DSH/Claude/Codex不同协议；warm pool 按完整执行指纹复用                     | 通用接口存在不等于每provider实现全部能力                         |
| 终态/评论     | task.go 终态+输入结算事务；chat推进续接与唯一回复；provider完成不自动等于issue done                                                              | 空输出/附件/系统检查可能无普通评论；评论副作用失败不等于持久补发 |
| 日志/回执     | 实时message批次尽力上报；终态有独立持久outbox与HTTP重试                                                                                          | 实时日志不是outbox，Windows持久性/ACL未由阅读证明                |
| retry/rerun   | 基础设施限定重试；手工rerun保来源，不杀running；委托失败信号可持久恢复、有限耗尽                                                                 | 用户开发返工次数、运行重试和outbox次数不能混用                   |
| 权限          | middleware Auth/task-token重签身份、workspace selector严格核；private project成员可见，owner/admin不自动可见；guest白名单另加行过滤              | membership cache不存role；撤缓存失败只日志，不能声称瞬时撤权     |

精读 daemon.go 527428字符、client.go 66020字符、service/task.go 400232字符、agent.sql 142464字符及部分adapter已由主线程覆盖，本阶段优先补装配和相邻调用段。

## 2. 服务启动、路由与后台装配（关键段粗读）

证据：cmd/server/main.go 294–449、606–886；router.go 431–586、1553–1654、1766–1865、2254–2370。完整行段与SHA见 evidence records 1–8。仅符号定位覆盖的其它 router 行不计正文。

- main 生产模式校验 JWT 配置，feature flags/LLM重试和thinking配置格式错误会阻止启动；数据库先建pool，再有信号取消的暂时错误重试。replica可选，配置错误退主库；未读取任何真实环境或连接信息。
- 公共HTTP ReadHeaderTimeout=5秒、IdleTimeout=120秒，Read/Write总超时未设以保WS。logger/bus/hub/daemonHub在router前建立。
- subscriber监听必须先于notification，后者在同次同步事件里查订阅表；activity、chat reply、unread、inbox trimmer也装入bus。hub装scope authorizer与membership checker。
- router.New通过handler.New接pool，TaskService被后台复用，避免另一个实例发唤醒却不提升EmptyClaim缓存版本。EmptyClaim与ReclaimCheck独立；WS heartbeat/RPC接同一handler，而不是另做任务状态机。
- storage优先S3、否则local；collab配置错误禁live编辑；daemon通知按接口能力分别接profile/workspace/pending/supplement/runtime-gone；Redis存在才启共享stores/rate limiters。
- main启动runtime liveness、委托失败恢复、独立runtime GC、source context、inbox、环境日志、comment idempotency、connected apps、heartbeat、autopilot失败/配额、webhook/seat、channels/media等workers。DB scheduler注册usage rollup、search prune、issue/chat wakeup、child sweep、autopilot和plugin schedule。
- main 841–854注释说注册失败fatal，实际856–883仅日志，后续照常Run；以实现为准。worker是否安全重试要继续读家族，不因启动goroutine就宣称可靠执行。

| HTTP边界          | 实际装配                                                                                                                                                                                                       |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 全局              | RequestID、ClientMetadata、日志、可选metrics、Recoverer、PluginSurfaceHostBoundary、CSP、CORS；WS origin/proxy共用配置                                                                                         |
| /ws               | 独立HandleWebSocket，显式membership/PAT/slug resolver；不靠外层普通Auth组                                                                                                                                      |
| /api/daemon       | DaemonAuth；register/heartbeat/ws/workspaces、runtime与batch claim、prepare lease、start、supplement/ack、wait、progress、complete/fail、usage、context/messages、cancel-ack、GC、orphan recovery、session pin |
| Plugin public API | PluginBearerOnly+独立rate limit；browser bridge另走普通Auth，避免浏览器cookie混入public API身份                                                                                                                |
| 普通用户业务      | Auth + RefreshCloudFrontCookies；workspace业务再 RequireWorkspaceMember                                                                                                                                        |
| /api/search-index | workspace成员 + RequireHumanActor + RequireLocalSearchIndex；manifest/snapshot/changes                                                                                                                         |
| /api/issues       | CRUD/quick-create/preview/batch、评论、workflow handoff、wakeup、cancel/rerun、runs/messages/receipt、environment、PR；supplement与环境写部分另加Human                                                         |

## 3. 本地搜索索引服务端契约（关键段粗读）

证据：internal/handler/search_index.go 1–740（按粗读记录，即使已显示全文件也不改全文主账本）；pkg/db/queries/search_index.sql 1–150；router 2262–2269。

1. 每次读独立主库 READ ONLY REPEATABLE READ 事务，第一条设隔离，statement_timeout=15秒。manifest提供当前pg_snapshot与可见issue/comment/project数量、UTF-8文字字节。并发bootstrap每API进程4槽，最多等2秒，忙时503和Retry-After=5。
2. snapshot不接收manifest cursor，不把跨HTTP请求钉在同一历史事务。按issue.number keyset，默认200最大500；每页带该页live comments，after_number=0才带全workspace projects。先取原始页，再过滤隐藏项目，next与done依据原始页，避免隐藏行让分页提前结束。单页comments和第一页projects没有独立分页上限，issue页数限制不等于响应大小上限。
3. cursor是base64url JSON（v/s/t/x/e/i/a），256KiB上限；pg_snapshot文本、xid、entity type、UUID有验证，未签名/未带workspace或user。HTTP当前身份与workspace决定授权，客户端不得修改cursor作权限凭证。
4. changes默认500最大1000，since和target的pg_visible_in_snapshot差异决定哪些entity已提交可见，按xid/type/id keyset。某entity后续又改到target外，会延至下次catch-up；不是仅按更新时间或递增序号推断提交顺序。
5. 一次多页catch-up固定target，末页把target提升为新since。实现读limit+1后先截成limit，再以len==limit置has_more，因此恰满一页也会多请求一个空尾页。
6. retention prune mark在同一SQL语句中随分批删除提高，SKIP LOCKED限竞争；since可能遗漏被prune记录时410。member_search_access记录workspace/user的权限变更xid，若不在since快照内同样410；access rules版本不一致且当前有隐藏项目也410。功能关404，与前篇client回退契约一致。
7. manifest在SQL过滤hidden；snapshot过滤issue后按可见issue IDs过滤comments；changes把隐藏/已删entity发进deleted，comment还核parent项目。权限marker在增量事务检查，但hidden、status category/blocker等响应填充有事务后的查询，不能写成所有payload/ACL跨页强一致。
8. search_index.sql的manifest用零UUID代表无项目以配guest隐藏集合；comments只统计未删。status_category由handler newStatusCategoryFiller补，微秒SearchUpdatedAt保留排序精度。状态目录改动如何触发相应change log仍需读迁移/状态handler。

后续本批补齐了guest授权marker、project member touch、561触发器与保留期任务，见§9；仍未闭合所有member角色变更入口、status目录变动的索引通知、SearchIssues/SearchProjects排序。搜索家族测试正文未在本批阅读，不报告测试通过。

## 4. 创建、领取、执行、结果与恢复链（阶段补充）

新增证据：handler/task_lifecycle.go 1–333；handler/daemon.go 58–295、2157–2477、2552–2694、4838–4957、5080–5240、5845–5910、6130–6239；service/issue.go 234–470、500–657、959–1105；handler/issue.go 3376–3502、4460–4677。各大文件其余行仍保持待读，不能从入口段扩写全文件覆盖。

### 创建与触发

HTTP CreateIssue 默认todo/none，从Auth context取creator；验证status/priority/stage、assignee type/id配对、父issue/project同workspace和可见性，再检查受派者能否访问项目。agent/squad指派走invoke权限，不以可查看agent代替；private无admin或任意A2A豁免，按顶层人类originator判断；squad需leader可调用。现有400/403不同仍暴露“存在但不可调用”的区别，不能宣称完全防枚举。

IssueService.Create统一清NUL；编号碰撞修counter后只重试一次。createOnce事务内核父/project、source-context digest、custom status目录共享锁、labels、blockers、duplicate guard、issue counter和初始position。普通创建在commit后才链接附件、发布事件、analytics、入队；注释“atomically end-to-end”不能覆盖这些提交后副作用。媒体等待路径特殊：issue与deferred assigned task同事务，commit后才唤醒。

backlog与triage不启动；custom unstarted不继承backlog停车语义。直接agent仅Blocked阻止，offline可以排队等机器回来；squad leader要求Ready，不能假定两者离线策略相同。普通入队失败仅日志，已建issue仍成功。

UpdateIssue与preview共用WillEnqueueRun，handoff在事件前决定。改负责人不自动杀旧任务；状态改成cancelled也不隐式停止运行。workflow handoff可显式StopPreviousAssigneeRuns。删除issue另有任务取消链，尚需接删除家族。child状态/父/stage变化交持久事件+周期sweep补处理。

### 身份与claim交付

daemon token须workspace相符、非空daemon id匹配runtime且当前owner匹配token绑定；Qoder-managed走独立credential规则。普通PAT/JWT即使是workspace成员，也须runtime owner才能作为执行端。task写回先解析所属scope，再要求runtime同workspace且绑定可证明；无runtime历史不能任意写。DB暂错500、真正不存在404，避免daemon把暂错解释成任务删除而杀进程。

machine batch claim要求daemon_id；max_tasks<0报错，0不领取，正数受cap。runtime IDs去重、坏UUID跳过、批量读后逐个权限过滤；force-recheck仅保授权集合。内部runtime顺序源于map，不保证完全确定公平性。

TaskService领取提交后，handler构造上下文、修stale comment plan，finalize事务重新锁runtime与agent：绑定变化拒绝，private runtime检查agent owner，缺owner拒绝，并以锁定当前owner重建请求人context和task token身份。token摘要、输入receipt、issue snapshot通过FinalizeTaskClaim同事务提交后才把敏感执行能力交daemon；本任务只读代码，不生成或读取任何真实凭据。

成功batch项先回包；未交付项在HTTP flush后或WS response callback后回队，避免恢复副作用拖丢整批成功结果。force-recheck字段缺失与显式空数组代表不同能力/确认含义；下一次deferred poll hint只在无遗漏且能力声明时给出。

### Start、terminal与停止确认

StartTask先核runtime_id+PostgreSQL微秒dispatched_at，旧claim返回409，再看cleanup guard：前运行仍停则重排，cleanup不确定则失败并要求手动rerun。legacy空body保旧路径。supplement/process-cleanup能力以服务端提交回包为准，不能把daemon offer当已协商。

Complete先sanitize；旧daemon将context-overflow提示当成功时重路Fail并保branch。Complete/FailWithTransition事务错误返回500供终态重投；重复终态直接200。首次转移后才执行评论输入差额reconcile、runtime唤醒、best-effort token撤销等。故终态事务可幂等，不等于这些提交后副作用必达：重复回执提前返回，不会自动重做每项失败副作用。

Cancel ack兼容旧空body/解码失败，先持久化durable目录、branch/error、retired session，写错500避免丢唯一工作入口；SQL cancelled CAS防迟到回执污染其它终态。若cleanup pending且未明确确认，按cleanup-unconfirmed失败，再清pending；补广播交付字段并finalize deferred cancelled chat。多步写入未在该handler统一事务，依靠幂等重投。

RecoverOrphanedTasks先runtime授权，恢复后走统一HandleFailedTasks，保持任务失败事件、agent状态、issue回退与retry路径一致。PinTaskSession按chat_session→task锁序在事务内记录session并推进取消chat的续接指针，避免迟到pin拉回旧turn。

rerun按历史task的agent和invoke权限，不默认当前assignee；task-scoped入口先核workspace/project可见，只允许issue-linked运行。source-context quick-create retry还需原requester与上下文仍可用；失效409，不能静默重建不可复现上下文。

### 审核边界

已有精读证明review SHA参与同范围去重、会话/输入和squad执行。本批补到了squad评价入口、workflow handoff保revision以及status行为映射，见§8；PR head/check/reviewer最终裁决、workflow定义编辑/remap等仍待读。provider完成、任务completed、issue done、人工审核通过是不同事实；本分册只闭合已列调用边，不把未读审核系统写成已证明。

## 5. Chat：私有会话、幂等提交与补充消息

证据：handler/chat.go 268–357、884–1128、1918–2035；service/chat_submission.go 1–145、chat_supplement.go 1–74（records 30–36；符号索引不计正文）。884–1128首次输出截断已discard，重新拆段记录32/33。

会话的workspace和creator必须与请求相符；读公开投影还核private-agent可见权，内部channel command会话不会直接暴露到普通聊天列表。发送再核invoke，管理员可读记录也不表示能调用私有agent。旧会话不保留永久授权。session归档、agent归档或无runtime阻止新消息；offline runtime可以排队。清理/恢复入口保留较低层owner gate，避免用户失去invoke后连自己的草稿也不能处理。

SendChatMessage先解析附件ID，再由TaskService原子写task、message输入归属、实际绑定附件和session touch，commit后通知daemon。返回queued/steered、message所属task及真正绑定的附件；请求附件不等于成功绑定。标题只在第一条用户消息后best-effort生成，以CAS防覆盖人工重命名，查询失败会跳过标题生成而不影响发送。

submission幂等键含session/workspace/initiator/actor/submission ID；fingerprint为原content字节、排序去重后的附件ID和steer。相同key不同内容冲突；相同请求返回原接收快照，后来的取消/队列改动不会改写快照。重放仍先走当前授权，但有旧receipt即可绕过当前runtime readiness等非授权预检。keyed send必须存在真实事务starter；不能把随意生成新ID的重试当去重。

supplement投递失败或原turn结束时，在原task行锁与同一终态事务内，把既有message移到新的immutable输入owner；不复制历史消息。取消且有delivering补充时先标deferred finalize，等daemon投递/ack收束，防后来的消息越过前项。新任务保人类归因与overlay/apps；后续广播另在提交后执行。

取消chat仅creator可做；issue/autopilot任务另要求项目可见与agent可见，不用invoke替代取消权。队列编辑/移除须expected_status=queued和指定session匹配，已被领取则409；草稿恢复以客户端capability协商。该入口的“取消已接收”仍须接daemon cancel ack/cleanup确认，不能当进程已停止。

## 6. Agent / Runtime：可用性与撤销边界

证据：service/agent_ready.go 1–224、agent_invocation.go 1–81；handler/runtime_sharing.go 1–184、runtime.go 1148–1295（records 37–40），其余agent访问主干复用§1。

AgentReadiness分available、waitable、blocked。archived/unbound、CLI不可执行、缺DSH profile且没有有效安装claim均blocked；offline通常waitable。安装claim窗口定义为5分钟，具体时间判断后段本轮未读。private runtime校agent owner是否在允许集合；调用者的管理员身份不替agent owner取得执行机器权限。查询失败由不同入口决定继续或拒绝，不是所有路径统一fail-closed。

durable trigger用CanMemberInvokeAgent，查询错返回false，guest明确拒绝；owner或public_to目标可通过。细节：member不存在后，此helper仍可让agent owner或明确member target返回true，故完整workspace成员资格必须靠上游入口/归因校验，不能复制此helper就宣称完整租户隔离。

runtime共享输入最多1000项，去owner/重复后排序并锁定验证所有recipient属于workspace。只有新增private成员共享受付费功能门控，移除、转public、只保owner不算新增；降级不会自动取消既有claim/binding权限。显式visibility而无recipient列表会清共享，兼容老客户端的隐私动作。

撤共享需runtime owner，锁前/锁后重复检查，并与binding使用同一个access-change锁。先锁agents→chat sessions→tasks，再比对用户确认的expected agent/task集合；变化409返回新plan。事务里改访问范围、取消不再授权任务、处理chat取消、解绑agent、暂停相关autopilot。commit后才发布teardown和finalize ready chat。Qoder管理的runtime拒绝此收窄。源码删除/撤销语句均只阅读，没有执行。

## 7. Autopilot：规则授权、调度幂等与完成定义

证据：service/autopilot.go 485–773、1200–1343、1636–1733；handler/autopilot.go 650–836、2430–2521；scheduler/jobs_autopilot.go 1–218（records 41–47）。webhook worker与scheduler执行恢复补充于§10，具体quota SQL与webhook ingress签名验证仍待读。

自动化写权由creator、workspace owner/admin或collaborator持有；管理collaborator名单更窄，只限creator/owner/admin。agent请求消费运行originator的权力，不消费task-token所绑定runtime owner的权力；无originator或人类不在workspace拒绝。memberCanWriteAutopilot上方注释把管理access也列入协作者权限，与后面更窄实现不一致，参考以requireAutopilotAccessManagement为准。拥有规则编辑权仍不绕过实际assignee的invoke与私有项目检查。

手动Run Now先核授权再看active，接受最多255字符Idempotency-Key；缺省生成新key，调用方重试需保原key。额度拒绝429，含Retry-After/reset事实；内部错误固定500避免泄漏DB细节。schedule/webhook的人类principal来自trigger创建者，手动来自下令的人类/originator；没有principal拒绝。create_issue允许waitable offline，run_only需Ready；暂时DB lookup错误可能继续到下游，不等于准入已肯定。

dispatch先记录skipped或以额度/幂等机制创建run，再单独做create_issue/run_only下游副作用。执行前刷新autopilot的project，核人类principal和agent owner的项目可见权。已落run是webhook恢复锚点；普通run创建和下游并非天然同一事务。UpdateAutopilotLastRunAt错误在已读段未处理，事件也在下游后单独发。

schedule按(trigger_id, planned_at UTC)去重，key为稳定schedule occurrence；已terminal，或issue_created且有issue，或running且有task，可复用。这儿的complete只表示可重用，不表示业务执行完。半成品先repair task链接，否则CAS恢复并释放旧slot后重派。每tick从DB重建eligible trigger集合，使用DB时钟及cron/timezone；job配置2分钟执行超时、5分钟stale、30秒heartbeat、最多3 attempts、1/5/15分钟退避；latest-only并定义5分钟最大迟到窗。执行/续租见§10，plan枚举与迟到判断正文仍待读。

run_only按task completed/failed/cancelled结算。create_issue按自己的dispatch/retry链结算，不能被同issue后来的mention任务替代；链仍active不因issue先变done/in_review就报成功，已failed的task优先于issue状态。无task但agent/squad仍待入队时继续等。issue cancelled令未结算run失败。代码明确：自动化成功表示它创建并执行的工作无错误结束，不能当人工审核通过或整个issue验收。

## 8. Squad、workflow与状态行为

证据：service/squad_handoff.go 1–117、workflow_squad_handoff.go 1–51；handler/squad_handoff.go 1–208、squad.go 123–169、1045–1162、1258–1338；issuestatus/issuestatus.go 370–451、564–679；issuestatus/lifecycle_test.go 1–66（records 48–52、68–71）。

### 管理权、运行权与角色证明

squad可由creator或workspace owner/admin管理。把agent装进squad时，owner/admin有管理绕过，普通creator须具有该agent的invoke权。这与真正派发时的invoke是两项检查，不能把“管理员能配成员”推导成“管理员能跑任意私有agent”。enqueueSquadLeaderTask按与最终任务相同的人类originator检查leader，普通派发以issue/agent/review head去重；workflow handoff单独保留步骤。

leader evaluation接受action/no_action/failed。先按task workspace查、证明actor是该task的agent，再允许返回带task issue ID的细化错误，避免跨租户探测。leader身份来自task.is_leader_task及task.squad_id，不依赖issue当前是否squad assignee；还需是squad当前leader，因为claim可能把旧leader任务降级但未改数据库标记。运行中换leader会使旧run评价被拒，代码注释要求其退回短评论。此接口是leader决策记录入口，不等于人工审核验收；评价写入段及具体评论抑制分支本轮未新读。

### 直接交接与恢复

leader模式把成员回复送leader；direct模式允许成员间显式mention交接。启用direct必须证明comment的authoring task同issue、actor匹配，且为合法leader turn或当前squad成员。成员间连续同向交接最多3轮，单issue滚动24小时最多20次，超过转leader并给handed_to_leader原因；只统计服务器实际路由的活动。代码忽略最近历史与日计数查询错误，且已读段未锁定这些计数，不能视为严格并发配额。leader分发、第三人或人类交接会打断来回计数。

失败恢复只在同issue的direct成员交接且source/failed均非leader等条件下回送leader；活动记录与持久recovery signal同事务。后台独立sweeper能重放没有被可执行任务接住的信号，不能只靠新failure事件。

workflow squad handoff强制事务，通过issue handoff锁与(issue revision, agent, squad)去重。旧pending槽占用时新handoff可留deferred，不改已交daemon任务的角色、binding、评论输入或归因；由既有promoter在槽释放后推进。步骤与revision被保存用于防串阶段。workflow定义本身、remap和UI设置不在本批正文覆盖。

### 状态 normalization 与缓存边界

服务端Effective对7个built-in key不查DB；自定义状态的done/closed类别映射done/cancelled行为，其余保留原key。目录读失败也保留原key，避免误触发、误清扫或误完成。Category是四值lifecycle；CategoryWithError为副作用调用保留查询错误。built-in名称返回空，由客户端本地化。

Resolver按实例懒读一次、包含archived；失败也会置loaded并缓存Err，重试需新实例。成功快照也可能没有后来创建的key。WritableCategory拒绝归档、自定义缺失与非法category。它不是全局可自动失效缓存，不应把前端状态目录事件与该实例缓存混为一体。

代表测试正文仅读：lifecycle_test.go要求custom started/unstarted不获得review/blocked/backlog的专用行为；shipped(done)与abandoned(closed)才获得终态行为；WireCategory仅为旧客户端编码兼容；ParseCategory接受旧/新枚举及completed/canceled别名、拒unknown。未运行，也未新读fake querier依赖来扩成集成测试保证。

## 9. 权限刷新、索引失效与实时可见性

证据：migrations/561_search_index_change.up.sql 1–95；scheduler/jobs_search_index.go 1–76；handler/guest.go 317–372、project_member.go 596–681；cmd/server/scope_authorizer.go 1–112、private_project_realtime.go 87–207、listeners.go 299–407（records 59–65）。

561迁移为issue/comment/project每entity保存最新xid8，不存正文、不用FK。issue/project任意IUD，comment的content/deleted_at/issue_id/created_at变化触发；workspace_teardown标志会跳过。触发器与业务写同事务，失败能使用户写失败。相比只看updated_at，它保留晚提交和删除的可发现性；多次变化折叠，不是完整事件历史。该DDL仅读，未执行任何清理/删除。

增量日志每小时清理30天以前的记录，按计划时间cutoff，每批5000、每run最多200批，批间续租失败则停；10分钟run timeout/15分钟stale/最多3 attempts。被prune的旧cursor走410重建，与前端索引恢复契约相接。

setGuestProjects只改操作者有权看到的项目，保留其看不到的私有项目grant，owner/admin也无可见权绕过。集合实际变化才在caller事务写member_search_access xid，内容未变也能要求索引重建。普通project member变动另用TouchProjectSearchIndexEntries重公告该项目issue/comment，在当前权限下upsert或delete。RemoveProjectMember删除成员后touch失败只日志、仍204并发members_changed；因此这个路径不能被写成原子且瞬时的本地缓存撤权。跨客户端失效还依赖客户端事件处理、下次同步和失败恢复。

base scope authorizer只检查资源workspace及chat creator；issue-task订阅在该层没有私有项目ACL。真正内容限制在事件出口：project/member事件使受众cache失效，另有TTL；多私有项目取成员交集。task message/progress收窄，任务排队/开始/终态/usage等状态事件仍允许workspace fanout，错误/内部字段经projection处理。受众查询失败直接drop，不扩大广播。

聊天及member私有事件发workspace_member scope，必须同时有workspace和recipient；不能发到跨workspace的全user连接，否则离开workspace仍可能收到旧会话内容。缺标识直接丢弃。listeners明确task/chat资源scope路由尚未启用，虽Hub已有subscribe/authorize/relay协议，当前任务主要仍workspace fanout。不要因存在接口就记为前后端已启用。

本节没有把实时链证明成无损交付；relay stream保留/重连/慢消费者/guest过滤细节仍属于待读家族。

## 10. 后台恢复、插件与通道装配

### Runtime与调度恢复

证据：cmd/server/runtime_sweeper.go 163–362、593–691；scheduler/manager.go 319–467；handler/webhook_delivery_worker.go 1–195（records 53–55、67）。

runtime sweeper依次做liveness、离线任务、过期重连retry、陈旧dispatch/running、队列过期、deferred chat finalize。标offline和任务终止分开，后者每tick检查reconnect grace，避免只在首次offline那一刻处理。队列过期依据runtime不再证明活跃，而非任务排队年龄；忙但心跳正常的机器不会仅因排队久就被清掉。统一HandleFailedTasks承担广播、agent reconcile、issue回退及auto-retry。GC和delegated recovery独立低频运行。

cancel ack丢失有deferred chat超grace兜底，finalizer原子claim标记，防与晚ack重复结算。以上是服务器状态收束，不能证明本地进程已物理退出。

scheduler给handler RunTimeout context，另起独立heartbeat；panic转换为FAILED。结束写SUCCESS/FAILED携lease token，租约被抢的旧owner不能覆盖新终态。**heartbeat发现ErrLeaseLost只退出续租goroutine，没有cancel正在运行的handler**；超时context也依赖handler响应取消。业务副作用仍须自身幂等、CAS或事务，不能由scheduler lease推导端到端exactly-once。

Webhook worker用Postgres queue/lease、4个进程worker和1秒轮询，notify只是延迟提示；trigger限流后携lease token延期，ownership不符失败。已durable admission的run不会因随后暂停而被抛下；仅pre-admission崩溃恢复重看trigger enabled、autopilot active与filter。此处已闭合入口到dispatch的恢复调用边；终态/retryOrFail后段及具体SQL lease实现未新读，不扩大保证。

### Plugin权限、外呼与事件

证据：service/plugin_event_dispatch.go 1–176、183–323；plugin_hook.go 197–356；plugin_action.go 1–100；plugin_token.go 103–245；middleware/plugin_auth.go 1–47（records 56–58、72–74）。

插件事件把同步bus listener转交512深度内存队列、4 worker；满则drop并计数。每job两分钟，读取当前feature flag、enabled installation与manifest声明的event后再外呼；breaker已开则跳过，refused不重试，其余有限退避。invocation telemetry保留7天、每小时清理。Close停止worker，没有持久重放或drain保证。任务执行没有必须阻塞的before/after hook；agent可选调用tool。不要把插件事件队列与任务terminal outbox或webhook DB队列混称一个可靠队列。

Hook要求enabled、已声明trigger、HTTP transport及rate gate。网络目的必须在已授予net scopes内；普通路径要求public HTTPS并在dial再次解析防私网重绑定。显式dev origin豁免部分网络限制，但仍不扩大net scope。请求有签名、timeout，响应有限读入后验2xx/JSON；response LimitReader本身不等于额外检查是否还有剩余内容。

public API的PluginBearerOnly只按机器token前缀选择认证路径，不能当有效凭据验证；浏览器surface走独立session bridge。安装token用hash查DB且检查enabled；Action授权读安装时持久GrantedScopes，不用今天远端manifest扩权，资源loader还须校用户/成员/具体资源权限。IssueScope可把callback限制到一次事件的issue。PluginActionCaller顶部“总是真人session”注释只适用surface路径，不适用于这里的server event actor。

CallbackGrant固定installation/workspace/actor/issue/expiry，可在本次hook期间多次用，调用结束defer revoke。存储是本进程内存hash map，重启或请求落到其它实例会提前403；本批未证明负载均衡粘性或共享存储，因此不能承诺多实例callback可靠。安装token认证段没有expiry验证，勿把callback短期授权推及安装token。

### 通道层边界

仅阅读internal/integrations/channel/engine/doc.go模块说明（record66）：Supervisor经Registry创建平台Channel，Router经ResolverSet共用inbound pipeline，说明的顺序为installation route→两阶段dedup→群bot过滤→identity/membership→session→append/mark→命令/防抖运行→outbound/typing；连接说明包括installation lease、backoff/jitter与凭据轮换重连。这里是模块文档正文，不是各平台实现/lease CAS已验证。Feishu、Slack、DingTalk、Telegram、WeCom、Weixin等适配和VCS app/webhook继续仅索引，消息发送未执行。

## 11. 完整家族分布与职责入口

以下六组精确覆盖4680跟踪文件，不排除测试、生成代码或fixture。87个家族的逐项数量、Go测试数、入口候选、正文/复用数量和全部文件归属见[family-index.md](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-backend/family-index.md)与同目录family-index.json。根文件不冒充业务模块。

| 一级范围     | 文件数 | 已读调用边界/职责定位                                                                  |
| ------------ | -----: | -------------------------------------------------------------------------------------- |
| server根文件 |      3 | go.mod、go.sum、sqlc.yaml；依赖/代码生成配置仅索引，未执行工具链                       |
| cmd/         |    315 | server入口装配已粗读；multica CLI、migrate、maintenance、backfill、qoder-runtime仅索引 |
| internal/    |   2138 | handler→service→db/protocol/agent与后台worker为核心；按下表分级                        |
| pkg/         |    657 | 运行适配、DB查询/生成、协议与公共能力；agent/db部分精读复用，其余不继承覆盖            |
| migrations/  |   1558 | 24份旧精读复用，561本批正文；剩余按家族索引，不以迁移文件名证明在线schema              |
| ee/          |      9 | 扩展注册与projectfolder，全部仅索引；不推断许可或已部署功能                            |

下表的“索引”表示从文件名/已读上层装配定位的职责和后续入口，**底层具体调用未核**；它不等价于正文完成。多个小家族并列只为方便交接，每个真实目录都在完整索引中独立列出。

| 家族                                                                      | 入口与职责定位                                                                                                        | 调用边界与阅读等级                                                                               |
| ------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| cmd/server                                                                | main.go/router.go/listeners.go/runtime_sweeper.go                                                                     | 装配Auth、HTTP/WS、service与worker；本批关键段，测试大多索引                                     |
| cmd/multica + internal/cli                                                | main.go、cmd_agent/chat/autopilot等；cli/client.go/config.go                                                          | 用户CLI到HTTP契约的入口候选；仅索引，不读取本地真实CLI配置，不运行                               |
| cmd/migrate + internal/migrations                                         | main.go、migrations.go                                                                                                | 迁移启动/执行器候选；仅索引，未核并发索引/重试/锁策略                                            |
| cmd/maintenance + internal/maintenance                                    | main.go、http.go/job.go/status_category.go                                                                            | 独立维护与status回填入口；索引，不当正常请求的一部分或执行清理                                   |
| 四个cmd/backfill_*                                                        | codex_usage_cache/delegated_failure_settled/issue_last_activity/task_usage_hourly的main.go                            | 离线数据修复入口；索引，幂等/生产执行条件待读                                                    |
| internal/*backfill                                                        | attributionbackfill/chatoriginbackfill/delegatedrecoverybackfill/issueactivitybackfill/taskusagebackfill的backfill.go | 历史归因/恢复/活动/用量修正；索引，不与实时写链混同                                              |
| internal/handler + service                                                | issue/chat/daemon/autopilot/squad/runtime/plugin及邻接服务                                                            | 本批与旧精读详见§1–10；其它handler/service不继承家族覆盖                                         |
| internal/daemon                                                           | daemon.go/client.go与localenv、workspace相关文件                                                                      | 领取→provider→终态outbox由旧精读复用；本批不重复巨型正文；本地环境/工作区子家族仍有未读          |
| internal/daemonws                                                         | hub.go/notifier.go/rpc_completion.go                                                                                  | 上层已确认HTTP/WS复用同handler；下层连接、路由/背压仅索引                                        |
| internal/qoderruntime + cmd/qoder-runtime + cloudruntime                  | bridge.go/claim.go/http.go，main.go，client.go                                                                        | Qoder托管执行与云runtime边界候选；仅索引；不读取credentials/config实例，不能推导与本地daemon等价 |
| internal/agentconfig + attribution + dispatch                             | concurrency.go、attribution.go、reason.go                                                                             | 并发配置、人类归因、结构化拒绝码；有已读调用者，helper本身索引                                   |
| internal/auth + middleware + projectaccess                                | auth/task-token/daemon_auth/workspace/guest；projectaccess.go/task.go                                                 | 核心旧精读复用；plugin_auth本批正文，余项按索引；真正授权不在前端布尔值                          |
| internal/events + realtime                                                | bus.go；hub.go/membership/redis_relay/sharded_stream_relay                                                            | bus同步及realtime出口由调用者正文证实；底层bus/relay/retention仅索引                             |
| internal/inbox + inboxread                                                | create/deliver/snooze/trim/guard等                                                                                    | 旧精读复用全部14文件；从主审计复用通知幂等/读guard，不在本批重做测试                             |
| internal/integrations                                                     | channel/engine Router/Supervisor、各平台Channel、VCS连接                                                              | 只有engine模块doc正文，具体平台都索引；外部身份→workspace身份→task边界须另审                     |
| internal/issueguard/issueposition/issueproperty                           | duplicate.go、position.go、value.go                                                                                   | 重复保护、排序、属性值 helper；有IssueService调用位置，但helper正文索引，不宣称并发唯一排序      |
| internal/issuestatus + issueworkflow                                      | issuestatus.go；default.go/issueworkflow.go/statusmap.go                                                              | status关键段与一个测试正文；workflow定义/映射仅索引，handoff调用由service段证明                  |
| internal/scheduler                                                        | manager.go/db_ops.go/jobs_*                                                                                           | manager执行、autopilot/prune job本批正文；claim SQL/其它jobs仅索引                               |
| internal/database/dbreader/dbstartup                                      | redis.go、selector.go、startup.go                                                                                     | Redis连接、主/副本选择、启动可取消重试；上层main已读，helper策略仅索引                           |
| internal/connectedapps + runtimeapps                                      | service.go/policy.go/gateway.go/remote_gateway.go，connected_app.go                                                   | 连接账户与runtime可用app边界；上层装配已见，工具权限/额度/OAuth细节索引                          |
| internal/entitlement + seatcapacity + featureflags                        | cache/client/types、worker/workspace_locker、keys.go                                                                  | 付费功能、席位、功能开关；runtime/autopilot/plugin已读caller，TTL/一致性/收回细节索引            |
| internal/storage + attachmentpreview/imagemetadata/thumbnail/channelmedia | storage.go/local.go/s3.go；size/dimensions/thumbnail/markdown                                                         | 存储后端与附件媒体预处理；上层S3/local选择已见，文件名/路径/限流/解码边界索引                    |
| internal/collab + chattitle + themestore                                  | client.go/edits.go/ticket.go、title.go、store.go                                                                      | 协作编辑、聊天标题、主题存储入口；索引；外部协作服务故障及票据/同步需专项                        |
| internal/analytics/metrics/selfhosttelemetry/logger/profiling             | client/events/business/collector/worker/logger/server                                                                 | 观测与自托管遥测，不是业务成功回执；除旧metrics一份外索引，未读真实遥测配置                      |
| internal/skill + gitca + selfexec + util + testutil                       | frontmatter/file_path/reserved；gitca.go；selfexec.go；path/proc/json/secretbox；db/home                              | 技能解析、Git证书/目录、自执行、通用安全helper与测试隔离；索引，不执行清理/进程操作              |
| internal/extension + ee                                                   | extension.go、ee.go、projectfolder/handler.go                                                                         | 企业扩展注册与文件夹功能候选；索引，部署启用状态未知                                             |
| pkg/agent                                                                 | agent.go、各provider/ACP/session/process/workspace能力                                                                | 27文件旧精读复用，其余按provider/会话/工具/平台差异索引；不能把可选capability算全provider支持    |
| pkg/db                                                                    | queries/_.sql→generated/_.sql.go                                                                                      | agent.sql等4份旧精读；search_index.sql本批；generated为派生执行绑定，仅索引不代替原SQL           |
| pkg/protocol + eventcontract + publicapi                                  | claim/events/messages、events.go、v1/foundation/routes/openapi                                                        | HTTP/WS/public API线协议及事件契约；caller段已读，定义文档多数索引；不能由路由声明推调用成功     |
| pkg/plugincontract + remotemcp + composio                                 | manifest/capabilities/bundle、client/session/oauth、client/tools/connected_accounts                                   | 插件声明、受限外呼/MCP、外部app API；hook caller已读，底层SSRF/OAuth/分页细节索引                |
| pkg/featureflag                                                           | service.go与chain/env/static provider                                                                                 | 功能决策抽象；索引，配置实例和实际命中未知                                                       |
| pkg/taskfailure + awakeclock                                              | classify/resume/context_exhausted、awakeclock/sleep                                                                   | 失败分类与恢复决策、休眠感知计时；调用者部分已见，helper与平台差异索引                           |
| pkg/dbid + httptransport + llm + redact + skillbundle                     | dbid.go、transport.go、client.go、redact.go、hash.go                                                                  | ID、HTTP、LLM、日志脱敏、技能摘要；索引，不以包名证明安全/去重/保密性                            |

server/没有独立顶层workspace或worker包；workspace/本地目录工作主要分布在daemon、service/handler及pkg/agent的适配调用。后台任务实际在cmd/server、scheduler、handler worker与integration engine中，不应按想象创建缺失路径。

### 测试、SQL与迁移家族

测试按家族保留在索引中，不逐字扩读巨型*_test.go。本批只对issuestatus/lifecycle_test.go的实际断言作正文说明；chat幂等/取消、runtime共享、autopilot归因/额度/webhook、squad交接/角色、plugin hook等测试均属于仅索引或旧精读复用范围，不能写“测试通过”。旧精读测试身份来自开始时主账本，不表示本代理重跑或重新看过。

migrations/按命名归为schema/索引并发构建、任务租约与输入/补充、chat队列/恢复、autopilot调度/额度、项目/guest权限、本地索引、协作/附件/连接app等。只有本批561触发器与主账本24份可给正文机制；562/563和700–702等已定位但正文仍未读。相邻编号和up/down配对不是生产迁移已成功的证据。生成SQL、OpenAPI/fixture按派生材料归纳，未生成、未运行。

## 12. 交接清单、对齐约束与剩余

### 已闭合到可引用的源码调用边

| 主题                       | 本批可引用的边界                                                                      | 仍不可声称                                                    |
| -------------------------- | ------------------------------------------------------------------------------------- | ------------------------------------------------------------- |
| 启动→路由→worker           | 同TaskService/缓存版本、HTTP/WS共handler、worker装配                                  | 所有后台启动成功或配置已验证                                  |
| 创建/触发→claim→start→终态 | 旧精读主干加HTTP身份/finalize/回执具体段                                              | 全链exactly-once、所有提交后副作用必达                        |
| chat                       | 每次授权、原子整turn、submission receipt、supplement重排、取消入口和deferred恢复      | daemon物理停止已经确认、所有provider可steer                   |
| autopilot                  | acting human、admission、调度occurrence去重、run/task结算、webhook恢复入口            | 人工验收通过、所有额度/签名SQL已审                            |
| squad/runtime              | 管理与调用区别、role证明、交接限额、deferred revision、共享撤销事务                   | 管理员可任意调用、严格并发handoff配额                         |
| 索引/状态/实时             | cursor分页、410、触发器/retention、guest marker、项目touch、status Resolver、出口受众 | 跨HTTP快照一致、撤权立即清尽全部客户端缓存、资源scope已经启用 |
| plugin                     | 安装scope与资源权分层、net外呼边界、内存事件/回调生命周期                             | 事件无损、跨实例callback透明、示例存储提供CAS                 |

### 待读与下次入口（本批到此停止）

1. 审核闭环：handler/issue_workflow.go、issue_workflow_entry.go、PR/check/reviewer相关handler及查询；squad评价落库后段。要核review head变化、人工交接/拒绝与重跑，而非再读整份task.go。
2. Durable wakeup/child barrier：service/issue_wakeup*.go、chat_wakeup*.go、scheduler/jobs_child_done.go及原SQL；当前只确认装配与主任务恢复相连，尚未逐一验证条件、去重和事件丢失补偿。
3. 自动化末端：webhook_delivery_worker.go 196以后、autopilot_webhook.go ingress、service/autopilot_quota.go与原查询、autopilot_failure_monitor.go；检查signature/lease terminal/计费预留/自动暂停的竞态。仅测试名称不作结论。
4. 本地索引余边：guest角色变更全部caller、project权限更新/新增事务段、status目录变化对索引的影响、普通SearchIssues/SearchProjects排序；561以外迁移仅索引。
5. 实时底层：realtime/hub、membership、redis/sharded stream relay/retention，daemonws；验证跨pod失效、慢消费者、guest成员剥离和重连，不把目前出口策略当relay保证。
6. 插件安装/升级/卸载与storage/schedule、publicapi资源loader，connectedapps/OAuth、各channel engine实现；当前只闭合关键授权/外呼/分发边。平台插件example由主线程负责，本代理不读。
7. 其余87家族中的索引文件：按§11候选入口按需分配，特别是迁移执行器、localenv/workspace路径隔离、非DSH/Claude/Codex provider能力、云/Qoder执行、安全helper；不在此批继续扩读。

### 交给AgentTerm实现决策的约束事实

主线程负责最终差距映射，本分册只交实现约束：区分accepted/queued/claimed/started/provider done/任务终态/业务审核；把身份、originator、runtime owner和资源可见权分别建模；用具体claim/receipt/revision隔离重放；保存断线恢复锚点、物理清理确认和提交后失败补偿；索引以权限变化可重建；callback与事件队列的丢失/跨实例限制必须在产品方案里明确处理。源码机制不自动构成AgentTerm现有实现结论，本批不修改产品。

主线程本轮通报（未在本lane读源、无ACK）：desktop updater上层忽略prepare timeout并catch后继续安装；schedule-pulse example为last_delivery读改写、无CAS。整合时保留AgentTerm自身fail-closed清理要求，不把下层PID等待或示例重复检测提升为全链保证。这与本侧scheduler失lease不取消handler、plugin内存队列会drop的源码事实共同说明：各层保证必须分别验明。

### 产物自检与冻结

build_handoff.py仅校验本lane证据与指定文档：HEAD/4680跟踪集合、实际看过行号及原始SHA、连续记录ID、无pending、已记录源码无diff；产出family-index与evidence-index及coarse-self-check.json。读取原始字节核hash不增加正文阅读分级。文档UTF-8无替代字符，文档正文与家族索引已回读，证据表由已验证记录生成；最终文档/SHA、证据SHA和冻结状态见[delivery-status.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-backend/delivery-status.json)。

未验：测试执行、业务行为、真实运行配置、真实ACL/数据、部署、迁移效果、所有未读行段。没有开启浏览器、访问凭据、发消息、删除、提交或派生agent。主账本、audit/reference、其它lane及旧冻结文档保持不写；新全文ACK为0。由主线程统一整合，本代理到此交接。
