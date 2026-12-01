# Multica 源码阅读：权限、身份、Workspace 与 Issue Status

## 1. 范围、证据与阅读状态

源码根：C:/Users/Administrator/.multica/server。固定 HEAD：35b54a3742bb51bdf5ffa688655367ec98044862。

本篇覆盖 packages/core/permissions/、packages/core/auth/、packages/core/workspace/、packages/core/issue-statuses/ 的全部 36 个文本文件、167172 字符，其中实现/出口文件 21 个、测试文件 15 个。全部正文通过个人 read_source.py 分批输出，看到完整批次尾标记后才 ack；并非粗读。9 个已确认批次范围连续，pending=null。

- [个人账本](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/lane-workspace-permissions/manifest.json)：逐文件字符数、原始 SHA-256、已读偏移及逐批机制笔记。
- [自检结果](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/lane-workspace-permissions/self-check.json)：固定 HEAD、限定目录的 Git 文件集合、原始字节哈希、行数、连续偏移、预算与源码未改动核验。
- [自检脚本](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/lane-workspace-permissions/verify_reading.py)：仅检验本 lane 的阅读证据，不导入或执行产品。
- 前篇：[Search UI 与聚合](E:/AgentTerm/delivery-work/docs/multica-source-search.md)、[本地索引与 Command Bar](E:/AgentTerm/delivery-work/docs/multica-source-search-foundations.md)。保持冻结，本篇追加补证，不修改前篇。

第一版 pending 0002 的工具输出被截断，未确认，已 discard，再按 permissions 单独重发；最终 0002 是重新完整显示后的记录。账本不记录 discard 历史，此处保存过程说明。0001 23991、0002 10641、0003 18103、0004 23994、0005 23996、0006 16577、0007 23323、0008 23926、0009 2621 字符，均不超过 24000。

所有测试均只读，未执行；未运行业务 CLI、产品代码、浏览器、部署、消息或任何源码中的清理语句，未读取真实配置/凭据。仅写本 lane 与本篇；不修改其它 lane、主账本、共享日志，不提交 Git、不派生代理。用户后续允许粗读，不改变本组的全文阅读记录；后续粗读必须另记 coarse evidence，不使用全文 ack。

本篇区分三种证据：已读实现可以描述实际分支；已读测试只能描述测试代码的断言；注释提及的服务端/外部实现必须由主线程补读。本范围没有生产 UI 组件或样式，测试中的 JSX 只是 Provider/Probe。对话框尺寸、按钮布局、侧栏与登录页层级均未在本组获得新证据，不编造尺寸。

## 2. 入口与真实调用链

| 模块                | 入口及本范围真实调用                                                                                                                                              | 范围外衔接                                                                              |
| ------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| permissions         | useCurrentMember(wsId) → useAuthStore.user.id + memberListOptions → members.find(user_id) → 纯规则 Decision；useAgentPermissions/useSkillPermissions 封装资源动作 | API/服务端权限、视图是否等待 loading、成员变更事件                                      |
| auth                | 应用 createAuthStore → registerAuthStore → useAuthStore Proxy；登录方法 → API → 可选 token 写入 → onLogin → analytics → 状态更新                                  | 应用启动注册、AuthInitializer、API 401 hook、onLogin/onLogout/onSessionExpired 回调内容 |
| workspace 查询      | workspaceListOptions → api.listWorkspaces；workspaceBySlugOptions 在同一个 list key 上 select；useWorkspaceList 暴露权威快照状态                                  | URL/Provider 与 API workspace 上下文、全局 QueryClient 默认策略                         |
| workspace 删除/离开 | mutation → API 成功 → forgetLocalSearchIndex；删除额外 clearWorkspaceStorage(defaultStorage, 捕获的slug)                                                          | 搜索索引实现前组已读；storage-cleanup 与实时删除处理器本组未读                          |
| issue-statuses      | useIssueStatuses(wsId) → listIssueStatuses(true) → select statuses → buildIssueStatusCatalog → category/label/color/icon                                          | normalizeIssueStatusCategory、默认状态配置与服务端状态行为                              |
| 状态写入            | useCatalogCache 取当前 wsId → API 写入 + 局部缓存更新；失败 invalidate；成功依赖 issue_status:changed 的后续刷新                                                  | 实时事件生产与消费、API 与 SQL 事务/排序                                                |

Workspace ID 用于查询 key；slug 用于路由和部分持久化命名；user ID 用于当前成员匹配。三者不能互换。账号级的 workspace list、my invitations key 本身没有 user ID。仅改变 key 不会主动擦除旧缓存，身份隔离与账号清理仍要看应用层。

## 3. Permissions：guest 入口、资源权限与加载边界

### 3.1 文件职责与 Decision 契约

permissions/types.ts 定义 PermissionContext={userId,role}，均可为 null；Decision 包含 allowed、稳定 reason、message。reason 为 allowed/not_authenticated/not_member/guest_role/not_owner_role/not_admin_role/not_resource_owner/last_owner/private_visibility/unknown，供 UI 区分禁用、提示、横幅，避免解析字符串。ALLOW 是共享对象；deny 创建拒绝对象。

permissions/index.ts 只公开部分规则：canAssignAgentToIssue、canEditAgent，以及资源/成员 hooks 和类型；完整规则在 rules.ts，不能把 barrel 当成全部权限面。

use-current-member.ts 明确接收 wsId，从 auth.user.id 取得用户，再查 workspaceKeys.members(wsId)，按 user_id 查成员。未返回数据、没匹配、无用户均可形成 role=null。它暴露 isLoading，但没有把查询错误独立暴露。memberListOptions 自身没有 enabled 检查，因此调用者应保证 wsId 有效。

useIsGuest(wsId) 只有 wsId 和 userId 都存在才启用查询；members 未到、失败且无缓存、没找到用户均返回 false。这个布尔值表达“已识别为 guest”，不表达“已确认有普通成员权限”。首篇搜索 UI 按 guest 隐藏入口的证据仍成立，但冷加载前 false 的时窗必须结合调用者和服务端授权理解。

### 3.2 权限矩阵与顺序

