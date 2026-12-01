# Multica 全量源码阅读

2026-12-01，用户要求先读全部源码，再确定完全对齐的实现。此文是阅读记录，不是功能验收或全量已读声明。

**最新阅读方式（2026-12-01）**：用户允许“粗读也行”，改为全仓模块粗读、核心界面及接单/恢复调用链重点精读。当前允许按独立写集并行使用子代理。粗读记录入口、关键分支、依赖、测试类别和未核实项；生成文件、翻译、迁移与重复测试按家族归纳并标实际查看范围，不冒称逐字全文阅读。原manifest继续只计全文已确认范围。预计4–8小时形成一版全仓实现参考，不含产品开发，是需随证据调整的工作量估计。

## 固定基线

- 本机源码：`C:/Users/Administrator/.multica/server`，提交 `35b54a3742bb51bdf5ffa688655367ec98044862`。
- 运行的 frontend/backend 镜像标签为 `v0.13.0`，OCI revision 均与源码提交相同；原工作树干净。
- Git 跟踪文件共 9618 份，含实现、测试、SQL 迁移、平台代码、文档和静态资源。依赖、运行配置中的凭据和构建产物不读。
- 逐文件清单及已读范围保存在本工作树 `backups/multica-source-read-20261201/manifest.json`。索引、哈希、输出到工具不自动算已读；实际reader阅读全文并记录机制后才确认对应范围。0211起包含明确标注来源的子代理批次，主线程负责校验整合，不冒称重新逐字阅读。截断输出不确认。
- 全量阅读期间不继续改 AgentTerm 产品代码，不修改或重启 Multica，不创建业务任务。

## 进度

截至主账本批次0286，已确认551个完整文本文件、6183600个字符，主账本无待确认批次。包含主线程阅读及已校验汇入的三轮支路217份文本，分别保留reader来源。第三组平台34份、权限/工作区36份已核固定HEAD、当前SHA、连续偏移与文档证据后汇入。9403个可读文本、83510496字符的全量阅读尚未完成；粗读另记，不把索引/抽段加进此数，也不把阅读量当AgentTerm达标率。

最新粗读入口：[平台外壳与UI](multica-coarse-platform.md)、[前端业务地图](multica-coarse-frontend.md)、[服务端地图](multica-coarse-backend.md)，均为持续补充的阶段文档。全仓按模块梳理尚未闭合；平台文档已加入当前AgentTerm实际代码对应点与验收场景。

后补平台批次：新增44份源码/文档实际行段，平台粗读累计108份参考文件及2份AgentTerm对应源码。机制已写入平台分册：页面与daemon故障分开、有限恢复与进程归属、退出/更新回执边界、runtime状态动作、表单键盘/附件、协作冲突、插件签核与投递幂等局限。参考源码只读，未执行其中安装/删除/业务操作；主账本仍为0286/551份/6183600字符，未增加全文ack。两名子代理继续业务/服务端模块粗读，未把未交接的阶段报告计作全仓闭合。

用户再次确认“坚持全量读完后再实现”，并要求把阅读结论形成文档，避免后续遗忘。按模块组织的交互、数据流、执行协议、对齐要求和未验边界写在[实现参考](multica-implementation-reference.md)；本页保留覆盖与发现。两者持续更新，不等全量阅读结束才整理。实现参考当前仍是阶段稿，不能替代全量完成。

## 已确认的结构

- `packages/views` 承载网页与桌面共享业务页面，`packages/core` 承载API、查询与本地状态，`packages/ui` 承载样式和基础组件。依赖方向由lint约束，视图层不自行定义store或绑定框架路由。
- API服务端数据由TanStack Query管理；筛选、草稿和布局等本机状态由Zustand管理；不同工作区有明确命名空间。创建等操作等待回执后再跳转。
- Web/桌面通过NavigationAdapter接入同一业务视图；不是两套分别维护的任务页面。这是AgentTerm后续统一工作区时必须对照的设计机制。

后续逐模块补充文件证据、行为、依赖、AgentTerm对应位置与差距，未读模块保持未读。

## 逐批阅读记录：0001–0011

账本已确认 47 个完整文本文件、300969 个字符；总计 9403 个可读文本文件、83510496 个字符。这个数字是覆盖记录，不是达标率。209 个静态资源已核对扩展名，全部为图片或视频；6 个凭据环境文件保持排除。0004 曾因输出截断被丢弃，重新完整读取后才确认，没有把截断内容算入覆盖。

### 已读范围

- `packages/core/navigation/`：全部实现和测试。
- `packages/views/navigation/`：全部实现和测试。
- `packages/ui/styles/`：全部样式及减少动画的审计测试。
- `packages/ui/components/ui/sidebar.tsx`：完整实现。
- `packages/views/layout/`：完整阅读 `animated-right-sidebar`、`app-shell-context`、`app-rail`、`list-column`、`object-page`、`page-header`、`space-panel` 的实现与对应测试，以及 `dashboard-layout.tsx`、`panel-resize-handle.tsx`、`rail-styles.ts`、`reading-column.ts`。
- layout 的其它文件、任务模块、平台模块、服务端等仍未完整覆盖，不能据此宣布全量阅读完成。

### 布局机制与后续对照点

| 证据文件（相对 Multica 根目录）                    | 实际机制                                                                               | AgentTerm 后续必须核对的行为                         |
| -------------------------------------------------- | -------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| `packages/views/layout/dashboard-layout.tsx`       | 左侧空间面板与正文处于同一画布，细线分隔；桌面有外壳留白，窄屏画布铺满                 | 不能只用独立卡片拼出近似截图，必须统一页面层级       |
| `packages/views/layout/app-rail.tsx`               | 56px 应用栏；48px 空间按钮；工作区块与页头中心对齐；空间有自己的导航和最后访问位置     | 工作/团队/聊天/自动化入口及回到上次页面的行为        |
| `packages/ui/components/ui/sidebar.tsx`            | 导航列默认280px、范围200–320；列表列默认320px、范围280–480，两种宽度分别保存           | 导航和承载任务内容的列表不能共用同一尺寸假设         |
| `packages/views/layout/reading-column.ts`          | 任务/聊天阅读区为 `clamp(56rem,70cqi,70rem)`，随承载区伸缩                             | 标题、描述、动态、输入框应共用阅读区边缘             |
| `packages/views/layout/object-page.tsx`            | 其它对象页居中正文上限760px；右栏默认300px、范围260–420；移动侧板独立开关              | 任务详情与Agent/项目等对象详情的尺寸规则需要分别核对 |
| `packages/views/layout/page-header.tsx`            | 48px页头；统一16px默认横边距；内容组用flex-1推开操作区；已有外层导航按钮时不再重复     | 多栏/窄窗/桌面标题栏下，标题和操作不能漂移或重复     |
| `packages/views/layout/app-shell-context.tsx`      | 正在渲染的页面与将到达的路由分开；空间记忆按工作区隔离；折叠后鼠标预览150ms开、200ms关 | 页面切换不能提前套用新空间布局；切换不能丢上下文     |
| `packages/views/layout/list-column.tsx`            | 折叠不卸载；隐藏内容inert；预览退出帧保持浮动直到动画结束                              | 滚动位置和未提交草稿保留；隐藏控件不可误触           |
| `packages/views/layout/panel-resize-handle.tsx`    | 2px阈值区分拖动与点击；拖动只改局部尺寸，抬手才提交；取消回退                          | 拖宽不能触发折叠，窗口失焦不能遗留拖动态             |
| `packages/views/layout/animated-right-sidebar.tsx` | 读保存的尺寸判断开关；只在显式切换时开动画；快捷键只由可见详情领取                     | 恢复页面不闪动画；多个挂载详情不能同时响应快捷键     |

### 样式与导航机制

- `tokens.css` 将界面字号按角色固定到11/12/13/14/15/16/18/20/24/36px；任务行默认36px；按钮高度24/28/32/36px。画布、壳层、内容块、浮层有不同的颜色和阴影。
- `theme-variables.css` 的组件别名在使用元素上解析，保留局部主题覆盖；`reduced-motion.test.ts` 逐样式文件检查动画停止规则，不能以另一文件的规则代替。
- `AppLink`、`useRowLink` 统一当前页/前台标签/后台标签；行内控件停止事件冒泡。网页保留原生链接语义，桌面由适配器打开内部标签。
- 路由预热区分代码和数据；同类详情只在空闲时预热一次。返回页面时不能重放已经失效的收件箱选择。
- 应用栏的工作徽标是未读通知数；聊天徽标排除前台正在阅读的会话；团队提示对应卡住的Agent，不用永久无法清除的提示点。

本阶段只阅读源码与测试，未运行 Multica 测试，未重新验证浏览器表现；以上不是 AgentTerm 已实现声明。

## 逐批阅读记录：0012–0021

累计已确认 57 个完整文本文件、610093 个字符。已完成任务详情主体 `packages/views/issues/components/issue-detail.tsx` 全部220381字符；对应 `issue-detail.test.tsx` 尚未读，不把主文件阅读等同于整个任务模块完成。

新增完整覆盖：`issue-detail-route.tsx` 及两份路由/评论深链测试、`list-row.tsx` 与 `list-row-peek.test.tsx`、`issue-peek.tsx` 与测试、`surface/peek-context.tsx` 与测试。其余被导入组件、core查询/写入与服务端实现继续保持未验明状态。

### 任务详情实际结构

