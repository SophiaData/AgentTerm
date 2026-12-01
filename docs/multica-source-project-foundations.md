# Multica 项目直接依赖：集合与草稿基础模块阅读参考

本组已全文阅读 24 个文件，共 133,034 字符；包含 8 个测试文件。源码根为 `C:/Users/Administrator/.multica/server`，固定 HEAD 为 `35b54a3742bb51bdf5ffa688655367ec98044862`。证据来自独立个人账本 `backups/multica-source-read-20261201/lane-project-foundations/manifest.json`，reader 为 `lane-project-foundations`，批次 `0001`—`0007`。各文件范围和 SHA256 见文末账本附录。

本次只读取 `packages/core/collections/`、`packages/core/drafts/` 和 `packages/views/layout/collection-` 清单指定文件。未执行测试、未加载产品模块或运行业务 CLI。下文的“测试断言”均指源码中的预期，**未执行**；前组部分 note 中的“测试证明”应按此口径理解，旧 lane 保持原样。范围外实现仅记录导入或调用契约，不据此断言存储、导航、上传服务和权限校验已实现或已验证。旧答复中无依据的磁盘容量及 token 数字不作为本报告依据。

## 1. 入口与范围内调用关系

| 模块入口                                                        | 负责的机制                                               | 外部责任边界                                                                   |
| --------------------------------------------------------------- | -------------------------------------------------------- | ------------------------------------------------------------------------------ |
| `core/collections/view-store.ts` 的 `createCollectionViewStore` | 统一排序、列显隐、筛选、搜索与扩展状态；持久化选定偏好   | 页面仍负责数据查询、实际排序过滤、权限；workspace storage 的实现不在本组       |
| `core/drafts/create-draft-store.ts` 的 `createDraftStore`       | 草稿浅补丁、空数据深克隆、hydrate 迁移、自动清理注册     | 业务字段、有效草稿判定及迁移由调用方定义                                       |
| `core/drafts/cleanup-registry.ts`                               | 草稿 key 注册、持久化移除入口、上传取消后重置内存        | 何时登出、清理哪些 workspace、异常如何对用户展示由外部决定                     |
| `core/drafts/draft-upload.ts` 与 `upload-coordinator.ts`        | 持久化上传元数据、完成附件筛选、独立于组件的上传请求跟踪 | 文件上传 API、服务端附件归属、请求取消是否被实际执行、过期结果隔离均有外部责任 |
| `core/drafts/reply-annotation.ts`                               | 批注形状校验、引用文本转义、回复拼接、引用重定位         | 富文本渲染器、mention 解析与发布流程在范围外                                   |
| `views/layout/collection-list/index.ts`                         | 列表、菜单、显示设置、批量条和单元格的导出入口           | 不提供实体查询或业务批量动作                                                   |
| `views/layout/collection-page.tsx`                              | 页头、scope 菜单、搜索、筛选/显示/创建控件、空态         | `PageHeader` 和 UI primitives 的样式、焦点底层行为未读                         |

范围内能直接连上的调用链如下。箭头只表示源码调用，不表示已经执行：

```text
createDraftStore
  → Zustand persist + merge
  → registerDraftCleanup({storageKey, workspaceScoped, resetInMemory})
  → [scoped 时] registerForWorkspaceRehydration

resetAllRegisteredDrafts
  → upload-coordinator.abortAll
  → 每个注册项的 resetInMemory
      → factory store 恢复深克隆的 emptyData

业务调用方 → startUpload({api, file, clientUploadId, ctx, onSettled})
  → api.uploadFile(file, {issueId, commentId, chatSessionId}, signal) [范围外]
  → onSettled(uploaded 或 failed) [回调由调用方提供]
  → 调用方更新草稿 → uploadedAttachments / hasUploadingDraft
    （最后这一步是接入契约，本组未追读业务调用方）

CollectionDisplayMenu
  → CollectionDisplayButton 作为 PopoverTrigger 的呈现组件
  → 菜单控件调用 sort.onFieldChange 或 onToggle / onDirectionChange / onToggleColumn
    （受控回调，不在菜单内部重新排序数据）

CollectionList → HeaderRow / CollectionRow / SkeletonRow
  → CollectionRowContext → CollectionRowMenu
  → useRowLink 或 useIntentNavigate [范围外]

CollectionNoMatches → CollectionPageState → 外部 Empty primitives
```

`core/drafts/index.ts` 汇总导出 factory、cleanup、coordinator、upload model；批注模块没有从此 barrel 导出。`collection-list/index.ts` 导出列表接口、菜单、批量条、显示菜单与单元格辅助组件；row context 是独立内部入口。页面搜索与 view store 没有在本组直接绑定，绑定关系由各业务页建立，不能把两个模块并列出现当作已连接的调用链。

## 2. 集合视图状态工厂

`createCollectionViewStore` 用 Zustand 将 `sortField`、`sortDirection`、`hiddenColumns`、`filters`、`search` 和调用者的 `extraState` 合成一个 store；额外行为由 `extraActions` 提供。筛选维度的值是字符串数组，切换列和筛选值时创建新数组。`onToggleFilter` 允许业务在一次筛选切换中追加扩展状态 patch，因此 UI 筛选变化可能同时改变 scope 等附加状态，不能仅监听 filters 推断完整行为。

排序有两个不同入口：`toggleSort` 对同一列反向，切换到另一列时选用该列默认方向；`setSortField` 选择当前列时不反向。表头适合前者，显示菜单优先调用后者。若菜单调用者未提供 `onFieldChange`，菜单会回落到 `onToggle`，再次选择相同字段仍可能改变方向。