| 动作                              | 实际允许条件/顺序                                                           | 关键边界                                                                            |
| --------------------------------- | --------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| canEditAgent                      | user 非空 → guest 拒绝 → workspace owner/admin 或 agent.owner_id 匹配允许   | guest 拒绝在资源 owner 前；role=null 的资源 owner 仍可允许                          |
| canAssignAgentToIssue             | user 非空 → guest 拒绝 → agent owner 允许 → private 拒绝 → public_to grants | workspace admin 不自动获得别人 private agent 的调用权；不由 derived visibility 决定 |
| public_to workspace grant         | targets 含 workspace 且 role 非 null                                        | 非成员/成员加载未定 role=null 拒绝 not_member；guest 已在前面拒绝                   |
| public_to member grant            | target_type=member 且 target_id=userId                                      | 此分支未额外要求 role 非 null；team target 在 v1 不授予权限                         |
| canEditSkill/canDeleteSkill       | user 非空 → guest 拒绝 → owner/admin 或 created_by=userId                   | creator 为 null 时普通成员不允许；delete 直接复用 edit                              |
| canDeleteRuntime                  | user 非空 → guest 拒绝 → owner/admin 或 runtime.owner_id=userId             | 不证明 runtime 可用性或任务路由条件                                                 |
| canEditComment                    | user 非空，必须 author_type=member，然后作者本人或 owner/admin              | agent 作者的评论任何人类角色均不能 edit                                             |
| canDeleteComment                  | user 非空，member 作者本人或 owner/admin                                    | owner/admin 可删除 agent 评论；guest 可删自己的 member 评论                         |
| workspace settings/manage members | role=owner/admin                                                            | 这些函数不检查 userId，依赖上下文一致性                                             |
| workspace delete                  | role=owner                                                                  | admin 无删除权限；函数同样不检查 userId                                             |
| canChangeMemberRole               | 先 canManageMembers；目标当前是 owner 时，操作者须 owner 且 ownerCount>1    | 入参没有目标新 role，因此不能由本函数证明“admin 不能将 member 提升为 owner”         |

canAssignAgentToIssue 的 invocation_targets 缺失按空数组处理，避免旧 payload 抛错；agent owner 的早返回仍允许。workspace grant 在 member grant 前执行：若同时出现 workspace grant 且 role=null，该分支会先拒绝，不继续匹配 member grant。资源调用规则未检查 runtime 绑定、健康状态或任务排队，不能把 canAssign 视为完整执行可行性。

types.ts 注释说 null 情形应拒绝，但实际 owner/member-target 早返回有上述例外；workspace 管理规则又仅查 role。应按代码记录，不把注释扩为统一 deny-all 契约。canChangeMemberRole 注释提到后端矩阵，实际本函数只管“当前目标能否更改”；新角色选项过滤与后端校验是独立待读边界。ownerCount 来自调用者缓存，不能替代服务端事务防止并发降掉最后 owner。

### 3.3 hooks 对 UI 的契约

use-resource-permissions.ts 的空资源统一返回 PENDING={allowed:false,reason:unknown,message:""}。非空资源即刻执行规则，不会因成员查询加载中就统一返回 PENDING。useAgentPermissions 额外返回 isLoading，注释要求始终可点的控件把 loading 视作未确定；useSkillPermissions 没有暴露该字段。

因此应区分“无资源”“成员身份未确定”“明确拒绝”。使用旧缓存时 isLoading 不必为真，角色变更何时刷新必须结合成员查询失效。纯规则不请求服务端、不更新缓存、不显示 Toast，也不负责 UI 尺寸或导航。

### 3.4 已读测试与权限边界

- guest-deny.test.ts 对每个拒绝用例使用同 fixture 的允许角色作正对照，覆盖降级 guest 仍拥有 agent/skill/runtime 等旧资源时必须拒绝。动态遍历 rules 的 can* 导出，要求表中覆盖或显式 guest allowlist；allowlist 仅 edit/delete comment。外部 issue/doc/project 删除与 project access/lead、issue view 管理只看到了本测试的调用和断言，未读其实现。
- rules.test.ts 覆盖资源 owner/admin、未登录、null owner；agent private 不被 admin 越权、workspace/member/team grants、缺 invocation_targets；skill/runtime；member/agent 作者评论的 edit/delete 差异；workspace owner/admin；最后 owner 不可降级、多个 owner 可改。
- 未见本目录对 useCurrentMember/useIsGuest/useResourcePermissions 的 hook 专门测试；加载 false、错误、缓存角色过期与 null role 例外不可宣称由测试保证。以上测试均未运行。

AgentTerm 对齐：保留统一 Decision reason；资源 ownership 不等同 workspace role；明确 guest pending 态；执行 API 必须独立授权。admin 的编辑权与调用权分开，成员角色修改必须把目标新 role 纳入完整判定并由服务端保护最后 owner。

## 4. Auth：身份状态、主动退出和会话过期

### 4.1 注册与状态机

auth/index.ts 用模块 _store 保存实例，registerAuthStore 赋值。useAuthStore 是 Proxy：作为 hook 调用前未注册会抛明确错误；属性检查前未注册返回 undefined，以兼容 HMR/React Refresh。注释要求 boot 时注册一次，但函数没有禁止重复注册；实际 boot 调用点不在本组。

store.ts 初始 user=null、isLoading=true、status=authenticating、retryGeneration=0、expired=false。AuthStatus 包含 recovering，但本文件没有设置 recovering 的动作；外围恢复管理器尚未读。retryAuthentication 只增加 generation 并发布 authenticating/loading，不执行网络请求，也不先清 user。

