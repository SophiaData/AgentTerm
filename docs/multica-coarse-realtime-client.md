# Multica 前端实时与保存后缓存一致性：G04

已收束，交接冻结。源码固定 `35b54a3742bb51bdf5ffa688655367ec98044862`，根目录 `C:/Users/Administrator/.multica/server`。本批12个关键源文件、23条正文记录，以入口/主要状态/API/错误恢复闭合为标准；未逐行显示的辅助细节不自动成为研究阻塞。只做静态粗读，未运行产品、测试、浏览器或业务，未读取真实配置凭据。证据仅写 `backups/multica-source-read-20261201/realtime-client-*`，全文ACK新增0。未读AgentTerm源码，不伪造本批目标代码映射。

**研究出口：本批G04前端主链参考足以进入对应实现。** 可据此确定连接状态、重连刷新、实体与辅助revision、服务查询投影、本地搜索副本及降级合同。剩余代码细节随实际工作包核对，不作为继续无界补读的理由。这不是整个R0完成声明，不表示服务端权限/数据事务或产品验收已通过。

## 已见主链

| 链路      | 实际调用与状态                                                                                            | 可复用设计与边界                                                                                                                      |
| --------- | --------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| WS连接    | WSProvider → WSClient，按用户/workspace slug切换；connecting/connected/reconnecting，未需要连接为offline  | 认证确认才connected；重连1秒指数退避、±20%抖动、上限30秒，重连通知上层；本层没有事件持久水位                                          |
| 页面恢复  | WSClient.onReconnect → useRealtimeSync → invalidateWorkspaceScopedQueries                                 | 当前空间各业务前缀及无wsId的timeline/chat/task等分别失效；新WS实例也触发，首实例跳过；失效不是所有数据已重取完成                      |
| Issue实体 | issue:updated → onIssueUpdated → applyIssueChange                                                         | 每个投影按revision接受更新；确定的已载行就地patch，未知成员/窗口顺序/计数依服务重取；广播blocked_by不直接当本读者可见关系             |
| 属性保存  | 前批mutation成功 → onIssuePropertiesChanged，与WS属性事件共用入口                                         | 辅助事件记录单独revision，不能抬高完整Issue版本；patch已载投影后标落后owner stale，并刷新属性筛选/排序/表格/子项等                    |
| Query默认 | createQueryClient：staleTime Infinity、gc10分钟、query retry1、mutation retry false                       | 需要显式领域失效；table错误等待手工重试，children每次挂载刷新；不能声称所有HTTP响应具备全局revision拦截                               |
| 搜索索引  | WSProvider → useLocalSearchIndexSync → LocalSearchIndexClient；SearchIndexHost → WorkspaceIndex → tab API | manifest建立起点，snapshot分页完成后changes追赶；410重建、403/404停本地、网络退避。worker装配细节未读，host/sync合同与实际API委托已见 |

证据R001–R023；每条实际行段/SHA/层级在独立evidence。首轮符号索引输出截断未计正文，R007/R008交界重复1行单列，不增加覆盖。旧[mutation补充](multica-coarse-mutations-supplement.md)保持冻结；本篇接续其中属性更新器/全局query缺口，未重写旧结论。

## 1. 连接与断线恢复：状态明确，补数据由领域负责

`core/realtime/provider.tsx:74–171`（R001）从auth user和当前workspace slug/id取得连接身份。user、slug不足或guest不建WS；token模式缺token也不建。cookie模式依宿主会话，token模式每次重连读取当前值，代码变量不是本轮读取真实凭据。effect清理时disconnect旧实例，新实例进入React state，保证事件订阅随着实例重绑；identity按platform/version/os原值依赖，避免只因对象新建重连。

guest分支每30秒及window focus失效active queries，没有伪装成实时socket。WSContext提供subscribe、onReconnect、status；没有client的`offline`表示不需要连接，不等于“服务器健康”。协作文档的`/collab` URL派生是独立能力，不表示普通WS具备CRDT协议。

