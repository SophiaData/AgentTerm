# Multica Search 源码实现参考（lane-search）

## 阅读状态与证据边界

- 源根：C:/Users/Administrator/.multica/server
- 固定提交：35b54a3742bb51bdf5ffa688655367ec98044862
- 范围：packages/core/search/ 与 packages/views/search/
- 个人账本：E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/lane-search/manifest.json
- 阅读结果：34/34 个文本文件全部 ack，274942/274942 字符；无 pending，无截断批次，未以 hash、索引或摘要抵扣正文。
- 本文只记录源码阅读，没有修改 Multica 产品代码，没有运行测试、CLI 业务、部署或消息发送，没有读取凭据或范围外依赖源码。
- 文中的“调用链”只把范围内真实发生的 import/调用写成确定事实。范围外模块只标为待主控分配的依赖边界，不推断其内部实现。

## 模块总览

Search 模块是命令面板（⌘K）与其检索数据的组合：

1. core/search/cancelled-rank.ts 只负责跨 issue/project 的结果稳定分区、cancelled/closed 降权和直接命中豁免；对应测试在 cancelled-rank.test.ts。
2. views/search/search-command.tsx 是入口壳，持有 Dialog、页栈、根/子页查询、键盘 intent 和高度动画。
3. use-root-model.ts 汇总上下文命令、全局命令、导航页、本地对象、本地/服务端 issue、project、doc 与 recent，并计算 best match、cancelled 分组和 hand-to-agent 种子。
4. commands/、pages/ 把根命中转成真实动作或二级选择页。
5. rows.tsx、result-rows.tsx 统一面板行、组标题、状态、摘要、checkmark 和尺寸。
6. register-context.ts 把当前页面对象注册为 CommandBarContext，并记录 project/agent/autopilot 最近访问。
7. use-server-search.ts、use-object-search.ts、use-doc-search.ts、use-recent-items.ts、use-actor-directory.ts 构成搜索的数据层。

## Core Search：cancelled 跨类型排序

### 入口与调用链

- partitionAggregatedSearchResults({ issues, projects, query }) 是 Core Search 的聚合入口。
- use-root-model.ts 在每次模型计算时调用它，输入是 useServerSearch 保留的“当前结果所回答的 query”。用户继续输入但新结果尚未回来时，分区仍对应旧结果集。
- root-view.tsx 先渲染 liveProjects、liveIssues，最后把 cancelledProjects 与 cancelledIssues 合成一个 trailing Cancelled 组。
- isIssueDirectHit、isProjectDirectHit、parseSearchQueryNumber、partitionStable 都被实现文件导出；测试直接覆盖。

### 状态、数据和算法

- 查询先 trim。MUL-123、V2-12 形式和裸正整数可解析成目标 issue number；0、负号、后缀字符、双横线、无数字等均不命中。
- issue 直接命中：显式 number 优先；缺失时从 identifier 派生；identifier 本身大小写不敏感精确匹配；完整 title 大小写不敏感精确匹配。
- project 直接命中只看完整 title。直接命中的 cancelled/closed 行豁免降权。
- issue 的降权条件是 issueBehavesAs(issue, "closed")，因此 cancelled 类别中的自定义状态也能降权；project 仍是显式 status === "cancelled"。
- partitionStable 保持每类原始相对顺序。最终渲染顺序必须是：live projects → live issues → cancelled projects → cancelled issues。
- 分区必须先于截断，否则某一类 cancelled 行会占用另一类的 live 名额。

### 失败、恢复和边界

- 该层无 I/O、无缓存和重试，不会失败；边界主要由输入解析和状态类别决定。
- 客户端 exact title 使用原始字符串，而服务端 documented tier-1 路径会 escape LIKE；含 _ 或 % 的 title 在服务端可能不算 direct hit，但客户端豁免只会把行保留在 live 侧。
- done 不是 closed 类别，因此仍算 live；只有 cancelled、closed 类别的 issue 进入 trailing 降权组。

### 权限、性能和 AgentTerm 对齐要求

- 这一层不判断用户权限，所有 issue/project 都按传入结果处理。
- 复杂度是 O(issue 数 + project 数)；数组只遍历一次，无二次排序。
- AgentTerm 若实现联合搜索，必须复用“先分区、后截断”的顺序、直接命中豁免和稳定相对顺序。