| 方法                         | 顺序与状态变化                                                                                                               | 失败/接入边界                                                                              |
| ---------------------------- | ---------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| sendCode                     | await api.sendCode(email)                                                                                                    | 无内部 catch、无 store loading 变化                                                        |
| verifyCode / loginWithGoogle | API 返回 token/user；非 cookieAuth 才写 storage 并 api.setToken；onLogin；identifyAnalytics；设 authenticated、expired=false | API/存储/回调同步异常均未在本层包裹；cookieAuth 省略 token 持久化                          |
| loginWithToken               | 总是先写 storage、api.setToken，再 getMe；后续 onLogin/analytics/set                                                         | 不受 cookieAuth 开关限制；getMe 被拒自身无 catch 清理，依赖 API 401 hook 调 sessionExpired |
| setUser                      | 直接设 user/authenticated/loading=false/expired=false                                                                        | 不触发 onLogin 或 analytics                                                                |
| refreshMe                    | await getMe 后更新同上                                                                                                       | 不触发 onLogin；拒绝交给调用者/外部 API 处理                                               |

这些方法不主动 cancel 正在进行的其它认证请求，也没有 generation/token 与成功响应的匹配守卫。是否存在旧身份响应在登出或新登录后落地的防护，要看外层；本范围不能保证竞态安全。onLogin 在 store.set 前调用，这个时刻回调读取 store 仍可能看到旧用户。

### 4.2 主动 logout 与 sessionExpired 的不同清理

主动 logout 的调用顺序：

cookieAuth 时 api.logout().catch(忽略) → storage.removeItem(token键) → api.setToken(null) → setCurrentWorkspace(null,null) → resetAnalytics → onLogout → 设置 user=null/isLoading=false/status=unauthenticated/expired=false。

cookie 远端退出不被 await，网络失败被忽略；本地显示退出不证明服务端 cookie 已清除。代码里只见 token 键名，阅读未触及真实存储值。onLogout 是可注入回调，本文件未定义 query cache、recent、search-index wipe、daemon 停止等具体内容；也没有 try/finally 确保回调异常后仍发布最终状态。

sessionExpired 的顺序更细：

1. 在清理前记录 hadCredential：当前 status=authenticated 或 storage 中存在 token。
2. 无条件 removeItem + setToken(null)，再判断 status 是否已经 unauthenticated。必须先清凭据，避免 deep-link 登录失败时 guard 提前返回而残留被拒 token。
3. 已 unauthenticated 则返回，后续 teardown 只做一次；已认证或首次 authenticating 时继续。
4. token 模式 setCurrentWorkspace(null,null)；cookieAuth 模式保留 workspace singleton，注释解释 URL 拥有身份，下一次进入登录路由覆盖，路由实现未读。
5. resetAnalytics；优先 onSessionExpired，否则 onLogout；最后 unauthenticated，expired=hadCredential。

因此同时若干 401 会重复清 token，但只对一次会话运行 teardown。首次无凭据身份探测被拒不应显示“会话已过期”；已存 token 被拒则显示过期。独立 onSessionExpired 可避免主动注销的破坏性 shell 清理；测试注释提到 Desktop 停 daemon，本组只证明选择哪个回调，未读 daemon 实现。

### 4.3 登录后跳转与测试

utils.ts 的 sanitizeNextUrl 只接受以单斜杠开头的非空字符串，拒绝 //、反斜杠和 ASCII 0x00–0x1f；原样保留 query/hash。绝对 URL、javascript/data 等因前导斜杠规则被拒。它不 trim、不 percent decode、不做路径规范化，未显式拒绝 0x7f；不要扩写成通用 URL 安全验证器，最终路由行为仍待调用者核对。

store.test.ts 使用内存 storage、mock API/回调，断言 retry generation、主动 logout 的状态和清 token、server expiry、无既有会话时也清被拒 token、首次无凭据不误称过期、stored token 开机被拒、两个 teardown 回调选择、并行 401 一次 teardown、重新登录清 expired。deep-link 用例手动调用 sessionExpired 代替 API hook，不证明真实 API 401 接入。

utils.test.ts 覆盖相对 URL/query/hash、空输入、绝对 URL、非 HTTP scheme、协议相对 URL、反斜杠和控制字符。未覆盖编码后控制字符、DEL 或实际导航。所有测试仅读。

AgentTerm 对齐：区分用户主动退出与服务端终止；先清被拒凭据再幂等退出；登录状态、workspace singleton、查询缓存、历史和索引应有明确生命周期。不能把此 auth store 的 onLogout 调用误写成“已经证明全量缓存擦除”。认证异步竞态与回调异常需要单独设计。

## 5. Workspace：权威快照、导航与持久化清理

### 5.1 查询 key、启用条件与新鲜度

workspace/index.ts 导出 queries/mutations/hooks；avatar、URL、排序、pending-delete 由各调用者直接导入。

| 查询/工具                         | key 或行为                                                               | 启用/新鲜度/边界                                                                                                   |
| --------------------------------- | ------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------ |
| workspaceListOptions              | workspaces/list → listWorkspaces                                         | 未在本函数设 staleTime、enabled；默认行为由范围外 QueryClient 决定                                                 |
| workspaceBySlugOptions            | 同 list key，select find slug，缺失返回 null                             | null 表示收到的列表不含该 slug，不能把请求失败的 undefined 当 null                                                 |
| memberListOptions                 | workspaces/wsId/members → listMembers(wsId)                              | 无本地 enabled、role gate                                                                                          |
| agentListOptions                  | workspaces/wsId/agents → listAgents(workspace_id, include_archived=true) | 活跃且 runtime_availability 为 online/unstable 的任一 agent 存在时 30 秒轮询；全 offline、归档、未知或空列表不轮询 |
| agentDetailOptions                | agents/detail/agentId 位于 workspace key 下                              | wsId/agentId 都存在才启用；retry=false                                                                             |
| cacheAgentResponse                | 先写 detail；热 list 替换同 id 或默认追加                                | 冷 list 保持 undefined，避免一个 agent 冒充全目录；insertIntoList=false 禁追加                                     |
| squadList / involvedSquadIds      | workspace/squads 及其 involved 子 key                                    | wsId 非空；实际 api.listSquads/listInvolvedSquadIds 未传 wsId，依赖 API 上下文                                     |
| squadMemberStatus                 | squads/squadId/members-status                                            | wsId/squadId 均有值；30秒 staleTime + focus；实时失效只在注释中提到                                                |
| squadBriefs                       | squads/squadId/briefs                                                    | 两 id 均有值，API 按 squadId                                                                                       |
| skills/detail/versions            | workspace skills 子树                                                    | list 无 enabled；detail/history 只检查 skillId；固定 version 非 null 后启用，staleTime=Infinity                    |
| workspace invitations/share links | workspace 对应子 key                                                     | invitation 无 enabled；share links 同时要求外部 enabled 与 wsId                                                    |
| my invitations                    | invitations/mine                                                         | 30秒 staleTime，refetchOnWindowFocus=true；账号级无 userId                                                         |
| workspace MCP library             | workspaces/wsId/mcp-servers                                              | wsId 非空；注释称仅名称/transport，无服务端响应体证据                                                              |
| agent MCP assignments             | agents/agentId/mcp-servers                                               | agentId 非空，key 不含 workspace                                                                                   |

