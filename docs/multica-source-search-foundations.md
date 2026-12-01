# Multica Search Foundations：本地索引、缓存和上下文实现参考

## 阅读结论与证据

- 源根：C:/Users/Administrator/.multica/server
- 固定 HEAD：35b54a3742bb51bdf5ffa688655367ec98044862
- 本轮范围：packages/core/search-index/ 的 15 文件，packages/core/command-bar/ 的 5 文件。
- 全文阅读：20/20 文件，141731/141731 字符；7 个 emit 批次，预算均为 24000 字符；每批完整看见 END BATCH 后单独记录机制 note 并 ack，pending 为 null。
- 新个人账本：[manifest.json](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/lane-search-foundations/manifest.json)。源文件范围、哈希和批次见文末。
- 前置研究：[Multica Search 源码实现参考](E:/AgentTerm/delivery-work/docs/multica-source-search.md)。不修改该文档和旧 lane 账本；补充、纠正集中在本篇。
- 所有产品代码只读。测试全文阅读但未运行；未调用任何索引函数、数据库清理函数、业务 CLI、浏览器、部署或消息工具。未启动子代理，未提交 Git。
- 本轮没有新的可视 UI 组件或 CSS；可见布局仍由前篇的 SearchCommand/RootView/rows 提供。这里补充影响加载、可用性、排序、上下文和恢复的实现机制。

本地检索并不是 React Query 的查询结果缓存，也不是倒排索引。它是 worker 内的一个工作空间文本副本：小写文本放入 Map，原始完整记录放 IndexedDB，查询扫描评论和 issue，再只回读命中页的完整对象。tab 使用 API client 为 worker 代理同步请求。CommandBar 则是单独的 Zustand 上下文、开关与访问历史 store。

## 入口与真实调用链

### 搜索请求

前篇 useServerSearch → search-index/index.ts 导出 → instance.ts searchIssues/searchProjects → tab 单例 LocalSearchIndexClient → search RPC → worker.ts → SearchIndexHost → WorkspaceIndex → SearchIndexEngine → IndexStore 回读完整记录/摘要 → search-result → tab caller。

instance.ts 对结果做 local ?? api.searchIssues/api.searchProjects。null 表示本地不可用；空数组的有效结果不触发 server 回退。searchDocs 始终直接调用 api.searchDocs，本地没有 doc 表、doc engine 或 doc 同步。

LocalSearchIndexClient 发往 worker 的 params 只有 q、limit、offset、include_closed、include_archived。请求本身没有 workspace key，host 根据发送 port 当前 attach 的目标路由；响应只有 request id 和 result。索引同步 RPC 则显式包含 workspaceSlug。

### 同步请求

useLocalSearchIndexSync → client.attach({ userId, workspaceId, workspaceSlug }) → host 按 userId:workspaceId 查找/创建 WorkspaceIndex → store.load/read → manifest → snapshot(afterNumber, 200) → changes(cursor, 500)。

网络反向链是 WorkspaceIndex.fetcher → host 向一个 tab 发送 fetch → client.runFetch → tab 现有 api.getSearchIndexManifest/Snapshot/Changes → fetch-result → host pending promise → WorkspaceIndex 原子持久化及 engine 更新。

worker 中无 Cookie、Token 或登录态参数；实际认证、续期、服务端权限由范围外 API client 和服务端执行，本轮没有读取它们的实现。

### 上下文

前篇 useRegisterCommandBarContext(useId token, context) → command-bar/context-store.register → entries → selectCommandBarContexts → 前篇 useRootModel 按 kind 找第一项 → 上下文命令组。原页面特有的副作用通过 context 中的回调传入，不由 URL 逆向猜测。

## tab client、worker 协议与恢复

证据：search-index/client.ts、client.test.ts、protocol.ts、instance.ts、index.ts。

### 生命周期与身份

- 每个 tab 的 instance.ts 懒建一个 client。attach 对比 user/workspace key 和 slug：两者都没变直接返回；key 改变立即清 serving；同 key 改 slug 重发 attach，保留 serving。
- client.isServing() 要同时满足 serving、helloReceived、未 failed。
- 未启动 worker、尚未 hello/serving、没有 target、worker 失败时 search 返回 null。
- 启动顺序是 SharedWorker → 构造异常时尝试 dedicated Worker → 都不可用返回 null。两者均为 module worker，名字 multica-search-index，worker URL 为字面 new URL 便于打包器识别。
- SharedWorker 成功构造但随后触发 onerror 时，当前 client 标记 failed，不会再自动换 dedicated worker。failed 是该单例的持久状态，文件内没有 reset/retry-start 入口。
- detach 清 target/serving 并通知 host；它不清空待决 search map。跨 target 的 pending request 在此层没有 generation 校验。

### 请求结算

- 搜索 request id 单调递增；searches Map 保存 resolver。
- 搜索超时 1500ms 时移除该 resolver，返回 null，迟到响应忽略。
- **超时本身不把 serving 设为 false**；明确收到 search-result:null 才在 resolver 中降低 serving。因此慢 worker 可在下一次查询继续先等待 1500ms，不能把“timeout 回退”写成“永久切回 server debounce”。
- onerror 会把所有 pending search 结算 null、清 map，并标 failed/serving=false。
- serving 消息只有 key 与当前 target 匹配才接收。search-result 只按 id 结算，没有 key 校验。
- WorkerChannel.post 抛错在 search 的 Promise executor 内会 reject；instance 的 local ?? server 没有 try/catch 该 reject。常规失败设计为 null，但不能断言每一种异常均无条件回退。

### 活跃检测与持久化请求

- client 每 20 秒 ping；pagehide 发 close；pageshow 且 event.persisted 时重新 attach，恢复 BFCache 页面。
- requestPersistentStorage 仅每个 tab 模块尝试一次 navigator.storage.persist，属于 best effort；未使用返回布尔值决定索引是否启用。
- 挂起 tab 能否继续收到心跳由浏览器决定，host 的 suspended 恢复机制见下一节。

### 协议的边界

