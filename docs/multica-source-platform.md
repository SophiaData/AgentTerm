# Multica 平台层全文阅读参考

源码根 `C:/Users/Administrator/.multica/server`；固定 HEAD `35b54a3742bb51bdf5ffa688655367ec98044862`。本组 34 个文件、158,073 字符已经完整读取并逐批 ack，包含 10 个测试文件；个人 reader `lane-platform`，批次 `0001`—`0007`，pending 为空。文末范围与 SHA256 来自本 lane 的 manifest，非根据索引推算的阅读量。

仅研究源码，未加载应用、执行测试或业务、读取真实配置/凭据。文中所有“测试断言”均未执行；测试文件中的身份、存储和通知由 fixture/mock 构造，不代表真实环境。范围外服务端与 Electron 主进程只记契约，不推断实现。前组 foundations 产物保持冻结，本组补齐其平台依赖。

## 1. 范围、入口与已闭合调用链

| 入口/文件                                              | 本组责任                                           | 尚未核验的外部实现                                  |
| ------------------------------------------------------ | -------------------------------------------------- | --------------------------------------------------- |
| `core/platform/core-provider.tsx`、`types.ts`          | 平台注入、单例初始化、Provider 树、活动续期        | API/auth/chat stores、WS、QueryProvider、i18n、遥测 |
| `auth-initializer.tsx`                                 | 配置恢复、身份探测、workspace 预热、会话结束后清理 | API 响应解析、auth store 的 sessionExpired 动作     |
| `session-renewal.ts`                                   | token 模式活动触发续期、退避与晚响应保护           | refresh API 的鉴权、签发和服务端 cadence            |
| `types/storage.ts`、`storage.ts`、`persist-storage.ts` | 同步存储契约、SSR 安全包装、persist 透传           | 浏览器 localStorage 运行环境                        |
| `workspace-storage.ts`                                 | 当前 slug/UUID、微任务通知、动态 namespace         | URL layout 的 setCurrentWorkspace 调用点            |
| `storage-cleanup.ts`、`session-cleanup.ts`             | 清理键选择、内存/持久化/查询清理顺序               | 显式 logout 调用点、搜索索引真正删除                |
| `system-notification.ts`                               | Web 通知、native bridge 分流、点击路径             | 订阅偏好/静音、主进程权限及去重                     |
| `views/platform/scroll-restoration.tsx`                | 挂载恢复、短时布局稳定、capture 接口、view state   | route/tab host 保存和隔离实现                       |
| views 其余 bridge/hook                                 | 本地目录、daemon、语音、主题、系统窗口能力包装     | preload/main/daemon 的实际操作和授权                |

可由本组源码闭合的链：

```text
CoreProvider
  → initCore（首 render 一次）
      → ApiClient(onUnauthorized → authStore.sessionExpired)
      → create/register AuthStore、ChatStore
      → token 模式 createSessionRenewal
  → AuthInitializer
      → getConfig（可恢复；独立于 getMe）
      → getMe 成功 → 发布 authenticated → fetchQuery(workspaceListOptions)
      → 401 / 无 token → sessionExpired [外部动作]
      → 观察 unauthenticated → clearClientSessionData
          → resetAllRegisteredDrafts [前组已读：先 abortAllUploads]
          → clearAllWorkspaceStorage
              → register-all-drafts 副作用登记 [前组已读]
              → 固定非草稿 prefix + registeredDraftKeys
          → 若无 keys 能力：cached workspace list → clearWorkspaceStorage
          → 清 last_workspace_slug cookie、tabs
          → void wipeLocalSearchIndex [外部]
          → queryClient.clear

setCurrentWorkspace(slug, wsId)
  → 同步更新身份
  → 微任务通知 slug subscribers
  → 另一微任务调用已注册 persist.rehydrate
      → workspace adapter 每次 get/set/remove 用当前 slug

CollectionList [前组精读]
  → useRestoredScrollOffset(scrollKey) → virtualizer.initialOffset
  → attach → useRestoredScrollRef(scrollKey)
      → adapter.get → restoreOffsets
      → adapter.registerScrollRoot → detach 时 capture
```

`core/platform/index.ts` 导出核心 Provider、storage/workspace、单 workspace 清理、会话清理与通知入口；`clearAllWorkspaceStorage` 未从该 index 导出，但 session-cleanup 直接 import。`views/platform/index.ts` 汇集本地能力、窗口、滚动 hooks/types。前组 factory 对 workspace adapter、register-all 对清理入口的依赖已在本组连上；显式 logout、tab host 和真实 API 实现仍不能宣称闭合。

## 2. 存储命名空间与 rehydrate

`StorageAdapter` 的 get 返回 string/null，set/remove 返回 void；keys 可选且同步返回 string[]。这是明确的同步能力边界，不是可任意塞入异步存储的接口。`createPersistStorage` 只透传三方法，既不序列化也不命名空间化。`defaultStorage` 在无 window 时 get=null、set/remove no-op、keys=[]；浏览器中直接调用 localStorage/Object.keys，无配额、权限或 SecurityError 的 catch。SSR 安全不等于浏览器存储永不失败。