useWorkspaceList 用 data!==undefined 判断 ready；成功空数组同样 ready。首次失败且没数据才 unavailable；后台请求失败仍使用已有快照。它没有把 enabled=false 自动解释为无 workspace。useWorkspaceList 返回稳定 EMPTY_WORKSPACES，防止加载阶段数组引用漂移。

queries.ts 多处 API 调用不显式带 wsId（squad、skill、状态目录等）；查询 key 的隔离不等于 HTTP 寻址隔离。workspace-storage、API client 与 URL layout 的接入需一起核对。注释说 workspace switches naturally drop cache，本文件未实现 removeQueries/clear，不能仅凭 key 树声称切换会物理删除旧缓存。

### 5.2 Workspace 写入和索引清理

| 写入      | 缓存/清理顺序                                                                                                       | 失败/竞争边界                                                                       |
| --------- | ------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| create    | API 成功后把 newWs append 到 list，先于 mutateAsync 返回；成功不失效 list                                           | 失败失效以覆盖服务端提交后响应丢失；成功不去重、不排序；此 hook 不直接导航          |
| leave     | API 成功后 void forgetLocalSearchIndex(workspaceId)；settled 失效 list                                              | 失败保留索引；此处不 clearWorkspaceStorage、不 clear query tree、不改当前 workspace |
| delete    | onMutate 标记 self-initiated，并从 list 捕获 slug；不乐观移除；成功有 slug 才 clearWorkspaceStorage，再 void forget | 失败撤标记且不清存储；settled 失效 list；无 slug 时跳过该 namespace 清理            |
| pin/unpin | cancel list 在途 → 保存整个 previous → 乐观改 pinned_at 并排序 → 成功用服务端时间纠正                               | 失败回滚整份 previous；settled 失效；并发写入被旧快照暂时覆盖的情况未测试           |

delete/leave 的 forget 均未 await，mutation 成功只证明触发调用，不能证明所有 IndexedDB 已被物理删除。前篇 foundations 已说明 forget 清同 workspace 所有用户副本、活跃端口失去 target、磁盘清理受浏览器能力影响。本篇补到了两个实际调用点，没有补齐注销 wipe、外部踢人/删 workspace 的实时调用点。

pending-delete.ts 是每 tab 的模块 Set，供 React 外的 realtime handler 查询。本 tab 成功删除后永久保留标记以抑制任何迟到回声；失败才移除。其它 tab 不共享该标记。它不执行导航，导航是 mutation 调用者的职责；实际实时处理器尚未读。列表未缓存时“捕获 slug 一定存在”的注释并非运行时保证。

### 5.3 MCP library 与 assignment

createWorkspaceMcpServer 只加 library，settled 失效 library，不给 agent 自动分配。update settled 返回 Promise.all：失效 library 与整个 agents 前缀，因 assignment 缓存含库中名称/transport。delete 同样失效两类，但没有返回等待所有失效的 Promise。

add/enable/remove assignment 共用 useAgentMcpMutation，settled 只失效对应 agents/agentId/mcp-servers。注释声称“用服务端返回列表更新”，实际代码没有 setQueryData，走 invalidate 后权威回读，应以实现为准。配置参数只是函数形参，本次未读任何实际 MCP 配置或凭据。

### 5.4 Actor 展示、URL 与性能

hooks.ts 的 buildActorNameResolver 对显式 members/agents/squads/plugins 快照建 Map；member 未知→Unknown，agent→Unknown Agent，squad→Unknown Squad，plugin→Plugin，system→Multica，其它→System。异步导出应先 await 自己的目录，不能用渲染时闭包去推断稍后已加载的数据。

useActorName 使用模块稳定空数组与 useMemo/useCallback，避免冷加载每次创建新数组导致消费者依赖反复变化。插件查询只有 feature flag + 非空 wsId 才启用；本 hook 没有 guest role gate。getActorInitials 按空格首字母大写取前2字符；avatar 只处理 member/agent/squad。hasActor 对目录未拿到权威快照返回 undefined，不能解释为已离开；有快照才 true/false。插件未加载也 undefined；system 恒 true。

selectSkillAssignments 不新增请求，折叠 agent 内联 skills，排除 archived agent；每次调用仍创建 Map，调用者须 useMemo([agents]) 才有稳定引用。

avatar-url.ts 对斜杠开头字符串拼 API base（去尾斜杠），其它原样返回；不是 URL scheme 白名单。workspace-url.ts 用 URL.host 或无 scheme 的字符串截断显示 host，空配置回 multica.ai；它用于创建/引导页的显示前缀，不是权限/重定向验证。本任务未读取部署配置。sortWorkspaces 复制后排序：pin 时间字符串降序，未 pin 创建时间字符串升序；依赖输入时间可比较。

### 5.5 已读 workspace 测试家族