- TabMessage：attach/detach/close/poke/ping/search/fetch-result/wipe/forget/prune。
- WorkerMessage：hello/serving/fetch/search-result/wiped。
- type 声明约束编译时形状；host.handle 未做运行时结构校验，也未将 fetch-result 的发送 port 与 pending.entry 再比对。不能把同 origin 内部消息通道当作跨不可信端点的安全协议。
- AbortSignal 不在 IssueSearchParams，也不进入 worker RPC。前篇 hook 可以阻止已 abort 请求更新 UI，但不会取消 worker 已接收的计算；同步 API 请求也没有由此传入的 abort。

### 权限与性能

client 不按 guest/role/项目权限过滤记录；它依赖服务器允许同步的内容。网络与认证调用入口留在 tab 的 API client，其限流实现本轮未读。1500ms 是本地尝试等待上限，不包括之后 HTTP 回退时长；20 秒 ping、事件驱动同步、worker 共享共同降低重复工作。

### 已读测试断言

client.test.ts 断言：无 worker 返回 null；hello+正确 key serving 后才发搜索；慢查询返回 null；错误 workspace serving 被忽略；retarget 清 serving；fetch 代理带 slug 且保留 API 404 status；worker 失败退出本地服务；明确 null response 降 serving；forget 同 workspace 所有用户副本；prune 在 worker hello 前由 tab 执行、hello 后交 worker。

测试使用 fakeChannel 和 mocked deleteSearchIndexDatabases，只验证消息/谓词，不验证真实 Worker、IndexedDB 删除、权限或网络。未执行测试。

## Host：多 tab 共享与故障转移

证据：search-index/host.ts、host.test.ts、worker.ts、protocol.ts。

### 结构

- ports Map：port、target、lastSeen、suspended。
- indexes Map：userId:workspaceId → WorkspaceIndex、target、当前 slug、ports 集合、releaseTimer。
- pending Map：fetch id → 被询问 tab、resolver/rejecter、timer。
- connect 立即发 hello 并启动 sweep。
- 同 user/workspace 的多个 tab 共享一份 WorkspaceIndex；不同 user/workspace key 分离。workspace rename 更新 slug，后续 fetch 使用新 slug。
- 新 index 启动并 requestSync；attach 立即报告当时 serving。每次 WorkspaceIndex onChange 再 broadcast 给所有仍 attach 的 ports。

### 释放与恢复

| 时钟                   |                  默认值 | 行为                                           |
| ---------------------- | ----------------------: | ---------------------------------------------- |
| 最后 tab detach 后释放 |                   60 秒 | dispose engine 与定时器，保留磁盘副本          |
| 代理 fetch 等待        |          60 秒/候选 tab | 超时作为 PortGoneError，换下一个 tab           |
| port 静默阈值          |                 10 分钟 | sweep 认为关闭，detach 并保存 suspended target |
| sweep 周期             | min(portTimeout, 60 秒) | 默认每分钟                                     |

- sweep 丢弃的 port 后续发 ping/poke/search 等普通消息，可恢复 suspended target；重新 attach/detach 时由当前消息决定。
- 主动 close 不保存 suspended；之后 ping 仅恢复 port 注册，不恢复 target，必须再 attach。
- disconnect 会取消该 tab 的 pending fetch 并拒绝为 PortGoneError，允许转向其它 tab。
- host 只有一个 tab 时仍可用同样协议；dedicated worker 并不会共享同一内存 engine，但磁盘和锁可共享。

### fetch 选择与失败

按 lastSeen 从新到旧枚举 attach 同 key 的 tab。lastSeen 是最近消息时间，包含 heartbeat，并不是浏览器焦点或真实交互时间。只在 PortGoneError（超时/离开）时重试下一 tab；IndexFetchError，包括 403/404/503，直接交给 sync 层处理，避免用另一 tab 绕过服务端拒绝。

host.search 在 WorkspaceIndex 异常时返回 null；无当前 index 也返回 null。结果发送前没有再次验证 port 是否 retarget，因此跨上下文 pending 仍需上层忽略旧消费；前篇 palette 通过卸载/AbortSignal 防 UI 写回，不能由此推断其它消费者也安全。

### 本地副本清理（只读代码）

- wipe：销毁所有 in-memory indexes 和该 origin 的 search-index 数据库，再发 wiped。
- forget(workspaceId)：销毁该 workspace 的所有 user 副本，即使有活跃 tab，也把对应 port.target 清空并广播 serving=false。
- prune(userId, workspaceIds)：保留此用户列表内 key，同时保留当前任何活跃 port 的 index key；后者甚至不限传入 userId，这是避免旧 workspace list 把正在显示的新成员空间清掉的保守策略。
- 因此 prune 不能等价于立即撤权；活跃空间的撤权依赖 explicit forget 或同步 API 的 403/404。清理入口的实际外部调用点本轮未读。
- 客户端 wipe 最长等 worker ack 5 秒，然后仍从 tab 枚举数据库删除；forget 则 worker 内存清理与 tab 磁盘清理双路触发，以应对页面导航提前结束 worker。

### AgentTerm 对齐要求

多 tab 共享需要明确按稳定 user/workspace ID 隔离、slug 只供路由；不能仅以 workspace slug 缓存。要区分主动离开与浏览器冻结；API 拒绝不可跨 tab 重试。文档中应把 prune 的“活跃副本例外”与强制 revoke/forget 明确分开。

### 已读测试断言

host.test.ts 断言：附着 tab 代理同步并本地搜索；静默 tab 超时后另一 tab 接管；404 不换 tab；最后 tab 离开后释放并从 store 重建；wipe 后 search 为 null；sweep 后 ping 可恢复；主动 close 后 ping 不恢复，attach 才恢复；forget 活跃副本也清；prune 保留活跃新 workspace 并删除未加入/其它用户的非活跃副本。

测试采用 FakeTab、FakeServer、MemoryIndexStore、短 timer。没有真实多窗口 SharedWorker、浏览器冻结或 IndexedDB 实测。

## WorkspaceIndex：同步状态机、新鲜度、预算

证据：search-index/sync.ts、sync.test.ts、testing.ts、worker.ts。

### 配置