`workspace-storage.ts` 用模块变量保存 `_currentSlug`、`_currentWsId`。slug 相同只更新 UUID 镜像，既不通知也不 rehydrate；slug 不同立即更新两者，分别用 pending 标记将通知和 rehydrate 合并到两个微任务。通知遍历 Set，rehydrate 遍历数组，执行时取最新状态；同一同步周期快速 A→B→C，不应假定每个中间 workspace 都完成 hydrate。

订阅 slug 返回 unsubscribe；rehydrate 注册只有 push，没有注销或去重。回调循环没有逐项 try/catch，也不 await Promise；一个同步抛错可能中断同一循环后续回调，异步 hydrate 的完成顺序不由这个模块管理。实现目的包括避免 render 中跨组件 setState，但不能据此断言所有并发切换与异常均被解决。

workspace adapter 在每次调用时读取 slug，以 `${key}:${slug}` 命名空间化；没有 slug 时 read=null，write/remove 跳过，不回退 bare key。namespace 是 workspace slug 级，而非用户级；跨账号安全依赖会话清理。延迟任务若在 workspace 切换后才写入，adapter 会使用新 slug；业务调用者仍须防止旧任务写错 workspace。更改 slug/key 后的历史迁移未在本文件实现。

AgentTerm 对齐：同步存储契约、可枚举能力、工作区身份和账户身份应分清；切换时明确“最新 workspace 生效”与异步 hydrate 竞争策略；长期实例应考虑 rehydrate 注销和错误隔离。前组 view factory 的 search 清空/filters 补默认，以及 draft factory 的 emptyData 合并，均由这里的 rehydrate 调度触发。

## 3. 会话清理：顺序、覆盖与失败边界

`storage-cleanup.ts` 顶层导入 `../drafts/register-all-drafts`，所以清理前会加载前组列出的模块级草稿注册。非草稿固定清单共 10 项：`multica_issue_surface_views`、`multica_issues_view`、`multica_issues_scope`、`multica_my_issues_view`、`multica:chat:selectedAgentId`、`multica:chat:selectedProjectId`、`multica:chat:activeSessionId`、`multica:chat:expanded`、`multica_navigation`、`multica:upgrade_invite`。它不是全部 workspace store 的自动发现机制，新增非草稿 key 仍须维护此表。

`clearWorkspaceStorage(adapter, slug)` 逐个删上述 `${key}:${slug}`，再调 registered drafts 清理，global 草稿也会被处理。`clearAllWorkspaceStorage` 首先尝试 keys；缺能力返回 false，不自行猜 slug；有能力则匹配固定项和 registered scoped draft 的 `${base}:` 前缀，覆盖未知或已离开的 workspace，并单独清 registered global keys。其他 key（测试中的 locale、unrelated）保留。它只保证列入清单/注册表的键，不应称为“整个 localStorage 清空”。

`clearClientSessionData` 先 reset 全部内存草稿，再清持久化。原因是 Zustand reset 也可能立即触发 persist；若顺序反过来，会把刚移除的 key 写回来。可枚举 adapter 走全 prefix 清扫；不可枚举时读 Query 缓存的 workspace list 逐 slug 清扫。冷启动缓存为空且 adapter 不支持 keys 时，这个降级不能发现任何旧 workspace，global 草稿清理也不会由空循环触发。

随后将 `last_workspace_slug` cookie 以 path=/、max-age=0、SameSite=Lax 过期，移除 `multica_tabs`，异步启动本地搜索索引 wipe，最后 clear QueryClient。该函数不修改 auth state，也不停止 daemon。搜索 wipe 未 await；注释说下一会话按 user id 连接，但索引实现范围外，不能用此注释证明删除完成或用户隔离。

函数无逐项异常隔离或事务：storage/reset 同步异常可能中止后续清理；keys 返回 [] 被视为枚举成功；cookie 可清的 domain/path 范围由浏览器决定。`setCurrentWorkspace(null,null)` 未在此函数中调用，身份清空依赖外部 auth/layout。源码内 clear/remove 是研究对象，任务没有执行。

AgentTerm 对齐：以“先停止旧结果回写→内存重置→持久化清扫→缓存清空”设计账户切换；明确不可枚举存储的冷启动降级风险；非草稿清单与草稿自动注册都要覆盖；清理失败需可观察而非静默判完成。前组上传 coordinator 的晚成功回调 guard 仍是业务责任，reset 顺序不能替代它。

## 4. CoreProvider 与身份初始化

`initCore` 用模块级 initialized 首次初始化 API/auth/chat，React useMemo 的空依赖使 apiBaseUrl、storage、callbacks、identity 等读一次。Provider props 运行时改变不会重建这些单例；多实例/热更新行为不能只依据注释泛称安全。快捷键 OS 接受 macos/windows/linux/unknown，否则 null；runtime desktop 显式配置。API 的 unauthorized 回调调用 authStore.sessionExpired，token 模式 getToken 每请求透读 storage，减少多窗口续期后的缓存凭据滞后。这里只读代码，没有读取任何真实 token。