| 文件                         | 代码实际断言                                                                                                                                                                                        | 不能外推                                                     |
| ---------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| avatar-url.test.ts           | 根相对拼接、尾斜杠、绝对 URL 原样、空值、隐式 API base                                                                                                                                              | 无恶意 URL/真实上传测试                                      |
| hooks.test.tsx               | 首次失败非权威空列表、后台失败保快照；冷加载 actor resolver 引用稳定；加载后解析与 hasActor                                                                                                         | 无 guest/API 授权集成                                        |
| invitation-recovery.test.tsx | 29秒 repeated visible/online 不再读；31秒读取邀请且 workspace 不再读；两次暂错后下次 online 恢复                                                                                                    | 使用 createQueryClient，默认策略实现不在本组；未运行浏览器   |
| mutations.test.tsx           | create seed/失败失效；delete pending 不移除、成功只清本 slug/索引、失败保留、标记生命周期；leave 失败不清索引；MCP 更新后 active 刷新/inactive 失效、响应丢失保 rejection；pin 乐观/服务端时间/回滚 | forget 被 mock；不证明真实 IDB 删除或网络提交                |
| navigation-cache.test.tsx    | hydrate/cache 更新/clear 改变 slug 识别；构造 client 不绑定；旧 unbind 不清新绑定；普通/StrictMode Provider 挂载绑定、卸载解除                                                                      | query-client/provider/path helper 实现未读，只有测试调用证据 |
| queries.test.ts              | slug 匹配/权威缺失 null；在线/不稳 agent 轮询，offline/归档/空不轮询                                                                                                                                | 没覆盖所有 query option                                      |
| sort-workspaces.test.ts      | pin 新到旧、未 pin 旧到新且输入未变                                                                                                                                                                 | 非法时间/相同时间未测                                        |
| workspace-url.test.ts        | full URL/bare host/path/端口/空配置 fallback                                                                                                                                                        | 非导航安全测试                                               |

AgentTerm 对齐：区分初始请求失败与权威空列表；同源 cache 账号切换应清理；稳定目录引用避免渲染循环；删除保服务端真实状态，成功后才清本地副本；离开、删除、踢人、注销分别制定 query/recent/draft/index 的清理矩阵。

## 6. Issue Status：归一化、归档与缓存收敛

### 6.1 目录入口和数据层级

issue-statuses/index.ts 导出 query/catalog、比较器、archive helper、hook 和四类 mutation。issueStatusKeys 为 issue-statuses/wsId[/list]；listIssueStatuses(true) 包含 archived，select 仅返回 statuses，staleTime=5分钟。真实调用的 workspace 来自 API 隐式上下文，query key 中的 wsId 不作为该 API 的参数。

useIssueStatuses 显式接 wsId，非空才启用，useMemo 将 data/isPending/isError/retry 组合成 catalog。retry void refetch；消费者可据初次加载和初次错误显示 spinner/重试。isLoaded 按 entries!==undefined；成功空数组也已加载。isError 仅 query 失败且无 entries，后台失败保留可用目录；isPending 可以由调用者显式覆盖。禁用但无数据时的 pending 需要调用者处理。

buildIssueStatusCatalog 不主动排序或补造7个默认条目，statuses 保留输入顺序，Map 按 key 以最后一个条目覆盖重复。activeStatuses 排除 archived；hasCustomStatuses 只要求加载后任一 is_system!==true，因此归档的 custom 仍可触发。

### 6.2 normalization 的已读边界

normalizeIssueStatusCategory 从 packages/core/issues/config/status 导入再导出。本组读到了使用位置和兼容性测试，没有读该函数正文，不能宣称已覆盖全部别名。BUILT_IN_STATUS_CATEGORY/LABEL/ORDER、STATUS_CONFIG/ORDER 也来自范围外配置。

已读测试明确七个内置状态：backlog/todo→unstarted，in_progress/in_review/blocked→started，done→done，cancelled→closed；旧 entry.category=in_review 可规范化为 started。queries.ts 顶部说明四个生命周期类别，mutation 测试 fixture 也列 unstarted/started/done/closed。queries.test.ts 的 it 名称“accepts exactly the 5”是旧文字，实际仅断言 started=true、in_review=false、human_review=false，不能据标题报五类。

categoryOf 先尝试条目 category 归一化，再按内置 key 映射，否则 unstarted；labelOf 先 entry.name，再 builtin label，再 category label，最后 raw key。未知/坏类别不丢 issue，但这只是可渲染 fallback，不能拿来证明 custom 状态的行为语义。

inCategory 只按条目 category 归一化等于目标且未归档筛选，没有 categoryOf 的 fallback。因此坏类别可能 categoryOf=unstarted，却不在 inCategory(unstarted)；没有目录时能解析内置类别/label，但 statuses/activeStatuses 仍为空。

colorOf 调 issueStatusColor：缺 entry 或 is_system=true 返回 null，custom 返回自身 color；iconOf 同样以 is_system 判定，custom 使用 icon 或 null。判定依据是标记，不是 key 是否内置；依赖服务端/解析层保持一致。测试所谓内置不可覆盖，实际 fixture 带 is_system=true；未验证伪造同名 custom。颜色/图形只用于展示，不能驱动自动化。

compareIssueStatusEntries 顺序：规范化 category rank → position → 同 position 时 system 优先 → 两 system 的内置 rank → key.localeCompare。未知 category 排最后；已保存 position 优先于内置 rank。注释称镜像 SQL，本组未读 SQL，不能证明所有 collation/tie 与后端一致。

### 6.3 写入、实时事件和失败恢复

useCatalogCache 通过 useWorkspaceId 取当前 key；writeStatuses 仅修改已缓存目录，不把冷缓存建成部分列表，每次更新后排序。新增 total+1，patch total 不变。

| 动作                                 | 本地策略                                                                                     | 成功和失败                                                                                |
| ------------------------------------ | -------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| create                               | 等服务器返回后 insert；仅检查 entry.id 非空，已有相同 id 不覆盖                              | 成功不失效；失败失效 catalog。测试同时用空 id/key 的 fallback，实际 guard 不检查 key      |
| update（rename/recolor/position 等） | cancel list → 保存 previous → 仅 patch 请求字段                                              | 成功不安装响应，也不刷新 issues；失败整份 previous 回滚并失效 catalog                     |
| archive                              | 不乐观，等服务器成功后只 patch archived_at                                                   | 保留行和 total，不覆并发 rename；失败失效。客户端不自行验证 built-in/在用数量             |
| reorder                              | 一次调用 category + 全 ordered ids + includeBuiltIns=true；cancel、快照、位置从1起、重排数组 | 成功忽略整份响应；失败恢复快照再失效。客户端不校验 ordered 覆盖完整分类或 category 一致性 |