- 独立页、收件箱嵌入页、520px浮动预览复用同一个 `IssueDetail`。预览只有一列，核心属性以标题下的小标签展示；独立页右栏默认320px、范围260–420px；移动端属性为320px侧板。这与通用 `ObjectPage` 默认300px右栏不同。
- 正常右栏只有状态和负责人固定显示；项目、优先级、阶段、起止日期、标签按已有值或本次主动添加渐显。清空值后本次仍保留该行，换任务才重新初始化。源码早段“project是core”的旧注释与实际分支不一致，本文按实际分支记录。
- 右栏可组织属性、快捷动作、唤醒、插件、父任务、依赖与重复关系、PR、运行环境、交付物、应用使用、执行摘要、元数据；各节的空态和写入实现仍需读对应组件。
- 页头显示任务编号/标题、协作者和执行中的Agent。属性栏关闭后把常用任务操作移到页头；收件箱和预览由宿主提供相应操作。标题/描述/子任务/动态/评论在同一阅读列中。
- 面包屑只显示实际直接容器：父任务优先，其次项目，不把相互独立的关系拼成虚假层级；收件箱嵌入时不添加容器链。

### 阅读、交互与数据一致性

- 任务路由先解析UUID以统一查询缓存和实时更新，再用replace把地址规范到可读编号；保持评论、App确认请求和交付物深链。嵌入详情不修改父页面地址。404/读取失败/加载是不同页面状态，等待或错误时仍保留关闭和返回入口。
- 列表行限制PR、标签、自定义属性的宽度和数量，避免挤掉标题。点击默认去完整页或侧预览，由用户偏好决定；Shift打开与首选相反的目标；Cmd/Ctrl/Alt等保留原生含义。
- 预览分离稳定操作、任务ID、位置三个context；切换视图保留预览，使用新视图顺序。J/K上下，H/L跨列；编辑区、弹层、输入法组合过程不抢快捷键，阅读预览时箭头留给滚动。删除后只跳仍存在的相邻任务。
- 动态把Agent运行与评论线程放在同一时间线；历史活动折叠，最新活动组默认最多8条。普通连续同类活动可合并，评估、交接等审计事件不合并。右栏的执行摘要与时间线相互定位。
- 时间线使用虚拟列表；搜索从文本建立索引，不为搜索全量挂载评论。深链、语义阅读位置、像素恢复有明确优先级；定位回复/运行时先展开所属线程并避开输入栏。用户滚动会取消自动定位。
- 标题按基准版本提交，发生冲突保留本地稿并展示服务端/本地版本选择。描述1500ms防抖，保存串行、保留最新待存稿，卸载前flush；附件只绑定仍被正文引用的ID。协作编辑连接未就绪时先保留单人编辑路径。
- 订阅控件等待权威状态，区分委托/项目/手动以及取消当前任务/整棵子任务树；不能把尚未读取的空数组当作“没有子任务”。子任务列表有独立选择状态和就地批量工具条。
- 审批请求组件位于评论输入前。输入器随任务ID重置，防止把上张任务的草稿写入下一张任务。上述动作是否真正派工、如何持久化与恢复，要继续读core和服务端，不能只凭详情页声明。

本批次之后从 `issue-detail.test.tsx` 开头继续，后续实际覆盖见下节。所有未读项以阅读账本为准。

## 逐批阅读记录：0022–0054

累计已确认70个完整文本文件、1395718个字符；本段不包含产品修改或测试执行。0027最初的工具输出截断，未确认；清除pending后从已确认偏移重新读取。

新增完整覆盖：

- `packages/views/issues/components/issue-detail.test.tsx`，225381字符。
- `packages/core/issues/{canonical-id,queries,read-state,mutations}.ts`。
- `packages/views/issues/hooks/{use-issue-reactions,use-issue-subscribers,use-issue-timeline,use-mark-issue-read-while-viewing,use-mark-issue-inbox-read-while-viewing}.ts`。
- `server/internal/service/issue_trigger.go`、`server/internal/handler/issue_trigger.go`。
- `server/internal/service/task.go`，400232字符。调用的SQL、daemon、本文件外的服务及对应测试尚未完整阅读，不能把这一个主文件当成整个执行系统。

### 任务详情测试带来的边界

- 测试保留部分真实React hook/store和真实菜单，但Tiptap、API、实时连接、尺寸组件、Virtuoso等使用mock。虚拟列表mock模拟窗口和测量延迟，不能证明真实尺寸、网络派工或桌面体验。
- 通知可以展开已解决或手动折叠的线程并定位回复；被删除的评论退到存活锚点；没有留下评论的运行按task id定位。用户主动滚动后，其他线程的新回复不应再次把页面拉回。
- 描述是last-write-wins，串行自动保存并以之前已提交正文为后续base；失败保留稿并允许继续保存，不弹版本比较。标题冲突则保留本地稿并让用户选择版本，不能把两者混用。
- 子任务仅在正文显示，具有独立选择、批量工具条、阶段分组及可配置行属性。取消订阅的单任务/子树范围不同，查询尚未返回不能默认作出选择。
- 运行输出和人类插入的回复按各自发布时间排序；初始运行块保持稳定位置，不因后来的提及而移到其后。

### 前端缓存、实时与提交

| 文件                               | 读到的机制                                                                                                           | 后续对齐需要验证的表面                               |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| `canonical-id.ts`、`read-state.ts` | UUID统一缓存/实时键，编号只用于路由；initialData避免规范URL后重复取数；未缓存的权限/不存在与暂时失败分开             | 打开任务、错误页、手动重试、切换任务时的草稿和状态   |
| `queries.ts`                       | 过滤/排序随分页请求并进入缓存键；表格分支独立cursor；timeline/tasks等没有workspace键，要独立恢复；子单再次挂载总刷新 | 分页不漏单、断线补状态、跨工作区后子单可见           |
| `mutations.ts`                     | 跨视图定点补丁和失败回滚；旧HTTP回执不能盖过较新WS revision；描述与自定义属性分开处理；批量部分成功不能猜具体成功项  | 操作后列表、详情、收件箱一致；失败有反馈；拖动不闪回 |
| `use-issue-timeline.ts`            | 评论HTTP/WS按id去重、按revision保序；深链超出主列表另取线程；保存成功但Agent触发被拒时提示原因                       | 发消息与接单结果分开呈现；失败保留输入               |
| 订阅及已读hooks                    | 订阅权威状态未返回时禁用相关操作；同步in-flight锁防同tick双击；前台才标已读，保留用户手动未读                        | 无误订阅、无后台消掉未读、无双击重复写               |

### 服务端触发与执行机制

- `WillEnqueueRun`供预览及写入共用。创建/改负责人和从固定backlog转活跃状态可以触发；backlog停放、triage拒绝、未解决依赖阻挡。直接Agent与squad leader的准备检查分支不同。阻挡依赖的当前分支没有填DeclineReason，不能概括为每种拒绝都提供了完整解释。
- 写入可以返回`queued/coalesced/deferred/blocked`和原因，且只给有权调用该目标的请求者。预览仅列会触发的项，最多500张，不返回每个不触发项的说明。保存任务属性与启动运行是不同结果。
- 入队持久化触发评论、合并输入、目标Agent/runtime、优先级、review SHA、来源及责任人；正常先广播queued，再通知daemon。空队列缓存先增加失效版本再唤醒，版本取在查询前，避免并发入队被迟到的“空”结果覆盖。
- 自然语言quick-create先产生无Issue的执行任务，由Agent实际创建Issue。结果按`origin_type + origin_task_id`精确关联；本文件前段“按开始时间找最近Issue”的注释已过时，实际函数不这样做。源评论创建子单时保存不可变上下文并锁定核对digest。
- claim事务检查当前runtime绑定、Agent容量和runtime总容量；准备租约与心跳新鲜度传给SQL。回包前持久化输入receipt及快照，回包前失败按`runtime + dispatched_at`退回原行。失去响应的dispatched任务走原行reclaim；完整SQL和daemon启动机制仍待读，不能据此宣称端到端绝不重复执行。
- 机器级批量领取在后续项失败时仍交回已经提交的领取结果，防止客户端fallback再领第二批。强制复查空缓存的提示只在实际查到空后确认消费。
- `waiting_local_directory`是独立等待状态，有展示原因并重新计算Agent工作状态。已领取不等于正在运行；StartTask按具体claim幂等处理，只有新状态转移才广播running。
- complete/fail/cancel与关联输入结算使用同一事务；聊天还同时推进session/runtime续接指针和唯一回复结果。`runInTx`在没有TxStarter时不提供事务，后续要确认生产装配，不能只凭函数名判断。
- 本地Agent的运行完成通常不自动等于Issue完成；Agent通过CLI改变Issue状态，Qoder另有专门同步。聊天空输出可成为明确的no_response，不会为凑出回复自动重跑；纯附件回合是正常交付。
- 自动重试仅针对指定基础设施故障。provider网络故障通常首轮、立即重试、约5秒后最后一轮；`max_attempts <= 1`仍禁用。其他原因沿用任务上限；编译失败、模型拒绝不盲目重跑。离线重试等待新心跳，autopilot/triage由各自恢复机制处理。
- 手动重跑保留所点历史运行的Agent、角色、输入和来源；只替换相同范围的未执行pending，不打断running或目录等待任务。新运行排后，人工重跑与系统重试争抢时只额外争取一次，不无限循环。
- 委托失败先保存系统恢复信号，再唤醒原协调者；可合并进pending或等待已发出的运行结束后继续。协调者始终未收到信号的自动恢复最多3次，耗尽后持久化说明和人工处理通知；这个上限与开发验收三轮不是同一概念。
- 人工取消会确认相关恢复输入，避免sweeper重新创建；自动取消不冒充用户决定。空聊天草稿恢复要等daemon flush回执或宽限期，并保存恢复记录，断线后能再读取。

### 不应照旧注释或局部测试作出的结论