`core/api/ws-client.ts`（R002/R003）连接URL附workspace slug与client identity；token只在打开后的auth首帧发送，收到auth_ack才认已认证；cookie模式在onopen进入认证完成。正文只校验JSON可解析且type为string；坏帧丢弃，事件payload的领域校验在消费者，不能写成完整schema校验。

close触发1秒起指数退避，±20% jitter，实际delay上限30秒，无固定次数上限；error等待close。认证成功重置重试计数；曾连接过或首次连接失败后恢复都会触发onReconnect。主动disconnect取消计时器、关socket、清handler与status订阅，不继续重连。send仅OPEN时发送，无持久发件箱、离线队列或消息ACK。源码注释“页面尚无断线显示”不是本批UI现状证明，本批只确认有状态接口。

`use-realtime-sync.ts:2225–2257`（R011）重连调用`invalidateWorkspaceScopedQueries`；新WSClient实例替换也调用，初始非null实例跳过。具体清单（R012/R013/R023）包括当前workspace的issues、agents、members、squads、skills、projects、runtimes、autopilots、工作快照、chat、labels、properties、status/workflow/view目录与偏好、docs，以及跨workspace收件箱摘要/邀请、没有wsId的timeline/subscribers/usage/attachments/tasks/chat消息与草稿恢复/wakeups、workspace列表。

这是一条**HTTP权威重取**恢复链，不是按WS事件游标补播。inactive查询只标stale待挂载；各invalidate大多未await汇总。不能把`connected`/重连回调结束当作“所有数据同步完成”。Inbox调用其专用刷新入口以避开首次在途读，内部复用既有inbox分册；本批不扩读。

## 2. 事件路由、保存回执与同一缓存规则

`useRealtimeSync`由WSProvider单处调用。specific事件走精确handler，通用onAny按prefix分派并100ms防抖，避免同事件重复全量刷新。task流式message不进通用refresh，daemon heartbeat也被排除；这是降低请求量的设计，不能把未订阅事件自动当已有数据。开发工具的replay只重放本sync自己的cache handlers，特意不碰其它可能发服务写请求的订阅；它不承担生产断线补播。

真实链有：

- `issue:updated` → `onIssueUpdated(qc,wsId,issue,服务变更flags)` → `applyIssueChange` → per-cache patch/stale keys → 派生查询失效。
- `issue_properties:changed` → `onIssuePropertiesChanged`，与前批 `useSetIssueProperty/useUnsetIssueProperty` 的HTTP成功回执同入口；property定义变更另刷新目录与table。
- `issue_view:*` → 保存视图目录失效；`issue_view_preference:*`只刷新当前没有同key mutation的偏好文档，在途写由settled恢复，避免旧读盖乐观值。
- workspace/project变更刷新对应目录、workflow usage、table与project scoped saved view目录。成员删除自己的事件进入workspace-loss流程，非单纯toast。

flags优先于从乐观cache做diff，避免“本地已经改成新值，比较后误以为没变”。老服务缺flags才使用现有副本推断。ws-updaters忽略广播中的`blocked_by`，因为它属于写者权限投影；关系变化走本读者的权威查询。这是可复用的“事件给出变更信号、按读者重取可见数据”边界，而非服务端权限已被本轮审验。

## 3. revision与多投影：完整快照、辅助水位不能混用

`issues/ws-updaters.ts:37–119、240–370`（R004/R005）把辅助水位保存在`WeakMap<QueryClient, Map<ws:issue:projection, revision>>`，区分labels/metadata/properties/reactions/generic。辅助事件只证明owner已有新版本，不含完整title等字段，因此**不直接提高缓存Issue.revision**。它patch能确定的字段，再把低于辅助revision的已载owner投影标stale。

完整snapshot到来后，已覆盖的辅助水位清除；仍落后于某辅助事件，则恢复其stale标记，避免setQueryData把未完成恢复的inactive query误置fresh。已有versioned副本时收到无revision事件，本层放弃覆盖并失效issues前缀，兼容混合版本部署。