成功路径依赖 post-commit issue_status:changed 刷新，避免写入者多读一次。旧响应晚于实时新快照时不能重新安装旧 row/全目录；create 同 id 已在缓存时不覆盖，archive 只施加单调终态标志。是否真的可靠收到事件、掉线如何补偿，需读实时链。5分钟 staleTime 是 freshness 参数，不是自动定时轮询承诺。

失败路径却仍整体回滚旧快照：若等待期间实时 refetch 或另一 mutation 已带入新数据，短暂回退可能覆盖新值，再靠 invalidate 收敛。已读测试覆盖普通失败回滚和“成功慢响应”竞争，没有证明“失败回滚并发”安全。更新/重排未在本层按 workspace 切换校验响应归属；API 隐式上下文需主线程核对。

rename 不失效 issue scope，因为 issue 行存 status key，UI 从 catalog 解析 label/color。该事实不证明本地 search-index 的 status_category 会随目录事件同步；前篇索引 hook 事件集与状态目录改动的连接仍未补齐。

### 6.4 Archive 冲突与检查列表

archive.ts 仅接受 ApiError 且 status=409，body 经 zod 验证 code=issue_status_in_use、issue_count 为正整数，否则 null。普通 Error、旧/畸形 body、字符串数字、0/负数均不解释为有效在用冲突。

createIssueStatusListStore(key) 新建独立 vanilla store：viewMode=list、grouping=status、精确 statusFilters=[key]；清优先级/受派/创建者/项目/标签/关系/到期/否定/属性/高级/日期过滤，关闭 agentRunning/unread，显示 subissues，清 hidden/listCollapsed。它帮助查看所有该状态任务，不改用户 saved view、active view 或全局 scope。本组没有自动迁移 issue 到其它状态、物理删除状态或 unarchive 实现；注释说归档终态/服务端拒绝在用需由服务端再证。

### 6.5 已读状态测试

- archive.test.ts：结构化冲突计数；新检查 store 不受旧过滤、隐藏、折叠影响；包括子 issue，且不污染其它 store/saved view/active/scope。
- mutations.test.tsx：built-in 重排含 include true；成功无重复 catalog invalidate，失败有；create 分类排序/total、schema fallback 忽略、实时已见 id 不覆；rename 不刷新 issue、乐观与回滚；慢 rename/reorder 不覆新目录；archive 保行、只改 flag 保并发 rename。
- queries.test.ts：无 catalog 的内置 label/category；custom 与旧类别归一；unknown/corrupt fallback；system color/icon=null、custom geometry；archived 仍可解析但不可选；category/position/key 排序、内置初始顺序及保存位置优先。

所有测试仅读。无真实事件总线、SQL/事务、浏览器持久化或跨用户授权验证。hooks.ts 没有本目录独立 hook 测试。

AgentTerm 对齐：将 status key、lifecycle category、展示 label/color/icon 分层；旧 key/归档仍可解析；未知 custom 在 catalog 未到前不要据猜测路由；成功的响应与实时快照竞争要有合并规则，失败回滚也需处理并发；状态归档的在用冲突必须可检查和重试。

## 7. 对前两篇的补充和收窄

| 前篇主题                          | 本篇新增证据                                                               | 当前可下结论                                                                      |
| --------------------------------- | -------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| guest 命令与请求门控              | useIsGuest 初次加载=false；资源 hook 使用独立 Decision                     | UI 门控已读，但不是后端授权，冷启动身份未定须另处理                               |
| forget 外部调用点未读             | workspace mutations 删除/离开成功后实际调用                                | 两条主动操作链已补；注销 wipe、被踢/外部删除仍未读                                |
| prune 跟随 workspace list         | useWorkspaceList 权威快照与账号级 key、mutation invalidation               | 初始失败不可当空成员列表；key 自身无 user namespace；后台失败保旧数据             |
| workspace/身份切换清理            | auth logout 清 workspace singleton；cookie expiry 刻意不清；query 导航测试 | 尚不能说退出清完 recent/index/query；URL layout 和 shell 回调待读                 |
| engine/UI 状态分类差异            | catalog normalization 调用/测试与未知 fallback                             | 没改变前篇 literal cancelled vs closed-category 的差异；真正 normalize 函数仍未读 |
| status config 与 index 新鲜度     | catalog 成功写依赖 issue_status:changed                                    | 本组未见该事件更新索引 status_category 的直接接线                                 |
| “服务端回执更新 assignment cache” | workspace MCP helper 实际仅 invalidate                                     | 应写“失效后回读”，不能按注释说直接安装结果                                        |
| “角色变更完整矩阵”                | canChangeMemberRole 无新角色参数                                           | 只覆盖操作者和目标当前角色/ownerCount，提升角色限制待读                           |

## 8. 范围外待读清单（未计全文阅读）