- quick-create运行结束不代表已建单：查询失败使用unconfirmed，真实查无才failed；通知写入仍可能失败，源码没有为该通知承诺永久重试。
- 服务层的“每个完成任务都有评论”注释存在例外：wakeup check-in、无动作评估、空输出、纯完成标记，以及写评论失败都不能据此当作已交付。
- 后台把卡住的Issue复位时，当前事件形状能更新前端，但不等同于HTTP路径的全部活动/通知副作用。
- SQL原子性、本机进程控制、真实UI渲染和整个工作流效果仍要读取并验证。阅读不能替代运行证据。

下一段读取任务服务直接调用的持久化查询，再继续本机daemon、相关服务、前端运行与审批组件。其它模块及全部未读测试仍在全量范围内，按账本继续，未改为抽样。

## 逐批阅读记录：0055–0073

固定源码仍为`35b54a3742bb51bdf5ffa688655367ec98044862`。累计确认105个完整文本文件、1854297字符。0055前次输出被截断，未确认，清除pending后从0重新读取。全量9403个文本、83510496字符远未读完。

新增完整覆盖：

- `server/pkg/db/queries/agent.sql`，142464字符。
- `server/internal/daemon/reconcile.go`、`task_slot.go`、`terminal_report_queue.go`、两个`terminal_report_queue_sync_*`、`terminal_report_queue_test.go`。
- `server/internal/daemon/processtree/`全部四个文件，包含Unix测试；未运行。
- 迁移037、067、124的三组、257、284、390、451、452、453、557各自的up/down，共24个文件。编号124有三组不同迁移，不能按编号视作一个文件。

部分覆盖：`server/internal/daemon/daemon.go`已读`0:214834/527428`字符，下一段从该偏移继续。其余daemon模块与测试未因这些入口已读而计入覆盖。

### 持久化队列与可见进度

- 创建任务在写入语句自身事务内调用`lock_task_owner_rows`，先按ID锁workspace，再锁agent、issue、runtime；防止删除工作区或合并runtime期间落下新任务。该函数核引用存在，不证明三者同属一个workspace，授权仍要看调用层。
- 最终pending唯一索引按`issue + agent + comment_thread`约束，覆盖queued、dispatched与等待渠道媒体的deferred。running不占该索引；领取还要检查活跃同issue/agent任务，配合服务层Agent行锁和容量检查。尚未做数据库并发实验，不能据此声称端到端恰好执行一次。
- 领取先写dispatched与准备租约，回执、快照和StartTask都绑定`runtime_id + dispatched_at`。回包前失败只退回这次领取，回包丢失则重领原行。准备租约、运行心跳、排队宽限、目录等待是不同状态和超时依据。
- 任务详情live查询包含queued，任务一入队就有可见状态；“当前正在执行”列表只计running。等待本地目录仍占服务端容量，但Agent工作状态可为idle，不能把这些状态压成单个忙闲灯。
- 新评论只在领取前合并，并同步更新人类归属与相关应用权限；已经领取的运行只能追加待投递计划，不能伪增已送达receipt。结束时据计划与receipt之差补后续运行。SHA和评论线程都参与范围判断。
- 人工rerun替换未执行计划，不自动杀running/目录等待；并发产生的延迟自动重试若已有同范围活跃后继会被取消，避免人工点一次最终跑两次。
- 委托失败使用持久化恢复信号，只有终态投递回执或明确耗尽处置才结算。人工取消确认恢复输入，自动取消保留恢复义务。该恢复预算与用户要求的开发返工三轮不是同一个计数。
- resume先选每个session的最新终态再过滤坏会话，已退休session不能被较老的健康记录复活；实际续接行决定快照差异基准。triage与执行会话隔离。

### 本机执行端已读机制

- 终态回执按server/profile/daemon隔离，以task ID摘要命名，持久化原输出而不保存认证信息；同任务不同payload不能覆盖。完整临时文件可在重启时恢复，坏文件或未来版本保留并持续告警。
- 回执重放每轮单次发送，退避从5秒到5分钟；明确永久拒绝至少三次且跨十分钟才移入failed保留。成功结果被拒时另尝试失败补偿；补偿本身失败只记录日志，这里没有持久化补偿重试保证。
- Windows目录fsync是空实现，文件权限位也不提供ACL；不能把这段实现说成已证明断电绝不丢。测试中的重启是新建Daemon实例，不是杀掉真实Windows进程。
- 辅助命令Unix用进程组，Windows用Job Object；停止后还检查后代进程。Windows先Start再attach，相关源码未证明这段窗口不存在逃逸后代；当前目录仅有Unix进程测试。
- 本机任务park可以释放执行槽但保留任务归属；重新拿槽时处理取消竞争。升级屏障则看所有claimed任务和领取中的请求，不能用仅provider运行数决定可以重启。
- 启动先提供health starting，认证预检与runtime注册后才ready；缺协议、过旧版本、不可执行文件、暂时探测失败各有不同结果，离线修复原因在源头结构化。
- DSH先确认CLI版本探测可用，再检查Multica运行profile。只有确认缺少且配置了bundle才尝试安装；需迁移只提示手工处理，协议不兼容不擅自覆盖。本文只读代码，没有执行安装或读取真实凭据。
- 内建CLI探测结果按机器复用，自定义profile按workspace注册；版本与可执行路径成对使用。Windows安装junction每次启动重新解析目标，不在旧版本策略下盲跑新路径。
- workspace注册锁覆盖发送、应用回包和清理全部阶段；暂时探测失败不抹掉已注册runtime，过时回包不能复活已被确认下线的provider。profile变化不调用孤儿恢复去杀正在执行的任务。
- WS重连触发状态核对和outbox重放，HTTP心跳提供后备；workspace变更、profile变更、仓库授权与任务专属repo/ref分别维护，不能用一次空请求覆盖全部状态。

### 源码阅读边界与注释修正

- `UpdateAgentCustomEnv`注释说通用UpdateAgent不再写custom_env，但SQL正文仍包含该字段；调用层权限尚需继续读，不能凭注释下结论。
- workflow_step注释引用557，但此基线557正文是wakeup条件；不把过时编号当实现证据。
- 运行不可用的确认窗口并非全部统一：已解析且低于最低版本可直接判定，其它可下线的探测结果才要求跨一分钟再次确认。
- 本段没有运行Multica测试、浏览器实机操作或修改AgentTerm产品代码；没有产生全面对齐或验收通过结论。

## 逐批阅读记录：0074–0086

固定源码仍为`35b54a3742bb51bdf5ffa688655367ec98044862`。累计确认106个完整文本文件、2166891字符。新增完整文件为`server/internal/daemon/daemon.go`：接续读完`214834:527428`，全文件527428字符。0080前次工具输出被截断，未确认；本次清除pending后从376718重新读取并确认，没有把不可见输出计入覆盖。

### 领取、等待与启动

- `pending_work`只提示领取，实际内容仍从服务端claim；每个runtime限制提示频率并合并在途请求。机器级poller先取得本机执行槽再批量领取，activeTasks在领取屏障释放前登记；关闭先停poller，再等任务，避免Wait与新增任务竞争。
- 定向唤醒携带强制复查，修复迟到空队列缓存；网络失败保留该提示，新服务端只有实际查空才确认消费。旧服务端缺少确认字段走兼容行为，不与新协议保证混用。
- 本地目录争用释放执行槽、保留领取和续租，显示等待原因并监视取消；拿到目录但拿不到执行槽时先放目录，避免与worktree快照等待互锁。等待状态回写失败仍继续等锁，此时UI可能没有等待徽标。
- 取消监视只接受权威终态或明确的task-not-found，不因网络故障、5xx杀Agent。过期claim的StartTask被拒时直接丢弃，不再按task ID发失败回执去影响新owner。
- Prepare与Reuse在生产通过可终止helper执行，准备预算与实际Agent执行预算分开。env-root claim由父daemon持有，不能放在准备完就退出的helper中。
- 托管环境复用核对路径布局、workspace/agent/scope provenance、任务标记和目录身份，锁前后与使用前再核SameFile；取消等待直接退出，不能偷偷退到新环境继续工作。主机GC与任务活动通过计数及预约互斥，防止检查后删除竞态。

### 多运行时与上下文

- custom runtime按真实命令和固定前缀发现能力，不要求同名builtin已安装；Windows每次启动解析安装junction，并把路径与探测版本配对。fallback或发现不完整不能当成权威支持列表。
- 模型选择按Agent显式设置、daemon默认、provider自身默认逐层处理。只有权威能力发现才纠正无效配置，未知或fallback保留用户值；thinking警告进入执行记录。
- 模型与技能发现回执是有界重试，4xx立即停止，与终态持久outbox不同。技能逐项下载和缓存以便失败后继续收敛；plugin技能核claim引用，普通技能可以采用服务端当前且摘要自洽的版本。
- Remote MCP broker启动失败阻止运行；plugin hook启动失败允许降级。runtime与Agent MCP合并失败回退Agent配置，远程broker配置合并失败则中止，不能将这些失败统一为无影响。
- backend统一由ResolveBackend选择。launch prefix与extra/custom args分开；custom wrapper不使用warm pool，让启动包装命令实际读到每次任务的环境。
- 保留用户HOME/XDG及日常工具状态；Multica身份只能是task范围，不回退daemon owner身份。DSH按runtime/agent隔离会话存储，继续使用用户DSH配置；Reasonix同样分离状态与配置。Codex受管环境策略只写获准变量名，策略构建失败阻止启动。
- runtime brief按provider使用文件或内联，避免重复注入；运行前记录实际context receipt，包含技能、MCP、续接状态和指令来源。进度与context receipt为异步尽力上报，退出前等待，不是终态outbox的永久补发保证。

### 会话、工作树与完成状态