| 参数                     |            默认值 | 说明                                                         |
| ------------------------ | ----------------: | ------------------------------------------------------------ |
| maxTextBytes             | 500 × 1024 × 1024 | 500 MiB 原始 UTF-8 标题/描述/评论文本，不是 heap 上限        |
| snapshot page            |               200 | 请求 afterNumber 之后的 issue 页，响应也带 comments/projects |
| changes page             |               500 | 增量 cursor 页                                               |
| tooLargeRecheckMs        |           24 小时 | 超预算后重新测 manifest                                      |
| unavailableRetryMs       |            1 小时 | 403/404 后下次同步允许重试的冷却                             |
| pollIntervalMs           |            5 分钟 | 挂载期间 requestSync                                         |
| staleAfterMs             |           10 分钟 | 后续同步失败时允许旧副本继续服务的窗口                       |
| syncDebounceMs           |              2 秒 | 合并 WS/重连/可见性 poke                                     |
| retryBaseMs / retryMaxMs |     5 秒 / 5 分钟 | 指数退避基数/抖动前上限                                      |

退避实际乘 0.5+random，因此实际等待为基数的 0.5～1.5 倍，达到 cap 后最多接近 7.5 分钟；不能把 5 分钟写成最终硬上限。源码注释提到 150MB 文本、185MB worker heap、10～25ms/query 的历史测量，本任务未复测，且不作为 AgentTerm SLA。

### 状态转换与同步串行化

- start：只接受 idle，转 loading，启动 poll，立即 sync。
- sync：当前有 running 时设置 rerun=true 并返回同一个 Promise；当前 run 完后按需再跑，不并行启动第二次同实例同步。
- 每次 syncOnce 在 withLock("multica-search-index:"+key) 内；worker.ts 有 navigator.locks 时调用 Web Locks，缺失时直接执行。
- 不能因此断言所有浏览器 dedicated worker 都跨 tab 串行；无 Web Locks 时只有每个实例自身的 running 保护。
- state：idle / loading / bootstrapping / ready / too_large / unavailable / disposed。
- setState 遇 disposed 后不允许复活；dispose 清定时器、engine，可选 destroy store，但不等待已在运行的同步请求，也未发送网络取消。

### 首次 bootstrap 与断点续传

1. 读 IndexMeta；缺失或 schemaVersion 不等于 1，则 reset 空库并忘记 engine cursor。
2. 无完成 cursor 且不在 tooLarge 冷却中：有 bootstrap 进度则从磁盘重载已有页；否则先取 manifest。
3. manifest.text_bytes 超预算即拒绝，不下载 snapshot；通过时保存 manifest.cursor 和 afterNumber=0。
4. 顺序请求 snapshot，每页把 issues/comments/projects 和下一 afterNumber 的 bootstrap meta 放一个事务。
5. 事务成功后更新 engine，并重新检查实际 textBytes；manifest 估算过低也能在页写入后中止并清库。
6. page.done 时，把 meta.cursor 设置为最初 manifest.cursor，bootstrap 清空；然后从此 cursor 拉 changes，补上分页下载期间的变化。
7. 中途网络失败保留已有页和 afterNumber，下次从进度续传，不重复 manifest。

核心不变量是“持久化 cursor/进度永不早于同一事务的数据”。这不等价于 engine、磁盘和并发查询在同一事务中，它们仍有异步边界。

### 增量与多 context 缓存

- 有完整 cursor、但 loadedCursor 与磁盘 meta.cursor 不同：loadAll、清 engine、重新 upsert，并查预算。这覆盖另一 dedicated worker 已推进同库的情况。
- catchUp 从 cursor 顺序读 changes；每页事务包含 upserts、deleted IDs 和新 cursor，成功后更新 engine；has_more=false 才结束并记录 lastSyncOkAt。
- engine 处理顺序为先 delete 再 upsert；store.write 则先 put 后 delete。若同一变化页含相同 id 的 upsert 与 delete，两者结局不同；服务端是否保证互斥不在本轮范围，作为数据契约待核对，不能直接判生产缺陷。
- snapshot/changes 每页、loadAll 后均检查实际文本预算。
- 搜索先 engine 排名，按命中 id 从 store 读完整 issue/project/评论。途中记录已删除则略过；返回 { issues } 或 { projects }，没有重新计算总命中 total。
- 单条 search 不用 withLock；engine 排名与 IDB 回读之间可能同步推进，因此行内容与排名不是强一致快照。

### 三层新鲜度

| 层             | 判据                                                             | 作用与边界                                  |
| -------------- | ---------------------------------------------------------------- | ------------------------------------------- |
| UI query       | 前篇 results.query 与当前输入不同                                | 旧行可绘制但不可操作；不是索引数据版本      |
| tab client     | hello + serving + !failed                                        | host 广播的可用性提示，可比实际时间窗口滞后 |
| WorkspaceIndex | ready + 至少一次成功；成功后若出现错误，则距最后成功不足 10 分钟 | 搜索入口再次检查，过期返回 null             |

isServing 不是无条件 TTL：若 lastErrorAt 为空或不晚于 lastSyncOkAt，即使距成功已超过 10 分钟仍返回 true。只在失败晚于最后成功时比较时间。比如 catch-up 长时间不返回且未报错，不能声称 10 分钟后自动禁用。时间跨阈值也没有专用广播 timer；client 可能下一次查询收到 null 后才恢复 server debounce。

冷启动从磁盘加载完整数据后，也必须完成本次 catch-up 取得 lastSyncOkAt，才能服务；不是读取本地 cursor 就立即可用。已有成功副本在短暂网络故障时继续服务，到失败窗口后退 server。

### 失败与恢复矩阵

| 条件                             | 动作                                               | 后续                                    |
| -------------------------------- | -------------------------------------------------- | --------------------------------------- |
| manifest/载入/增量实际文本超预算 | 尝试清记录并写 tooLargeAt，清 engine，too_large    | 24 小时后再测；持久记录使重载不反复下载 |
| HTTP 410                         | reset 空 meta、清 engine、loading                  | scheduleRetry(0)，取新 manifest 重建    |
| HTTP 403/404                     | reset 空 meta、清 engine、unavailable              | 1 小时后后续同步才再试                  |
| 网络/503/无 tab 等其它异常       | 记 lastErrorAt，指数退避加抖动                     | 可短期继续用上次成功副本，超窗退 server |
| dispose                          | disposed、清 timer/poll/engine；可选 destroy store | 不再 serving，不允许状态复活            |