### 测试断言

cancelled-rank.test.ts 覆盖：合法/非法 identifier、裸数字、显式 number 优先、@mention 无 number 时派生、完整 title 才命中、stable partition、跨类型 cancelled 降权、done 保持 live、direct hit 豁免和 hasCancelled。以上测试仅阅读，没有运行。

## 命令面板壳层：SearchCommand

### 入口与调用链

index.ts 只导出 SearchCommand。真实范围链是 SearchCommand → Base UI Dialog → PaletteBody → PaletteFrame → RootView 或 PageView → PaletteFooter。PaletteApi 提供 push、close、navigate、openHostDialog；PaletteHostDialogs 位于 Dialog 外，因此面板关闭后仍能显示确认框或表单。

### UI 层级与尺寸

- Dialog 顶部固定 20%，取消默认 translateY，圆角 rounded-xl，桌面最大宽度 640px，关闭按钮隐藏。
- Dialog 标题和描述放在 sr-only header，保证可访问名称。
- Command 容器是 flex size-full flex-col，rounded-xl，popover 背景。
- 输入区 border-b、px-4 py-3、内部 gap 8px；Search icon 16px；输入文本 text-body；Escape keycap 在窄屏隐藏、sm 以上显示。
- 面包屑 chip 最大宽度 160px，圆角 6px，px-1.5 py-0.5，caption；chevron 12px；页切换淡入并水平移动 10px，时长 0.14 秒。
- 结果列表 max-h-[min(440px,55vh)]、纵向滚动、横向隐藏、py-1；高度变化 140ms，缓动 cubic-bezier(0.23,1,0.32,1)。
- Footer 固定为 Command 最后一行。

### 状态与数据流

- open 来自 useSearchStore。SearchCommand 始终构造 Dialog；PaletteBody 以 workspace slug 为 key，切换 workspace 时清空 query、选择、页栈和 pending search。
- PaletteBody 持有 stack 与 pageQuery；PaletteFrame 持有根 rawQuery、cmdk selected、input/list/content refs。
- current = stack.at(-1)。有子页时 input 使用 pageQuery，否则使用 rawQuery。
- 深度变化会记录方向并清空 selected，避免上一页 row value 继续主导 cmdk 选择。
- 点击和 Enter 的修饰键在 capture 阶段写成一次 intent。navigate 关闭面板并消费 intent；新标签打开时不执行本 tab 的 onNavigateInPlace，消费后立即重置为 push。
- useRootModel(rawQuery, contexts, { active: true }) 只在 Body mounted 时运行；关闭退出帧仍保持模型，避免列表闪空。

### 失败、恢复和性能边界

- Escape 用 document capture 阶段一次关闭，避免 Base UI 与 cmdk 二次处理。
- Home/End 在 input 层 stopPropagation，恢复文本光标；其他键继续交给 cmdk 导航。
- 子页空 query 时 Backspace 退栈；有 query 时先清字符，清空后再按一次才退栈。
- 列表高度由 ResizeObserver 根据未被 transform 缩放的 offsetHeight 计算，并 clamp 到 CSS max-height。初次打开不动画，退出时不收缩，reduced-motion 完全禁用动态高度。
- 页切换重置 scrollTop，并把输入光标放到末尾。

### AgentTerm 对齐要求

必须区分根查询与子页查询；命令子页入栈；根 query 始终是全局搜索；当前对象只通过上下文组体现。

### 测试断言

- 单次 Escape 立即关闭。
- Home/End 只移动输入光标，不劫持 first/last 选择。
- Cmd-click 和 Cmd+Enter 通过 window.open(..., "_blank", "noopener,noreferrer") 打开；in-place push 不执行。
- 废弃的 cmd-click intent 不会污染之后普通 click。
- 子页打开后默认选第一行，返回根后恢复根第一行；子页 Backspace 先清 filter 再返回。
- workspace slug 变化后整个 Body 重建，避免携带旧 workspace 查询。

以上测试仅阅读，没有运行。

## 行、分组、高亮与 Footer

### UI 尺寸和真实链路