- Claude会话与cwd相关，续接worktree时可迁移会话；Codex须确认当前会话store存在rollout，运行中pin和结束时保存都核对。丢失时清除指针并披露连续性缺口，不能静默声称接着旧对话。
- fresh session重试只允许failed、有旧会话且未观察到工具调用；明确续接拒绝、不可恢复历史等可触发。网络、额度、认证和配置等通常保留会话；不能检测拒绝的backend另有有界兼容分支。零工具计数只证明未观察到调用，不证明没有副作用。
- fresh重试只一次，重新构造冷启动brief与prompt，不把旧坏session嫁接到新结果。worktree交付修复另有一轮最多10分钟的整理回合，禁收supplement，保留原回复、合并用量，最终仍由Finalize验证分支与基线。
- worktree每条退出路径都Finalize；先清理由runtime写入的指令和sidecar，再提交交付。清理失败阻止自动提交并保留工作树；只有确认临时树移除成功才给DurableWorkDir。原地目录清理失败仅警告，不能宣称所有模式都已干净恢复。
- completed允许无文字输出；已知poison输出、超时、watchdog和进程清理未确认分别归类。provider完成不等于Issue完成，也不等于用户要求的独立复核与验收已经通过。

### 实时记录与不能扩大解释的保证

- thinking/text按连续帧封装，task内重试共享递增seq；工具call ID按每次execution重映射，防止重试复用provider ID串错结果。首条可见消息即时刷新，后续批量发送；工具输入出进程前脱敏，工具输出明确标记截断。
- **实时消息不是持久outbox**：flush先从内存取走batch，HTTP失败只记录日志，没有本段重入或持久补发。waitForDrain等到flush返回，不等于消息一定持久化；超出等待预算也允许任务结束。注释中的“tail persisted”不能直接作为无丢失证据。
- 终态回执先尝试持久化，但落盘失败仍可直接发HTTP；因此失败日志里的“durable report remains”不是无条件事实。补偿回执失败也没有被本段证明可以永久重放。
- 用量每30秒发送累计快照，以task/provider/model绝对覆盖，终态报告前停掉并等待在途写入。全零桶视为未上报，保留unknown，不伪装成零成本。
- watchdog按主机清醒时长计静默，工具进行中使用独立预算，消息缓冲未空不判卡死；强停前重查活动与权威终态。结果交接优先于取消/超时误分类，清理未确认须显式阻挡重跑。

本段只完成源码阅读与记录，没有执行Multica测试、改动AgentTerm产品或开展达标验收。其余源码及测试仍在全量范围内，下一段从统一Agent接口和provider适配器继续。

## 逐批阅读记录：0087–0119

固定源码仍为`35b54a3742bb51bdf5ffa688655367ec98044862`。累计确认134个完整文本文件、2837498字符。本段补齐上轮0087–0104的机制记录，并新增0105–0119；0105上次工具输出被截断，清除pending后重新完整读取才确认。全量未完成，本段没有运行测试、业务API或产品验收。

### 新增完整覆盖

- `server/pkg/agent/agent.go`、`dsh.go`、`dsh_test.go`。
- `server/pkg/agent/claude.go`、`claude_process.go`、`claude_supplement.go`、`claude_supplement_test.go`、`claude_models.go`、`claude_models_test.go`、`claude_test.go`、`claude_usage_test.go`。
- `server/pkg/agent/claude_cancel_unix_test.go`、`claude_config_test.go`、`claude_context_exhausted_test.go`、`claude_deadlock_test.go`、`claude_refusal_test.go`、`claude_resume_test.go`。
- `server/pkg/agent/warm_pool.go`、`warm_pool_test.go`、`warm_pool_parity_test.go`、`warm_pool_real_integration_test.go`、`warm_pool_real_workload_integration_test.go`。
- `server/pkg/agent/codex.go`全部159293字符、`codex_process.go`、`task_env_file.go`、`proc_other.go`、`proc_windows.go`。
- `server/internal/daemon/client.go`全部66020字符。

共28个新增完整文件。被测试引用但未打开的testdata正文、其它Codex辅助文件与测试均不计覆盖。

### 统一接入并不意味着每个Agent能力相同

- `Backend.Execute`统一返回消息流和单个结果；运行中补充输入、进程清理确认、工具活动、终态提前观测均为可选合同。`SupplementReady`缺失时不得领取追加输入。Builtin runtime身份、协议family与自定义命令前缀分别处理。
- DSH使用`multica` profile的自有v1 JSONL协议，并非ACP；DSH自己管理模型、工具和MCP循环。取消先协议请求，再有界TERM/KILL。该适配器只提供Messages/Result，没有补充输入、CleanupRequired、TerminalObserved或实时OnUsage回调。
- Claude使用双向stream-json，stdout持续读取与stdin写入分开，防止启动信息和大输入堵住双向管道。保留用户既有配置、代理与Windows Git Bash环境；只剥离明确的内部session标记。没有读取用户真实配置，也没有重新登录。
- Claude运行中追加指令通过SDK hooks在当前主回合边界注入；子代理不能领取，Stop时处理待送输入与停止之间的竞争。写入成功才确认投递；握手不支持时保留原运行，但不提供追加能力。
- Codex使用app-server的stdio JSON-RPC，追加输入走`turn/steer`并绑定`expectedTurnId`。thread/resume的`excludeTurns`仅缩小响应，不清掉模型上下文。恢复遭明确协议拒绝可新建会话，传输/进程失败不能在坏连接上偷偷新建。
- Claude与Codex返回的Session都没有设置通用CleanupRequired/TerminalObserved；不能因为daemon支持这些接口就宣称每个provider都提供同样的保障。

### 配置、会话和进程复用

- MCP三态区分未设置、显式空集合与有内容；只有受管配置存在时覆盖本机MCP。Codex写入任务自己的配置，写入失败或缺任务home时直接失败。自定义启动前缀也需遵守受管配置优先级。
- warm pool按provider/session定位，再核对可执行路径、命令前缀、参数、cwd、模型、thinking、tier、MCP、brief、配置摘要与显式环境指纹。指纹变化会关闭旧进程；未传入的ambient配置不自动包含在指纹内。
- 池内默认保留最多8个闲置进程、15分钟TTL；旧timer按具体entry身份判断，不能误杀同key的新进程。`Close`再次调用直接返回true，不能把这个值解释为此前关闭失败已恢复。
- 复用进程不静态继承上一任务的临时身份。白名单overlay每轮更新、结束时清空；读取时先清旧键，文件缺失或inactive不回退旧值。这里是源码机制，没有读取或生成真实凭据。
- overlay临时写入后rename，没有fsync；Windows不使用chmod提供ACL保证。Claude/Codex的clear调用忽略错误，不能无条件宣称闲置时清空一定成功。外层能力与这些失败边界都必须保留。

### Windows进程控制：按实现修正旧注释

- `codex.go`和`codex_process.go`部分注释仍称Windows只杀直接子进程、不能确认整树，0110的阅读note曾引用这一说法；0116读到实际helper后作出纠正。
- **实际`server/pkg/agent/proc_windows.go`先CREATE_SUSPENDED，再分配Job Object，最后恢复线程。** Job设置KILL_ON_JOB_CLOSE；按`*exec.Cmd`保存归属，防止PID复用误杀。停止通过TerminateJobObject，清理通过ActiveProcesses为零确认。
- `codexInitializeRetrySupported()`在Windows实际返回true；只有本次取得Job归属且清理确认为真时，重试门槛才满足。取得归属失败会告警并继续无归属运行，届时只停止直接子进程、清理确认返回false；恢复初始线程失败才直接终止启动。
- 这一实现与先前阅读的`server/internal/daemon/processtree`辅助进程实现不同。不能把两条路径的启动窗口和证明范围混为一谈。本轮只读，未做Windows进程实验。

### 运行状态、最终交付和日志

- Codex把最终答案、全过程消息、工具结果和用量分开。`final_answer`才是优先交付内容；明确空答案或只有commentary不能将过程叙述冒充交付。最终答案到达仍要等待`turn/completed`，`thread/status/changed`不决定终态。
- 先过滤其它thread，再用当前turn过滤恢复期间的旧事件；没有turn ID或旧协议不发开始事件时保留兼容分支，源码明确承认不能区分所有迟到历史事件。不能宣称完全隔离已经被证明。
- 初始化、thread准备、首条进展、长期静默、取消、进程清理分别限时。取消先发interrupt并等待回合完成，单个RPC应答不算终止完成。只对满足内部条件的初始化/模型目录失败重试一次；这与用户要求的开发返工三轮不同。
- 连续两个独立Guardian review报告429基础设施故障会打开停止开关；带riskLevel的策略拒绝不按该故障计数。重试判断里的“未观察到工具/进展”是观测条件，不是对外部副作用的独立证明。
- Codex增量文本按item聚合，通道接受后才推进已送前缀，完成快照用于补尾；若快照与已送前缀冲突，只告警并保留原增量。detach时即使最后flush失败也清空stream，因此这不是持久补发保证。Claude部分trySend满通道直接丢消息，不能沿用“zero dropped”注释。
- patch日志区分新增/删除的全文与修改diff，先脱敏再按UTF-8限长，保留路径和截断标记；MCP工具日志不复制result正文，保留工具、来源和结果概要。日志中的unknown/truncated不能展示成完整证据。
- Codex用量按当前/刚结束turn归属，首样本last、之后total差分；JSON-RPC缺失时才用相同thread的rollout补值。session解析有1MiB行上限且该解析函数未检查scanner.Err，可能只得到部分记录。这里只读解析代码，没有读取实际会话。
- daemon模式中的exec/patch等工具请求自动接受，这是运行时工具处理机制，**不是用户要求的开工和上线人工审批**。AgentTerm后续对齐不能把这两层混用。

### HTTP接单、补投和恢复

