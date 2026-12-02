# Multica 实现参考与 AgentTerm 对齐要求

> 2026-12-02：以下保留旧研究基线与阅读记录，不再作为全面复刻或继续全仓阅读的任务指令。当前核心研究见 [Multica/Orca 取舍](research/multica-orca-core.md)，产品范围见 [SPEC-AT-001](specs/agentterm-v1.md)。新设计不改变历史证据的适用提交。

## 使用边界与接续入口

用户要求界面、功能全面靠齐 Multica。2026-12-01最新允许“粗读也行”，阅读方式调整为**全仓按模块粗读、核心界面及任务执行/恢复链重点精读，先形成实现参考再改产品**。当前允许按独立写集并行使用子代理。本文件保存已读机制，粗读范围单独标注，不计入逐字账本；它不是实现完成、测试通过或用户验收声明。

- 源码根：`C:/Users/Administrator/.multica/server`，固定提交`35b54a3742bb51bdf5ffa688655367ec98044862`。下文路径均相对该根，符号名用于定位具体机制。
- 覆盖与证据边界：[全量阅读记录](multica-source-audit.md)。完整文件/偏移/哈希/每批说明在`backups/multica-source-read-20261201/manifest.json`，该账本不能代替本文件的设计解释。
- 当前主账本至0286：551个完整文本、6183600字符；全量9403文本、83510496字符尚未读完。含三轮支路217份文本，保留reader来源；粗读不增加全文ack。
- 当前唯一下一项：[任务状态](tasks.md#唯一下一项)。[实施清单](multica-alignment-plan.md)已把目标源码映射到P01–P26、R0–R6和A01–A12；仍须收齐R0的G01–G07研究缺口，再开始产品实施。此前4–8小时仅为形成参考的粗估，不是全面达标时间，也不当当前剩余工时承诺。
- 全量阅读期间仅更新资料与账本。AgentTerm现状和前轮实机差距见[对照记录](multica-parity.md)；下表“对齐要求”是后续要求，不代表当前代码已满足，也不冒充尚未核对的文件映射。

后续接手先读本节、模块规则、全量记录最新段及账本status。输出未完整看到不ack；源码基线变化要另行记录，不混入旧覆盖。每批新增结论都进入文档，不能只写“已读若干文件”。

新增参考分册：

- [平台层精读](multica-source-platform.md)：存储namespace、身份恢复、活动续期、通知桥、滚动恢复与宿主能力；[权限/工作区/状态精读](multica-source-workspace-permissions.md)：角色/资源权限、权威快照、状态目录和失败收敛。主线程核账本并阅读关键机制，源码reader仍为各子代理。
- [平台外壳、组件与设施粗读](multica-coarse-platform.md)：已记录108份参考文件的实际行段/SHA及2份AgentTerm对应源码；含导航、桌面故障/退出/更新、执行器状态动作、表单/附件、协作合并、插件示例和测试设施。后补44份不计全文ack；仍有外围家族待读，不能把模块粗读等同全部文件精读。
- [前端业务粗读](multica-coarse-frontend.md)、[服务端粗读](multica-coarse-backend.md)：本批已冻结交接，分别有116组和87家族地图；文档内“仅索引/待读”不能视为实现参考已闭合。[前端写入补充](multica-coarse-frontend-supplement.md)另补11份正文关键段和1份定位文件，保留12项后续验收及未读依赖；不更改原冻结证据或全文ack。
- [审核链补充](multica-coarse-review-supplement.md)：另有11份正文关键段和1份仅定位、27条记录，已核固定HEAD/工作树SHA与冻结产物。handoff预览不签发批准；run完成、PR合并同步、checks快照和人工授权是不同事实。实际采用AgentTerm原有版本绑定审批；剩余reviewer调用方/SQL/GraphQL边界见清单G02。
- 上条冻结报告的“GraphQL”名称由[检查快照后补](multica-source-check-snapshots.md)修正为REST；主线程已查看snapshot.go与client.go的指定行段，分页及Decided已有依据。Decided可含失败/无检查/合并冲突，不是审核或上线通过。仍缺全部reviewer调用方与部分SQL/提交后补偿；粗读不增加全文ack。

## 1. 页面结构与尺寸

| 源码                                                         | 已读机制                                                                 | AgentTerm对齐要求                                                          |
| ------------------------------------------------------------ | ------------------------------------------------------------------------ | -------------------------------------------------------------------------- |
| `packages/views/layout/dashboard-layout.tsx`、`app-rail.tsx` | 56px应用栏；空间面板与正文同一画布，细线划分；各空间保留导航位置         | 全局工作、团队、聊天、自动化与任务正文层次一致，不把业务主流程塞回设置抽屉 |
| `packages/ui/components/ui/sidebar.tsx`                      | 导航列默认280px、范围200–320；列表列默认320px、范围280–480，分别保存     | 导航与列表尺寸独立；源码默认值与用户拖后的实机宽度分别记                   |
| `packages/views/layout/panel-nav.tsx`                        | 页头48px、导航行32px；共享PanelBody滚动；Disclosure退场inert并在结束卸载 | 宽窄布局、焦点、退场点击、减少动画一起实现，不能只对齐截图                 |
| `packages/views/layout/reading-column.ts`                    | 阅读区`clamp(56rem,70cqi,70rem)`                                         | 标题、描述、动态、评论输入共用正文边缘                                     |
| `packages/views/layout/panels/sidebar-tree.tsx`              | 子任务行26px；状态与链接分离；按需状态菜单；显式定位等待展开后滚动       | 紧凑信息密度、状态交互和导航互不抢点击；普通开详情不擅自展开项目           |
| `packages/views/inbox/components/inbox-page.tsx`             | 桌面主区只详情，列表由工作栏提供；窄屏列表/详情切换                      | 详情只有一个实际滚动容器；加载、错误、找不到与正常状态都有返回入口         |

实机尺寸仍以同窗口截图/DOM核对为准。旧版截图、jsdom人工尺寸和上述源码常量不能合并宣称新AgentTerm已视觉达标。

## 2. 工作导航、项目与保存视图

源码：`packages/views/layout/panels/{work-panel,work-tree,sidebar-tree,views-section,pinned-section}.tsx`；`packages/core/issues/sidebar-list.ts`；`packages/core/issues/stores/{sidebar-tree-store,sidebar-kept-store}.ts`。

1. 同一任务可以从项目、收藏、收件箱、保存视图进入。高亮绑定实际来源，异步路由抵达前保留旧选择；修饰键开新页不改变原页状态。
2. 完成/转派令当前任务不再匹配列表时，保留原位置直到切走；删除任务清详情后不保留。显式换筛选、任务自身变化、用户离开是不同事件。
3. 默认5行，继续展示每次加10。列表依赖未加载、依赖失败、明确无匹配、成功空结果分开。计数独立facets查询；项目`issue_count-done_count`并不等于筛选后可见行数。
4. “无项目”是可展开分组，新建明确传`project_id:null`；项目中新建传真实ID。旧草稿不可暗中决定新任务归属。
5. 目录归属能力由扩展提供；5px拖动门槛、松手click抑制、手动排序、隐藏项目顺序保存共同构成拖拽规则。移出收藏与删除对象分开。
6. 收藏只有明确404才自动取消一次；500等失败不视为删除。拖拽时冻结本地列表，实时事件不能移动正在操作的对象。
7. `useIssueInTree`只监听相关sidebar查询与保留任务detail，不对任意缓存事件全扫。

对齐时按“同任务多入口→选中来源→打开/返回→任务退出筛选→删除/故障”的完整路径逐项核对，不只验一张列表截图。

## 3. 偏好与工作区隔离

源码：`packages/core/issue-views/preferences.ts`、`packages/core/issues/sidebar-project-prefs.ts`、`packages/views/layout/panels/sidebar-settings.tsx`。

- 用户偏好在服务端整份保存。未加载服务副本前禁止整文覆盖；首次保存前可沿用旧设备值。按query scope串行写，排队请求携带原workspace slug，最后一笔结束才刷新，防旧响应盖新值。
- 失败回滚有previous才发生，不可把“有回滚代码”表述为所有失败都不会残留。展开状态按workspace在设备保存，hydrate从初值合并；临时locate不持久化。
- compact新默认与旧用户偏好分别迁移。设置弹层320px、分组排布；任务筛选、显示密度、计数、收藏分别管理。
- 通知类型开关是服务投递偏好，不是当前列表过滤；重新打开不会补回静音期间没投递的通知。

后续AgentTerm存储设计必须标明每项属于账户、项目、设备、窗口还是瞬时状态，避免一个全局对象承载所有偏好。

## 4. 收件箱的数据流

源码：`packages/core/inbox/{group,filters,queries,mutations,ws-updaters,open-row,selection-store}.ts`；`packages/views/inbox/components/inbox-page.tsx`。

```text
服务通知/实时事件
  → 取消可能过期的在途读取 → 标记失效并重读
  → 全部通知按Issue分组（无Issue按通知ID）
  → 先匹配通知条件，再匹配Issue字段
  → 每组最新匹配项呈现；独立选评论/失败run定位锚点
  → 当前选择、来源列表与保留原因
  → IssueDetail或普通通知正文

用户动作 → 共用处理器 → 服务写入
  → 列表按动作乐观变更/失败回滚或等待成功
  → 服务确认后刷新账号级未读摘要
  → 前进/撤销/原位置保留（由动作性质决定）
```

`useInboxUnreadCount`读服务摘要，不能从当前一页列表重算全局数量。列表与摘要是独立请求，需要处理首次请求的旧响应晚到；不能只处理已有cache的刷新。

| 行为        | 已读规则                                                                            | 后续对齐检查                                                        |
| ----------- | ----------------------------------------------------------------------------------- | ------------------------------------------------------------------- |
| 显示与定位  | 最新匹配通知做行；定位最早未读评论/失败run；reaction次优先，app request保留独立目标 | 标题、未读状态、点入定位必须各用正确来源                            |
| 标已读/未读 | 已读覆盖目标及同Issue活跃兄弟；未读只目标                                           | 手动标未读不被自动已读立即撤销，离开后释放guard                     |
| 筛选        | 同维OR、跨维AND；否定按维度；无Issue不匹配Issue字段                                 | 当前行pin只穿透已读或Agent自己的维度；不能越过显式业务筛选          |
| 服务能力    | omitted与null不同；空列表unknown；所有行有字段才支持                                | 不用版本猜能力，不让一次patch伪造支持；未知筛选休眠并保留语义       |
| 保留当前行  | 外部归档/延后/字段变化保留原位置与原因；本人处理前进                                | 界面说明为何停留，settled状态不再提供无效动作                       |
| 归档/恢复   | 整Issue组；恢复保留read状态                                                         | 失败回滚与来源列表一致，不造成另一tab状态矛盾                       |
| 退订与撤销  | 先退订成功再归档；撤销恢复原订阅来源                                                | 不以新manual订阅冒充原关系恢复；subtree范围单独处理                 |
| 删除        | 服务成功后清理；打断旧读取则补读                                                    | 不等WS回声，旧响应不得复活已删行；任务删除后不再archive已不存在通知 |
| 分页/深链   | 失败保留旧页、重试原cursor；target lookup找离页项                                   | 不强拉全量页；空查结果要区分filtered和missing                       |
| 请求失败    | 首次失败显示错误重试；已有数据刷新失败保留旧行                                      | 不能把失败、重试等待、被筛空包装成“没有任务”                        |

已读边界：批量撤销只掌握本地启动快照ID；并发新通知未必被撤回。`inboxFacetCounts`没有显式复制延后排除，需调用方保证输入。不要把这些限制抄成更强的保证。

## 5. 收件箱页面与任务详情衔接

源码：`packages/views/inbox/components/inbox-page.tsx`及同目录全部组件、hook与测试已读；具体覆盖见阅读记录0166–0189。

- URL变化在同次render同步selection，避免effect作用旧任务。桌面侧栏切tab可保留正文；窄屏整页切tab清selection，返回文字指向原来源。
- 点击先更新高亮与URL，`useDeferredValue`让昂贵详情随后渲染，旧正文短暂保留，外壳有导航进度提示。
- 详情按Issue ID挂载而不是每条通知ID；新消息不能清空评论草稿、重置滚动。收件箱独占自动已读，传`readsInbox=false`防详情再处理一次。
- 定位锚点在每次打开或重点击时固定。标已读改变分组锚点后，不应再次滚到更晚的评论；URL恢复保留memento，不假装新点击。
- 归档深链先带筛选lookup但去unread，再按需无筛选presence。已知选择消失清选中留Inbox；未知共享链接才去任务详情；读取失败时不得错当404。
- J/K按可见顺序有界前后移动，E、U、命令面板复用相同处理器。归档/恢复先移动选择，settled行仅移动不重复写服务。
- compact IssueDetail拥有内部滚动，外层只给确定高度。普通通知自己提供滚动和返回。错误边界也要保留出口。
- quick-create失败保留原prompt；可带原source context重试，或回填高级表单。配额、文档、app请求使用真实类型对应入口，不用统一任务卡掩盖差异。

待核：desktop空正文仅显式处理liveFailed，其余archive/lookup失败展示分布在侧栏/listPanel；测试已读，但宽度、详情和查询部分被mock，仍需后续浏览器核对每个表面的错误出口。

### 5.1 列表、操作条与键盘

| 源码（均在`packages/views/inbox/components/`）                           | 机制                                                                             | 对齐要求与边界                                                                          |
| ------------------------------------------------------------------------ | -------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| `inbox-list-item.tsx`、`inbox-detail-label.tsx`                          | 两行结构，标题优先；动态保持inline文本逐字省略；状态按本workspace目录带颜色/名称 | 紧凑行保持内容可读，避免整个inline-flex动态被截成省略号；任务活动徽标与头像卡片职责分开 |
| `inbox-list.tsx`                                                         | 58px估高、上下400px预渲染、seed首帧恢复高度；方向键按数据寻址，容器持焦点        | 真长列表核滚动/焦点，不以mock全行渲染当虚拟化通过；Tab只访问已挂载行                    |
| `inbox-context-menu.tsx`、`inbox-item-actions.tsx`、`inbox-row-menu.tsx` | 全列表共享右键菜单；触屏与右键共享动作；虚拟行卸载不带走右键菜单                 | 菜单、归档按钮和选行不串点击；不能按窗口宽度猜是否触屏                                  |
| `inbox-bar.tsx`、`inbox-kept-actions.tsx`                                | 按正文容器40rem/32rem收起键帽/名称，保aria和tooltip；未处理/已处理角色不同       | 动作条不挤动正文，状态变化说明刚发生什么和可做什么；隐藏文字后仍可理解                  |
| `inbox-tabs.tsx`                                                         | 窄栏当前标签展开，其余图标；未读计数持续可见；中途动画可续接                     | 宽窄栏、快速切换、键盘焦点、减少动画一并核对；本实现箭头事件未过滤修饰键/IME            |
| `inbox-shortcut.ts`、`use-inbox-shortcut.ts`                             | 单键让位输入、IME、菜单、modal、Peek及已处理事件；ref取最新handler               | 全局快捷键不能抢评论输入，也不能因详情重挂重复处理                                      |

### 5.2 操作反馈、失败恢复与筛选

源码：`inbox-undo-toast.ts`、`inbox-empty-state.tsx`、`inbox-more-menu.tsx`、`use-unsubscribe-archive.ts`、`use-inbox-snooze.ts`、`inbox-filter-menu.tsx`、`inbox-filter-options.tsx`、`use-inbox-issue-prefetch.ts`（均在上述components目录）。

- 成功toast的撤销保留10秒，Z只响应最近操作；inline撤销在toast消失后接管。请求失败保留原入口并明确提示，离开当前任务不吞回执。子树退订没有不完整的单项撤销。
- 归档视图隐藏读态操作，但保留数据本身；延后撤销恢复原时间或原read。成员自己的任务与自己Agent的任务不提供旁观者退订，子任务数量未知也需要明确范围选择。
- 真清空、筛选后无结果、归档空、延后空与读取失败分别表达。quick-create无法确认与明确失败分开，保原prompt和恢复入口，不能用失败文案推动重复建单。
- 过滤条件按维度分组并固定打开时位置，facet计数忽略自己的维度，归档取全范围facet；失败有独立重试。已选过时值可移除，不从候选中突然消失。chips按维度清除，菜单关闭后焦点回到实际入口。
- 预取两个邻项和最多三个未读候选，逐Issue进行；guest不取runs。预取失败留给正常页面重试，不冒充加载成功；取消只阻止后续项。
- 需要补证：inline撤销等待刷新不等于已核目标行；原因提示并非持久证据；字段能力只降不升的workspace隔离；延后列表旧服务查询失败无本地错误出口。实现这些路径时保留可恢复状态，不照搬未证实保证。

### 5.3 通知偏好、投递与容量

源码：`packages/core/notification-preferences/{patch,mutations,queries,auto-archive-presets}.ts`；`packages/core/types/inbox.ts`；`server/internal/inbox/{registry,auto_archive,deliver,create,snooze,tier,trim}.go`。

```text
用户通知偏好 → 按render快照派生最小patch → 按workspace串行保存
  → 乐观合并/按键回滚 → 最后一笔结束刷新偏好与订阅者

领域事件 → 注册类型与偏好过滤 → SQL插入时校验成员资格
  → 加入延后或提前唤醒 → 事务提交后发布通知事件
  → 客户端刷新列表与未读摘要
```

- 通知偏好与侧栏布局偏好分开：前者最小patch，后者前段所述整份保存。读请求缓存用workspace ID，实际请求可选slug覆盖；没有slug时跟活动工作区，不能只凭缓存键推断隔离。
- 已读前后端默认规则一致：状态变化静音；完成/触发Agent自动归档；其它编辑动作默认不归档；旁观者key_updates。提及与评论独立，小队中间交接可静音而最终结果补报。
- 自动归档偏好读错保留通知；普通批量加载偏好读错用默认，两者不能合并成“所有失败都安全保留”。rollback按值不按代次，ABA同值竞态待更强证据。
- `Deliver`拒绝未知/退休类型；退休类型仍保留显示历史。`Deferred`只是内存事件暂存，需调用方commit后Flush；不是离线可靠消息队列。插入成功与提前唤醒成功是两个结果。
- 直接提及、指派、失败、需人工响应动作及依赖完成可打断延后，群体提及不打断；一般新通知跟随延后。延后通知不应错误触发新消息横幅。
- 容量策略是超过2000条的旧活跃通知转归档；每批500、每轮最多20批，先稳定返回排序，锁跳过或未完成下轮继续。隐藏项目不占可见上限，查权限失败不猜测；SQL已补读，规则见5.4，调用方仍未全读。
- AgentTerm后续应分别建模业务交付、通知、订阅、未读、延后与容量整理。通知归档不结束任务，Agent回执不等于用户验收，上线人工审批继续独立绑定最终SHA。

通知偏好接口已补读：`server/internal/handler/notification_preference.go`及测试、`server/pkg/db/queries/notification_preference.sql`。PATCH以数据库jsonb按键合并，PUT保旧整文替换；一次性prompt限定自动归档键，按user及非空marker跨workspace清标记并合并，空选择只清标记。该SQL未额外检查当前成员关系；handler回读坏JSON退到默认。后续实现需区分普通工作区设置与用户级一次性确认的范围，不能复用错目标。测试含数据库回读，但缺DB会skip，本轮未执行；路由/鉴权和生成query wrapper仍未全读。

### 5.4 收件箱后端与持久状态

源码：`server/internal/handler/{inbox,inbox_archive,inbox_read,inbox_snooze}.go`、`server/pkg/db/queries/{inbox,inbox_archive}.sql`、`server/internal/inboxread/guard.go`；对应测试的覆盖与限制见[阅读记录](multica-source-audit.md)的0193–0206段。

| 用户动作/表面   | 源码规则                                              | AgentTerm后续实现要求                                      |
| --------------- | ----------------------------------------------------- | ---------------------------------------------------------- |
| 选择通知/标未读 | 已读覆盖本项及活跃兄弟；未读仅本项；业务完成另有状态  | 阅读、处理、审批、任务终态不能用一个布尔值代替             |
| 归档/恢复       | 整Issue组；恢复保read并让代表行按返回时间排序         | 恢复后能找到；不会被列表上限立即挤走；失败保留可恢复身份   |
| 稍后再看        | 组隐藏、最新未读；新安静通知跟随，重要通知可唤醒      | 延后与派工时间窗分别建模；保留期间新增计数和恢复时刻       |
| 归档筛选        | 通知条件先选匹配代表，再按任务属性筛选、游标分页      | 不在当前页本地筛全部归档；同任务不同评论须定位匹配那条     |
| 统计/权限变化   | facets忽略自身维度；每页重新过滤不可见项目            | 筛选数量与完整集合一致，撤权后不依赖旧缓存继续展示         |
| 超限整理        | 限可见原始行；恢复排序规范完才trim，跳锁后再核settled | 历史清理与用户操作协调；有不确定状态先保留，不假报丢弃成功 |

列表正文仅对Issue评论保200码点摘要，完整内容从任务详情读取，保评论锚点；无Issue通知仍从列表缓存显示全文。分页游标绑定查询scope但不是授权凭据。旧归档接口200组与新分页50/100组应作为不同协议能力对待，不能混用上限。未读单工作区原始行数与账号摘要组数也须区分。

已发现且不得当作保证的边界：单项归档/恢复的兄弟写错误被忽略；取消延后再标已读非事务；目标count来自先读旧状态；批量归档不都清过期snooze字段。后续应实现可见的完整结果及重试恢复，不能因源码存在这些路径而复制“部分失败仍成功”的行为。

### 5.5 刷新预算与身份隔离

源码：`server/internal/inboxread/{guard.go,guard_test.go}`、`server/internal/metrics/inbox_read.go`、`server/internal/handler/agent_access.go`、`inbox_access_test.go`和`inbox_write_access_test.go`。

- 请求先占有界容量再取数据库连接。默认每进程并发2、排队20/200ms；SQL已开始时HTTP断开不提前放额度，传输不确定等待SQL预算。忙返回503及Retry-After=1，取消返回499，普通故障500。AgentTerm后续需区分暂忙、权限拒绝和损坏，不能都表现为“没有任务”。
- 同账号汇总分当前代和下一代；开查后的刷新不能复用旧快照。取消者槽位到本代结束才释放，防堆积后台请求。此处限额按进程，不能声称部署全局并发上限；事务合同限一个完整扫描查询。
- 人类和Agent即便共用一个账号查询，也各自产生权限限定的返回切片；机器只得到绑定工作区，不能裁坏人类共享结果。日志指标只用固定操作/原因标签，不含用户或工作区ID。
- 可见Agent与可运行Agent独立；管理员可见不赋私有Agent执行权，跨Agent委派保原人类originator。内部系统允许调用workspace公开目标，不允许借用指定个人授权；未知任务状态目前非终态、部分成员检查依赖外层，完整鉴权仍待读调用方。
- 通知操作的机器授权要求原发起人等于当前runtime owner；cloud-node及无归属不借accountable身份。不可逆通知删除只允许人类，且不删除任务或执行记录。这些是参考产品权限规则，不替代用户原有开工/上线人工审批。

测试源码已包含数据库权限矩阵、受锁修复、等时间游标和共享汇总隔离的断言；本轮未运行。fake Tx、手动Flush、SQL改到期时间和逆序顺序调用都只能描述测试设计，不能写成数据库/后台/真实并发通过。

### 5.6 身份、可见性与可执行权限

源码：`server/internal/handler/{handler,project_access}.go`、`server/internal/projectaccess/`、`server/internal/middleware/{auth,daemon_auth,workspace,task_token_workspace,guest,session_renewal}.go`。

- 界面能展示Agent不表示能够给它派工；私有项目需同时满足触发者和Agent owner访问权。项目manager/lead、workspace admin、实际project_member各有不同含义，不能合并成一个“管理员可做全部”的开关。
- 任务评论、附件、运行记录、搜索和计数都必须继承项目范围。quick-create还需核父任务项目；chat撤权仅去掉不可见上下文。隐藏与不存在使用相同响应，派工受阻则给用户明确可操作的原因。
- 人类与机器身份来自受信通道；不能靠客户端传AgentID+TaskID声明执行身份。工作区选择冲突先拒绝，不能静默改投另一个项目/工作区；请求参数、当前页面与服务保存的身份应一致。
- 认证失败、临时服务故障、暂忙、权限拒绝、查询为空应分别展示和恢复；503不引导用户重复登录，guest后台读的空结果不作全系统无任务证据。
- 参考源码本身存在helper边界与注释差异：两workspace resolver优先级不同，无private项目快路不等于guest完整限制，TaskProjects空项目结果不自动拒guest。后续将产品语义定清楚并验证，不能把注释抄成实现保证。
- 本段仅读，Auth路由装配与缓存实现尚未全读；测试未运行。运行时工具授权也不能代替用户要求的开工和上线人工审批。

### 5.7 项目页面与搜索命令

项目支路全文结论见[项目阅读文档](multica-source-projects.md)，搜索支路见[搜索阅读文档](multica-source-search.md)。它们由子代理逐文件阅读、主线程整合，包含源位置、交互、状态与测试边界。

- 项目列表/看板共享状态分组，但看板保留空列供拖放、表格隐藏空组；All/Active/Closed与Archived分开。详情右栏默认320、范围260–420，移动侧板320，骨架保持同一正文/属性层级。
- 工作区本机偏好、跨设备显示设置、会话搜索和URL tab分别保存；资源引用整对象更新时必须保留其它字段。删除失败保留操作上下文，批量只重试剩余项；本轮只读机制，没有执行删除。
- 搜索由本地对象、远端Issue/项目、文档、recent及上下文命令组成，加载与失败独立。旧query结果可留视觉位置但不可点击；文档旧摘要不能混进新query。
- Agent指派、workflow handoff和fanout需确认；“交给Agent”可只是预填创建，不等于已经执行。命令面板关闭后的异步失败仍需反馈，不能随组件卸载消失。
- 搜索弹窗上限640，列表上限`min(440px,55vh)`，图标16、首行28、摘要缩进26；精确视觉仍需全量读完后的同尺寸实机比对。索引、命令store、集合/草稿基础的第二组文档待整合。

### 5.8 集合、草稿、本地搜索与上下文基础

第二组完整证据：[集合与草稿基础](multica-source-project-foundations.md)、[本地搜索与命令基础](multica-source-search-foundations.md)。前节提到的第二组已在本节整合；首篇搜索中的简称以基础篇明确修正为准。

| 模块         | 已读机制                                                                              | 后续AgentTerm实现约束                                                             |
| ------------ | ------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| 集合布局     | 36px行/表头，组头估高50，subgrid对齐；非嵌入且含组头超过80项才虚拟化，overscan12      | 列定义统一驱动头与行，嵌入详情时明确父级滚动；恢复偏移前先保留足够内容总高度      |
| 集合交互     | 排序/选择为受控回调；全选替换为当前可选集合，Shift追加范围                            | 明确跨页选择语义；交互列和portal事件不误开行；不能把展示组件当权限或查询层        |
| 搜索框       | 左工具容器22rem以下展开搜索可隐藏标题；恢复非空值不抢焦点；清除后还焦点               | 按容器响应式，避免狭窄分栏溢出；搜索内容与展开状态分开保存                        |
| 草稿         | 空数据深克隆、patch与hydrate overlay浅合并，注册scoped/global清理                     | 新字段迁移明确，切身份时清理次序可追踪；不依赖React卸载终止上传                   |
| 上传         | clientUploadId与附件ID分开；reload丢弃未完成上传元数据；同ID新请求不自动取消旧请求    | 状态回写校验请求代次，API忽略abort仍resolve不能写回旧草稿；仅完成附件可提交       |
| 本地索引     | 稳定user/workspace分库；snapshot断点后接changes；记录与cursor一个IDB事务              | 原子记录水位，跨worker互斥/冲突要明确；登录态留在可信API层，worker不承载凭据      |
| 回退与新鲜度 | local null才回API，空命中有效；1.5秒超时不自动永久降serving；403/404清索引，401走暂错 | 不混淆无结果/不可用/失效；query、目标身份和数据年龄分别约束；不可用不反复要求登录 |
| 搜索排序     | 本地engine与UI聚合不是同一算法；TopK先分页，custom closed/LIKE字符规则有差异          | 服务/本地排序共享契约并验证边界；不将静态注释当一致性通过                         |
| 上下文命令   | 新token置前，已有token原位更新，相同引用no-op；回调由页面提供                         | 详情预览不被后台列表更新抢上下文；执行目标绑定实际页面身份                        |
| recent       | 非Issue按workspace ID保存20条/桶，最多50桶；UI联合展示限8                             | 展示限额与保存容量分开；账号隔离还需storage层证据                                 |

本地搜索500MiB限制针对原始文本字节，不是进程内存上限；无Web Locks时没有跨worker写锁；prune保留活跃空间不等于即时撤权。缓存实现也有边界：服务端PAT/daemon TTL10分钟、membership存在性5分钟，清缓存失败靠TTL恢复；角色判断必须另查。以上均为源码机制/测试断言，未执行测试，不构成性能、浏览器或产品验收。

## 6. Agent可用性、负载与机器

源码：`packages/core/agents/{derive-presence,use-agent-presence}.ts`、`packages/core/runtimes/derive-health.ts`、`packages/views/runtimes/components/runtime-machines.ts`、`packages/views/layout/panels/team-panel.tsx`。

- 可用性与工作负载是两条轴。在线+排队不等于坏了；离线+排队才需要恢复提示。stuck优先于working，归档Agent不计活跃，历史成功/失败不算当前运行。
- queued包含dispatched和waiting_local_directory；Issue活动另把带wakeup的deferred计queued，不能把不同口径数字硬对齐。
- 服务标online时前端不因旧last_seen自判离线。非online按最近失联/较久离线区间表达，30秒tick更新；查询失败的降级值不能作为无任务权威证据。
- 机器按mode+daemon聚合同机provider，无daemon才退到设备/runtime。一个provider在线即可机器在线；异常provider数不等于任务数。合成本机offline占位必须说明未发现真实runtime。
- 团队运行按小队聚合，独立Agent仍可见；单run才有唯一当前任务直达，多run显示数量。前端权限控制入口不替代后端授权。

AgentTerm后续应让用户看到“哪个Agent接了什么、在哪台机、等待原因、恢复动作”。不得只展示一个在线绿点推断可派工。

## 7. 执行与恢复机制（前段已读记录的设计索引）

源码：`server/internal/daemon/daemon.go`、`server/internal/daemon/client.go`、`server/pkg/agent/{agent,dsh,claude,codex,warm_pool}.go`、`server/internal/service/task.go`、`server/pkg/db/queries/agent.sql`。详细机制与边界以阅读记录0001–0119为准。

| 环节               | 已读机制                                                               | AgentTerm必须保留的用户要求                                        |
| ------------------ | ---------------------------------------------------------------------- | ------------------------------------------------------------------ |
| 领取与执行位       | 本地先拿槽再claim，Start携runtime与claim代次；旧claim拒绝不误杀新owner | 应用级单主任务占用；不能重复执行同一未知领取结果                   |
| 本地目录与worktree | 目录等待与槽位协调；父daemon持锁；Finalize所有退出路径，失败保留树     | 断线/重启后沿原身份与原成果接续，不制造第二份任务                  |
| 终态与日志         | 终态持久outbox，实时日志部分路径无持久补投                             | 有退出码/消息不等于验收完成；缺失回执不能假报成功                  |
| 适配器能力         | supplement、清理、终态观测是可选合同；DSH、Claude、Codex支持不一       | 可换Agent但不假定能力完全一致；明确每一步所需能力                  |
| Claude入口         | 继承已有用户配置和Windows环境，stream-json双向持续读写                 | 本机已有Claude直接使用，不重新要求登录；启动探针失败不等于凭据失败 |
| 协议与工具         | DSH自有v1 JSONL；运行时工具自动接受不等于业务审批                      | 开工人工审批与上线人工审批独立、绑定方案/最终测试SHA               |
| 重试与修复         | HTTP退避、session重试、worktree修复分别计数                            | 开发失败含首次最多三轮并通知；不能拿网络重试覆盖业务上限           |

不可忽略的边界：provider completed不等于Issue done，更不等于独立验收通过；实时日志丢失不能因终态在而称证据完整；可选cleanup合同不能泛化到所有provider。其它未读适配器、服务和协议继续保留未读状态。

## 8. 全仓模块参考收束后的实现输入与验收条件

按最新粗读授权，先收束全仓模块参考。下列内容已开始落入[实施清单](multica-alignment-plan.md)，不表示研究已全部闭合或产品已经实现：

1. 补齐所有页面和功能模块索引：工作/详情/收件箱、创建、团队/小队/runtime、聊天、自动化、项目、搜索、设置、权限、平台与服务端；每项关联源文件、状态转移、调用链、失败恢复和测试边界。
2. 将已读规则逐条映射AgentTerm真实模块，列已有、行为不同、缺失及依赖。未知项保留未知，不用相似界面掩盖后端缺口。
3. 确认共享数据模型与页面壳，再按完整用户路径实现。保留原会话、文件、定时任务能力；Teambition按本人子任务/每小时/23–08暂停、Issue去重、单占用、可换Agent、独立复核、三轮上限与最终人工审批仍是原目标。
4. 每条验收用实际行为证据：同尺寸页面对照、真实点击路径、服务持久回读、失败/重连/重启、审批版本绑定。测试名、mock绿灯、旧安装版截图不替代新版本实机证据。
5. 明确源码提交、测试提交、包摘要和运行版本对应关系。用户拒绝的旧外观不得继续标成视觉通过；全面靠齐未证实前不宣称达标。

## 9. 文档维护与证据分级

### 补充参考入口（2026-12-01）

- [保存与mutation恢复](multica-coarse-mutations-supplement.md)：视图/插件/通知/MCP/属性/Skills的回执、失败回滚与在途草稿，接P06/P16/P19–P21。2xx、toast和invalidate均不能替代有效实体回读。
- [持久唤醒与自动化末端](multica-coarse-wakeup-supplement.md)：receipt、入队、started、终态、业务验收分层；child取消结束等待不等于成功；旧lease token拒写不保证外部副作用恰好一次，接P10/P15/P23。
- [外围页面与目标承接](multica-coarse-peripheral-target.md)：Dashboard的共用筛选和数据作用域、入门的同一页面外壳、账号/付款返回的确认状态、语音的编辑器身份与取消代次；目标只读文件浏览、主题、布局和IPC注册表的可复用边界，接P18–P26。
- 三份分册保留源码位置、未读部分和未执行验收。粗读不增全文ACK；全产品范围和R0剩余入口仍以[实施清单](multica-alignment-plan.md)为准。实现时再核直接依赖，不以所有间接helper均未逐行审完为由无限扩大R0。

- 每读一个完整模块，补“入口与源码→机制→对齐要求→限制→下一处”。先写可定位结论，再更新覆盖数字；数字不是成果替代物。
- 源码逻辑、测试断言、测试实际执行、浏览器操作、Windows安装版、用户验收分别标注。本轮只阅读与文档回读，没有运行测试。
- 本轮见到的虚拟化尺寸是jsdom人工值；徽标25-seed测试使用fake server且复用生产去重；100Agent用例是合成数据；DST测试未固定时区。都不能提前当实机验收。
- 无真实凭据、Cookie、会话原文或业务隐私进入资料。阅读工具输出乱码先核编码，不改写已确认原始内容；本轮核对0120/0149/0150/0165记录无Unicode替换字符。