默认 API 为同源空字符串，WS 默认 `ws://localhost:8080/ws`。identity 的 platform/version/os 是可选字符串并传 API/WS；这只是客户端标记，不构成授权。cookieAuth 下不从 storage 加载 token，也不创建客户端续期控制器；“Cookie 由服务端请求续期”来自注释，需服务端范围证据。

渲染层级为 I18nProvider → 可选 LocaleAdapterProvider（可挂 UserLocaleSync）→ QueryProvider → AuthInitializer → WSProvider → children。非 desktop 挂 ClientUsageReporter，desktop 的 reporter 由外部持有；freeze watchdog 在 effect 安装。locale/resources 须由外部一致提供，语言切换注释要求 reload。所有遥测、watchdog、WS 实现未在本组打开。

AuthInitializer 的 config 与 identity 分为两条恢复链。配置 loadConfig 共享正在进行的 Promise，成功后 configLoadedRef 阻止重复；失败 daemonConfigStatus=error 并返回 false。配置发布附件 public URL、CDN/签名标记、注册/OAuth/workspace 创建/VCS 可用性、daemon target/URLs、feature flags、server version，以及 worktree/webhook conditions/conversation starters/issue properties/comment keep replies/theme store 等 capability。新增能力多采用 `=== true`，旧服务未声明时不开放；不应据前端 flag 推断后端权限校验。

daemon target 在响应没有值时以两个规范化 URL 都存在推断 self_host，否则 unknown；显式 cloud 保留。测试通过真实 ApiClient 的 getConfig 解析路径注入 mock fetch，说明畸形值/显式 null 等行为与外部解析器有关；本模块独立的 `??` 分支不能代替解析器完整规则。若 config 中有 analytics key 则调用 initAnalytics；这里只记录字段名，不获取真实值。

config 恢复使用 1/2/4/8/16/30 秒上限退避和 online 提前重试，inFlight/retryAfterFlight 合并重叠触发；成功移除 online listener。清理 effect 会停 timer/listener，但已经发出的 loadConfig 本身没有 AbortSignal 或 cancelled 写入 guard，卸载后的请求仍可能更新模块配置。

身份探测 getMe 成功后先 onLogin，再发布 user/authenticated/isLoading=false/expired=false，识别 analytics，独立预热 workspace 查询。普通 workspace 错误只记录并留给 React Query 恢复；401 仍触发 sessionExpired。getMe 的非 401（包括网络/5xx/其他异常）进入 recovering、user=null/isLoading=true，保留 storage 会话和草稿，按相同退避重试且每轮 effect 仅记录一次 transient error；online/manual retryGeneration 可加速。非 cookie 模式无 token 直接 sessionExpired；有 token 先传 API；cookie 模式直接探测。

身份 effect 用 cancelled 忽略卸载后结果；retryGeneration 重建 effect。未提供 AbortSignal，旧请求并未由这里取消。onLogin/analytics 回调若抛错也可能落入 attempt 的 catch，不能把所有 catch 仅等同网络失败。unauthenticated 的观察 effect 每会话只调用一次 clearClientSessionData，authenticated 将 guard 重置；因此冷启动被拒绝即便从未经过 authenticated，也能清理旧状态。guard 在清理前设为 true，清理同步抛错时不会自动重试同一会话。

AgentTerm 对齐：认证与 workspace 查询解耦；网络失联保留用户工作，明确的身份拒绝才结束会话；配置兼容采用声明能力；Provider 初始化契约不应允许运行时换 API/账号域却继续用旧单例。显式 logout 和 daemon 保留策略需与外部 auth/main 链一起确认。

## 5. 活动驱动续期

createSessionRenewal 在 token 模式使用，内部 nextCheckAt=0、失败计数和 inFlight。maybeRenew 在 deadline 前跳过；renewNow 忽略 deadline，但仍要求 authenticated、存储值存在且满足三段非空 base64url 字符形状，并共享当前请求。形状判断不解码、不校验签名/exp/issuer，不能当作有效 JWT 鉴权。

正常响应以 check_again_in_seconds 建下一 deadline，最小 5 秒；<=0 被当作失败用 1/2/4/8/16/30 秒退避，成功重置失败计数。即使 cadence 无效，只要 renewed=true 且 token 存在，仍继续考虑写入。写入前检查当前仍 authenticated 且 storage 值等于 startedFrom，丢弃 logout/换账号/其他窗口更新后的过期响应；先 storage.setItem，再 api.setToken。返回的 expires_at 只供日志，本模块不以其验证到期时间。

catch 只设退避和 debug，不自行 logout；401 的处理被委托给外部 ApiClient unauthorized。所谓“重试”只是更新允许时间，没有定时器自动发起；下一次 focus、pointerdown、keydown 或 visible visibilitychange 才会 maybeRenew，CoreProvider 的 authStore 订阅和挂载也触发。长时间无人交互不会由该控制器自行续期。