持久化只包含排序字段、方向、隐藏列、筛选，以及 `extraState` 声明的键；搜索和方法不持久化。storage 通过 workspace-aware adapter 包装，并注册 rehydrate 回调。无持久化数据时 merge 以当前状态加默认值恢复；存在数据时以当前状态叠加 persisted 数据，单独用默认空 filters 补齐新增筛选维度，并把 search 清空。**存在旧 payload 时，不是所有字段都无条件重置为 defaults**：persisted 缺字段会保留 current 对应值。默认对象/数组在这个工厂里未做深克隆，不能套用草稿工厂的深克隆保障。

工厂还透传可选 version 与 migrate 给 persist；具体迁移函数由业务方提供。name 是持久化 key，改名不会在本工厂内自动搬迁旧偏好。失败与边界：本文件未见对 persisted 结构做完整 runtime schema 校验，也未给存储读写错误定义 UI；需由 storage/middleware 与调用方承担。workspace 隔离在这里体现为使用特定 adapter 和注册接口，尚不能确认 workspace 切换、登出、冷启动清扫全链。工厂无实体权限校验、无列表排序算法、无分页请求。

AgentTerm 对齐：表头切换方向与菜单选字段需分开；新增 filter 维度要有 hydrate 默认值；需决定搜索是否临时状态，不能从“返回列表仍显示查询”的组件注释推断此工厂会持久化 search。跨 workspace 时须同时核对旧字段缺省、扩展状态和搜索清空契约。本组没有 `view-store` 专属测试文件，不能报告该工厂已获本组自动化覆盖。

## 3. 草稿工厂、注册与清理

### 3.1 数据生命周期

`createDraftStore` 接收 `storageKey`、`emptyData`、`hasMeaningful`，默认 `workspaceScoped=true`，可提供 `migrateData`。`setDraft` 只把 patch 浅合并到现有 draft；更深层的对象更新需要调用方提交完整对应字段。`clearDraft` 使用新深克隆，优先 `structuredClone`，不可用时 JSON roundtrip；这样重复清空后的数组不会与 `emptyData` 共享引用。

hydrate 将 current 与 persisted 合并，再把 draft 设置为“深克隆默认值 + migration 或存储 draft 的 overlay”，用于补齐新增字段。这个合并仍是浅层，不会自动递归补齐嵌套对象。`hasDraft` 的意义完全取决于 `hasMeaningful`，工厂不自行把任意非空对象认作有效草稿。

创建时自动注册 cleanup；scoped store 另外注册 workspace rehydrate。global store 使用全局 storage，不注册 scoped rehydrate。factory 解决的是状态与登记的一致性，未在本文件提供草稿内容长度、附件数量、业务必填和权限校验。

### 3.2 注册表与冷启动入口

cleanup registry 是模块级 `Map<storageKey, entry>`，重复注册同 key 替换旧 entry。`clearRegisteredWorkspaceDrafts(adapter, slug)` 对 scoped 项使用 `${storageKey}:${slug}`，global 项使用原 key，调用 adapter 的 `removeItem`。`resetAllRegisteredDrafts` 先取消所有被 coordinator 跟踪的上传，再按注册项重置内存。`registeredDraftKeys` 将 key 分 scoped/global 返回，供外部 cold-start sweep 使用。上述删除/清理函数只是阅读对象，本任务未调用。

`register-all-drafts.ts` 靠副作用 import 让 issues 的 draft、quick-create、comment-draft，projects、feedback、agents manual、docs 共七个 store 注册；chat 不在这里导入，由实例 store 自注册。退役 key `multica_task_supplement_drafts` 仍登记为 scoped 清理项，内存 reset 为 no-op。只导入这个模块并不等于我们已确认外部登出入口必定调用全部清理路径。

失败与恢复边界：持久化移除与内存 reset 是两个入口，不应把其中一个等同为全部清理完成；Map 同名覆盖也意味着 key 必须避免不同业务冲突。取消上传在 reset 之前可减少晚到回调写回，但 coordinator 的成功回调仍需 caller guard，见下一节。未核验 storage adapter 的同步/异步异常处理、磁盘清理策略或 logout 流程。

AgentTerm 对齐：业务草稿统一声明空值、有效性、迁移和 namespace；新增 draft store 必须可被冷启动登记发现，实例草稿需独立生命周期登记。附件请求和草稿清空之间应有 generation/version 检查；仅靠卸载 React 组件或清掉持久化 key 无法由本组代码确认彻底终止回写。

## 4. 上传元数据与请求协调

### 4.1 可持久化记录与迁移

`DraftUpload` 把客户端 `clientUploadId` 与服务端 attachment id 分开，状态为 `uploading`、`uploaded`、`failed`、`interrupted`。这些记录保存元数据而不是 File bytes。`uploadedAttachments` 仅提取 uploaded 附件并保留原顺序；`hasUploadingDraft` 判断是否还有 uploading，用于调用者阻止过早提交。它们不在这里自动禁用按钮或发起提交。

`attachmentToDraftUpload` 使用附件 id 或 url 作为 clientUploadId，并复制附件、清空 `download_url` 与 `attachment_download_url`，保留 durable url / markdown_url。这个清洗保障只适用于经过该包装的记录，不能扩大为任何历史持久化值都已移除临时下载地址。

`normalizeStoredUploads` 的实际分支：

| 输入                               | 实际处理                                  | 边界                                                                                            |
| ---------------------------------- | ----------------------------------------- | ----------------------------------------------------------------------------------------------- |
| 非数组                             | 返回空数组                                | 无恢复错误 UI                                                                                   |
| DraftUpload shape 且 uploading     | 丢弃                                      | 页面重载后没有 File bytes，不能继续这个请求；不是自动转 interrupted                             |
| shape 且 uploaded                  | 仅附件 id/filename/url 均为 string 才保留 | 不重新经过附件包装清洗                                                                          |
| shape 且其他 status                | 原样保留                                  | shape 仅要求 clientUploadId/status 为字符串；未知 status 也可能被保留，filename/size 未完整校验 |
| bare Attachment                    | 包装成 uploaded                           | 兼容旧格式                                                                                      |
| 其他垃圾或缺失 uploaded attachment | 丢弃                                      | 这是局部迁移容错，不是严格 schema 校验                                                          |