- Group px-2 py-1。heading 使用 cmdk Group.heading，自动形成 [cmdk-group-heading] 和 aria-labelledby；heading gap-1.5、px-2、pt-1.5、pb-1、caption、中等字重、muted。
- 普通行 gap-2.5、rounded-md、px-2、py-1、text-body；最小高度 var(--issue-row-height)；selected 使用 accent；disabled 半透明并禁 pointer events；transition 100ms。
- 标准 icon 16px；RowHint caption、右对齐、不收缩；checkmark 16px。
- Project/Issue 首行至少 28px。摘要行 gap-2、pl-[26px]，caption 单行 truncate；issue 摘要 icon 12px。
- issue 状态 icon 16px；identifier caption；label 色点 10px；workspace unread 点 8px。
- Footer border-t、px-3 py-2、gap-4、caption；根模式提示 navigate/select/Cmd+Enter 和 >/#/@；子页提示 Backspace 返回。
- RootView、PageView、各命令组都经 PaletteGroup、CommandRow、IssueResultRow、ProjectResultRow、ActorRow、ObjectRow 输出 cmdk rows。
- CommandRow 遇 command.page 调 palette.push；否则先 close 再 run。page/view 导航走 palette.navigate。
- HighlightText 高亮 label，stripMentionMarkdown 清洗 snippet。

### 边界与对齐要求

- CommandRow 把 group id 加进 cmdk value。当前 issue 和 selected issues 同时存在时，只按 command id 会发生 Enter 执行错组；scope 保证值唯一。
- CommandGroupView 不渲染空组。
- RowCheck 有可见 label 时暴露给辅助技术，仅装饰时 aria-hidden。
- HighlightText 先高亮完整 trimmed query，再补各空白分词；特殊正则字符转义，大小写不敏感。
- scoreRow 对可见 label 任意位置匹配；hidden keywords 只 prefix。因此输入 s 不能经 hidden notifications 意外显示 Inbox。
- pinyin 只在 30 分档；scope parser 只认首字符：> commands、# issues、@ people。
- AgentTerm 应保留统一 row height、caption 副信息、单行截断和 selected/disabled；子菜单必须 group/id 唯一；隐藏 keyword 只 prefix。

### 测试断言

CommandInput 测试断言 Home/End 不冒泡到 cmdk 但调用 caller，ArrowDown 照常冒泡。SearchCommand 测试断言页面 label 可映射不同 route segment、新标签不 push、scope 限制对象与请求、长主题名 truncate。以上测试仅阅读，没有运行。

## RootModel：组合、评分和结果门控

### 入口和顺序

useRootModel(rawQuery, contexts, { active })：

1. parseScope 得 scope/text，lowercase 得 q。
2. CommandBar context 按 kind 取最新注册项，构造 issue/selection target，并调用 issue、project、agent、autopilot、inbox、chat 上下文命令 hook 与 global command hook。
3. 输入可搜索时调用 useServerSearch；all scope 再调 useDocSearch；非 issues/commands scope 调 useObjectSearch；空 query 调 useRecentItems。
4. WORKSPACE_PAGES 总表映射为导航页；docs 受 feature flag、apps 受 composio available 控制。
5. partitionAggregatedSearchResults 分区服务端结果；mergeDocHits 合并本地标题和远端正文命中；再计算 best match、hasResults、hand-to-agent。
6. RootView 把各来源转成 RankedGroup 并排序、渲染。

### 页面与命令规则

- 空 all query：上下文组只展示 primary 命令；无 context 时测试断言只有 new-issue 与 chat-with-agent。
- 空 commands scope：展示完整上下文组和完整全局命令。
- 非空 all/commands：上下文组、全局命令、导航页按 scoreRow 评分。
- 空 issues/people scope：只显示相关上下文和提示。
- PAGE_KEYWORDS 是 total Record，新增 WorkspacePageKey 无 keyword 会类型失败。导航页从 WORKSPACE_PAGES 派生，与 sidebar/tab 同源。

### 评分和 best match

- 文本分档 exact 100、prefix 80、词首 60、substring 40、pinyin 30；hidden keyword prefix 25。
- server issue identifier exact 100；其它 title 按 scoreText，snippet-only 至少 10。
- server project 同理，title 分数或最低 10。
- context group 在 RootView 排序时加 5；同分跨类型顺序为 context → pages → views → commands → agents → squads → members → projects → docs → issues → autopilots → chats → skills → workspaces。
- best match 只考虑 agent/squad/member 与 qualified project；必须达到 80 且不低于 live issue 最高分，project best 要求非 stale。
- 选中对象从普通组剔除，进入 Best match + Actions 组。agent 可 chat/指派；squad/member 可在 issue target 存在时指派；project 可新 issue，但归档或 guest 时不能。