- 控制HTTP默认30秒；大技能下载独立使用按大小制定的context预算。HTTP与WS能力声明不同，不能让HTTP宣称自己可消费WS专属调度提示。
- claim响应对强制复查回执区分“字段缺失”和“显式空集合”；批量领取短限时，失败部分保留已领取任务。领取结果不确定要走原任务reclaim，不能直接把未知当没领到。
- 支持claim合同的Start必须带runtime和dispatched_at，总30秒内短重试；旧服务端只尝试一次。409明确拒绝旧claim；无效JSON不重试；空应答不假定补充输入能力已协商。
- cancel ack除清理三态，还携带部分工作分支、保留目录、Finalize失败与退休session。完成和失败同样保留交付与续接信息；取消不能吞掉已做工作的唯一入口。
- 终态HTTP退避4/8/16/32/64秒，最多六次请求，仍受context约束；与持久outbox和开发返工次数分别计数。5xx/408/429可重试，其它4xx及显式响应校验错误不可重试。普通JSON解码错误未标记为永久错误。
- 实时消息、进度、session pin、context receipt仍为单次post。无响应正文调用忽略io.Copy错误，收到2xx即可返回；这不证明客户端完整读取了应答，更不能证明全部实时日志已保存。
- runtime离线原因含稳定code、修复说明和installing，区分等待恢复、正在安装与需要人工修复。workspace ETag缓存无缓存却收到304时报错；GC批量接口只在明确路由不存在时退到逐项查询，不把授权失败或临时故障放大成大量请求。

### 测试源码的证据边界

- DSH与大量Claude/Codex回放用例使用fake CLI，执行用例在Windows跳过；自身test binary模拟管道背压也不是实际CLI。本轮所有测试均未运行。
- `claude_resume_test.go`名为warm的子例每轮用新cwd，不能据此证明同进程命中；`warm_pool_parity_test.go`确有恒定cwd和冷三次/热一次spawn断言，但仍为fake。
- warm真实集成测试有agentintegration标签和显式运行开关。两回合测试检查codeword、session、流、usage和reuse；工作负载测试由harness独立运行`go test -race -count=1 -cover`并核四包90%覆盖率及原测试内容。
- 工作负载测试只在prompt要求vet/gofmt，未独立检查；followup测试文件不存在会被`changedTestFiles`跳过，不能证明第二轮未删除它们。取消分支只要求不completed，没有断言确实cancelled；未配对工具调用只记录。测试名称与注释不替代实际断言。

下一项仍是继续全量阅读，先接Codex直接辅助模块与测试，再按账本展开未读页面、服务和平台代码；没有缩成抽样，也没有进入产品修改或达标验收。

## 逐批阅读记录：0120–0165

此段接续上一段历史断点。确认进度从134个完整文本、2837498字符增加到210个完整文本、3715454字符。0150输出曾被上下文截断，丢弃pending后重发，完整看过才确认；没有计入未看到的内容。账本逐批保留文件、字符偏移和机制说明。

### 已读范围

- `packages/views/layout/panel-nav.tsx`及`packages/views/layout/panels/`全部跟踪文本（实现与测试）；以账本筛出该目录未读项，结果为空。
- `packages/core/inbox/`全部跟踪文本（实现与测试），包括筛选、分组、已打开行保留、偏好、查询、变更、重试、实时更新、延后唤醒和徽标一致性；账本该目录未读项为空。
- `packages/core/issues/sidebar-list.ts`、`sidebar-project-prefs.ts`及测试、`stores/sidebar-kept-store.ts`及测试、`stores/sidebar-tree-store.ts`及测试；`packages/core/issue-views/preferences.ts`。
- `packages/core/agents/index.ts`、`derive-presence.ts`及测试、`use-agent-presence.ts`；`packages/core/runtimes/derive-health.ts`及测试；`packages/views/runtimes/components/runtime-machines.ts`、`packages/views/issues/surface/activity.ts`。
- `packages/views/inbox/components/use-filtered-inbox-rows.ts`、`use-kept-open-inbox-row.ts`、`use-leave-inbox-row.ts`、`inbox-page.tsx`。主页面64035字符完整；该页面测试和其它子组件仍未全读。
- 指定`use-agent-presence.test`前缀未输出文件，不计为读过不存在的测试。以上目录闭合不代表其所有外部依赖闭合，更不代表全仓闭合。

### 工作导航、偏好与团队

- 工作栏页头48px、导航行32px、子任务行26px，列表共享滚动容器。Disclosure退场期间inert、结束卸载；显式定位等展开动画结束再滚动，减少动画模式即时处理。
- 同一Issue可能出现在收藏、项目、视图与收件箱，只有实际打开来源亮起。异步路由抵达前保持旧选择；打开任务不自动展开项目，只有显式“在侧栏定位”展开祖先。完成或转派使任务离开筛选时保留当前行到用户切走，删除则清除。
- 依赖未就绪、依赖失败、明确无匹配、服务成功空列表分别表达，不能统一成空状态。项目默认5条、增加10条；计数用facets。项目总计`issue_count-done_count`不等于当前筛选结果数量。
- 拖拽阈值5px，阻止松手误导航；状态按钮不嵌入任务链接；菜单与计数同槽位。无项目新建显式`project_id:null`，防旧草稿带入项目。目录功能取决于扩展能力；不能从测试mock推断所有分发版均有。
- 服务端保存整份用户偏好，加载前禁止覆盖，写入按query scope串行，排队写携带原workspace，只有最后一笔结束才invalidate。未保存前可沿用设备旧值；设备展开状态按workspace隔离，locate不持久化。失败回滚依赖previous存在。
- 仅明确404的收藏自动移除一次，500等错误不当成对象消失；拖拽时冻结呈现，避免实时更新移动手下目标。
- 团队将可用性与负载分开：在线但排队不是掉线；非online且有queued才待处理；stuck优先working，历史终态不计当前负载。Issue活动把带wakeup的deferred计queued，与Agent负载口径不完全相同。
- runtime为online时信任服务状态，非online再按5分钟/6天区间分类；presence查询失败存在空数组降级，不能当权威“无任务”。机器按mode+daemon聚合同机provider，任一provider在线可令机器在线；异常数是provider数，非任务数。

### 收件箱数据与交互

- 一Issue一行，通常展示最新通知，定位最早未读评论或失败run；reaction次优先，app request保持原目标。筛通知类型或actor时展示最新匹配通知，不能先去重再筛。无Issue通知按自己的ID独立保留。
- 标已读覆盖目标及同Issue活跃通知；标未读只改目标，防复活已处理通知。列表可乐观更新，账号级总未读数只读服务摘要；删除成功才更改视图，恢复归档保留原read状态。
- 明确区分首次失败和刷新失败：前者显示错误/重试，后者保留已有行。408/429/502/503/504及网络TypeError有3次重试（含首次4次），其他错误仍有1次重试；指数退避、Retry-After与抖动属于读取恢复，不等于开发返工次数。
- 实时更新先取消旧请求再invalidate，防首次响应清掉待刷新标记；局部patch保留invalidated，不给旧协议行伪造新字段。删除直接清理缓存并刷新summary，不依赖socket回声；打断列表读取时补读。
- 筛选按workspace持久化；同维OR、跨维AND，每维可否定。服务能力按字段缺失/null/数组区分，空响应为unknown；不能用局部patch或版本号宣称能力。归档不支持Agent维度。当前行的已读/Agent pin仅穿透各自维度。
- 当前行因外部归档、延后或字段编辑离开列表时保留位置与原因；本人主动处理则先下后上前进，支持撤销。批量撤销只有启动时本地cache掌握的ID，不保证覆盖并发新通知；退订撤销恢复原订阅来源，不能简单重新subscribe。
- 侧栏三tab可独立浏览并保留正文；compact整页tab切换清除选择。超limit仍保留当前行，超过50条才虚拟化，共用工作栏scroll。hover预览按下即关闭，防延迟重新盖住详情。
- 归档深链用target lookup，不为找一条任务强拉全部页；带筛选查不到再查presence，区分被筛掉与不存在。已解析项消失留在Inbox，未知共享链接才fallback任务页；加载/失败时不误跳转。
- 详情按Issue ID挂载，新通知不清草稿和滚动；点击立即改高亮/URL，昂贵详情延后渲染。定位评论每次打开固定一次，已读回写后不再跳过用户要看的内容。
- compact详情四态都需可返回，IssueDetail拥有唯一滚动容器，外层不重复套overflow。桌面列表位于工作栏，主页面只显示正文。J/K、E、U和命令面板复用同组处理动作。
- 延后通知的本地日历选项不同于用户的派工时间窗。唤醒定时加1.5秒余量、单次不超1天，focus时补查。自动归档原因只在内存保留30秒，不能充当持久交付回执。

### 边界与待补证据

- 本阶段所有测试只读、未执行。jsdom尺寸、fake clock、mock fetch、QueryObserver及伪服务器不证明真实浏览器、多窗口、服务端鉴权、断网或Windows运行。
- 徽标收敛测试覆盖25个固定seed、每个40步交错，fake server复用生产去重函数；不能当独立SQL对账或任意消息丢失证明。
- 虚拟化测试人为设置offset/rect；100Agent测试是合成数据；时间边界有前后1秒用例但未覆盖精确阈值，DST用例未固定真实切换时区。
- `inboxFacetCounts`自身没有列表过滤函数中的延后排除，是否一致依赖调用方输入；不要仅看注释判为任何输入都一致。`inboxSnoozePickedTime`未显式校小时/分钟范围。
- 收件箱主页面desktop空正文仅显式处理liveFailed，其它归档/lookup错误在侧栏或listPanel处理；后续需读测试和实机核对，不能笼统声称各表面都一致。

当前下一处：`packages/views/inbox/components/inbox-page-query.test.tsx`及`inbox-page.test.tsx`，再读主页面直接子组件；其余模块仍按全量账本推进。产品代码、打包与验收继续等待全量源码阅读完成。