reset/destroy 某些异常被 catch 吞掉；因此“调用了清理”不能作为物理数据必已删除的证据。本任务没有执行任何清理。

### 权限、性能与 AgentTerm 对齐

同步按服务器给出的 workspace 全量记录构建，不在 engine 做 membership/guest/项目 ACL。被拒绝后清理设计依赖服务器正确返回 403/404；401 未被特别归为 unavailable，会走暂时错误路径。实际认证响应归一化未读。

预算是原始 UTF-8 字节累积，不含 Map、JS 字符串、临时 getAll、完整 records、结果对象和排序开销。loadAll 同时把完整对象读进来再构造小写 engine，因此不能称严格 500MiB 内存 cap。AgentTerm 应单独定义真实内存监测、锁缺失策略和查询/版本失效策略，不把注释中的经验值当验收证据。

### 已读测试断言与边界

sync.test.ts 断言 bootstrap 顺序 manifest→多 snapshot→changes；行转换/摘要；增量改名/删除及评论级联；中断从 afterNumber=2 续传；超预算冷却后重试；410 重建；404 清空；短失败继续、长失败停止、成功恢复；另一 context cursor 提升后重载；已存/增量/快照页实际超预算均清理。

FakeServer 的 snapshot 人为最多 2 个 issue；changes 始终 has_more=false；projects 始终为空；textBytes 默认是固定数；MemoryIndexStore 不模拟 IDB transaction。现有测试不能证明真实 changes 多页、project 同步、浏览器锁、崩溃原子性或真实服务端权限。以上全部仅读，未执行。

## Store：持久化、隔离和删除语义

证据：search-index/store.ts、worker.ts。

### 数据结构

- DB name：multica-search-index:{userId}:{workspaceId}。稳定 ID 用于隔离，slug 不参与。
- IDB 版本固定为 1；另有 meta.schemaVersion=1 作为业务数据 schema。修改后者会让 sync reset 记录，不等于 IDB object store migration。
- 四个 store：meta（key 为 state）、issues（id keyPath）、comments（id keyPath，issue_id 二级索引）、projects（id keyPath）。
- IndexMeta：schemaVersion、完成 cursor、bootstrap{cursor,afterNumber}、tooLargeAt。
- loadAll 在一个只读 transaction 读三类对象；getMany 只取当前命中页的 id。
- write 在四 store 一个 readwrite transaction 中 put upserts、删除显式 ids、按 comments.issue_id 级联删 issue 评论，最后 put meta。
- reset 在一个 readwrite transaction 清三类记录并替换 meta。

### 销毁与恢复

- open() 若 destroyed 为真立即拒绝，防止同 store 对象在 logout wipe 后重新创建数据库。
- open Promise 失败后清 db 引用，允许下一次打开重试；onblocked 报错。
- onversionchange 关闭连接并清 db 引用，允许另一 context 删除；它本身不置 destroyed。
- destroy 先置 destroyed、等待已有 open 后关连接，再 deleteDatabase。
- deleteDatabase 被 blocked 时不 resolve/reject，等待其它连接释放；没有这里的硬超时。
- deleteSearchIndexDatabases 只枚举当前 origin，以 DB_PREFIX 冒号前缀过滤；格式不能解析的同前缀库也视为旧库删除；单库删除异常吞掉。
- 无 indexedDB 或无 indexedDB.databases 时，批量枚举清理直接返回。因此 wipe 的作用域是“当前 origin 可枚举的库”，不是整台设备、全部浏览器 profile 或其它域名。

### 权限与测试限制

store 按 user/workspace 分库，但写入的是完整 records，没有文件内加密或字段脱敏。它靠同 origin 存储隔离和服务端同步授权，不能把 DB 名称隔离当成记录 ACL。

MemoryIndexStore 同接口但只是 Map；readMeta 仅浅拷贝；destroy 置标志并清 Map，后续 write 本身仍可写。它不实现真实 IDB 的事务/版本变化/销毁保护。范围内没有 store 专属测试文件，存储语义主要由 sync/host 的内存替身间接使用。

AgentTerm 要对齐 records+cursor 原子写、issue 删除级联、稳定 ID 命名、destroyed 防重建，同时明确不支持枚举、锁和持久化的降级表面。

## Engine：匹配、排序、摘要与资源消耗

证据：search-index/engine.ts、engine.test.ts。

### 内存与匹配

- issues Map 保存 id/number/status/terminal/lowercase title/description/updatedAt/bytes。
- comments Map 保存 id/issueId/lowercase content/createdAt/bytes；projects Map 保存 id/status/archived/lowercase title/description/updatedAt/bytes。
- utf8Length 按字符计数，测试含 ASCII、é、中文、emoji；upsert 调整差额，删除 issue 会遍历评论清其所属项。
- isTerminal 优先规范化 status_category，再退 built-in 映射；done/closed 为终态。未知旧 status 没有 category 时保留，不误判终态。
- terms 按 Go Unicode 空白集合拆分，含全角空格；匹配是大小写不敏感 substring/整句，不使用前篇 object search 的拼音或词首评分。
- engine 一般不 trim 文本 phrase；parseQueryNumber 会 trim。上层 useServerSearch 已 trim，直接其它 caller 的多余空格行为不能按上层假定。
- 一次遍历全部 comments，按 issue 汇总整句、各 term、单 comment 是否含所有 term；最新可供摘要的 comment 按 createdAt 微秒再 id 降序取。
- issue eligibility 可是整句 title/description/comment 或 number exact；多词还允许 terms 分散在 title、description 和不同 comments。

### issue 排名

先按 cancelledRank，再按 relevance，再 statusRank，再 search_updated_at/updated_at 微秒倒序，最后 id 升序。