### 4.2 请求与取消

coordinator 用模块级 Map 跟踪 `clientUploadId → AbortController`，因此请求生命周期独立于 React mount。`startUpload` 注入 API，调用 `uploadFile(file, {issueId, commentId, chatSessionId}, signal)`，函数本身返回 void。请求成功向 `onSettled` 传 uploaded；非取消异常传 failed，非 Error 值包装为通用 Error。catch 发现 signal 已 aborted 或错误名为 AbortError 时只记录日志，不给 settled 回调。finally 仅在 Map 内仍是本次 controller 时删除，防旧请求的 finally 擦掉同 id 新请求。

`abortUpload` 先移除对应 Map 项再 abort；`abortAll` 对全部当前跟踪项 abort 后清 Map。重试、toast、附件状态更新和服务器附件回收均不在本模块中实现。

关键静态边界：

- 同 clientUploadId 再次 start 会替换 Map 中 controller，**不主动 abort 旧请求**；旧请求仍可结束并回调。
- 成功分支没有再次检查 signal.aborted。若注入 API 忽略 abort 并成功 resolve，仍可能出现成功回调；现有取消测试的 mock 是收到 abort 后 reject，未覆盖这一情况。
- 调用者必须在写草稿前确认 clientUploadId/generation 仍有效，不能把 Map 的 finally 身份保护当作结果写入保护。
- 成功 `onSettled` 位于 try 内，若回调自身抛错会进入 catch；非 abort 情形可能再调用 failed 分支。应保持 settled 回调的状态变更与异常策略明确。

权限边界：这里只能看到上下文 id 透传，不能推断服务端验证 issue/comment/chat 的归属、附件访问权、大小与类型限制、内容扫描或取消后的服务端状态。日志实现也未读，不推断其采集策略。

AgentTerm 对齐：把上传任务和渲染组件解耦；取消时同步更新业务草稿；使用唯一请求代次隔离旧回调；提交附件只取 completed；reload 后让用户重新选择没有持久化的 File。若要严格校验历史数据，应明确这是 AgentTerm 的实现要求，不能假称 Multica 当前 normalize 已严格验证枚举和全部字段。

## 5. 回复批注与安全引用

`ReplyAnnotation` 记录来源 comment、actor、可选 revision，以及 quote、note、start、prefix、suffix。normalize 最多保留 20 条，quote 要非空且不超过 4,000 字符，note 非空，start 为非负整数；revision 存在时须为整数，其他元信息按字符串形状检查。compose 并不会自动先 normalize，调用端仍需在边界应用校验。

引用转换先处理 `&`，再把 Markdown/HTML/mention 相关标点写成数字实体；行首空格及 Tab 转为 `&nbsp;`（Tab 按 4 列处理），以减少引用被渲染器重新识别为格式或主动 mention 的机会。用户主动输入的 note 保持 Markdown 与 mention 语义。这里是拼接层机制，不能据此保证所有渲染器下的安全性或完整 HTML sanitization。

`composeAnnotatedReply` 识别带 token 边界、大小写兼容的 `/note` 命令，保持它位于最终文本开头；`/notes` 不按该命令处理。多段批注间以 `&nbsp;` 空段隔开，总回复与批注之间以 `---` 分隔。`composeSelectionReply` 遇到空 instruction 或只有 `/note` 时返回空，不仅凭引用发送回复。`hasReplyIntent` 只检查 content/note 的 trim 是否非空，不代替字段和长度校验。

`locateReplyAnnotation` 扫描 quote 的全部出现位置，要求 quote 加 prefix/suffix 上下文仅有一个匹配才返回位置；无匹配或歧义返回 null。保存的 start 不作为强行定位依据，避免正文改变后把标注贴错位置。来源 revision 的读取/比较或服务端并发控制不在本函数内。

AgentTerm 对齐：区分引用文本与用户主动指令，保留命令首 token；锚点无法唯一定位时需降级为失效/待确认显示，不能猜一个出现位置。限制条数和 quote 长度要在 compose 调用边界生效；本组没有依据确认外部发布链已经这样接入。

## 6. CollectionList：布局、数据、交互与性能

### 6.1 UI 层级和尺寸

常规层级为自有滚动容器 `min-h-0 flex-1 overflow-auto @container` → `role=grid` → sticky HeaderRow → group/row 或 skeleton/spacer → 可选加载更多。embedded 模式仅包 `@container min-w-0 overflow-x-auto`，使用页面纵向滚动，不启用本组件的虚拟化和自有滚动根标记。

| 元素          | 源码尺寸/类                                               | 含义                                                  |
| ------------- | --------------------------------------------------------- | ----------------------------------------------------- |
| 行、表头      | `ROW_HEIGHT=36`、`HEADER_HEIGHT=36`；`h-9`                | 估算高度和实际行类配套；行 `scroll-mt-9` 避让表头     |
| 分组          | `GROUP_HEIGHT=50`，内层 `h-10`、外层 `pt-2 pb-0.5`        | label、可选 count、右侧 actions；group 也计入虚拟项数 |
| Grid          | `PAD=8`、`GAP=12`、`EDGE=4`                               | 两侧 padding、列间距、首尾边缘轨道                    |
| 选择与菜单槽  | `SLOT=16`、`MENU=24`                                      | 选择槽只在 wide；菜单槽有 rowMenu 时保留              |
| 主列          | wide `minmax(width ?? 200px,1fr)`；narrow `minmax(0,1fr)` | 首列始终保留，窄屏允许收缩                            |
| 其余列        | `width ?? 120px`                                          | wide 显示；narrow 仅 `core` 列显示                    |
| wide 条件     | `@2xl` 容器查询                                           | 本组未读取主题定义，不将该 token 擅自换算成已验证 px  |
| sticky / 底部 | 表头 `top-0 z-10`；非 embedded grid `pb-16`               | 表头固定与底部操作空间                                |
| skeleton      | 6 行，首格圆形 `size-5` 和 `h-3.5 w-40`，余格 `h-3 w-14`  | 不随数据长度生成同数量骨架                            |