### 陈旧结果、恢复和 hand-to-agent

- server rows 携带 results.query；stale = results.query !== 当前 trimmed query。
- stale row 继续绘制但 disabled；Enter/click 不可执行；hand-to-agent 也 disabled。新请求失败时清空当前 query 结果。
- doc 旧 query 行可绘制但 disabled，且不给新 title 命中借用旧 snippet。
- 输入时保留旧列表，只有完全没有内容才显示 spinner。
- hand-to-agent 只在 all scope、有查询、非 guest 时出现；固定最后，无其它命中时是默认 Enter 行；只打开预填 quick-create-issue，不直接创建或运行。
- seed 包含原文；当前 project context 优先给 project_id；当前 open issue 再带 parent id/identifier。

### 权限、性能和测试

- guest 不新建 issue、不把工作交给 agent、不取 autopilot/skill/doc；recent 中旧 autopilot 也不查询。
- object lists 只在输入后加载；recent 受 open 门控；慢 doc 不阻塞 issue/project。
- 测试断言 agent/member exact best match、workspace 组和未读点、view active sync、context 命令顺序、scope API 隔离、localized project status、cancelled 实际 DOM 顺序、stale Enter/click 禁止。以上测试仅阅读，没有运行。

## 数据层：server、object、actor、doc、recent

### Server search

- useServerSearch 每次清除旧 debounce、abort 旧请求。
- 本地 index ready 时 delay 0ms；否则 300ms。空 query 不发请求。
- 并发请求 issue 与 optional project：issue limit 20、include_closed true；project limit 10、include_closed true、include_archived true。
- Promise.all 成功才一起更新；任一失败则当前 query 返回空 issue/project。
- 返回 results、isLoading、stale；消费者按 answered query 区分新鲜度。

### Object search / actor directory

- views/autopilots/chats/skills/doc tree 只在 palette open 且 query 非空后启用；workspace list 读 sidebar 已有 account cache。
- guest 不启用 autopilot、skill、doc tree；archived autopilot/chat 过滤；空 title doc 过滤。
- limit：agent 8、squad 5、member 10、view 8、autopilot 5、chat 5、skill 5、doc 6、workspace 50。
- member 名称走通用分数；email 包含 40；长度至少 3 时 role prefix 25、people/team alias prefix 20。
- workspace 名称/alias 打分，slug 包含 40；排除当前 workspace，稳定保留 server created_at 顺序。
- actor directory 并行取 agents/squads/members/runtimes/presence；归档的 agent/squad 排除。
- agent assignable = canAssignAgentToIssue.allowed && isAgentRuntimeBound；squad assignable 取决于 leader。

### Doc / recent

- doc 永远走 server，debounce 300ms，最终 query、limit 10、AbortSignal；cleanup 先 clear timer 再 abort。
- mergeDocHits 保留本地 title hit；server 同 id 只借 snippet，不重复；server-only content hit 追加并补 folder。
- recent 最多 8 条，按 visitedAt 跨 issue/project/agent/autopilot 倒序。
- issue useQueries 和 project/agent/autopilot 查询全部受 open 门控；每种 visit 只在实际存在时启用 list query。
- 不存在或尚未加载的 recent 不显示；agent/autopilot 过滤 archived；guest 不请求 autopilot。
- 该门控避免 palette 整个 session 挂载时在冷启动产生最多 20 个 issue detail 请求。

### 失败、权限、对齐和测试

- 异步链必须 abort 旧请求；旧数据可绘制但不能操作；失败清空当前 query。
- 列表查询按 UI 可见性和权限 enabled；guest 权限同时影响命令和 API 请求。
- AgentTerm 应对齐 request budget、enabled gate、answered-query 标签、stable rank limits。
- doc 测试断言：远端 doc pending 时 local issue 立即返回；300ms burst 只请求最终 query；disabled 不发请求。
- merge 测试断言 server content 在 local title 后去重，旧 query 行 stale 且不借摘要。
- visibility 测试断言关闭 palette 与 sidebar 共享 inbox query，后台三次 invalidate 不单独请求，焦点恢复合并刷新一次。