静态边界：cadence 在晚响应的账户/token guard 之前更新，旧响应虽不能覆盖 token，仍可能影响这个控制器后续时机；控制器没有用户切换自动 reset。多窗口只保证各自 single-flight，未实现跨窗口锁；读写相等检查也不是跨进程原子 CAS。reset 是测试 seam，只清变量，不取消请求。ApiClient 返回类型之外的 NaN/Infinity 等未由本函数完整校验，依赖 API schema。注释中服务端 TTL、cookie 续期和 PAT 接受范围仍为外部契约。

AgentTerm 对齐：区分正常检查周期和失败退避；活动触发、单请求合并、账号/代次防晚回写；跨窗口刷新需要明确一致性策略。凭据只应经现有 adapter 运行时处理，阅读/报告不收集真实值。

## 6. 系统通知与权限边界

systemNotificationPath 无 slug 返回 null；chatSessionId 优先路由 chat?session=编码值，否则 issueKey 路由 inbox?issue=编码值；都无则 null。slug 的路径规范化在外部 paths 实现。payload 包含来源 workspace、稳定 itemId、title/body。

showSystemNotification 优先 globalThis.desktopAPI.showNotification，否则 Web Notification。systemNotificationSuppressedByFocus 仅当没有 native show bridge 且 document.hasFocus 才返回 true；show 函数自身不执行这个检查，不读静音/偏好。native 的焦点和去重由注释声明主进程负责，本组无法验证。

Web 通过 window.Notification 函数存在性探测；permission 不支持则 unsupported，只有 default 时 requestPermission，已 granted/denied 不重复请求，异常返回当前 permission。show 必须 granted 才创建，tag=itemId 用于浏览器合并重复；constructor 抛错时静默放弃。点击 best-effort focus、close，再调用模块单例 handler；未注册则没有导航。close/handler 和 native bridge 异常没有统一 catch。

没有 push/service worker 后台投递实现，也不保证 OS banner 必显示。权限是浏览器通知权限，与 workspace 可读权不同；title/body 的隐私脱敏由调用者负责。AgentTerm 应注入宿主导航，并明确通知来源 workspace、静音、后台行为和点击路由。任务未请求权限、创建通知或发送消息。

## 7. 滚动恢复与视图状态

ScrollRestorationAdapter 的必需 get(containerKey) 返回 `{top,height,left?,contentKey?}`；可选 registerScrollRoot 返回 detach capture cleanup，registerExternalSource 处理 iframe 等外部来源，get/setViewState 支持字符串状态。Context 默认 null；无 provider 的 hooks 返回 undefined 或写入 no-op。provider 不产生 DOM、不管理尺寸，也没有自己的持久化。

useRestoredScrollEntry 直接 get；offset 只返回正 top，横向恢复或 top=0 对它表现为 undefined。普通容器 useRestoredScrollRef 在 attach 时先读取 entry 并恢复，再注册 capture；换节点或 detach 会先 cancel hold、再调用旧 capture。callback 按 adapter/containerKey memo，disabled 存 ref，切换 disabled 不换 callback；disabled=true 取消现有 hold，但仍注册 capture。重新变 false 不自动对已挂节点重新 apply，通常要等 attach。

restoreOffsets 仅恢复正数 top/left，不主动把轴归零；立即 apply 后，若有 requestAnimationFrame，在 **1,500ms** 窗口内每帧观察 scrollHeight/scrollWidth 和所恢复轴的位置。尺寸变化导致位置移动时重试 saved offset；尺寸不变而位置被其他代码移动则让步；wheel/touchstart/pointerdown/keydown 任意事件、脱离 DOM 或超时也停止。用户事件 listener passive；没有 RAF 则仅首次赋值。超时采用 `performance.now()>deadline`。

这个策略应对初挂内容不足导致的钳制和后续布局变化，但无法区分所有“程序滚动+同时尺寸变化”；pointerdown/keydown 即使不是滚动意图也终止 hold；窗口 resize 只以 scrollWidth/Height 变化间接判断。saved.height 没有在 restoreOffsets 内参与计算；contentKey 也不由此 hook 比较，iframe 或其他调用者须自行校验内容身份。本组不实现跨 route/tab 隔离，adapter 宿主需保证注册时归属和 key 唯一。

前组 CollectionList 用 offset 作为虚拟器 initialOffset，同时以 ref 恢复真实滚动容器，未测量时全高 spacer 配合本模块的短时 hold。源码特别提示 Virtuoso 配 customScrollParent 时不应把容器 offset 直接作为 initialScrollTop，因为列表上方内容会重复计入。useRestoredViewState 读挂载时保存值，useViewStateWriter 透传 string/undefined，不提供响应式订阅。

AgentTerm 对齐：把恢复值作为视图输入，虚拟化窗口、DOM offset 和内容身份一致；语义锚点/deep link 主导时 disabled 像素恢复但继续捕获；用户介入立刻停止修正；tab host 需独立实现 route+tab namespace 和 detach 时保存。1,500ms 是源码策略，不是网络加载时限保证。

## 8. 本地能力 adapter 与窗口 UI