## 逐批阅读记录：0166–0189

本段取代上一段的历史接续点。确认进度从210个完整文本、3715454字符增加到287个完整文本、4218283字符。0171上次输出未看到，先核实0170已确认，再丢弃0171 pending并重发；完整看到后才ack。本段包括前次已读但未汇入正文的0166–0170。源码基线不变，未运行测试、未改产品、未打包。

### 已读范围

- `packages/views/inbox/`全部60个跟踪文本，共476678字符：主页面及查询/交互测试、列表与行、浮动操作条、保留原因、快捷键、撤销、筛选与标签、延后、退订、删除确认、配额提示、预取与导出索引。目录数量包含此前已读内容，不计为本轮全部新增。
- `packages/core/notification-preferences/`全部8个跟踪文本，共28648字符：默认值、预设、最小patch、查询、串行mutation及测试。
- `server/internal/inbox/`全部12个跟踪文本，共69581字符：类型注册、投递、自动归档、延后、订阅投递层级、上限整理及测试。
- `packages/core/types/inbox.ts`全文5426字符。上述目录的账本未读项为空，但其API handler、SQL、调用方、事件总线等外部依赖尚未全部读完。

### 列表、详情与视觉交互

- 普通通知列表用两行：第一行给标题，第二行放动态、任务活动、状态与时间；任务活动只显示徽标，避免与左侧头像重复弹出卡片。自定义状态同分类仍保留自己的颜色与名称，状态目录按通知自己的workspace读取。
- 行使用`div role=button`及键盘激活，避免原生button嵌套交互控件。普通点击选中正文，修饰键/中键独立导航；归档按钮和菜单不误选行。悬停入口依据`hover:hover`而非窗口宽度；触屏用同一动作定义的紧凑菜单。
- `InboxList`以58px估高、上下各400px overscan做虚拟滚动，首帧seed保高度以恢复滚动。焦点落容器并`preventScroll`，方向键按完整数据寻址，用Virtuoso滚入目标而不拉动整个外壳。Tab只能到已挂载行，这是已知取舍。
- 收件箱动作条悬浮于正文列，按容器宽度40rem隐藏快捷键、32rem隐藏名称，仍保留aria与tooltip。未处理态为toolbar，已处理态为status；减少动画模式即时显示。不能把未处理按钮原样留在已归档状态。
- 三标签在窄工作栏只展开当前名称，其余保持图标；未读数始终可见，延后数随tooltip或当前标签显示。左右键循环选择，元素不换身份以保焦点。布局前测量、ResizeObserver和中途动画接续共同避免切换跳动；代码未显式过滤该处的修饰键/IME。
- 首次查询失败留错误入口，已有数据刷新或lookup失败保旧行；归档离页查找只重试目标查询。详情按Issue身份保挂载，已读回写不重选定位锚点。测试中的390/669/768/951/1440是mock分支，不能证明CSS或实机尺寸。

### 操作、撤销与筛选

- 自动归档/转派导致当前通知退出列表时保留正文并解释原因；本人显式归档、延后、退订则前进。清空、筛空、归档空、延后空、尚未选择分别呈现。
- toast撤销窗口10秒，只有最新toast响应Z；旧toast按钮仍保留各自撤销。页面内inline撤销可在toast消失后使用，等待中避免重复提交；键盘让位编辑域、输入法、菜单、modal、Issue Peek和已消费事件。
- 归档保留真实read状态，归档页仅隐藏未读标识和读态切换；恢复后带回原状态。延后撤销恢复未过期旧时间，或恢复原read；组件离页后仍由promise或mutation级回调报告结果。
- 退订入口等待任务、Agent和订阅已知；本人任务/本人Agent任务不提供。子任务数量未知也让用户选单项或子树，不能默认扩大。单项undo恢复原订阅来源；子树没有伪造的单项撤销。行级可退订判断只用归属投影，没有再次核订阅列表。
- 删除对话框等待服务回执，pending禁重复及取消，失败留框可重试；批量归档先确认总范围。这里只读删除实现，没有执行删除。
- 筛选菜单按通知字段、Issue字段分组。打开时固定“已用维度”位置，避免切换后选项跳到鼠标上方；搜索字段与值，值最多50项。每维计数忽略自身条件，归档计数取全归档服务facet，不从已加载页猜总数。
- 服务能力unknown保留但休眠条件，unsupported才清除相关旧选择。旧归档服务不提供会被忽略的type/received/否定条件，归档不提供Agent状态。facet失败有错误和重试，菜单关闭动画完成才卸载，外部打开时恢复焦点到原入口。
- 预取先当前项之后两个邻项，再最多三个未读候选；逐Issue等待，guest不预取runs。缓存同时用identifier和UUID，hover可补取。effect只依目标ID和workspace，取消仅阻止后续项，不证明在途请求停止或权限变化立即重算。

### 通知偏好与服务投递

- 通知偏好不是侧栏整份偏好：UI整对象按render快照派生最小patch，工作区scope串行保存，变量保留原slug，最后一笔完成才刷新偏好与订阅者列表。rollback仅在当前值仍等于本次乐观值时还原，没有版本号，不能保证ABA同值竞态。
- 前后端已读默认值对应：状态变化默认静音；完成和实际触发Agent默认自动归档；其余编辑动作默认不归档；旁观者默认key_updates。聊天回复、评论、提及和小队交接各有独立偏好，静音评论不应吞提及。
- 自动归档只处理member自己的该Issue通知。偏好读取失败/坏JSON保留通知；普通扇出批量读取偏好失败却回默认值，两条路径的失败策略不同。完成reason优先，Agent触发用旧reason加新trigger兼容旧客户端。
- `Deliver`拒绝未注册和退休类型，成员可静音组先查偏好，再调用插入。成员资格由SQL插入快照决定，具体SQL待读。`Deferred`只在内存暂存事件，要求调用方commit后Flush；先清内存再publish，不是持久outbox。
- 延后中的普通新通知加入原延后；直接提及、指派、失败、需确认应用动作、依赖完成等可提前唤醒，@all和旧squad提及不唤醒。坏提及JSON按唤醒处理。插入成功但提前唤醒失败返回inserted=true、保留延后，不能把它解释为唤醒成功。
- 订阅区分all、key_updates、delegated：旁观原因只有任务属于别人时缩减；manual/autopilot全量；delegated单独口径；项目订阅的全量覆盖由调用方另加。无负责人不算别人的任务，小队不属于单一成员。
- 活跃上限2000，后台30秒一轮、轮预算25秒，500条一批最多20批；先校正延后返回排序并确认全部settled，再归档超限行。锁跳过或预算不足重新排队，隐藏项目查询失败不贸然整理。事件仅向member广播，reason为inbox_limit。排序SQL与进程重启恢复未由本目录证明。

### 限制和下一处

- 空态“恢复后打开”测试实际只核invalidate先于导航，未核恢复行存在；组件刷新异常无覆盖finally。自动归档原因在cache缺Issue时接受本地动作，assignment只比ID不比type；不能把原因提示当独立执行证据。
- 归档字段支持状态在hook内只降不升且无显式workspace重置；是否由上层重挂隔离仍待核。延后列表没有虚拟化和本地错误出口，旧服务按行请求失败可能一直显示skeleton。
- 主页面测试替身、虚拟列表全行mock、fake API/Date、内存event bus和fake SQL计数不代表浏览器、实际数据库或跨进程。所有测试只读未运行。registry的前端类型对账测试已读，但本轮未执行它。
- 下一处为`server/internal/handler/notification_preference.go`及其测试，再接inbox handler和SQL；继续完整覆盖其它未读模块。产品实现、打包与验收仍等待全量阅读完成。

## 逐批阅读记录：0190–0192

接续上一段，新增3个完整文本：`server/internal/handler/notification_preference.go`（11230字符）、同目录`notification_preference_test.go`（19572字符）、`server/pkg/db/queries/notification_preference.sql`（1278字符）。累计290个完整文本、4250363字符，pending为空。

- handler先要求用户身份，普通GET/PUT/PATCH使用context workspace。组和值分别白名单；others_issues只接受all/key_updates，不能静音；旧after_auto_archive仍接受stay/next以兼容旧客户端，不代表新UI还按next跳转。
- PATCH冲突时SQL用当前jsonb与EXCLUDED按键合并；PUT保整文替换兼容，并补旧客户端省略状态通知所表示的all。GET默认静音值显式返回；坏存储JSON回空默认而不是错误，内部prompt标记剥离为独立布尔字段。
- 一次性prompt接口只准auto_archive_*合法键，SQL单条UPDATE按user_id和非空marker跨workspace合并并去标记；空对象保原偏好但清标记。SQL未额外join当前成员关系，不能把“用户所有待确认偏好”说成“当前有权限工作区已重新核权”。
- issue写入的“触发Agent”只认queued/coalesced；comment另认deferred/steered。不能把不同触发路径的所有deferred统一解释成已经接单。
- 测试用httptest直接调handler并查测试数据库，含PATCH不覆盖其它键、默认不强制落盘、旧PUT通过Deliver影响真实插入的设计、两workspace同用户resolve而另一用户保持pending。缺测试数据库会skip，当前未运行；不作为持久化实测，也未覆盖完整HTTP鉴权中间件。

当前下一处：`server/internal/handler/inbox.go`及其读/归档/延后入口，再接`server/pkg/db/queries/inbox.sql`与`inbox_archive.sql`及对应测试。继续全量阅读，未进入产品实现或验收。

## 逐批阅读记录：0193–0206

本段接替上一处断点。0193上次输出没有看到，先discard再完整重发后确认；不是重复计数。新增286346字符，累计310个完整文本、4536709字符；此处为主线程已读量，尚不包含下面并发支路。未运行任何测试、未改产品。