`--cl-wide`、`--cl-narrow` 保存两套轨道，`--cl-minw` 按 wide 轨道中的像素值、padding、gap 求和；wide 布局可横向溢出滚动。各行采用 CSS subgrid，表头和正文共享轨道。首列不受 hiddenColumns 控制；其他列仅当自身 hideable 且 key 在 hiddenColumns 时才移除。隐藏控制与窄屏隐藏是两个独立条件。

### 6.2 数据模型和渲染分支

有 `groups` 时优先采用分组，即使 `rows` 同时传入也不使用后者；组头和其下 rows 展平为 items，再提取 flatRows、rowIds、id→itemIndex。选择/键盘的顺序基于 flatRows，滚动定位使用含组头的 items 索引。调用方须保证稳定且唯一的 row id；本文件不校验重复 id，重复会影响 React key、DOM id 和索引 Map。

loading 时渲染六行 skeleton；无行且也无分组时显示 empty；存在空组则仍可呈现组头。`hasMore && onLoadMore && !loading` 才显示加载更多按钮，loadingMore 时禁用并显示 spinner。分页仅回调，未内建 observer、自动请求、重试或业务错误态。

排序只是 `CollectionSort` 受控接口：表头显示方向/aria-sort 并触发 onToggle。CollectionList 不改 rows 顺序，也不请求排序数据。selection 同样受控，组件回调 new Set，外部负责保存和业务批量动作。

### 6.3 选择与键盘状态

可选行由 `isSelectable` 决定；selectedVisible 只统计当前 flatRows 中可选 id，anySelected 则看外部 Set 的全部 size。单选 toggle 用现有 Set 副本；Shift 以 anchor 和当前行间的顺序追加可选 id，不执行反向范围缩减。点击全选时若全部当前可选行已选则返回空 Set，否则只返回当前 selectableIds 的新 Set，**会替换原集合，不能假定保留不可见页的选择**。

键盘维护 activeId/showActive；指针按下更新 activeId 并隐藏键盘活动环。方向键和 J/K 移动、Home/End 到边界；Shift 移动追加范围；X 切换活动可选行；Ctrl/Meta+A 全选当前可选行；Escape 优先清选择并清 anchor，其次清活动行。Enter 仅当事件直接来自 grid 且有活动行时打开，修饰键可请求新标签。组件未在数据集合变化时主动清理 activeId/anchor，调用方变化数据后的体验需另行验证。

grid handler 跳过已处理事件、IME 及 editable target，并检查 target 在 grid 内。页面级 J/K/箭头还跳过重复键、修饰键、portal target、modal、页面不可见，以及焦点不在 body 的情形；启用默认值为 `!embedded`。页面 handler 聚焦 grid 后移动。UI 提供 grid/row/gridcell/columnheader、aria-multiselectable、busy、activedescendant、selected、checkbox mixed、aria-sort 等语义；某些表头/行控件 `tabIndex=-1`，完整可访问性仍须对照实际浏览器和辅助技术，不由静态语义直接判通过。

### 6.4 行导航、菜单和事件隔离

键盘打开有 href 的行时调用 `useIntentNavigate(href, push 或 foreground-tab, title)`；仅原地导航先调用 onRowNavigate。无 href 时调用 onRowOpen。指针导航通过 `useRowLink` 返回的 click/auxclick/mouseenter 行为处理，新标签、预取等实际策略属于范围外 hook。

行事件先确认 target 仍在当前 DOM 行内，以避免 portal 内容冒泡激活原行。已有选中项且该行可选时 Shift 点击改为范围选择；否则走导航。交互列、选择按钮和菜单格阻止 click/auxclick 向行冒泡，调用方给含控件的列设置 interactive 才能获得这层隔离。

每行自带菜单 state 和 `CollectionRowContext.Provider`，右键保存鼠标坐标并打开同一个 rowMenu；不为右键另造业务菜单。右键入口存在与否由实际 menu 内容决定，菜单槽是否占宽则由列表 rowMenu prop 决定，二者可能不同。

### 6.5 虚拟化和滚动恢复

仅 `!embedded && !loading && items.length > 80` 启用 `useVirtualizer`；row 估 36px、group 估 50px，overscan 为 12，paddingStart/scrollPaddingStart 为 36。threshold 统计组头加行，而非只数实体。代码未为每行提供动态 measureElement，扩展为不定高行时不能沿用固定估高而不处理误差。

滚动根默认 key `collection`，支持 scrollKey 区分同路由的不同列表；挂载同时设置 scrollRef 并调用 restored-scroll ref，虚拟器 initialOffset 也传 restoredScrollTop，避免 attach 后默认滚到 0。已窗口化时通过顶部与底部 spacer 补全高度；虚拟器尚未测出窗口时，也用 totalSize 减 header 的底部 spacer 占满所有项，避免浏览器将恢复偏移钳制到顶部。

虚拟化减少的是 DOM 行数；items/flatRows/rowIds/Map/可选 id 等仍按全部输入数据构建，范围选择和 indexOf 仍会线性遍历。此处没有数据量上限或服务端分页性能保证。滚动 adapter 的存储时机、路由 key 分配与跨标签保存由范围外平台负责。

AgentTerm 对齐：保留固定高与 subgrid 约束；区分 data rows 与 virtual items；先提供足够总高度再恢复偏移；嵌入模式明确由哪个祖先滚动；跨页选择策略要显式设计；排序、筛选、分页错误和权限应放到实体页/数据层，不指望该展示组件完成。