| relevance | 条件                                             |
| --------: | ------------------------------------------------ |
|         0 | 编号 exact（字母起始可含数字 prefix 或裸正整数） |
|         1 | title exact，但用 LIKE 转义过的 phrase 比较      |
|         2 | title prefix                                     |
|         3 | title phrase                                     |
|         4 | title 包含所有 terms                             |
|         5 | description phrase                               |
|         6 | description 包含所有 terms                       |
|         7 | comment phrase                                   |
|         8 | 同一个 comment 含所有 terms                      |
|         9 | terms 分散跨字段/多评论                          |

statusRank 顺序为 in_progress、in_review、todo、blocked、backlog、done、cancelled，其它 key 为 7。category 用于 terminal 过滤，但 cancelledRank **只检查 status === cancelled**；number exact 或转义 title exact 豁免。

TopK 是有序数组：容量 offset+limit，用二分找插入位后 splice，容量满且不优于末项则略过。它不是 heap；避免全量命中排序，但高 offset 仍扩大内存/移动成本。默认 limit=20、正数最多 50；offset 正数不封顶。

### project 排名

默认过滤 completed/cancelled（除非 include_closed），过滤 archived（除非 include_archived）。按 archived=2、cancelled=1、其它=0 排前后，exact title rank0 豁免；其后 exact/prefix/phrase/title-all/desc-phrase/其它 terms，再时间倒序、id 升序。project 是收集全部候选后 sort，不使用 issue 的 TopK。源码明确本地 id tie-breaker 是为稳定性增加，不能据注释断言与服务器每个 tie 完全同序。

### 返回与摘要

engine 返回轻量 hit，WorkspaceIndex 再回读 full record。toSearchIssueResult/toSearchProjectResult 去掉 search_updated_at，添加 match_source。

只有 number exact、无 title/description 文本命中时，issue matchSource 仍可能为 comment，即使没有 snippet comment；测试专门断言这一兼容形状，不能从 match_source=comment 必然推断有可展示评论。

comment snippet 有时和 title/description 命中同时展示；matched_snippet 只在 comment matchSource 时指向 comment snippet；description 满足整句/所有 terms 时另设 matched_description_snippet。project 仅 description 命中才有 matched_snippet。

extractSnippet 按 Unicode code point，先找整句，再最早 term；命中点左 40、右 matchLen+80，有裁切则加省略号。无命中返回前 120 code point 或完整短文本。因此它不是严格固定 120 长度，query 长时也更长；不拆 emoji surrogate pair。

### 与聚合层差异和 AgentTerm 要求

前篇 core/search/cancelled-rank 对 issue 用 closed 类别降权，且 raw exact title 豁免；engine 用字面 cancelled 和 LIKE-escaped exact title。最终聚合发生在 engine 单类型分页之后，能移动当前返回页的行，却无法找回被本地 TopK 已挤掉的其它 live 行。自定义 closed 状态和含百分号/下划线/反斜杠 exact title 是需要明确对齐的案例。

这只是已确认算法差异与后果推导，未执行线上样本，也未读 server handler 来判断谁应调整。AgentTerm 参考实现不应照抄后宣称 server/local 排名绝对等价。

### 已读测试断言

engine.test.ts 全文涵盖 8 层常规文本 relevance、number tier、status/微秒/id tie、digit-prefix cancelled direct hit 在 limit 前豁免、取消降权、terminal 自定义 category 过滤/未知 key 保留、terms 跨字段/多评论、最新 comment、LIKE 字面字符、全角空格、中英文 case、limit/offset、删除评论/issue级联、response shape、snippet codepoint、project closed/archived 与 exact 豁免、UTF-8预算变化。

未见断言覆盖“include_closed=true 时自定义 closed 的降权”或 high offset 资源上限，也没有同服务端实跑对账。测试未运行。

## Hooks：实时事件与权限失效

证据：search-index/hooks.ts。

- userId/workspaceId/workspaceSlug 齐备才 attach，effect cleanup detach；不按 palette open 开关启动索引。
- workspaceListOptions 在有 userId 时启用；列表返回后调用 prune(userId, IDs)。
- 事件清单：issue created/updated/deleted、issue_metadata changed、issue_properties changed、comment created/updated/deleted、project created/updated/deleted，共 11 类。
- 同样监听 WS reconnect、document visibilitychange 变 visible；都只 poke，实际 changes 数据仍由 API 取。
- hook 没有显式 guest/role 过滤，没有解析事件 payload 内记录和权限，也没有在 userId 缺失时直接调用 wipe；logout/leave/remove 的外部调用点仍未读。
- “membership 是唯一访问边界”出现在注释，不足以证明服务端没有项目/角色规则。已读代码能确认的是本地查询不再逐行鉴权、服务器错误可触发 reset。
- 同步的 2 秒 debounce 与搜索输入的 300ms debounce 是两条不同节流路径。

AgentTerm 应明确启动同步的位置、logout 清理调用点、角色变更策略和状态目录更新事件。当前 11 事件未列独立 issue-status 配置事件，catalog 变化如何传播到已存 status_category 需要外部契约确认。

## CommandBar：注册顺序、页面回调、recent 持久化

证据：command-bar/context-store.ts、recent-store.ts、search-store.ts、index.ts、command-bar-stores.test.ts。

### context store 的真正排序

register(token, context)：

1. token 不存在：新 entry prepend，优先级最高。
2. token 存在且 context 引用相同：返回原 state，entries 引用不变。
3. token 存在但 context 引用不同：复制 entries，在原 index 替换，**不重新排序**。

unregister 不存在 token 时 no-op；移除最后项时复用稳定 EMPTY。selector 直接返回 state.entries，不按 kind 过滤、不按时间排序。

这解释前篇的 preview 行为：新打开的 preview token 比列表 selection 先，但后台刷新 selection 的 context 对象不会抢回优先级。前篇“context 要 memoize”仍有性能意义，因为新引用会触发 state 更新；它不是防止优先级跳动的必要条件。

### Context 类型与边界