### 完整读取的文件

- `server/internal/handler/`：`inbox.go`、`inbox_read.go`、`inbox_archive.go`、`inbox_snooze.go`，以及`inbox_access_test.go`、`inbox_archive_legacy_types_test.go`、`inbox_archive_test.go`、`inbox_delete_test.go`、`inbox_issue_read_test.go`、`inbox_limit_test.go`、`inbox_read_test.go`、`inbox_snooze_test.go`、`inbox_test.go`、`inbox_write_access_test.go`；另完整读取`agent_access.go`。
- `server/pkg/db/queries/inbox.sql`、`inbox_archive.sql`全文。
- `server/internal/inboxread/guard.go`、`guard_test.go`，目录2份文本全部闭合；`server/internal/metrics/inbox_read.go`全文。

### 数据与操作规则

- 活跃列表按`GREATEST(created_at, returned_at)`及ID倒序限2000个原始通知行。旧归档接口按200个Issue组限量，每组最多返回最新通知及另一条评论锚点；新接口默认50、最大100个组，使用时间+ID游标分页。
- 通知类型、发送者、接收时间先过滤，再选每组最新匹配通知；任务属性和未读后过滤。无Issue通知即使在否定任务属性条件下也不匹配。筛选计数独立忽略自身维度，类型/发送者使用各自代表行的读态。匹配通知自身的评论锚点优先，缺失才用该组最新锚点。
- 游标scope绑定用户、工作区、规范化筛选、group与精确类型，防止错误续页；它是可重算摘要，不是授权签名。项目可见性每页重新求值，在分组分页前过滤，不绑定游标。精确notification_types/group只用于分页接口，facets没有同样参数。
- 列表仅把关联Issue的new_comment正文缩至200码点，保comment_id；无Issue通知、其它类型与单项返回保全文。返回规范Issue identifier避免UUID打开后改址重挂。码点截取保证UTF-8，不保证字素簇完整。
- 已读选中项与同Issue活跃兄弟，SQL单语句CTE；未读仅选中项。读取归档项会同时读取活跃兄弟，保其它归档项。按Issue外部阅读跳过未来延后，count为0不广播。单工作区未读数数原始行，跨工作区摘要数最新行未读的组，两者不能混用。
- 单项归档及恢复采用目标和兄弟两次写，兄弟写错误被忽略；不是原子成功。count的目标项变化由先读prev判断，串行幂等测试不能证明并发count精确。恢复保read，只有选中行获新returned_at。
- 延后整组并令最新行未读，改时间保原snoozed_at，范围为未来且一年内。提前结束和可选标已读也是两次写。批量已读/全部归档跳过未来延后，完成归档包含它；ArchiveAll/ArchiveAllRead只清returned_at，不能把注释泛化为所有归档路径都清过期snooze元数据。
- 清理超限按行而不是整Issue，隐藏和未来延后行既不占额度也不被清理。先规范成每组最新一行持返回排序；SKIP LOCKED后另查settled，仍有被锁旧rank则不归档。handoff只清更旧行，反向到达不清新行；恢复/到期任务不因旧created_at立刻又被归档。

### 查询与权限

- 查询保护器默认每进程并发2，排队20项/200ms，事务建立200ms、SQL3秒、请求5秒、清理250ms；多实例不是共享额度。SQL开始后不随HTTP断开释放额度，非PG传输错误等待数据库预算后再释放。合同是一个完整扫描的sqlc查询，不能泛化为任意多语句；Commit错误分支未赋uncertainUntil。
- 账号汇总按current/next代合并；已开查后的刷新进入下一代，避免修改后再返回旧快照。每代独立预算，旧代成功立即返回，无完成后缓存；已取消调用者仍占waiter到该代完成，防取消风暴留下无限后台任务。人类与Agent可共享同账号查询，但各自结果另建切片过滤，不污染共享值。
- 可见Agent与可调用Agent分开，管理员可见不代表可调用私有Agent。A2A沿顶层人类originator；public_to workspace允许无originator的内部系统/Agent，member目标不允许，team目标当前无效。guest被明确阻止调用，但owner/member目标分支未强制成员查询成功，仍须核外层权限，不能称整条链已完备。
- 个人通知机器访问须task_token、非已知终态、原人类originator、Agent身份和当前runtime owner相符。无source按人类处理，依赖Auth清洗header；cloud-node不通过。未知任务状态被当非终态，不能误称未知状态失败关闭。机器禁止删除通知；人类删除仅同视图同Issue组，保另一个视图历史、底层Issue和run。

### 测试证据边界

- 已读测试设计包括205个相同时间组分页、过滤后选评论、跨用户/工作区隔离、私有项目撤权、实际DB事务锁、限流与两种汇总到达顺序。这里只读，未执行，不能记为通过。
- 延后到期用SQL改时间，trim用手动Flush；不是自然时钟或后台调度验收。逆序handoff是顺序调用模拟，非同时并发。guard单测用fake Tx，真实DB设计另在handler测试；三实例压测不证明部署环境SLO。插入延后事件测试部分只核函数返回类型，非端到端消息送达。
- `handler.go`的`loadInboxItemForUser`、Auth路由、private project调用链与generated wrapper仍未全文读完，不以当前覆盖宣称完整鉴权链闭合。

## 2026-12-01 并发阅读调整

用户本轮明确允许“本任务最高3并发”，覆盖本任务旧单线程限制；不改变“全量读完后再实现”的顺序。主线程继续handler和权限主链；子代理分别读项目与搜索，最多主线程加两子代理，不再递归派生。

- 项目支路：`packages/core/projects/`、`packages/views/projects/`，69文本；专用账本`backups/multica-source-read-20261201/lane-projects/manifest.json`，正文`docs/multica-source-projects.md`。
- 搜索支路：`packages/core/search/`、`packages/views/search/`，34文本；专用账本`backups/multica-source-read-20261201/lane-search/manifest.json`，正文`docs/multica-source-search.md`。
- 支路不写主账本和公共文档。每批完整阅读再确认；主线程汇入时校验固定SHA、连续偏移、具体结论和无重叠，并保留reader来源。子代理已读不得改称主线程逐字已读；主线程整合也不得冒称独立review或产品验收。派发量不计已读量。

此处分工已接续至下面记录；下一处以顶部进度及任务状态为准。

## 逐批阅读记录：0207–0254

0207–0210由主线程读完两份文本；0211–0233汇入项目支路，0234–0245汇入搜索支路；0246–0254由主线程读完权限与身份校验16份文本。主账本从310/4536709增加到431/5562907。0246跨上下文输出未见、0249合并输出截断，均discard重发全文后才ack。没有改产品或运行测试。

### 范围与阅读者

- 主线程：`server/internal/handler/{handler.go,private_project_inbox_relations_test.go,project_access.go}`；`server/internal/projectaccess/`四份文本；`server/internal/middleware/{auth,auth_test,daemon_auth,daemon_auth_test,session_renewal,session_renewal_test,task_token_workspace,task_token_workspace_test,workspace,workspace_test,guest}.go`。
- 项目支路Meitner（`01a23114-e6a8-7583-a24e-76f1ebd4ab96`）：`packages/core/projects/`22份、`packages/views/projects/`47份，共524248字符；[项目阅读文档](multica-source-projects.md)。
- 搜索支路Euclid（`01a23114-e7e8-7b33-8f31-81613662b75b`）：`packages/core/search/`2份、`packages/views/search/`32份，共274942字符；[搜索阅读文档](multica-source-search.md)。
- 两支路首次合并已校验固定HEAD、103份文件SHA、连续偏移、完整终点、无pending、主账本起点一致且互不重叠；每批保留`reader`、`readerLane`、`sourceBatch`。主线程读文档正文并检查文件表，不冒称主线程重复读了这103份源码。

### Handler与项目可见性

- Handler启动配置区分API地址、应用地址、可信代理、插件无Cookie独立origin；文件送达能力由adapter和storage同分支显式声明。New装配并不证明worker已在router/main启动。writeJSON先序列化再写长度；功能未开启403，版本冲突409。
- `loadInboxItemForUser`先校UUID/workspace/owner触发关系，再校recipient为本人member、Issue/project可见性；guest无Issue对象另核。GetInboxItem任意查询错误折成404，不可沿用其它owner查询的503/500区分。
- 私有项目只对project_member可见；workspace owner/admin的管理权不直接赋可见性。guest只看加入的项目并隐藏无项目对象。运行可见性受原发起者（缺省accountable）及Agent owner共同限制。
- 评论/附件需追溯Issue项目；quick-create需同时看到目标项目与父Issue项目；run-only autopilot也需解析项目。TaskProjects按页至多两次批查，无项目列表返回true，chat及guest仍依赖外层限制。
- 隐藏对象与不存在对象用同样响应；给无项目访问权的Agent owner派工提前给稳定403原因。chat运行撤权时剥项目上下文但保留会话关系，恢复权限后可重新带上下文。
- 边界：`hiddenProjectsForAgentRun`在无private项目时直接空集合，而通用ForPrincipals仍会处理guest；ForPrincipals无主体或任一主体非workspace成员时返回仅private集合。不能把所有helper概括为完整guest授权。assignment预检的部分查询错误交外围验证处理。

### 身份、工作区和失败状态