## 7. 列表辅助组件

### 7.1 显示设置

`CollectionDisplayMenu` 由列定义派生排序候选（同时有 sortKey 与 header）和隐藏开关（排除首列，要求 hideable 与 header，并且 showColumns/onToggleColumn 开启）。popover `align=end w-64 p-0`；extra 位于顶部，然后 grouping、sort、列开关，分区 `px-3 py-2.5`。grouping 展示外部 options 并回调 onChange，不在此处分组。

排序字段菜单优先 onFieldChange，否则 onToggle；有 onDirectionChange 才呈现单独方向按钮，按钮切换 asc/desc。列开关 checked 为 key 不在 hiddenColumns。组件不验证 sortKey 唯一性或外部状态合法值；当前 field/group 不在 options 时显示原值。`showColumns=false` 只移除列开关，不会自动关掉排序或分组。

### 7.2 行菜单

`CollectionRowMenu` 优先使用 row context，否则用本地 closed state。省略号按钮和右键共享 children；point 定位时创建带 id 的隐藏 trigger，让 Base UI 浮层拥有可关联 trigger，避免 submenu 被当作 sibling 的问题（这里记录源码设计说明，底层浮层实现未读）。开关状态经过范围外 `nextRowMenuState`，锚点经 `usePointAnchor`。

按钮 `size-6`，图标 `size-4`，默认透明，行 hover、focus-visible、菜单打开或无 hover 设备时显示；`triggerHidden` 可隐藏按钮。内容默认 `w-48`，point 时左对齐，否则右对齐，finalFocus 透传。独立于 row context 使用且隐藏 trigger 时，需要调用者提供有效打开入口；组件不会自行监听任意区域右键。

### 7.3 批量条与单元格

`CollectionBatchBar` 仅 count>0 挂载，默认 absolute，以最近定位祖先居中；fixed 以视口居中；inline 留在流中。悬浮模式 `bottom-6 left-1/2 -translate-x-1/2`，小屏使用 `max-md:above-chat-launcher`；外壳 z-50，内层 toolbar 的 `gap-1 rounded-lg border px-2 py-1.5 shadow-lg`。label 可覆盖可见计数字样，但 aria-label 仍取“已选 count”翻译。清除按钮调用 onClear，业务动作直接来自 children，没有内部 pending/disabled/权限规则。

动画用 AnimatePresence，初始动画总开关 initial=false；非 reduced-motion 时有 8px 上升/下降和 opacity，进入 fast、退出 micro。reduced-motion 时 offset 为 0 且 duration 为 0；这些 token 的实际时间与系统偏好 hook 在范围外，未读取即不补数值。容器必须设合适 positioned ancestor 才能让 absolute 居中对准列表。

`CollectionNameCell` 单行 flex：icon → min-w-0/truncate 标题（可加截断 tooltip）→ badges → 余量描述（flex-1 basis-0/truncate）或占位 spacer → trailing。muted 影响标题文字。Tag 为 shrink-0、rounded-xs、px-1、text-micro、leading-4；空值组件输出淡色破折号。描述、tooltip 和标签不做权限过滤或内容解析。

AgentTerm 对齐：共用一套列定义驱动布局与显示菜单；行菜单保持两入口一致；批量条定位需以工作区分栏为参照；reduced-motion 同时兼顾应用设置和系统设置（聚合实现待查）；富行控件必须明确事件传播边界。

## 8. 集合页框架、搜索与恢复入口

页头为外部 PageHeader 包裹左侧 tools group 与右侧 actions。左组是命名容器 `collection-tools`；标题有 menu 时用 h1 + ghost Button 打开 scope radio 菜单，否则为纯 h1。标题按钮 `h-7 min-w-0 max-w-64 px-2`、图标 size-4，scope popup `min-w-52`。scope count 只在菜单项显示，不在页头加总数。

容器宽度小于 22rem 且搜索展开时，标题通过 group-has 规则隐藏，为 filter/search/reset 留空间；这是左侧容器条件，不能写成浏览器视口断点。搜索 flex item 展开后 `min-w-0 max-w-60 flex-1`，22rem 以上额外 `min-w-32`，InputGroup `h-7 w-full`。实际主题 spacing 与 PageHeader 高度未读，保留类名；仅源码直接出现的数值（如动画初始 width=28）作明确数值记录。

搜索的 value/onChange 受控，局部 open 只控制展开/焦点。expanded 为 open 或 value 非空；空搜索失焦后折叠，有查询则保持展开。点击搜索/按 `/` 才主动聚焦；初始从外部恢复非空 value 时展示字段但不抢焦点，且不播放初始展开动画。后续展开从 opacity .4、width 28 到全宽，reduce-motion 则 duration 0。

`/` listener 跳过已处理/重复、Meta/Ctrl/Alt、IME、editable、portal、modal，以及 getClientRects 为空的隐藏页。它并非只在 body 焦点时响应，这一点与列表 J/K 的页面 handler 不同。输入的 Escape 忽略 IME 组合，清空并关闭再 blur；清除按钮额外记录焦点恢复标志，关闭后主动把焦点交还替换出的搜索图标。InputGroup 内部焦点转移不关闭；切换窗口造成 blur 但 activeElement 仍是该元素时，也保留 open。

搜索组件没有 debounce、查询请求、大小写处理或过滤算法，回调每次输入；文本是空格也算非空展开，实际搜索 trim 由业务决定。重置按钮调用 onClick，显示条件依赖调用者；filter 按钮 count>0 显示数值 badge 与对应 accessible label；display/create 是图标控件和 tooltip，不自身执行创建或决定权限。