| 文件                          | 实际接口/状态/尺寸                                                                                                                           | 失败及权限边界；AgentTerm 对齐                                                                                                                                                                 |
| ----------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `local-directory.ts`          | pickDirectory(defaultPath)、validateLocalDirectory(path)；isDesktopShell 仅看 pickDirectory 是否函数；返回路径/名称或原因；is_git_repo 可选  | 无 bridge 返回 unsupported；有 bridge 直接 return Promise、不 catch 拒绝。undefined git 状态是 unknown。路径访问/写权限只作为返回契约，本层不验证磁盘，也不授权任意路径                        |
| `environment-focus.ts`        | daemonAPI.focusEnvironment(key)，canFocus 看函数；ok 或 gone/unsupported/unavailable/failed                                                  | 缺 bridge=unsupported，抛错转 failed/error 字符串；不在此解析 key 或验证窗口所属                                                                                                               |
| `use-local-daemon-status.ts`  | 初值 daemonId/deviceName=null、running=false；effect getStatus 一次并订阅；只有 state=running 映射 true                                      | getStatus 拒绝被吞并等 push；取消标记只保护 get 回调，subscription 靠 unsubscribe。初 paint 仍可能是空值，注释“不闪空态”不是同步实现；初始 get 与较新 push 无序列 guard，旧 get 可能覆盖新状态 |
| `local-voice.ts`              | list/download/cancel/delete model、prepare、16kHz 单声道 Float32Array transcribe；可选 history list/save/update/audio/remove/retention/clear | 只检查 listModels/onModelsChanged/transcribe 真值就 cast 完整 API，其余方法不确保存在；history 0天不保留/null永久是契约。隐私保存、下载许可、删除实现未读且未调用                              |
| `theme-folder.ts`             | read snapshot、change subscription、open/write；文件 path+Uint8Array；write ok 或 exists/invalid/error                                       | 四属性真值检查而非逐个 typeof function；不在此验证文件名、路径穿越、大小或真实写入权限，须主进程证据                                                                                           |
| `open-external.ts`            | SSR no-op；desktop bridge 优先；Web same-tab location.assign 或 `_blank` + noopener,noreferrer                                               | 本层不校验 scheme，不 catch bridge Promise；注释的 http/https guard 位于外部主进程，不能据此证明 Web 输入安全                                                                                  |
| `use-desktop-unread-badge.ts` | Inbox hook whileHidden=true + 当前 ws Chat sessions 的 unread 求和，effect 写 setUnreadBadge                                                 | 缺 bridge 只让写 badge no-op，查询 hook 仍调用；ws 无值时 Chat 禁用，Inbox 归零依赖外部 hook。未读定义/后台刷新周期在外部，不能当消息全部跨 workspace 汇总                                     |
| `use-immersive-mode.ts`       | enabled 默认 true；effect 调 true，cleanup false；false 完全不调用                                                                           | 本层不判断 macOS，只依赖 bridge 的平台语义；不 await/catch，无引用计数，多组件重叠可能互相撤销模式                                                                                             |
| `drag-strip.tsx`              | aria-hidden flex child，`h-12 shrink-0`，WebkitAppRegion=drag；注释目标48px                                                                  | 无 overlay，浏览器忽略 drag 仍占高度；实际 spacing 主题未在本组读，不当作测量结果。完整非 dashboard 页可用，不能叠加重复标题行                                                                 |
| `window-title-bar.tsx`        | Context 默认 null；leadingInset 数值→paddingLeft，WebkitAppRegion=drag；交互后代选择器 no-drag                                               | selector 包括 a/button/input/textarea/select/role=button/contenteditable=true；不自动覆盖自定义其他交互 role。浮层可 provider=null，避免错误拖拽；本模块未硬编码标题栏高度                     |

以上能力都通过 window/globalThis 的 preload surface 识别，不读取真实本机配置。桥存在性只能说明入口可用，不能证明底层权限、版本、结果结构和安全校验。AgentTerm 应将 capability availability 与动作错误分开呈现，并由宿主约束 URL、目录、语音、主题等敏感操作。

## 9. 测试断言与边界（10 文件，全部未执行）