以上测试仅阅读，没有运行。

## 上下文命令与真实写路径

### 命令入口和上下文

- global-commands.tsx：新建 issue/project/autopilot、agent chat、inbox 全已读/归档、theme、feedback。
- context-commands.tsx：project、agent、autopilot、inbox、chat 当前对象动作。
- issue-commands.tsx：single/batch IssueTarget 的真实动作。
- register-context.ts：注册上下文和 recent visit。
- Project：非 guest 有改状态/新 issue；所有人可 pin/unpin、复制 shareable project link。
- Agent：archived 无组；chat/assign/new issue 先查 assignable 和 runtime bound，不允许时 toast；pin/settings 仍可用。
- Autopilot：archived 或 can_write false 无组；active 才 run-now，toggle active↔paused。
- Inbox：archive；已读项可 mark unread。
- Chat：archived 无组；可选 project、pin、archive。
- Guest member-only 集合删除 new issue、chat with agent、new project、new autopilot。

### Issue 动作

- single/batch 共同：状态、负责人、优先级、标签、截止日、项目、父任务。
- single：active quick action、copy link、取消 active task、无 active 时 retry 最后可重试 task、创建 sub issue、subscribe、pin、copy identifier、fold/unfold comments、符合删除权时删除。
- batch：所有目标可删时批量删除。
- active task 状态：queued、dispatched、waiting_local_directory、deferred、running。
- retry 先 canRetryRun；invocation_not_allowed 翻译成权限阻断文案。
- fold/unfold 用 ensureQueryData 加载 timeline；失败静默。
- guest allowlist：copy link、copy identifier、pin、subscribe、fold/unfold comments；不请求 tasks 或 quick action。

### 失败恢复和权限

- palette 选值后通常先 close，再用 mutateAsync().then/catch；不能依赖已卸载 hook 的 per-call callback。
- single revision_conflict 显示冲突文案；batch 用 useBatchResultToast。
- 单 issue agent 指派或 workflow handoff 先开 confirm。
- batch agent/squad 指派只要不是全部 backlog，就先展示 run fan-out confirm。
- host dialog 用 retained state + sessionKey 保持退出动画期内容。
- 隐藏按钮时也要通过 query enabled 禁止不必要/不允许的请求。

### 测试断言

- issue 写失败即使 hook 已卸载仍 toast。
- agent 指派打开 issue-run-confirm，不直接 update。
- current issue 命令顺序、面包屑、默认选择、priority update、copy clipboard、fold/unfold resolved roots。
- batch priority 一次 batchUpdateIssues；agent fan-out 不直接写。
- preview issue + selected issues 的 cmdk value 唯一，pointer-select + Enter 命中正确组。
- Delete 只对 creator 且非 guest；guest 只剩 allowlist；注销 context 后命令消失。

以上测试仅阅读，没有运行。

## 二级页面

PageView 穷举 12 种 page：issue-status、issue-assignee、issue-priority、issue-labels、issue-due-date、issue-project、issue-parent、issue-quick-action、theme、project-status、agent-assign-issue、chat-project。

- Status：single 用 project workflow；同 project batch 用 shared workflow；跨 project 用状态交集。single 触发 handoff 时打开 issue-workflow-handoff。
- Priority：固定显示顺序，写 priority，共同当前值显示 check。
- Assignee：先列 unassigned；只列 assignable agent/squad；agent online→unstable→offline；member 按 name/email 搜索。
- Labels：批量整组 add/remove，部分已有显示 n/total；single 使用 attach/detach。
- Due date：today、tomorrow、+7 days；任一已有 due 时显示 clear。
- Project：排除 cancelled，除非当前；提供 no project。
- Parent：排除自身；server issue search；有 parent 且 query 空时提供 remove；stale disabled。
- Quick action：只列 active，显示 runner，选择后 useQuickActionRunner。
- Theme：Light/Dark/System 和 color themes；current check；未安装主题回退 Default。
- Project status：按 status order、本地 labels，异步错误 toast。
- Agent assign issue：先提供新 issue；选择已有 issue 时先 fetch 最新 detail，再跑 runConfirmIntent。
- Chat project：排除 cancelled 除非当前；可解绑/改绑。