`CollectionPageState` 统一承载初始空页、缺失、错误等 UI，tone 为 muted/destructive/warning，role 可选 alert/status。默认 `px-6 py-16`、媒体 `size-12`/图标 `size-6`；compact `gap-3.5 py-12`、媒体 `size-10`/图标 `size-5`，描述 `max-w-md`。动作区接受外部 ReactNode，不强制按钮数量；“至多一个实心按钮”属于注释设计意图，不是运行时约束。

`CollectionNoMatches` 使用 compact PageState；只有 onReset 且 hasFilters/hasSearch 至少一项才显示 outline 清除按钮，并区分“清除筛选及搜索”“清除搜索”“清除筛选”。没有内建创建、请求重试或返回逻辑；是否真有过滤、重置是否清全状态由调用方保证。

AgentTerm 对齐：scope/工具/动作层级统一，窄容器避免搜索溢出遮住 Reset；复原查询保留列表键盘焦点；错误态需由业务提供有效恢复回调；不要把显隐或 isSelectable 当授权验证。前端控件具备可访问名称不等于权限能力。

## 9. 测试断言与未覆盖边界（全部未执行）

| 测试文件                                                     | 阅读到的断言                                                                                                                                                                                                      | 本组不能据此确认的内容                                                                                             |
| ------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| `core/drafts/cleanup-registry.test.ts`                       | scoped/global 清理键；各 reset 被调用；重复注册同 key 幂等                                                                                                                                                        | 真实磁盘删除、外部登出、异步存储失败；上传取消与内存重置集成                                                       |
| `core/drafts/create-draft-store.test.ts`                     | patch 合并与 hasDraft；clear 后嵌套数组不污染 EMPTY；自动注册和内存 reset                                                                                                                                         | 真实存储异常、跨 workspace 往返、所有 migration 输入                                                               |
| `core/drafts/draft-upload.test.ts`                           | completed 附件按序提取；uploading gate；旧 Attachment 迁移；reload 丢 uploading 并保留其余三态；垃圾和 broken attachment 丢弃                                                                                     | 全字段 schema、未知 status 拒绝、全部历史记录下载 URL 清洗、真实上传                                               |
| `core/drafts/reply-annotation.test.ts`                       | 命令首 token、分隔布局、主动/引用 mention 区别、实体编码、形状/长度、重复或改变上下文时拒绝定位                                                                                                                   | 外部 parseMentions 实现、各 Markdown renderer、服务端发布和权限；compose 调用端是否先 normalize                    |
| `core/drafts/upload-coordinator.test.ts`                     | success 清 tracking；context/AbortSignal 转发；失败回调；单个 abort/abortAll 后信号 aborted 且不 settled                                                                                                          | API 忽略 abort 后 resolve、同 id 重启旧回调、回调自身抛错、真实网络取消/服务端回收                                 |
| `views/layout/collection-list/collection-batch-bar.test.tsx` | 正常动画选中后 toolbar 出现且首帧 opacity<1；应用或系统 reduced-motion 下首帧完全显示、撤销选中首帧移除                                                                                                           | 实际布局定位、屏幕阅读器、主题动画具体时长、批量业务成功/失败                                                      |
| `views/layout/collection-list/collection-list.test.tsx`      | 默认 collection key 恢复 scrollTop=640；自定义 wakeups 恢复 320；200 行未测量窗口时 spacer 合计 `200×36=7200`                                                                                                     | 浏览器真实尺寸/钳制；排序、选择、右键、键盘全链、动态行高、大数据性能；测试自己补了 scrollTo                       |
| `views/layout/collection-page.test.tsx`                      | scope h1/工具/创建按钮；菜单选中上报和 count；filter count；alert/h2/描述P；NoMatches 条件与清除文案；搜索点击聚焦、空值失焦关闭、有值保留、Esc/清除、清除还焦点、恢复不抢焦点、斜杠及 modifier/隐藏/其他输入保护 | 窄屏 22rem 样式真实渲染；IME/modal/portal 所有分支；窗口切换；真实查询与权限。测试对可见性使用 getClientRects mock |

没有专属测试文件的模块仍全文读过，不能按相邻测试名扩大覆盖。以上数值是测试数据或源码常量，不是本机性能、资源容量或运行结果。

## 10. 待主控分配的范围外调用链

以下只从本组 import、类型和注释中定位，**没有打开范围外正文**。列目录入口表示 import specifier，具体物理文件需主控按清单分配，不猜导出实现。