| 具体路径或已知符号                                                                                                                        | 已读来源                                      | 主线程要补的契约                                                                 |
| ----------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------- | -------------------------------------------------------------------------------- |
| packages/core/api、packages/core/api/client                                                                                               | auth/workspace/status imports                 | 401→sessionExpired、Cookie/token、隐式 workspace、response schema fallback、取消 |
| packages/core/platform/workspace-storage                                                                                                  | auth/store.ts                                 | setCurrentWorkspace 的真实副作用、身份切换与路由                                 |
| packages/core/platform/storage、storage-cleanup                                                                                           | workspace mutations、前组 recent-store        | 账号 namespace、slug 清理键集合、recent/query 是否随退出清除                     |
| packages/core/query-client、provider、paths/workspace-slugs                                                                               | navigation/invitation 测试                    | 默认 retry/reconnect/stale 与绑定生命周期；账号 clear 接入                       |
| packages/core/hooks（useWorkspaceId）、应用 AuthInitializer/registerAuthStore 调用点                                                      | auth/queries/mutations                        | 布局与 API 上下文同步、shell 清理回调，具体应用路径未在本组定位                  |
| packages/core/issues/config、issues/config/status                                                                                         | issue-statuses/queries.ts                     | 真正 normalization、完整类别/内置顺序和别名                                      |
| packages/core/issues/status-category                                                                                                      | 前篇搜索依赖                                  | issueBehavesAs 与 catalog/API status_category 优先级                             |
| packages/core/issues/stores/view-store、surface-view-store、issues-scope-store；issue-views/active-view-store                             | archive implementation/tests                  | 独立检查列表的完整默认状态、持久化隔离                                           |
| packages/core/docs/deletion-permissions、issues/deletion-permissions、projects/access、projects/deletion-permissions、issue-views/queries | guest-deny.test.ts                            | 外部 guest deny 规则本体                                                         |
| packages/core/analytics、config、feature-flags、plugins                                                                                   | auth/hooks                                    | analytics reset、插件作者权限与查询范围                                          |
| use-realtime-sync（注释符号，具体路径未在本组定位）                                                                                       | pending-delete、queries、status mutation 注释 | workspace deleted/member changed/status changed 的失效、导航、强制清理           |
| wipeLocalSearchIndex 的 shell 调用点                                                                                                      | 前组 exports、本组 auth 回调                  | 注销是否等待清理，401 与主动 logout 是否分开                                     |
| 服务端 workspace.go 与 issue_status.sql（仅源码注释文件名）                                                                               | permissions/status 注释                       | 服务端最后 owner、guest、归档冲突、事务与排序契约                                |

本组实现、测试均已全文读完，剩余项是范围外实现，不能用本组测试调用代计。后续主线程分配的粗读使用独立证据，不修改此全文账本。

## 9. 逐文件责任索引与哈希表

| 文件家族                                                                             | 实现/测试的阅读落点                              |
| ------------------------------------------------------------------------------------ | ------------------------------------------------ |
| permissions/index.ts、types.ts                                                       | §3.1 出口、Decision 与 null context              |
| permissions/rules.ts、rules.test.ts、guest-deny.test.ts                              | §3.2/3.4 权限矩阵、正对照与动态覆盖              |
| permissions/use-current-member.ts、use-resource-permissions.ts                       | §3.1/3.3 guest 冷加载与 pending 差异             |
| auth/index.ts、store.ts、store.test.ts                                               | §4 注册、状态机、logout/expiry、并发401断言      |
| auth/utils.ts、utils.test.ts                                                         | §4.3 跳转字符串约束及未覆盖编码情况              |
| workspace/index.ts、queries.ts、queries.test.ts                                      | §5.1 key、轮询、缓存写入与查询门控               |
| workspace/hooks.ts、hooks.test.tsx、invitation-recovery.test.tsx                     | §5.1/5.4/5.5 权威快照、稳定引用、恢复读          |
| workspace/mutations.ts、mutations.test.tsx、pending-delete.ts                        | §5.2/5.3 删除标记、存储/索引清理、pin与MCP失效   |
| workspace/navigation-cache.test.tsx                                                  | §5.5 绑定/卸载/StrictMode 测试边界               |
| workspace/avatar-url.ts、avatar-url.test.ts、workspace-url.ts、workspace-url.test.ts | §5.4 URL 展示与非验证器边界                      |
| workspace/sort-workspaces.ts、sort-workspaces.test.ts                                | §5.4 pin/创建时间排序与不修改输入                |
| issue-statuses/index.ts、hooks.ts、queries.ts、queries.test.ts                       | §6.1/6.2/6.5 catalog、归一化调用、fallback、排序 |
| issue-statuses/mutations.ts、mutations.test.tsx                                      | §6.3 局部写入、成功竞争、失败回滚                |
| issue-statuses/archive.ts、archive.test.ts                                           | §6.4 结构化冲突、独立检查store及不污染断言       |

以下字符范围、字节、行数和 SHA 全部由本 lane manifest 生成并对当前固定源码复核。字符偏移按 UTF-8-sig 解码后的字符串，SHA 按原始字节；正文显示时 CRLF 可规整为 LF，不据显示宽度计算偏移。