完整issue更新先拒比选中cached副本更旧的revision，再交coordinator的`acceptCurrent`对**每个缓存**判新版本，防较新列表被旧回执覆盖，同时允许较旧投影补齐。辅助patch会拒低于已记录同projection水位或低于实体revision的值；相等revision分支的具体规则由各入口决定，不简化成全域统一“<=全部丢弃”。

`issues/cache-coordinator.ts`（R007/R008/R022）集中处理bucket/flat/table/sidebar/detail/inbox等投影。先按data形状筛选同prefix查询，避免把facets/group/export当row数据。确定已载行就地更新；移出filter移除；成员关系未知、未载行的服务排序位置、分页窗口、group计数不猜，返回staleKeys。乐观mutation在settled才刷新这些key，已提交WS立即刷新。确定的bucket计数可以移动，但目标窗口仍需重取；最后失效按hash去重，inbox先取消旧读。

一般rollback恢复记录的旧快照，并不天然保留期间其它写入；前批properties单键rollback是另一实现。AgentTerm可复用协调器职责，但具体失败恢复仍须结合对象身份/expected revision及最终读回，而不能照搬“恢复快照即一致”。

## 4. 本批关闭前轮属性cache主链疑问

前轮mutation分册指出：属性写scope是整个workspace，最后settled只点名最后一条issue detail。当前看到`ws-updaters.ts:702–782`（R006）补齐了另一条恢复路径：**每次成功**调用`onIssuePropertiesChanged`，先patch属性bag并记辅助水位，再针对所有落后的已载owner投影发起权威重取，同时失效children/my/assignee groups/table、property-filter/property-sort以及updated_at/last_activity排序查询。

所以“较早Issue一定不会刷新”的推断不成立；保存成功与最终settled是两条互补路径。乐观腿只`patchIssueProperties`，不提前启动属性筛选重取；成功腿才按服务端变化恢复窗口。属性窗口predicate查query key里的`properties`和`sort_by=property:*`；table另有整体失效，不能只看predicate孤立判断。

仍须在实现时验：两Issue排队、早笔失败、同键WS与HTTP交错、回执无revision/坏schema、正在取第一页时断线。这里已具备架构参考，不再把每种竞态都设为R0继续读helper的理由；本轮没有执行这些场景，也没有据静态片段宣布漏洞。

## 5. Query策略决定哪些错误能自动恢复

`core/query-client.ts`（R009）默认staleTime=Infinity、gcTime=10分钟、focus不自动refetch、网络reconnect可refetch、query retry=1、mutation retry=false；inbox另设策略，内部未重读。领域WS回调是长期缓存的新鲜度来源，普通mutation不会因全局默认自动重放副作用。

`issues/queries.ts`（R010）把workspace/scope/filter/sort/page cursor写入key。Table每个branch页独立key，retry=false、retryOnMount=false；错误页等待用户Retry，成功但被失效的页重新挂载允许refetch，防滚动挂载循环重试。列表保留旧占位数据不等于新filter已确认；UI显示/不可点规则复用既有页面分册。children每次挂载always刷新，补离开workspace期间没有收到的子任务事件。

issueDetailOptions只是`api.getIssue(id)`。本批所见没有全局structuralSharing/revision合并器；不能由WS的版本规则推断所有HTTP旧响应都有同一拦截。**实现时**需要为AgentTerm正在编辑/切对象/旧请求迟到制定统一规则，与既有generation/expectedRevision结合；无需为了参考收束继续展开每个HTTP helper。

## 6. 搜索副本有独立水位，WS只负责提醒追赶

`search-index/hooks.ts`（R014）按userId/workspaceId/slug attach，卸载detach。issue/comment/project事件、WS reconnect和document重新可见都只poke；worker还自行轮询。workspace查询结果触发prune，用可访问workspace列表清理旧副本。`instance.ts`（R015）是tab单例：issues/projects本地结果为null时调用`api.searchIssues/searchProjects`，docs目前总走`api.searchDocs`。

`client.ts`（R016/R021）优先SharedWorker，同步创建失败回dedicated Worker，再失败则不可用。收到hello且serving且未failed才允许本地搜索；搜索1.5秒超时返回null，worker错误使未完成搜索回null。异步worker错误后该client置failed，未见自动重建worker。每20秒ping、pagehide close、BFcache pageshow重新attach。查询超时和本地不可用最终由服务端搜索承担，不把未ready结果伪装空集合。