- issue：完整 issue 与可选 onDeletedFallbackPath。
- issues：数组与 clearSelection。
- project / agent / autopilot：领域对象。
- inbox：item 或 null，archive/markUnread/markAllRead/archiveAllRead 回调。
- chat：session，archive/changeProject 回调。

store 只存当前页面对象/闭包，不反推 URL，不做权限过滤、不保证目标 workspace 和当前 workspace 一致、没有 user namespace、没有持久化。跨页面清理由前篇 hook useId+effect cleanup 承担；跨 workspace reset 的完整主壳调用时序不在本轮范围。

### recent store

- 非 issue 最近项只有 project、agent、autopilot；issue 仍由范围外 recent-issues store 负责。
- 按 workspace ID 分桶，不以 slug 命名：源码说明 child mount effect 可能先于 layout 设置当前 slug。
- 记录时 Date.now，type+id 相同去重、移动到首位，每桶最多 20 条。跨类型同 id 是不同项。
- workspace 桶超过 50 时，找每桶第一项 visitedAt 最小的桶删除一桶。常规记录路径最多 50；若持久化加载了异常超限状态，一次 record 只删一个，并非一次完全规整。
- pruneWorkspaces(activeIds) 过滤未授权桶，无变化返回原 state。
- persist key 为 multica_recent_visits、version=1、createJSONStorage(defaultStorage)，partialize 仅保存 byWorkspace。
- 文件本身没有 userId 前缀；defaultStorage 是否在外部进一步做账号/服务器隔离未读，不能断言跨账号安全或不安全。
- selectRecentVisits 返回现有桶或稳定 EMPTY。
- 前篇 UI 的最终 Recent 限额是 8；这里持久化非 issue 历史 20/桶，两者不是矛盾。

### search store

search-store.ts 只有 open=false、setOpen、toggle，无 query、页栈、历史或持久化。index.ts 统一导出三个 store、selector 和类型。不能把 palette root query 的存活时间归因于这个 store。

### UI、性能和 AgentTerm 对齐

本模块不定义像素尺寸。它决定的 UI 层级是新 context 优先、旧 context 原位更新，页面回调保留原页副作用；recent 保持跨类型去重和跨工作空间分桶。

AgentTerm 应用独立 token 注册替代路由猜测；不能把 register 更新实现成每次 prepend。历史持久化需要明确账号/工作空间命名、容量及退出清理；query/page stack 则留给 UI shell。

### 已读测试断言

command-bar-stores.test.ts 有 6 个 it：context 新注册排最前、同引用 no-op/新引用原位更新、注销存在/不存在；recent 按 workspace 分离且去重、不同 type 同 id 共存、prune 清除 workspace。

没有测试 20 条/50 桶容量边界、持久化恢复/defaultStorage、search-store toggle、context 跨工作空间生命周期。全部仅读。

## 对首份文档的修正与补充

旧文档保持不改；以下作为主控整合时的明确修订建议。

| 首份表述/位置                                       | 本轮证据                                                                    | 应改成                                                                                       |
| --------------------------------------------------- | --------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| useServerSearch 被多处称为“server 结果”             | instance.ts 19/25：local ?? API                                             | 这是本地优先的统一结果；只有 local null 才服务端，docs 始终服务端                            |
| 新鲜度只强调 answered-query                         | sync.ts 171；client.ts 83                                                   | query 归属、client 提示、index 时间/错误窗口三个层次                                         |
| “异步链必须 abort 旧请求”容易被当实际端到端机制     | client.ts 153 起仅转发五个 params；protocol 无 cancel                       | UI 防旧结果写回可确认；worker 计算和同步请求未通过该 AbortSignal 取消                        |
| “最新注册项”未解释 update                           | context-store.ts 64                                                         | 新 token prepend；已有 token 更新原位；相同引用不更新                                        |
| “分区必须先于截断”写成整体已满足                    | engine.ts 369/TopK 与前篇聚合                                               | engine 单类型先分页，UI 后联合分区；当前返回页有跨类型保证，整体候选截断前统一类别规则未成立 |
| cancelled 按类别、exact title 豁免                  | engine literal cancelled + escaped title；前篇 aggregate closed + raw title | 两层存在自定义 closed 和 LIKE 字符差异，不可声称完全相同                                     |
| UI scoreText 100/80/60 等易被当检索 engine 评分     | engine.ts relevance 0～9                                                    | UI 组评分与本地检索 tier 是两个算法；本地不做拼音                                            |
| recent 最多 8                                       | recent-store 20/桶、50桶                                                    | 8 为 UI 合并展示限额，非 issue 持久化另有容量                                                |
| 索引回退被概括为所有失败返回 null                   | client timeout不降serving，post可reject                                     | 常规 unavailable/null 路径回退；超时和异常边界需要分别说明                                   |
| guest 与“membership唯一边界”                        | hooks 没有 role gate；engine不逐行授权                                      | palette 层 guest 门控已读；本地索引内容权限须服务端同步接口证明                              |
| 删除“设备全部索引”                                  | store.ts 枚举当前 origin DB                                                 | 当前 origin、当前浏览器存储上下文范围，不是全设备                                            |
| 前篇 SearchCommand 测试段写 workspace slug 变化重建 | 先前实际正文为 PaletteBody key；无该场景独立 it                             | 这是实现证据，不计为已存在专门测试断言                                                       |

首篇对象列表“只在输入后查询”的规则只适用于 useObjectSearch，不适用于本地索引同步；后者由 workspace sync hook 管理，并可在 palette 未打开时同步。

## 已确认的实现边界与待验证风险

这些是静态机制与推导，不是复现报告，也未改产品。