| 待读路径/入口                                                                                                                                                                                                                                               | 本组看到的调用契约                                                          | 需要回答的问题                                                                        |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| `packages/core/platform/workspace-storage`、`packages/core/platform/storage`、`packages/core/types/storage`                                                                                                                                                 | factory 使用 workspace adapter、defaultStorage，cleanup 接受 StorageAdapter | key 隔离、rehydrate 调度、异步错误、切 workspace 与登出顺序                           |
| `packages/core/platform/storage-cleanup.ts`（源码注释指向）                                                                                                                                                                                                 | registeredDraftKeys 与 register-all 供清扫入口使用                          | 冷启动/登出是否实际枚举全部 key，何时调用持久化和内存两个入口                         |
| `packages/core/issues/stores/draft-store`、`quick-create-store`、`comment-draft-store`；`packages/core/feedback/draft-store`；`packages/core/agents/manual-draft-store`；`packages/core/docs/draft-store`                                                   | register-all 副作用导入                                                     | 各 store 注册 key、empty/meaningful/migrate、上传回调 guard                           |
| `packages/core/projects/draft-store`                                                                                                                                                                                                                        | 本组只看到 register-all 导入；前组已有阅读证据                              | 由主控复用前组证据连接 factory 调用，不在本组重读或改旧账本                           |
| chat 实例草稿入口（本文件注释未给精确路径）                                                                                                                                                                                                                 | chat 不由 register-all 导入                                                 | 实例登记/销毁和冷启动清理关系；先分配路径再读                                         |
| `packages/core/api/client`、`packages/core/types`、`packages/core/logger`                                                                                                                                                                                   | uploadFile 的参数、Attachment 类型、logger                                  | 上传 transport 是否尊重 signal、附件字段契约、错误记录；不能跳推服务端实现            |
| `packages/core/issues/comment-trigger-outcomes`                                                                                                                                                                                                             | 测试导入 parseMentions                                                      | 引用实体与主动 mention 的真实解析契约                                                 |
| `packages/views/navigation`                                                                                                                                                                                                                                 | useRowLink、useIntentNavigate；测试注入 NavigationProvider                  | push/新标签/中键/预取、回调时机与返回恢复                                             |
| `packages/views/platform/scroll-restoration`、`packages/views/platform`                                                                                                                                                                                     | restored offset/ref；测试注入 adapter                                       | route/tab key、退出捕获、偏移持久化与多滚动根冲突                                     |
| `packages/views/common/point-menu`                                                                                                                                                                                                                          | nextRowMenuState、usePointAnchor、CLOSED_ROW_MENU                           | 点菜单开关原因、虚拟锚点与 submenu 焦点行为                                           |
| `packages/core/shortcuts`、`packages/core/modals`、`packages/core/utils`                                                                                                                                                                                    | editable/portal/IME guards、modal 状态                                      | 这些分类如何识别富编辑器和多层弹窗；快捷键冲突                                        |
| `packages/core/appearance`                                                                                                                                                                                                                                  | useReducedMotion；测试 appearance reset/set                                 | 应用与系统设置如何合成、事件订阅                                                      |
| `packages/views/layout/page-header`、`packages/views/common/shortcut-keycaps`、`packages/views/i18n`、`packages/views/test/i18n`                                                                                                                            | 页头容器、快捷键标识、翻译与测试包装                                        | 页头高度、语言文本、provider 条件；测试包装不代替运行                                 |
| `@multica/ui/icons`、`@multica/ui/lib/{utils,motion}`、`@multica/ui/components/ui/{button,checkbox,skeleton,dropdown-menu,popover,switch,empty,input-group}`、`@multica/ui/components/common/{icon-button,tooltip-hint,truncated-tooltip,deferred-tooltip}` | 组件、类合并、动画 token 及 tooltip 接口                                    | 主题 spacing/容器断点、Base UI portal/focus、可访问性实际渲染；alias 的物理路径待分配 |

服务端授权、文件保存/回收与实体查询实现均未包含在本组。需要实现参考时，应先补上述依赖与主控 handler/授权链的证据，再形成端到端结论。

## 11. 本组交付与核对口径

本组只新增本文及 lane 内个人交付核对文件，推进当前 lane 的 emit/ack；未编辑前组 lane、共享 manifest/audit/reference/tasks/testing/task-log，未合并主账本，未提交 git。范围内源码 HEAD 与工作树状态通过只读 git 命令核对；最终每文件哈希、字符数、连续偏移、批次 note 和文档表由个人核对脚本再核对。该核对仅检验证据与文档一致性，**不是产品测试或测试执行成功**。

主要对齐要求是：草稿 reset 和取消后的旧请求回写隔离；旧上传数据迁移边界；受控列表不自行排序/授权；全选集合的替换语义；固定高度虚拟化与挂载恢复偏移；窄容器搜索布局及焦点恢复。以上均为实现前参考，尚未修改 AgentTerm 产品。

<!-- PERSONAL_LEDGER_START -->

## 12. 逐文件阅读证据（个人账本）

字符偏移为 UTF-8-SIG 解码后的左闭右开区间 `[begin,end)`；SHA256 对原始文件 bytes 计算。每行均完整覆盖 `0:chars`，批次区间连续且无缺口。行数为个人 manifest 记录的 splitlines 数。附录是已读证据索引，不替代正文阅读。