`SearchIndexHost`（R019/R020）按目标key维护WorkspaceIndex、注入IndexStore与options；同源SharedWorker多个tab共享，最后一个tab离开60秒后释放内存。tab10分钟静默视为离开，恢复消息可重新attach。网络请求选择最近活跃、仍绑定目标的tab；请求60秒无答或port关闭才换tab，HTTP错误保持原status交同步器，不绕到其它tab试权限。

真实API委托在client.runFetch：`getSearchIndexManifest({workspaceSlug})`、`getSearchIndexSnapshot({workspaceSlug,afterNumber,limit})`、`getSearchIndexChanges({workspaceSlug,cursor,limit})`。本批没新增`api/client.ts`读取，故不猜HTTP URL；调用名、参数和错误status传递已由函数正文证明。worker无需持有凭据，仍由tab现有API客户端负责会话。`worker.ts`的host/store/lock装配未读，不能用host合同冒称装配全验。

`WorkspaceIndex`（R017/R018）的生命周期：

1. start进入loading，5分钟poll；requestSync合并2秒内突发，运行中请求只设置rerun。withLock按index key串行，默认实现只是直接调用；真正跨tab锁由worker注入，实施时核。
2. 读meta，schema版本不符reset；无完整cursor则bootstrap。manifest提供起始cursor和text_bytes；snapshot每页200，保存实体与`bootstrap{cursor,afterNumber}`，中断后可以续页。只有done才把起点cursor作为完整副本cursor。
3. 紧接changes追赶，每页500，接收upserts和删除ID；一次store.write同时传数据与新cursor，然后更新engine。has_more结束后才记lastSyncOkAt。另一个context推进store cursor时，本engine先loadAll重建再追赶。
4. ready且至少一次成功同步才本地serving；后续暂时错误时，成功时间未超过10分钟仍可能服务旧副本。无后续错误时不会仅因时间过去自动停用。这是有边界的最终一致，不是每次搜索都与服务即时一致。

存储write/reset/loadAll是实际调用合同，**未读store内部事务**，不能称已证明断电原子性。也未证明snapshot/changes服务端的权限过滤、游标保留与提交顺序；与服务端分册在实施时对接即可，不在本线程重复审服务。

## 7. 索引失败、重建与访问变化

| 事件/失败                | 已见前端动作                                                               | 实现要求/限制                                                                             |
| ------------------------ | -------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| changes 410              | reset meta、清engine/loadedCursor、loading、立即计划重建                   | 保留明确恢复状态；不把旧cursor继续当有效水位                                              |
| 403/404                  | reset副本、清内存、unavailable；1小时内不重试同步                          | 可表示失权/删除/服务停用，不能只写“网络离线”；删除异常被catch，不能据分支断言物理副本已删 |
| 网络/503/无可用tab       | 5秒指数退避至5分钟的基值，再乘0.5–1.5 jitter                               | 实际最大随机delay可到7.5分钟；不同于WS重连的硬上限30秒                                    |
| 超500MiB文本预算         | reset并记tooLargeAt，清engine、too_large，24小时后可重新量                 | 数字是源码常量，不是本机实测或容量事实；超限回服务搜索                                    |
| worker不可用/搜索超时    | client返回null →服务搜索                                                   | 不把超时当真实无结果；服务搜索失败仍需页面可见                                            |
| workspace删除/自己被移除 | realtime调用forget index、清工作区storage，重新查询workspace列表并整页导航 | 自发删除由mutation处理，避免两路导航竞争。重定位失败回执/旧workspace事件时序实施时验      |
| workspace列表prune       | 清列表外副本，但host保留仍有活跃port的key                                  | 不能把“列表已移除”当实时销毁当前副本的唯一证明；还依赖明确失权事件或403/404               |