| 测试文件                            | 阅读到的断言                                                                                                                                                                                            | 未由这些断言确认                                                                             |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| `auth-initializer.test.tsx`         | daemon旧配置兼容/未知/显式cloud；延迟与失败重试；附件URL发布；online/人工恢复；退避上限；workspace失败不撤认证；config重试；live/cold-start 401清旧状态、非401保留                                      | 真实API解析全部分支、cookie/main teardown、卸载晚配置写入、并发账号切换                      |
| `doc-session-cleanup.test.ts`       | 未打开Docs的冷启动也清两workspace草稿；locale保留；同workspace第二账号无旧draft；已加载store含冲突backup清空                                                                                            | 真实登录流程/持久化后端/全部文档缓存                                                         |
| `persist-storage.test.ts`           | 三方法准确delegate、缺key返回null                                                                                                                                                                       | JSON/异步适配/异常处理（实现未添加这些能力）                                                 |
| `session-cleanup.test.ts`           | scoped/global会话状态清理、query/cookie移除、locale保留、多workspace、reset先于remove、无cached list仍枚举                                                                                              | keys缺失且缓存空的完整清理、同步异常后续步骤、异步索引wipe完成                               |
| `session-renewal.test.ts`           | 持久化与API同步、未renew不动、并发合并、server cadence、失败退避及重置、短周期、无cadence、非401/401不自行teardown、logout/account switch晚响应丢弃、未认证/无token/PAT跳过、JWT形状、活动无timer和卸载 | 签名/服务端TTL、跨窗口CAS、晚响应cadence污染、reset期间请求、所有畸形数字                    |
| `storage-cleanup.test.ts`           | 10固定key、registry scoped/global、未知slug prefix枚举、保locale/无关键、不可枚举返回false                                                                                                              | 清单外store自动发现、所有持久化故障                                                          |
| `system-notification.test.ts`       | 无API/permission状态、仅default请求、chat/inbox路径、granted body/tag、点击focus/close/handler、constructor异常吞掉                                                                                     | OS实际显示、desktop focus/dedupe、静音偏好、异常handler、服务工作线程                        |
| `workspace-storage.test.ts`         | 无slug丢写/null读、不remove；slug后缀；动态切换；同slug不rehydrate、真正切换及null后重入rehydrate                                                                                                       | 微任务快速多次切换、subscriber异常、异步hydrate竞争、注册泄漏                                |
| `scroll-restoration.test.tsx`       | no provider、top wrapper、双轴；延迟内容/布局漂移恢复；用户wheel/外部跳转让步；2秒后不再恢复；disabled保capture且callback稳定并取消hold                                                                 | 实际浏览器布局、iframe协议/contentKey、路由隔离、语义锚点、所有事件；测试用RAF/尺寸/时间mock |
| `use-desktop-unread-badge.test.tsx` | 后台Inbox 2 + Chat 3 = 5，Chat已读回2，ws=null归0                                                                                                                                                       | 真实dock、跨workspace总数、通知permission、离线轮询恢复                                      |

## 10. 待后续证据与实现要求

范围外 import/注释指向：`packages/core/api/{index,client,schemas}`、`auth`、`chat`、`workspace/queries`、`config`、`runtimes/commands`、`analytics`、`logger`、`realtime`、`provider`、`i18n/react`、`client-usage`、`shortcuts/platform`、`diagnostics/freeze-watchdog`、`search-index/instance`、`paths/paths`；views hooks 引用 `core/chat/{queries,unread}`、`core/inbox/queries`、`core/voice`。这些 specifier 的实体导出/实现需后续模块地图接上。前组 drafts factory/registry/register-all 已有精读证据，可直接复用。

宿主路线为 workspace layout→setCurrentWorkspace、显式 logout→clearClientSessionData、desktop preload/main 的目录/voice/theme/notification/window bridge、tab host 的 ScrollRestorationAdapter；源码未给精确文件者保留符号契约，不猜路径。服务端 session.go/handler/session.go 的续期、Cookie、中间件行为属于另一分工。

AgentTerm 优先对齐：同步可枚举存储与用户清理边界；工作区切换微任务和异步状态竞争；离线保草稿与401清理区分；活动续期的晚回写保护；两轴滚动与语义锚点优先级；宿主能力探测、结构化失败、真实权限检查。这里均为实现参考，没有改产品。

## 11. 交付状态

个人 manifest 已全量确认；仅新增本文及 lane-platform 核对产物，未触碰其他 lane 或共享账本，未提交。核对脚本只检查清单、哈希、连续偏移、文档证据和指定源码工作树，不运行产品。冻结后由主线程校验/合并；后续粗读另存 coarse evidence，不向本精读账本补未读 ack。

<!-- PERSONAL_LEDGER_START -->

## 12. 逐文件阅读证据

字符偏移为 UTF-8-SIG 解码后的左闭右开区间；SHA256 对原始 bytes 计算。各文件从0连续覆盖至总字符，索引不替代正文阅读。