失败和性能边界：所有页面选择后先关 palette，异步失败 toast；stale server 结果不可选；assignee 复用 actor directory 单次 pass。

AgentTerm 对齐要求：每页要有 current/common 值、空态、只显示允许候选项，并复用 run-confirm gate。

测试断言包括 theme group/value/current check/中文 keyword/default fallback/Backspace；batch priority；agent fan-out；context submenu 面包屑和返回。以上测试仅阅读，没有运行。

## 类型和上下文注册

- IssueTarget 是 single 或 batch；batch 携带 clearSelection。
- PalettePage 有 12 个 page payload；PaletteStackEntry 是 page + crumbs。
- PaletteCommand 有 id、label、icon，可选 hidden keywords、shortcut、hint、trailing、page、crumb、run、primary、destructive。
- PaletteCommandGroup 是 id、heading、commands。
- PaletteHostDialog 是 cancel-run、batch-delete、new-autopilot。
- useRegisterCommandBarContext 用 useId token 注册/注销；context 必须由调用方 memoize，否则每次渲染重注册。
- project/agent/autopilot 注册时同时写 recent visit；issue/selection/inbox/chat 不写。
- cleanup 保证卸载 unregister；usePalette 不在 provider 内时抛明确错误。
- 同一 kind 的 CommandBar context 取最新注册项；多个 issue/selection 可并存，所以 action target 与 cmdk value 必须区分。

## 范围内跨文件调用链

- 根搜索：SearchCommand → useRootModel → parseScope/scoreRow/scoreText、context/global command hooks、useServerSearch、useDocSearch、useObjectSearch、useRecentItems、partitionAggregatedSearchResults、mergeDocHits → RootView → row/command components → PaletteApi action。
- 子页：CommandRow 检测 page → PaletteApi.push → PaletteFrame.PageView → issue/other page → useIssueTargetWriter 或 domain mutation/openHostDialog → PaletteHostDialogs。
- 上下文：useRegisterCommandBarContext → CommandBar store → selectCommandBarContexts → useRootModel → command groups → RootView → action。
- 新鲜度：input change → hook cleanup abort/timeout → debounced search → answered-query result → stale 比较 → disabled row → replacement 或 failure empty。
- recent：page register → recent visit store → palette open + empty query → recent selector → lazy queries → visitedAt merge/sort/limit 8。

## AgentTerm 实现对齐清单

1. 当前页面上下文与全局 query 分开；输入框不承载 context chip。
2. object、server issue/project、docs、recent、commands、pages 作为独立数据源组合；一个慢源不能阻塞其它源。
3. 所有异步搜索给结果打 answered-query 标签；当前与 answered 不一致时保留显示但不可选择。
4. cancelled 联合分区必须在聚合层完成，先分区后限流/截断，direct hit 豁免。
5. best match 只提升 prefix 及更优结果。
6. 写动作先过 run/delete/cancel confirm；palette 卸载不能吞失败。
7. guest 和 runtime/assignment 权限同时过滤 UI 与 enabled 请求。
8. 新导航页来自共享注册表，不维护手写第二份。
9. 保留根/子页双 query、页栈、面包屑、Home/End、Backspace、一次 modifier intent。
10. 行高、图标、caption、截断、selected/disabled 统一。
11. recent 和输入后列表 lazy enabled。
12. Hand to agent 固定末行，只打开预填 create/confirm。

## 待主控分配的调用链文件

以下路径只从范围内 import 识别，未读取正文：

- 结果和数据类型：packages/core/types/api、packages/core/types、packages/core/api 的实际 schema/API method 边界。
- cancelled 状态类别：packages/core/issues/status-category、packages/core/issue-statuses/。
- 搜索索引：packages/core/search-index 的 isLocalSearchReady/searchIssues/searchProjects/searchDocs。
- CommandBar/store：packages/core/command-bar 的 context、search、recent visit store/selectors。
- 写和权限：core issues mutations/queries/stores/use-issue-deletion、core permissions、core modals。
- 领域列表与 mutation：autopilots、chat、docs、inbox、issue views、labels、projects、quick-actions、runtimes、workspace queries。
- 导航：packages/core/paths、packages/views/navigation/、packages/views/issue-views/。
- UI：@multica/ui command/dialog/kbd/alert-dialog，以及 ActorAvatar、StatusIcon、PriorityIcon、ProjectIcon 的实际视觉尺寸。
- i18n：packages/views/locales/ 的 label、toast、空态、ARIA。