1. **排序前后不完全一致**：自定义 closed 与 LIKE 特殊字符 exact title 的规则在 engine 和聚合层不同；TopK 前已排除的结果无法由 UI 分区恢复。
2. **取消只保护 UI 消费**：worker 没有 cancel RPC，客户端 pending search 没有 target generation；其它消费者是否主动忽略旧响应未知。
3. **freshness 不是 TTL**：没有后续失败时 isServing 不检查距成功时间；未响应但未失败的同步与短暂断网语义不同。
4. **跨 context 依赖 Web Locks**：缺失时没有磁盘写入互斥；load cursor/reload 只能发现已提交进度，不能证明避免重叠 cursor 写。
5. **缓存撤权不是瞬时**：active prune 例外、同步频率、403/404 才 reset、401 走 transient；必须联合服务端和 logout/forget 调用点确认。
6. **数据和 cursor 原子，不代表跨层快照原子**：engine 与 IDB 回读间可能变化；同页 upsert/delete 重叠时两端顺序不同，需要服务端互斥保证。
7. **清理 best effort**：无数据库枚举则批量清理返回；blocked delete 无本层超时；reset 异常有吞掉；不能用成功返回推断所有存储物理删除。
8. **预算是文本量**：实际 heap 与冷加载峰值可高于 textBytes；高 offset 未封顶。
9. **测试替身有局限**：MemoryIndexStore 与 FakeServer 不覆盖真实事务、schema升级、project增量分页、SharedWorker打包、消息信任边界。

## AgentTerm 实现参考要求

- 分层实现 UI query、tab client、worker host、同步状态机、纯 engine、持久 store；避免用一个 loading/ready 布尔值混合全部状态。
- API 认证留在可信 tab/后端适配器，worker 用不含凭据的 target+请求协议；明确同 origin 信任模型。
- 稳定 user/workspace ID 隔离缓存，slug 仅寻址；清理区分 detach、释放内存、prune、forget 和 logout wipe。
- 首次快照固定水位，逐页记录进度，再拉增量补齐；数据与 cursor 一个事务，跨 worker 写必须有明确互斥或版本冲突策略。
- local unavailable 返回可区分的 sentinel，空命中仍是有效结果；未知错误与 timeout 要明确定义是否降级和是否恢复 debounce。
- freshness 要同时守住 query、目标 identity 和数据版本/年龄；不能只看输入是否相同。
- server/local 排序共享契约或对照用例，特别是自定义状态、编号、LIKE 字符、archived、精确 title、分页前降权。
- 只返回命中页 full records 减少内存，但不得声称与扫描时同一快照，除非另加版本约束。
- context token 原位更新不升权；历史按 stable workspace ID 去重并限额，账号隔离必须由真实 storage 适配层证明。
- 上述要求是阅读参考，尚未开始 AgentTerm 实现；需待用户要求的全部源码阅读完成。

## scope 外仅列未读的直接依赖/调用点

| 已读文件引用            | 未读范围                                                                             | 能补齐的问题                                              |
| ----------------------- | ------------------------------------------------------------------------------------ | --------------------------------------------------------- |
| client.ts / instance.ts | packages/core/api、api/client；具体 manifest/snapshot/changes API 实现               | 认证、401转换、workspace header、请求取消与 endpoint 契约 |
| hooks.ts                | packages/core/api/ws-client、workspace/queries                                       | 事件订阅语义、工作空间列表 cache/权限刷新                 |
| engine.ts               | packages/core/issues/config/status                                                   | category 规范化与 built-in 状态映射                       |
| 多文件 type import      | packages/core/types 及其导出目标                                                     | response 可选字段、cursor分页契约、完整记录字段           |
| recent-store.ts         | packages/core/platform/storage                                                       | defaultStorage 身份/域/工作空间命名、同步/异步持久化      |
| recent-store.ts 注释    | useRecentIssuesStore 实际文件（仅符号已知）                                          | issue 历史容量、账号清理、与非issue历史合并               |
| instance.ts 导出        | useLocalSearchIndexSync、forgetLocalSearchIndex、wipeLocalSearchIndex 的范围外调用点 | workspace挂载、logout、离开/删除workspace的真实生命周期   |
| engine.ts 注释          | server/internal/handler 的 issue/project search 与索引同步接口，具体文件未在本轮定位 | 权限、排序同序、变更页互斥、删除日志保留与cursor过期      |
| client.ts worker URL    | 范围外 bundler/桌面/浏览器宿主配置                                                   | SharedWorker构建、安全上下文、平台降级                    |

没有读取这些目录的正文、扫描邻接实现或运行相关工具。

## 逐文件职责与阅读索引

路径均相对 Multica 源根；范围/哈希统一在后表列出。

| 文件                                                 | 完整阅读后的机制与边界                                                                                |
| ---------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| packages/core/search-index/client.ts                 | tab RPC、1500ms fallback、hello/serving、20s心跳、BFCache、worker启动、tab API代理、wipe/forget/prune |
| packages/core/search-index/client.test.ts            | fakeChannel回退/target/错误/清理谓词；不是真实Worker/IDB                                              |
| packages/core/search-index/engine.ts                 | 小写文本Map、term聚合、tier/TopK、project sort、微秒与UTF8、snippet及row转换                          |
| packages/core/search-index/engine.test.ts            | 排名/终态/分页/转义/多语言/摘要/字节数断言，缺自定义closed降权场景                                    |
| packages/core/search-index/hooks.ts                  | 身份三元组attach、workspace list prune、11 WS事件/重连/visible poke                                   |
| packages/core/search-index/host.ts                   | 多port共享index、代理fetch候选、超时转移、sweep/suspended、释放与清理                                 |
| packages/core/search-index/host.test.ts              | FakeTab多tab/恢复/prune/wipe流程，无浏览器集成                                                        |
| packages/core/search-index/index.ts                  | 导出instance入口与同步hook，不额外运行逻辑                                                            |
| packages/core/search-index/instance.ts               | tab懒单例；issue/project local??API；docs固定API；清理包装入口                                        |
| packages/core/search-index/protocol.ts               | typed target/RPC union、user:workspace key，无cancel/credential/runtime校验                           |
| packages/core/search-index/store.ts                  | IDB事务、命中页回读、schema meta、级联删除、origin清理、MemoryIndexStore                              |
| packages/core/search-index/sync.ts                   | bootstrap/catchup/断点/cursor锁、新鲜度、预算、失败分类、退避、dispose                                |
| packages/core/search-index/sync.test.ts              | bootstrap/恢复/预算/权限/过期/跨context cursor；使用内存替身                                          |
| packages/core/search-index/testing.ts                | 数字cursor FakeServer、最多2行snapshot、无projects/多changes页                                        |
| packages/core/search-index/worker.ts                 | SharedWorker/dedicated统一port，IDB工厂与navigator.locks注入                                          |
| packages/core/command-bar/context-store.ts           | token首次prepend/更新原位/同引用no-op；保存页面回调，不鉴权                                           |
| packages/core/command-bar/recent-store.ts            | 非issue type+id历史，20/桶、50桶、workspace ID、persist/defaultStorage                                |
| packages/core/command-bar/search-store.ts            | 不持久化的open/setOpen/toggle                                                                         |
| packages/core/command-bar/index.ts                   | 三store/selector/type出口                                                                             |
| packages/core/command-bar/command-bar-stores.test.ts | context顺序/原位更新/注销，recent分桶/去重/prune；未测容量/真实持久化                                 |