| 文件                                                                                                                                                          | 已读范围 / 总字符 | 行数 | 批次区间                       | SHA256                                                             |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------- | ---- | ------------------------------ | ------------------------------------------------------------------ |
| [packages/core/platform/auth-initializer.test.tsx](C:/Users/Administrator/.multica/server/packages/core/platform/auth-initializer.test.tsx)                   | 0–19984 / 19984   | 567  | 0001:0–19984                   | `708d0b0259a1ad18f3605df660060899a811581cc1b5acb5fc2fe87066bff6d1` |
| [packages/core/platform/auth-initializer.tsx](C:/Users/Administrator/.multica/server/packages/core/platform/auth-initializer.tsx)                             | 0–14928 / 14928   | 411  | 0001:0–3951；0002:3951–14928   | `4a56d3d40b66125c04664c39abe29d92ac4da3ca8f4809636d745e1b1b169a8f` |
| [packages/core/platform/core-provider.tsx](C:/Users/Administrator/.multica/server/packages/core/platform/core-provider.tsx)                                   | 0–8005 / 8005     | 240  | 0002:0–8005                    | `0480389ce366cd63edca4750356d24b88f01aef0e3a699fffd0fc1deca337f52` |
| [packages/core/platform/doc-session-cleanup.test.ts](C:/Users/Administrator/.multica/server/packages/core/platform/doc-session-cleanup.test.ts)               | 0–2060 / 2060     | 53   | 0002:0–2060                    | `158345978572ba03d55ad5954eaa580c606555bc58a458156bf78382cd65e0f8` |
| [packages/core/platform/index.ts](C:/Users/Administrator/.multica/server/packages/core/platform/index.ts)                                                     | 0–949 / 949       | 20   | 0002:0–949                     | `bf73d985352e8e851ef470d70e991177af53d9a2a3c60898f3014651433b717b` |
| [packages/core/platform/persist-storage.test.ts](C:/Users/Administrator/.multica/server/packages/core/platform/persist-storage.test.ts)                       | 0–1401 / 1401     | 45   | 0002:0–1401                    | `86c9a80ec96166c78858acbed74277056fe720708f732e665dc6894cf38df08c` |
| [packages/core/platform/persist-storage.ts](C:/Users/Administrator/.multica/server/packages/core/platform/persist-storage.ts)                                 | 0–535 / 535       | 14   | 0003:0–535                     | `d2ba5742971182988d07f3018266be3ab0b7fbf7643de0e4c9e687d2a39be0b3` |
| [packages/core/platform/session-cleanup.test.ts](C:/Users/Administrator/.multica/server/packages/core/platform/session-cleanup.test.ts)                       | 0–5834 / 5834     | 145  | 0003:0–5834                    | `ef59d1aaa4501c6b9f1adc926850d4d6294771a8a24807f96548dd8b40c18cc1` |
| [packages/core/platform/session-cleanup.ts](C:/Users/Administrator/.multica/server/packages/core/platform/session-cleanup.ts)                                 | 0–3860 / 3860     | 78   | 0003:0–3860                    | `85e2428101628ccaefdab3a94fc6e18965a5cdcbf8da1d422fef0d7369ba1b4d` |
| [packages/core/platform/session-renewal.test.ts](C:/Users/Administrator/.multica/server/packages/core/platform/session-renewal.test.ts)                       | 0–19029 / 19029   | 517  | 0003:0–13748；0004:13748–19029 | `319ae7852a8f62caa225aeff699d6d988d69000d6678ec91a72439255ea974b1` |
| [packages/core/platform/session-renewal.ts](C:/Users/Administrator/.multica/server/packages/core/platform/session-renewal.ts)                                 | 0–10957 / 10957   | 250  | 0004:0–10957                   | `21ef2644c0d5d4903b8ba4ad240abde64d68bc493ac8a22a9a69fcea728a521a` |
| [packages/core/platform/storage-cleanup.test.ts](C:/Users/Administrator/.multica/server/packages/core/platform/storage-cleanup.test.ts)                       | 0–4362 / 4362     | 123  | 0004:0–4362                    | `2d2c7bab7e8b3adeeba248af707a872097a4fc5f5cbd63a082215f5a7789cc2b` |
| [packages/core/platform/storage-cleanup.ts](C:/Users/Administrator/.multica/server/packages/core/platform/storage-cleanup.ts)                                 | 0–3214 / 3214     | 80   | 0004:0–3214                    | `2a13d2c85036f67dbb8a298d88b53b167c85f18aa835f3dd138461164a132d6a` |
| [packages/core/platform/storage.ts](C:/Users/Administrator/.multica/server/packages/core/platform/storage.ts)                                                 | 0–598 / 598       | 17   | 0005:0–598                     | `cce83cab0fb853ce2212e268cd0766d6f69aa9db2b1ddb39fcea2024bce35a09` |
| [packages/core/platform/system-notification.test.ts](C:/Users/Administrator/.multica/server/packages/core/platform/system-notification.test.ts)               | 0–6005 / 6005     | 161  | 0005:0–6005                    | `e6be6a06802c60d44e421a173d99fcccd36d611b16ea8c707c604d8c8a0834d7` |
| [packages/core/platform/system-notification.ts](C:/Users/Administrator/.multica/server/packages/core/platform/system-notification.ts)                         | 0–6041 / 6041     | 150  | 0005:0–6041                    | `981dfe66ed754894fc968bfd7bb6963954530fd47d50226569d1be595f205457` |
| [packages/core/platform/types.ts](C:/Users/Administrator/.multica/server/packages/core/platform/types.ts)                                                     | 0–2217 / 2217     | 49   | 0005:0–2217                    | `e31e3f5293e6c9194547910e879c486bb5fecd6867ce3c449f3ab9f9baa7aeb5` |
| [packages/core/platform/workspace-storage.test.ts](C:/Users/Administrator/.multica/server/packages/core/platform/workspace-storage.test.ts)                   | 0–3885 / 3885     | 125  | 0005:0–3885                    | `2136ebaf6712ae7a4817883f7aa143e4521f687701f1272b209d5bcea2dbd231` |
| [packages/core/platform/workspace-storage.ts](C:/Users/Administrator/.multica/server/packages/core/platform/workspace-storage.ts)                             | 0–4353 / 4353     | 117  | 0005:0–4353                    | `556f2d8c879afa83659a84a75a1951ffa64acd579e19f9bae9b97ddb76b1136e` |
| [packages/core/types/storage.ts](C:/Users/Administrator/.multica/server/packages/core/types/storage.ts)                                                       | 0–667 / 667       | 15   | 0006:0–667                     | `e1adb0cd0e20e856499c804ac598d0a3506a471ba52fc7b69f37f1c57457ebad` |
| [packages/views/platform/drag-strip.tsx](C:/Users/Administrator/.multica/server/packages/views/platform/drag-strip.tsx)                                       | 0–1178 / 1178     | 30   | 0006:0–1178                    | `58555a40739939412436e1e302bbf8982d3d256c8605b2d055bdd0adcd290648` |
| [packages/views/platform/environment-focus.ts](C:/Users/Administrator/.multica/server/packages/views/platform/environment-focus.ts)                           | 0–1416 / 1416     | 37   | 0006:0–1416                    | `8dcb8c0b25b0496ab5fb30e991ca3d0e5f4a7b9c84aad2a4dfbe558597c12c68` |
| [packages/views/platform/index.ts](C:/Users/Administrator/.multica/server/packages/views/platform/index.ts)                                                   | 0–1350 / 1350     | 50   | 0006:0–1350                    | `cab9ebfa57b19747db2847e7f6590e6547eb40f9eced83d73c6e3505a47b6d96` |
| [packages/views/platform/local-directory.ts](C:/Users/Administrator/.multica/server/packages/views/platform/local-directory.ts)                               | 0–2317 / 2317     | 70   | 0006:0–2317                    | `5df86aaaf78fad5a8dde367bddb54361356f1fee62acbcc92ce25d5f72454853` |
| [packages/views/platform/local-voice.ts](C:/Users/Administrator/.multica/server/packages/views/platform/local-voice.ts)                                       | 0–2122 / 2122     | 47   | 0006:0–2122                    | `d2cd39137b1efcbb2dee185791d53b5da52905f534893434ea97eb6d74311a11` |
| [packages/views/platform/open-external.ts](C:/Users/Administrator/.multica/server/packages/views/platform/open-external.ts)                                   | 0–1669 / 1669     | 40   | 0006:0–1669                    | `b3bc76c028d87e9610d5a2deeedbc09ff9296dcef0ff6f6d66dada31acafe5c8` |
| [packages/views/platform/scroll-restoration.test.tsx](C:/Users/Administrator/.multica/server/packages/views/platform/scroll-restoration.test.tsx)             | 0–7505 / 7505     | 234  | 0006:0–7505                    | `66e2a1e295fd5002efe446136c10326ce441911718804b78fed94a251f8f74a4` |
| [packages/views/platform/scroll-restoration.tsx](C:/Users/Administrator/.multica/server/packages/views/platform/scroll-restoration.tsx)                       | 0–11490 / 11490   | 293  | 0006:0–5744；0007:5744–11490   | `2e60247fbecc00c67d540a1bf14a1fccfd897c1502734e55c841fab70b9f161a` |
| [packages/views/platform/theme-folder.ts](C:/Users/Administrator/.multica/server/packages/views/platform/theme-folder.ts)                                     | 0–1190 / 1190     | 31   | 0007:0–1190                    | `608e966462940f1d1ae6f7c8a090adc6f1b8c52a1cd648a8a5f78482167cc618` |
| [packages/views/platform/use-desktop-unread-badge.test.tsx](C:/Users/Administrator/.multica/server/packages/views/platform/use-desktop-unread-badge.test.tsx) | 0–2310 / 2310     | 42   | 0007:0–2310                    | `a76b3925629d6829ade9b9ffa7203c836317034ab6a8a80f9a5cf77b2ed7e36f` |
| [packages/views/platform/use-desktop-unread-badge.ts](C:/Users/Administrator/.multica/server/packages/views/platform/use-desktop-unread-badge.ts)             | 0–1323 / 1323     | 32   | 0007:0–1323                    | `6724e742e66c01bfa32ef140e37616935137086d63023f761397e7302782f8d1` |
| [packages/views/platform/use-immersive-mode.ts](C:/Users/Administrator/.multica/server/packages/views/platform/use-immersive-mode.ts)                         | 0–1234 / 1234     | 34   | 0007:0–1234                    | `2f5f8994ddb132a72fbaaffed0dffc334a58e446bc3048763f88c7664b6785a0` |
| [packages/views/platform/use-local-daemon-status.ts](C:/Users/Administrator/.multica/server/packages/views/platform/use-local-daemon-status.ts)               | 0–2482 / 2482     | 84   | 0007:0–2482                    | `74dcbafcaea6f86b11f64ada83625fb150aac7f58f8f442e1865e328f6bc17bd` |
| [packages/views/platform/window-title-bar.tsx](C:/Users/Administrator/.multica/server/packages/views/platform/window-title-bar.tsx)                           | 0–1603 / 1603     | 50   | 0007:0–1603                    | `f51e0ca14753c6d243d5e6471d2741d80f35cbc478cf16c2564b590f9c4eff87` |

<!-- PERSONAL_LEDGER_END -->