| 文件                                                                                                                                                                              | 已读字符范围 / 总字符 | 行数 | 批次与连续偏移                                 | SHA256                                                             |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------- | ---- | ---------------------------------------------- | ------------------------------------------------------------------ |
| [packages/core/collections/view-store.ts](C:/Users/Administrator/.multica/server/packages/core/collections/view-store.ts)                                                         | 0–7788 / 7788         | 215  | 0001:0–7788                                    | `884132530aaba19e1ec7bf33108e793b9047c3ce54d3af4f26eb8a3323c78d7f` |
| [packages/core/drafts/cleanup-registry.test.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/cleanup-registry.test.ts)                                             | 0–1829 / 1829         | 45   | 0001:0–1829                                    | `90cc66c989514a8597d53ccdf9971317c34fb11f838970a5bc90996c3d47b207` |
| [packages/core/drafts/cleanup-registry.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/cleanup-registry.ts)                                                       | 0–4003 / 4003         | 106  | 0001:0–4003                                    | `f97c6199d10ca5f5c256d8d1447857e57286b97caebd8f2d5afc9b1399d402ce` |
| [packages/core/drafts/create-draft-store.test.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/create-draft-store.test.ts)                                         | 0–2237 / 2237         | 68   | 0001:0–2237                                    | `f56ccea2843ea1a1defbfab09c101e3a25a7aec427e012b1e4ad8a97192f04f3` |
| [packages/core/drafts/create-draft-store.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/create-draft-store.ts)                                                   | 0–4681 / 4681         | 113  | 0001:0–4681                                    | `e89c787d9de88c378db256613b3dcab6daf86838f0460c7ae625f6b9ca8afda1` |
| [packages/core/drafts/draft-upload.test.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/draft-upload.test.ts)                                                     | 0–3825 / 3825         | 97   | 0001:0–3421；0002:3421–3825                    | `2be0885cd95591881580997736f40ec329ed75147445034499ab8e0b7fd7b0f1` |
| [packages/core/drafts/draft-upload.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/draft-upload.ts)                                                               | 0–6333 / 6333         | 147  | 0002:0–6333                                    | `15fb0589212face20666cbb974f425c0daaf6cd0e081d724688d9bd9c57b93c0` |
| [packages/core/drafts/index.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/index.ts)                                                                             | 0–686 / 686           | 30   | 0002:0–686                                     | `5d8b2f24ef8834920d139bfe750c8155b98c3ef393c7fed2dd11c10461bf8a37` |
| [packages/core/drafts/register-all-drafts.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/register-all-drafts.ts)                                                 | 0–1599 / 1599         | 33   | 0002:0–1599                                    | `147b8360d9cb6864ea70e891a7d4d2272bc14a3bb51effa68bd420f9e66bc605` |
| [packages/core/drafts/reply-annotation.test.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/reply-annotation.test.ts)                                             | 0–5240 / 5240         | 87   | 0002:0–5240                                    | `15b6c51e3294dbd8b07f1b802fed938936c3a63e82ae8aa9a1ec2f92a219f42b` |
| [packages/core/drafts/reply-annotation.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/reply-annotation.ts)                                                       | 0–4674 / 4674         | 93   | 0002:0–4674                                    | `d6dc94ef65e62a639b5108693cab55161f828fc6a50ce53a7ca9b6ba9762b491` |
| [packages/core/drafts/upload-coordinator.test.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/upload-coordinator.test.ts)                                         | 0–5093 / 5093         | 155  | 0002:0–5033；0003:5033–5093                    | `84b83024634fdf339337fd81130b8585ea855e88d3b5a09280ba8e7059494de9` |
| [packages/core/drafts/upload-coordinator.ts](C:/Users/Administrator/.multica/server/packages/core/drafts/upload-coordinator.ts)                                                   | 0–4874 / 4874         | 131  | 0003:0–4874                                    | `e3a3642921bced2349d8de2d504c189c91dafe34f96f635ddf56ab1f8e3cd35f` |
| [packages/views/layout/collection-list/collection-batch-bar.test.tsx](C:/Users/Administrator/.multica/server/packages/views/layout/collection-list/collection-batch-bar.test.tsx) | 0–2016 / 2016         | 58   | 0004:0–2016                                    | `68bf6984a30598a82a46ee46a07a1b3ccb70735d0a94279505d2f6c0aa3f04ad` |
| [packages/views/layout/collection-list/collection-batch-bar.tsx](C:/Users/Administrator/.multica/server/packages/views/layout/collection-list/collection-batch-bar.tsx)           | 0–3179 / 3179         | 87   | 0004:0–3179                                    | `a803aa964fe67b9be729257ba09a5902850d763d7eb9b0b73e3843da9f937b17` |
| [packages/views/layout/collection-list/collection-cells.tsx](C:/Users/Administrator/.multica/server/packages/views/layout/collection-list/collection-cells.tsx)                   | 0–1834 / 1834         | 71   | 0004:0–1834                                    | `79be89224cfaaf343865b78d4cb0dc07b95fb36a40b4e3df4d960e081da52cfe` |
| [packages/views/layout/collection-list/collection-display-menu.tsx](C:/Users/Administrator/.multica/server/packages/views/layout/collection-list/collection-display-menu.tsx)     | 0–7153 / 7153         | 183  | 0004:0–7153                                    | `aeb3f5c4b4c54de1b422cb65b10360ffbdcf53f21a4f35d72c53a13afc577ef9` |
| [packages/views/layout/collection-list/collection-list.test.tsx](C:/Users/Administrator/.multica/server/packages/views/layout/collection-list/collection-list.test.tsx)           | 0–3909 / 3909         | 107  | 0004:0–3909                                    | `a567b7ea1b33483bd6778a578996c83c96ca90f0609a74e800b0fc21cd219e00` |
| [packages/views/layout/collection-list/collection-list.tsx](C:/Users/Administrator/.multica/server/packages/views/layout/collection-list/collection-list.tsx)                     | 0–31220 / 31220       | 944  | 0004:0–5907；0005:5907–29904；0006:29904–31220 | `0f69ceea0a92d4d9e07cae4912d5f158b8722c96791f62d0131e767eca1ae7be` |
| [packages/views/layout/collection-list/collection-row-menu.tsx](C:/Users/Administrator/.multica/server/packages/views/layout/collection-list/collection-row-menu.tsx)             | 0–3593 / 3593         | 99   | 0006:0–3593                                    | `add56c8e51b36462350d5be5a0900020b7ef76e008f7a485550c893c4d4e444b` |
| [packages/views/layout/collection-list/index.ts](C:/Users/Administrator/.multica/server/packages/views/layout/collection-list/index.ts)                                           | 0–545 / 545           | 17   | 0006:0–545                                     | `0706cb2b662732536acf5a76b581334e5eaaadd8a31711562d7d573407484ee3` |
| [packages/views/layout/collection-list/row-context.ts](C:/Users/Administrator/.multica/server/packages/views/layout/collection-list/row-context.ts)                               | 0–677 / 677           | 20   | 0006:0–677                                     | `f8a6465453bf2355ac541b3251af8d9323dd273dbe4cb77f1d982eecb02bc01e` |
| [packages/views/layout/collection-page.test.tsx](C:/Users/Administrator/.multica/server/packages/views/layout/collection-page.test.tsx)                                           | 0–8450 / 8450         | 224  | 0006:0–8450                                    | `1c0661c6218d07232b4e2305bd294f089e4f9ca6935843d0d31d876186bdb6b8` |
| [packages/views/layout/collection-page.tsx](C:/Users/Administrator/.multica/server/packages/views/layout/collection-page.tsx)                                                     | 0–17596 / 17596       | 559  | 0006:0–9408；0007:9408–17596                   | `414afa2fc64ae57cee60f6ba3c72a4290cd16e29fbd39e12d8b9d44a1e945566` |

<!-- PERSONAL_LEDGER_END -->