## 完整字符范围与 SHA-256

字符偏移为 Python UTF-8-sig 解码后的半开区间；逐段连续性与源字节 SHA-256 以新个人 manifest 为准。正文阅读先于以下核验，哈希和表格不替代全文读取。

| 文件                                                 |  完整字符范围 | 行数 | SHA-256                                                          | ack 批次及片段                 |
| ---------------------------------------------------- | ------------: | ---: | ---------------------------------------------------------------- | ------------------------------ |
| packages/core/command-bar/command-bar-stores.test.ts |   0:3678/3678 |   89 | 1b99863c5f0b68d1097d91268b8f0dbe8e6333d833d16271d6d2b59458cd22ff | 0007:0:3678                    |
| packages/core/command-bar/context-store.ts           |   0:2706/2706 |   85 | 35f8ec3e38b2ca7fc3589f5638b83e19e75684c28c3a6258d69299c0b836c071 | 0007:0:2706                    |
| packages/core/command-bar/index.ts                   |     0:371/371 |   14 | e598a9ff82ac07fd047e3e722f6f6c9910c043c6f52011b3b47e5ad4241aae3e | 0007:0:371                     |
| packages/core/command-bar/recent-store.ts            |   0:3163/3163 |   84 | c55850e71f4bacd304b48ffea6e7dbc1477f25362c4984a236ec986077a48153 | 0007:0:3163                    |
| packages/core/command-bar/search-store.ts            |     0:334/334 |   15 | 22b05eb58cc662d0c480181b26d1c3601240b78168688e9064cb581edb274add | 0007:0:334                     |
| packages/core/search-index/client.test.ts            |   0:8301/8301 |  193 | c1979a8c1d64ef2de7480589e7a4b44f03eccd68304c443254ff70a5b5c6276c | 0001:0:8301                    |
| packages/core/search-index/client.ts                 | 0:11690/11690 |  317 | 526af41304415853cbbde0675444ffadbe190afa4bc64cd68b6acc10171e31c3 | 0001:0:11690                   |
| packages/core/search-index/engine.test.ts            | 0:17989/17989 |  399 | 651f59db6cd4e9202b4d622733910bdd8eed586cec67e52d120fbef155e92baa | 0001:0:3991, 0002:3991:17989   |
| packages/core/search-index/engine.ts                 | 0:20894/20894 |  594 | ea0a4e284c37d7a1595b56409404503cc292c9ebd61a78a7a5f98a761dcd16ca | 0002:0:9998, 0003:9998:20894   |
| packages/core/search-index/hooks.ts                  |   0:2596/2596 |   70 | 2d86405b1bcd557b3ad3630edbd5c6101e9cfedef31d0100cccf8cf9b6a5a949 | 0003:0:2596                    |
| packages/core/search-index/host.test.ts              | 0:10839/10839 |  267 | b56132a9ff0a556bea3be82da75bac1de3a20307eba48f43dd360d319fe42ac7 | 0003:0:10488, 0004:10488:10839 |
| packages/core/search-index/host.ts                   | 0:12700/12700 |  329 | 91d1d9bb453999a8690b4a444ab3a6a12e1bdb2adc799f4140207cd1fab76698 | 0004:0:12700                   |
| packages/core/search-index/index.ts                  |     0:234/234 |   10 | 827762e3b73af23d0040553b2ba9cab4cfe42da923b46f73ff92baa8154d5fbb | 0004:0:234                     |
| packages/core/search-index/instance.ts               |   0:2120/2120 |   52 | 6f258326a6ca20a17c7e9acca84cf9d9edb0c5724e4189d2d937128ffb0bd953 | 0004:0:2120                    |
| packages/core/search-index/protocol.ts               |   0:1814/1814 |   46 | 363c889cf800a585828d1c56339514901db31c18b373a7d86e4f81a68cfe00f9 | 0004:0:1814                    |
| packages/core/search-index/store.ts                  | 0:12014/12014 |  338 | bf3f02cf08bc06ce73f4893b39538b4f134d529d38af323d1939c2a22eda0091 | 0004:0:6759, 0005:6759:12014   |
| packages/core/search-index/sync.test.ts              |   0:9901/9901 |  229 | fd6769a8766cf7b135ed34b2cdac44c9f244385a9c9b4708fe026db5c290b97c | 0005:0:9901                    |
| packages/core/search-index/sync.ts                   | 0:14427/14427 |  385 | 4f382b5ed1e3028b7153f16a3b520ed1abd237c2b8cf317f3ced982bf788ec8e | 0005:0:8818, 0006:8818:14427   |
| packages/core/search-index/testing.ts                |   0:4469/4469 |  140 | 8e947c02f03801416bf24c871e23cf752a17b2188aeab529416b9836f0631c2a | 0006:0:4469                    |
| packages/core/search-index/worker.ts                 |   0:1491/1491 |   41 | a421a3279953d282b24d3c53d4662d720a111288279b72124cd88b23e37975c8 | 0006:0:1491                    |

本轮阅读证据核对：固定 HEAD、20 文件 tracked 清单、源字节哈希、字符/行数、每文件从 0 到末尾的连续 ack 偏移均一致。7 批次均有具体机制 note，无 pending。此核对仅校验阅读证据，不是执行产品测试。