| 文件（源码根下）                                      | 完整字符范围  | 原始字节 | 行数 | ack批次    | SHA-256                                                          |
| ----------------------------------------------------- | ------------- | -------: | ---: | ---------- | ---------------------------------------------------------------- |
| packages/core/auth/index.ts                           | 0:1359/1359   |     1365 |   40 | 0003       | ced14a9da567ee4e077fd939d7cdff87e80cac33c3b011a84b6fef157676b79f |
| packages/core/auth/store.test.ts                      | 0:7141/7141   |     7141 |  191 | 0003       | 4daaa90b61feb97bb061251d3e1b782242f3dbdaf08fdf1f1dc91aa6b73553a6 |
| packages/core/auth/store.ts                           | 0:6935/6935   |     6945 |  188 | 0003       | c1e51e88f6cfc57a2370556d42711da08bbaa34d56ee8ff1630fc527098ba2a6 |
| packages/core/auth/utils.test.ts                      | 0:1717/1717   |     1717 |   45 | 0003       | cd2b3dc108466b66dd2693ed6fd91021d44f768547eb1080b435927e720fed90 |
| packages/core/auth/utils.ts                           | 0:951/951     |      957 |   21 | 0003       | 6f2f2614a8862b99c24a42607cacaa4e966101c86c0fc26bde7f2c352b36644c |
| packages/core/issue-statuses/archive.test.ts          | 0:2799/2799   |     2799 |   39 | 0007       | 8a15c815fe6809122ded81585e146a0e86bc151c4eef233d9fd25cf172d8a389 |
| packages/core/issue-statuses/archive.ts               | 0:1412/1412   |     1412 |   30 | 0007       | 8cf185a2345c7b9a00ddd985cf961237efc90131d3d61e0edf2914e1783134c0 |
| packages/core/issue-statuses/hooks.ts                 | 0:1448/1448   |     1452 |   32 | 0007       | 5fad7185f420b2eddb3b0d09849586a897c220c57cb050f337e43685acf6b12a |
| packages/core/issue-statuses/index.ts                 | 0:567/567     |      567 |   19 | 0007       | 237bcba536b90807b87eb514aaefe2101b3512c8ade5d89ffe82227a056740a0 |
| packages/core/issue-statuses/mutations.test.tsx       | 0:17097/17097 |    17107 |  384 | 0007       | 3d79b25481e309b3768a4cd334dd5a1d221dc120e08c997e0294bf8515a6c313 |
| packages/core/issue-statuses/mutations.ts             | 0:7906/7906   |     7918 |  196 | 0008       | 4f665a6741ca2b299c30997d095ec888fbda9d5c13d30f2c54f7caf4ac483275 |
| packages/core/issue-statuses/queries.test.ts          | 0:8211/8211   |     8215 |  180 | 0008       | 59c393cf3c938b1ec11ac324d0a094d2b8c8339f4f4db2da48fb28873ce58f32 |
| packages/core/issue-statuses/queries.ts               | 0:10430/10430 |    10440 |  230 | 0008, 0009 | 2edfbe5c6e5fa92b23d60ce3998d0756656e3f1aee2c489a133b79b1e8c7d34a |
| packages/core/permissions/guest-deny.test.ts          | 0:5273/5273   |     5273 |   82 | 0001       | d975b9c83ce59e028b1f864cd458820ab32dbb8381a5e92a9fdd633e2dc3b67d |
| packages/core/permissions/index.ts                    | 0:660/660     |      662 |   21 | 0001       | 5a0d8f89f2b1cc83e5bf54b2812790826c86ae2991840f61ba4fb937839da0cf |
| packages/core/permissions/rules.test.ts               | 0:14454/14454 |    14458 |  437 | 0001       | e9266c6049ac13c590cd0c4a019c0b444e8b89846fd6a0d596434b3643935af9 |
| packages/core/permissions/rules.ts                    | 0:8806/8806   |     8824 |  260 | 0001, 0002 | 8e1aa15baa85f78dc2bc18eaf28a6e7ef38ec06b91faba62286d3bb398ddd39c |
| packages/core/permissions/types.ts                    | 0:1522/1522   |     1526 |   53 | 0002       | 85cb098070062629c053eef36f1231cb20e6dbfac0f22d4967283bb89001f4d1 |
| packages/core/permissions/use-current-member.ts       | 0:1698/1698   |     1700 |   47 | 0002       | 2a6e66e3f7f5da3404c73132a4a4f9858c434e54349189dd93d574e3844c6fe1 |
| packages/core/permissions/use-resource-permissions.ts | 0:2219/2219   |     2223 |   71 | 0002       | 11c72b00a8b6e13c1b5974b683ed288fa0daa2433db49b3a11a8374608c2db00 |
| packages/core/workspace/avatar-url.test.ts            | 0:1350/1350   |     1350 |   39 | 0004       | d3225bd12a9866a82768c02bfb8965dca9f0f18bcbabca23b3512a21075ce3ab |
| packages/core/workspace/avatar-url.ts                 | 0:483/483     |      483 |   12 | 0004       | da3ce879b73b8b39a78a9b15c6ef491eefa67fe35cffb3565a854a1392c25474 |
| packages/core/workspace/hooks.test.tsx                | 0:6171/6171   |     6177 |  165 | 0004       | 37d3c09a294a7031efb1678e754b7af99d57e86ba7d02c949e9a8c245b0106cb |
| packages/core/workspace/hooks.ts                      | 0:7755/7755   |     7763 |  197 | 0004       | 1617e65d888ea795228e416509bf23d466316ad1924cbbca3eaffffe69b040ae |
| packages/core/workspace/index.ts                      | 0:84/84       |       84 |    3 | 0004       | de3fff93c7b76bb65c8a5774de1f58fe7ab55af3d58f6f433b8e87c8855c4bb3 |
| packages/core/workspace/invitation-recovery.test.tsx  | 0:4709/4709   |     4709 |  131 | 0004       | 04bd635d6781ee65a609f118baaaedc04917c12ccd252c9013ec77db818b31d3 |
| packages/core/workspace/mutations.test.tsx            | 0:16568/16568 |    16568 |  418 | 0004, 0005 | 5d48d149c6a32d30d7a653ea700d0cfe25b8adc9ccfafe1883a41114c55b60b2 |
| packages/core/workspace/mutations.ts                  | 0:8390/8390   |     8396 |  198 | 0005       | 60a1aeafa116c843bcb20498d95cab83a80f3e06eeeabcae11cd319e292e7a5e |
| packages/core/workspace/navigation-cache.test.tsx     | 0:2872/2872   |     2872 |   72 | 0005, 0006 | 1d4abe62dfc7c8e2594abc28351d588fe92ba2526d147dfe021c58c7f735c1f3 |
| packages/core/workspace/pending-delete.ts             | 0:1387/1387   |     1389 |   32 | 0006       | a4082ea07259eab25333154d42854498679fabcf0409fb5f480c6714f3033ded |
| packages/core/workspace/queries.test.ts               | 0:1971/1971   |     1971 |   70 | 0006       | f005ee5685ce15c6d6f02c6cd2bb00776b3145c45027a67974e9fbaed6232d5d |
| packages/core/workspace/queries.ts                    | 0:9116/9116   |     9122 |  257 | 0006       | 084c81652f8fc0c6ad917d15d5a5f302dab160f88416363b3714b5098861e331 |
| packages/core/workspace/sort-workspaces.test.ts       | 0:692/692     |      692 |   11 | 0006       | 3544886536abbc0aca133cdba75cd04a4a94e0055666c21c5b66426d01fd2000 |
| packages/core/workspace/sort-workspaces.ts            | 0:374/374     |      374 |   10 | 0006       | 242cb4d23adb598369d683aad778fecc9d62bbc6ea3a1f3d03f6f4ba84841406 |
| packages/core/workspace/workspace-url.test.ts         | 0:1293/1293   |     1293 |   37 | 0006       | 8cf9e0a92a8e5f0bf3409f39526421d561905790d0e223cf2fdabd8325178d82 |
| packages/core/workspace/workspace-url.ts              | 0:1352/1352   |     1352 |   31 | 0006       | d6633d6da80b4c4a14bc4b8af3386af35b92d1c2e60f7e9b762060f3f507a869 |