hooks注释“membership是唯一访问边界”不能当作所有项目私有权限的事实。项目成员范围变化、撤权离线期间、已载搜索结果继续显示多久，需要和服务端权限合同一起核；这是真实尚未完成的**端到端保证**，不是未读完前端所有文件，也不阻塞先实现带身份隔离/服务降级的框架。

## 8. 可直接用于AgentTerm的设计与实施时验收

| 设计责任              | 可复用规则                                                       | 实现时最小验收（本轮均未执行）                                                       |
| --------------------- | ---------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| 连接与数据状态        | 分开连接恢复和数据恢复，按workspace重绑                          | 首次失败恢复、切空间、退出重登；connected期间查询失败仍能显示过期/错误               |
| 写回与事件共用路径    | 保存回执和WS进入同一个实体/投影协调入口                          | 本地保存后自事件重复、远端更新、旧revision迟到，不重复计数或覆盖新对象               |
| 完整/辅助revision     | 辅助变更不冒充完整snapshot，完整回读追平才清水位                 | 属性rev12后完整rev11再rev12，标题与属性都能收敛；无revision旧端事件改走重取          |
| 筛选与分页            | 只patch确定已载实体，未知成员/顺序重新查                         | 跨分组/视图/项目移动，目标页未加载、table尾cursor失效、错误页显式Retry               |
| 失败后恢复            | cache回滚、草稿保留、服务调和是不同责任                          | 网络丢回执不重复写；多Issue失败/WS交错后所有投影回读；保留用户输入                   |
| 本地搜索              | 完整快照+changes cursor，未ready/太旧/故障回服务端               | bootstrap中断续传、410重建、403/404停本地、worker失败、超预算、服务也离线            |
| 身份与访问            | user/workspace命名空间、显式forget、权限变化重查                 | 当前/非当前workspace撤权、活跃tab保留例外、同用户多窗/换用户，旧查询不能可点越权对象 |
| AgentTerm现有执行约束 | UI缓存只呈现，审批/单占用/三轮/08–23/旧TaskRef权威仍在可信执行层 | 重连/重放/页面恢复不重复领单，不据WS事件释放占用或生成批准                           |

## 9. 真正未闭合主链与实现时核项分开

**当前有限范围没有需要继续加源文件才能指导实现的前端主链空白。** 连接→领域事件→实体/辅助revision→投影失效、重连→权威查询、本地索引→bootstrap/changes/降级都已有正文依据。保存视图definition/name/visibility属本轮“必要时”项；前两份前端/mutation补充已有保存动作、expected_revision/null/409、缓存与权限镜像，本批补view事件及重连失效即可，未再选文件，不把这些控件细节记成没有参考。

真正尚未证明的端到端保证：服务端搜索权限变化如何反映在changes/tombstone、存储与cursor实际事务原子性、runtime worker装配中的跨context锁，以及AgentTerm最终页面/可信层在真实网络与重启下是否实现同样恢复。这些应分别纳入搜索/存储/平台与页面工作包验收，不在R0无限追依赖。

按实现工作包再看以下直接依赖，均仅定位/未在本批新增正文：

- `search-index/worker.ts`：启动、store/host/withLock注入；`store.ts`：schema、事务与删除确认；`protocol.ts`：target key完整编码；`engine.ts`：排序/词匹配与资源预算。已有搜索分册可复用，不重做全家族阅读。
- `issues/cache-helpers.ts`、`surface/membership.ts`、`status-category.ts`、`delete-cache.ts`：计数、成员判断、自定义状态与删除清理的边界；本篇已说明caller怎样在unknown时重取。
- `api/client.ts`搜索端点/解析与服务端游标合同：本批只核tab的方法/参数，精确HTTP和schema复用旧资料或落该接口时核。
- `issues`其它auxiliary updater与巨型realtime handler未选段：评论/reaction/chat等复用各模块分册；这里只是本批未展开，不降级为“全模块无参考”。
- issue-view definition/name/visibility交互余边、具体连接状态UI、table显式Retry按钮：落相应组件时核；页面焦点/草稿/原生重启必须实际验收。

不把这些项称漏洞，不宣称它们已经解决。R0全局出口由主线程合并其它支路决定，本批仅建议允许进入所对应的实现工作包。