- Auth先清客户端ActorSource/AgentID/TaskID，task-token按服务器记录重签身份；DaemonAuth还清UserID，daemon身份走context。公开可读的AgentID+TaskID不是身份凭据。
- task-token在覆盖workspace前严格解析全部query，检查每一个重复header/query selector；空值未指定、格式错误400、不存在slug404、不同workspace403、查库失败500，不能把请求悄悄改投绑定工作区。URL成员中间件再核绑定。
- 云凭据无效401、验证服务临时不可达503，避免短暂故障使客户端丢弃可用认证。普通PAT和daemon缓存有效期受凭据剩余寿命钳制；legacy daemon owner需同claim唯一记录，解析失败不缓存，最终拒绝仍依赖下游runtime绑定。
- Cookie会话只在安全方法和续期窗口重签，并同步CDN有效期；Bearer和写请求不续Cookie。失败保当前请求，不把源码注释“仍至少半个TTL”当保证。
- 两个workspace resolver实际不同：公开helper先header slug后query slug，查错可回退ID；内部resolver先query slug后header slug，slug查错立即404。测试只核公开helper，未证明注释所称统一顺序。后续实现应明确唯一语义，不照搬冲突注释。
- guest使用METHOD+等长单段通配白名单，未允许的请求默认拒绝；壳层部分后台读返回200空结果，不能拿这些空结果判断系统不存在Agent或任务。对象行过滤仍是另一层。

### 测试与未闭合范围

- 私有项目关系测试设计包含撤权后read/unread/archive/unarchive持久状态不变、订阅/标签/属性usage_count不暴露隐藏对象、视图偏好拒写；仅直接handler/部分middleware+DB夹具，不是完整Auth路由。
- Auth/Daemon缓存测试依Redis，未配置或不可达会skip且夹具会清逻辑测试DB；本轮未执行。Cloud多数使用httptest假服务，缺本地owner例才用DB。workspace测试数据库不可达会skip，只测公开resolver。
- session测试按TTL比例构造时间，检查sid、Cookie属性、过期401及有效请求CSRF。opaque-cookie例使用nil queries，不证明所有有效PAT-cookie都被禁用；legacy过期例从过期token造CSRF，不能泛化为浏览器真实生命周期。
- 路由装配、auth缓存底层、更多handler/SQL与其它全仓文件仍待读。项目/搜索第二组虽已各自确认源码范围，待文档交付和主线程合并后才计入总覆盖。

## 逐批阅读记录：0255–0270

0255–0256由主线程读完Auth三种缓存及三份测试，新增20683字符。0257–0263汇入项目基础支路24份133034字符，0264–0270汇入搜索基础支路20份141731字符。累计481份完整文本、5858355字符；两路第二组无pending、逐段连续，44份当前源码SHA与个人/主账本一致，文档路径和哈希表对应；主账本备份在`manifest.before-parallel-merge-0256.json`。主线程已读两篇正文，源码reader保留原子代理身份，不重复计数。

- 主线程：`server/internal/auth/{daemon_token_cache,membership_cache,pat_cache}.go`及对应三份测试全部。PAT/daemon默认TTL10分钟，membership存在性5分钟且不存role；nil/Redis失败回退DB，撤销缓存失败只日志，不能保证立即撤权。daemon v2隔离旧owner形状，但合法JSON不等于完整字段校验。测试依Redis DB11并可能skip，仅读未运行；测试注释60秒与常量10分钟不符，以代码为准。
- Meitner：`packages/core/collections/`、`packages/core/drafts/`、`packages/views/layout/collection-`，见[集合与草稿基础](multica-source-project-foundations.md)。受控排序/选择、36px行和表头、含组头超过80项才虚拟化、嵌入模式父级滚动、窄容器搜索焦点，以及草稿深克隆/浅补丁/上传中断与旧回调边界，均已形成实现要求。
- Euclid：`packages/core/search-index/`15份、`packages/core/command-bar/`5份，见[本地搜索与命令基础](multica-source-search-foundations.md)。补齐worker/host/IDB/cursor同步、新鲜度/回退、排序、上下文注册原位更新和recent保存；明确区分UI query新鲜度与数据新鲜度，空结果不回退server，数据与cursor同事务不等于查询强一致。
- 对首份搜索文档的修正以基础篇为准：useServerSearch实际本地优先；worker没有cancel RPC；新token prepend而更新原位；engine先TopK分页再UI联合分组，不能声称全体候选已统一按类别降权；原始文本500MiB预算不是heap上限；清理只作用当前origin可枚举存储。其它边界及文件证据见基础篇。
- 当前并发为主线程+两名原子代理：下一组分别`lane-platform`（34份，存储/平台/滚动）和`lane-workspace-permissions`（36份，auth/workspace/permissions/status）；独立账本，未合并不计数。主线程接服务端鉴权与路由调用链。不改产品、不运行测试、不打包。

## 0271–0286 与模块粗读接续

第三组70份精读校验后合入：0271–0277来自Meitner的平台34份/158073字符；0278–0286来自Euclid的权限、身份、workspace和状态36份/167172字符。主账本累计551份/6183600字符，pending为空。校验包含固定HEAD、Git范围集合、原始SHA、字符终点、批次连续、与主账本初始偏移不重叠、文档路径/哈希表存在；原reader/sourceBatch及文档指针保留。主线程阅读关键说明并核对资料，不冒称再次全文阅读。备份`manifest.before-0271-0286.json`，回执`merge-0271-0286.json`，可读实现参考见两篇source分册。

- 平台：workspace身份同步与微任务rehydrate；网络失败保会话，401清理与显式logout区分；存储枚举与草稿重置顺序；通知桥；滚动attach恢复/1500ms稳定期/用户介入让步。
- 权限/状态：角色加载未知不等于允许；成员/Agent/Squad身份与工作区query key不同；新建等待服务回执，workspace缓存权威空结果与失败区分；状态category驱动行为、label/icon只展示；成功写入和失败回滚的并发边界分别记录。
- 主线程另用粗读证据核64个Multica文件的全文查看或关键行段，以及2个AgentTerm文件对应段；不增加全文ack。覆盖外壳、导航/标签恢复、UI、mobile入口、collab、SDK、构建/测试设施。具体行段/SHA见`coarse-platform/evidence.json`，机制见[平台粗读](multica-coarse-platform.md)。部分合并输出截断后重读，未见段落不登记。
- 前端业务与server两路继续粗读，既有全文支路冻结。尚未全仓闭合，不改产品、运行产品测试、打包或宣称达标。

## 2026-12-01 模块参考汇总与目标映射

前端116组地图、服务端87家族地图已收回本批冻结交接；主线程核冻结文档和证据SHA，并读关键交接/剩余说明，不冒称再次全文阅读。主线程补核AgentTerm的外壳/导航CSS、创建输入、项目/定时模型、运行摘要、工具目录、受管Agent枚举、Workflow证据与原生批准调用段，形成[全面对齐实施清单](multica-alignment-plan.md)。目标HEAD `c7fdbcc`，现有未提交产品增量保留；具体T01–T10来源和备份/摘要入口见清单。

前端补充分册另收12份候选中的11份正文关键段、1份定位文件，包含Skills创建/添加、Saved view保存编辑、Plugins安装管理、Notifications/Members/MCP/Properties写入；16批、124段，详见独立status和[分册](multica-coarse-frontend-supplement.md)。这些数字只表示支路实际阅读，不增加主全文ack。保留部分成功、不确定回执、版本冲突、授权安装与runtime部署的差别，服务端与mutation缺口单列。

当前主账本仍551份/6183600字符，pending未新增；全仓参考尚未闭合。下一项为清单R0的G01–G07，非提前实现。全部新增内容为研究资料与计划；未跑产品测试、操作业务或打包，不作视觉/功能达标结论。

审核补充分册已冻结整合：12份中11份正文关键段、1份仅定位，共27条记录；主线程核工作树原始SHA、规范化换行后的固定Git blob、冻结产物摘要和旧分册不变。记录间包含95个重复显示的行引用，去重后正文或符号共3183行；不将它们虚增为全文覆盖。前两次主线程检查错误假设粗读记录完全不重叠、含定位记录集只有11份而失败；按原schema区分正文/定位后核对通过，原证据没有修改。回执见`alignment-plan-selfcheck.json`，机制和未读边界见[审核链补充](multica-coarse-review-supplement.md)。

主线程后补`ghsnapshot/snapshot.go:1–398`及`client.go:217–307`，独立证据`check-snapshot-correction.json`。实际是REST分页，修正审核分册对未读文件“GraphQL”的无依据命名；Decided为追查稳定条件，非检查成功/人工批准。未读鉴权生成与重定向策略不作安全保证，分页结果同count仍有竞态边界。完整规则见[检查快照分册](multica-source-check-snapshots.md)，不改原冻结报告、不增加全文ACK，未执行网络或测试。

## 2026-12-01 保存恢复、持久唤醒与外围页面

mutation补充12文件/18记录/1908唯一正文行、wakeup补充12文件/34记录/3417唯一正文行已收回。主线程读分册、核原始SHA/固定Git内容/行段边界/pending为空及冻结文件摘要；mutation与此前skill-detail记录重叠5行仍保留，两个批次不能相加冒称全仓新增唯一行。wakeup分册前次输出截断的正文已小批补读。原两份冻结报告和证据未改动。

主线程另粗读12个外围参考文件及7个目标文件，独立证据`peripheral-target-evidence.json`、[分册](multica-coarse-peripheral-target.md)。涵盖Dashboard、入门/账号/付款返回、语音及GitHub连接发起端；目标文件预览、主题/布局、IPC公开命令与页面入口用于补G07。包含已有阅读的重叠，不增加主全文ACK。两个工作目录曾混用导致只读文件未找到，已用正确目录补读；不把失败命令计覆盖。

已把机制接入主实施清单和总参考；实时客户端、普通事件producer/child写端与scheduler装配分两路续读，最高主线程加两名子代理。待收回不计覆盖。全文账本仍551份/6183600字符；本轮20份既定产品基线摘要未变，产品测试、业务操作、实机、打包均未运行。R0尚未整体闭合，不宣称产品完成。