## 风险与待核对点

- 范围内 stale gate 覆盖主 issue/project、doc、parent、agent assign；范围外 cache/enabled 行为未读，不能断言所有路径都无多余请求。
- 当前 issue 与 selected issue 的 command value 已用 group scope 去重；范围外 context store 注册顺序和页面卸载时序仍需主控核对。
- ActorAvatar 的 sm/md 像素、Dialog 父容器约束、Base UI exit 时机不在范围内，这里只记录范围内 class 与语义。
- 测试断言明确，但本任务未运行，不声称单测通过、浏览器视觉通过或无障碍实测通过。

## 个人文件账本

本节由本 lane 的 manifest.json 生成，覆盖全部 34 个文件、完整字符范围、字节/行数与 SHA-256。

| 文件                                                     |  已读字符范围 | bytes | lines | SHA-256                                                          |
| -------------------------------------------------------- | ------------: | ----: | ----: | ---------------------------------------------------------------- |
| packages/core/search/cancelled-rank.test.ts              |   0:6993/6993 |  6993 |   174 | c886f10feccdfca8c345fa4df13b2ec5bcd53dc81316304a07b08d2b24d79932 |
| packages/core/search/cancelled-rank.ts                   |   0:6415/6415 |  6429 |   175 | 14baf585eebdde004647bb8139ac474a8f10fe13dffc0fed26c2ad6d87f43555 |
| packages/views/search/command-input.test.tsx             |   0:2251/2251 |  2255 |    54 | 6f391bbe87b6fa35583f013341c87254c80e198b9a1f74022670feedc3060210 |
| packages/views/search/commands/context-commands.tsx      | 0:11693/11693 | 11797 |   324 | a71e57caf762e9f4e37ff61a3e865dbbedc353724a7b67ee93499658427adfd5 |
| packages/views/search/commands/context-heading.tsx       |     0:716/716 |   718 |    27 | 2e11d9d8cfccdfc4eb68d3dc76136c6761628ed9e227d9c33a232361c7d09605 |
| packages/views/search/commands/global-commands.tsx       |   0:6042/6042 |  6124 |   167 | 796c758ba65b9a87038ec2a6194afd31b7d31ff5a86e599fbebe8e3141a7cfd7 |
| packages/views/search/commands/issue-commands.tsx        | 0:13845/13845 | 13957 |   402 | efe1d4f5a1ccf8b2b7d6d9b1eb772e2813679b98a912efbecd2febe043a70f85 |
| packages/views/search/footer.tsx                         |   0:2624/2624 |  2624 |    77 | 7b0dcc65d9b5adf7a46895dc8879c601cd9b08c9d38ed410836bb4f124def4b2 |
| packages/views/search/highlight-text.tsx                 |   0:1642/1642 |  1642 |    50 | ca92363e65f5711fea1335bedc1389042ec1a41ea085ed9efd3e9dc36f114e0e |
| packages/views/search/host-dialogs.tsx                   |   0:5287/5287 |  5287 |   176 | bfa8a476418b6f19433bfb718ef849aad18a35a603f89e22c6055fb5f53400d5 |
| packages/views/search/index.ts                           |       0:51/51 |    51 |     1 | d76d21cbb3876dbefdc67c3a84a78cc04e4337b6e6bbc366f493cc3175fddaf6 |
| packages/views/search/issue-target.test.tsx              |   0:3696/3696 |  3700 |    96 | 6cc620b82cfeb345d9ce5ad3580e4df302698267e7f53d604b5dd6e46ea181df |
| packages/views/search/issue-target.ts                    |   0:4629/4629 |  4629 |   120 | 0bd2e90f9f17a78be1b4154678efb97da7550583d87f68c13925e586d2f7d161 |
| packages/views/search/matching.ts                        |   0:2463/2463 |  2472 |    64 | a88f6c128bd2e0ec9a5d3e7aa343b5d6b10bb6e0b50a5825856249491f019b62 |
| packages/views/search/merge-doc-hits.test.ts             |   0:1826/1826 |  1826 |    35 | 2aa11232f9df3fdca3d7a3356443a058f0d0fae7a1f5fb5ceb08459b17651b9b |
| packages/views/search/pages/issue-pages.tsx              | 0:22733/22733 | 22735 |   573 | 262516f4f2c3dded6f77b9bcc84ecdd5781a2f61640ab9ad3adb25d71be3fb11 |
| packages/views/search/pages/other-pages.tsx              | 0:11447/11447 | 11459 |   267 | 061c21b13c3a894c73416e5c0434368233e8eb4fdb46a0560ac86e11d0591d03 |
| packages/views/search/pages/page-view.tsx                |   0:1694/1694 |  1694 |    48 | 5e5d3d699d81f2c2d7017f181475d1853dd897c68b4884052def9fab2151ba90 |
| packages/views/search/palette-context.tsx                |     0:890/890 |   896 |    24 | 156c2503dffd114e745bfc5c21cca45b38bf36d0b881c6a23ed8ba928a472fcd |
| packages/views/search/register-context.ts                |   0:1779/1779 |  1779 |    54 | 5ee94beb31ed747cc5dcad87fca2d54bcf4068e3925115846d3dea1d9c8ae41a |
| packages/views/search/result-rows.tsx                    |   0:8522/8522 |  8526 |   280 | dddc67903bd45769300c9fe4ad2f54fcf379689e03af83d7a0f81b6ef750c921 |
| packages/views/search/root-view.tsx                      | 0:29773/29773 | 29779 |   845 | 9dc9ea4163eba3aadc0ca54eba715af85bb7885a6287b73e3996bde9c6a34a53 |
| packages/views/search/rows.tsx                           |   0:4291/4291 |  4291 |   114 | 725e997746efa8a8a25eb6ca228aa2c9d9e63fa4167d44974fab8ebd7b17c59e |
| packages/views/search/search-command.test.tsx            | 0:64842/64842 | 64892 |  1590 | f0ca01ccfa825d11a69d6b9560622ab5fb140cbac817272f31b0b8dd35cae366 |
| packages/views/search/search-command.tsx                 | 0:13991/13991 | 13995 |   369 | b793fbe2d91680ae3001e7ca52ac939b168c851d182d12ec2f66a7eddd8c4811 |
| packages/views/search/search-command.visibility.test.tsx |   0:3598/3598 |  3598 |    91 | 765ea36b24f8049c0032130b88833f9bf85b4c0ddd28b716a04efeea2f521ae1 |
| packages/views/search/types.ts                           |   0:2370/2370 |  2370 |    63 | 7cf6730c6d82c3c14044c8f262a39f258df6e8d8e1c5a0699b8641c3778302d1 |
| packages/views/search/use-actor-directory.ts             |   0:3197/3197 |  3197 |    75 | 76c71ba7b72fb342245bd0923cfae35d903b5a3dcd72f7d78fac802ee86dde0c |
| packages/views/search/use-doc-search.test.tsx            |   0:2668/2668 |  2668 |    64 | 95c373e814a98b841e6415fab281ffcebb246c6548474637d6982f8cc25fc3af |
| packages/views/search/use-doc-search.ts                  |   0:1585/1585 |  1585 |    49 | ec2e1fd9e7a63de2a530ae23ffdf511369ddcb6be7a01219dbf7fe3fc1a0a170 |
| packages/views/search/use-object-search.ts               |   0:7647/7647 |  7651 |   178 | b4dfd291219d86b1e1ebeb59639b61773b7f0cc4346b430ecb9b9834300ab4d0 |
| packages/views/search/use-recent-items.ts                |   0:3864/3864 |  3864 |    74 | 032c9bef606a420805b2aa8b8d604398e6895268e9217c90edbd1639f02ab7f7 |
| packages/views/search/use-root-model.ts                  | 0:16287/16287 | 16405 |   395 | e1b02ad1b4389e7e195d681a97441d8e2f5173f7502cc3d9970ca282fb34db11 |
| packages/views/search/use-server-search.ts               |   0:3591/3591 |  3599 |    88 | 685d91865ff35001c10dafc919275bad360db8f394a142ecf7d6267e9e6f4e1e |

- 个人账本 commit：35b54a3742bb51bdf5ffa688655367ec98044862
- 已完全确认：34/34，字符：274942/274942，pending：None