## 10. 证据与冻结

`realtime-client-evidence.json`记录每条显示正文的真实范围、SHA256、固定Git blob、层级和机制note；`realtime-client-files.tsv`/`realtime-client-ranges.tsv`汇总，`realtime-client-status.json`保存冻结摘要与静态检查结果。源工作树字节按CRLF规范化后与固定HEAD核对；没有将索引/摘要/hash当正文。

23条正文无截断待确认；初始rg符号清单截断只作为发现记录，未计正文，R007/R008的405行重复单列。短文件即使完整显示仍按关键链粗读记录。自检只核资料，不运行仓库测试，不声称cc门禁或产品通过。旧冻结分册和主账本未写入，不提交git；本篇到此停止扩读。

## 附录：本批实际查看文件

| 源码相对路径                                  | 显示行段                                                                                        | SHA256                                                             | 证据/层级                       |
| --------------------------------------------- | ----------------------------------------------------------------------------------------------- | ------------------------------------------------------------------ | ------------------------------- |
| `packages/core/realtime/provider.tsx`         | 1-217                                                                                           | `95bfc19989380f12e21349495794285753c5440d921f0c36c55e335b57e88f74` | R001；关键链粗读                |
| `packages/core/api/ws-client.ts`              | 1-170,171-303                                                                                   | `279bb0f83c54c77425f9b04ab3d7ad2b2abca4b7f7c8e12db8a812bbbfd1f9db` | R002,R003；关键链粗读           |
| `packages/core/issues/ws-updaters.ts`         | 1-220,221-386,387-424,425-462,463-489,490-550,702-786,880-904                                   | `3c702b3990cc4db3088dff336659c9374827cabf5a728ac8c9382583f21c30fa` | R004,R005,R006；关键链粗读      |
| `packages/core/issues/cache-coordinator.ts`   | 1-110,111-184,241-405,405-581,582-625,626-677,678-746                                           | `52b93c4979145cc98f0c40623b37e2ba61a2859541f9d08c5ac41ec11cc9de65` | R007,R008,R022；关键链粗读      |
| `packages/core/query-client.ts`               | 1-46                                                                                            | `90424961580d623f5b830dfe5b594888582d86446fd5568a765a28d3851da6c8` | R009；关键链粗读                |
| `packages/core/issues/queries.ts`             | 51-95,305-367,387-404,504-530,579-596                                                           | `1fd0c8d3d652e8d41e07ff8af10e5d17cb93f434ea1c23637cc0f8ef468f0d5a` | R010；关键链粗读                |
| `packages/core/realtime/use-realtime-sync.ts` | 39-70,698-742,743-759,760-768,780-910,932-989,1029-1054,1200-1248,1280-1418,1596-1679,2205-2258 | `066ee28d63b45baf9d128b8fb090b9b8889c80293afe22eb95c1233da2bd8c9c` | R011,R012,R013,R023；关键链粗读 |
| `packages/core/search-index/hooks.ts`         | 1-70                                                                                            | `2d86405b1bcd557b3ad3630edbd5c6101e9cfedef31d0100cccf8cf9b6a5a949` | R014；关键链粗读                |
| `packages/core/search-index/instance.ts`      | 1-52                                                                                            | `6f258326a6ca20a17c7e9acca84cf9d9edb0c5724e4189d2d937128ffb0bd953` | R015；关键链粗读                |
| `packages/core/search-index/client.ts`        | 1-260,261-317                                                                                   | `526af41304415853cbbde0675444ffadbe190afa4bc64cd68b6acc10171e31c3` | R016,R021；关键链粗读           |
| `packages/core/search-index/sync.ts`          | 1-224,225-385                                                                                   | `4f382b5ed1e3028b7153f16a3b520ed1abd237c2b8cf317f3ced982bf788ec8e` | R017,R018；关键链粗读           |
| `packages/core/search-index/host.ts`          | 1-184,185-329                                                                                   | `91d1d9bb453999a8690b4a444ab3a6a12e1bdb2adc799f4140207cd1fab76698` | R019,R020；关键链粗读           |
