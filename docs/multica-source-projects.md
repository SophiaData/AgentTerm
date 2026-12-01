# Multica projects 模块源码实现参考

## 阅读结论与边界

- 固定源码：`C:/Users/Administrator/.multica/server`，HEAD `35b54a3742bb51bdf5ffa688655367ec98044862`。
- 范围：`packages/core/projects/` 22 文件 83,038 字符；`packages/views/projects/` 47 文件 441,210 字符；合计 69 文件 524,248 字符。
- 个人账本：`E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/lane-projects/manifest.json`。所有文件均经 `read_source.py emit` 正文展示后逐批 `ack`；最终状态为 `fullyAcknowledged=69`、`acknowledgedChars=524248/524248`、`pending=null`。
- 源码范围内的 git 状态在交付整理时为空；范围外共享改动未触碰。这里只陈述本模块结果。
- 本任务只阅读源码和测试文件，未运行测试、未执行项目 CLI 或产品、未调用业务 API、未访问凭据、未连数据库、未构建、未部署、未发消息。测试断言是源码事实，不是运行结果。
- 阅读只覆盖给定 prefix。源码 import 指向的范围外模块没有打开；待主控分配的调用链列在文末。

## 模块结构

Core 是项目领域规则、查询键、缓存/持久化与 mutation 层；Views 把这些能力组装成 All Projects、Project Detail、Access、Resources、Board、Progress 等界面。真实迁移时应保留这条分层：权限与缓存一致性属于 core，视觉和交互状态属于 views。

### Core 入口与职责

| 模块              | 入口/函数                                                                                                                                                  | 关键状态与数据流                                                                                                                                                                                                                           |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 访问控制          | `canManageProjectAccess`、`canChangeProjectLead`、`useProjectAccessManagerId`、`useProjectAccessMutation`                                                  | owner/admin 直接授权；私密项目再由服务端 `manager_id` 指定一名成员；`manager_id` 未加载时才用 person lead 回退。mutation 按 visibility/add/remove 调 API，结束失效 projects 与 issues 全树。                                               |
| 删除权限          | `canDeleteProject`                                                                                                                                         | 必须具备登录和角色；owner/admin 可删；member 仅删本人创建的项目；agent 创建项只有该 agent 当前 owner 可删；guest、未知 creator、已换 owner 均不可删。                                                                                      |
| 生命周期          | `projectLastActivityAt`、`isProjectArchived`、`selectableProjects`、`PROJECT_STATUS_ORDER/CONFIG`、`PROJECT_PRIORITY_ORDER/CONFIG`                         | 活动时间优先 issue 活动；归档项目保留读取和当前选择，但不进入新选择；状态和优先级有稳定枚举顺序及颜色。                                                                                                                                    |
| 草稿              | `useProjectDraftStore`                                                                                                                                     | 本地持久化 title/description/status/priority/lead/icon/date/visibility/members；只有 title 或 description 让草稿“有意义”。                                                                                                                 |
| 文件夹树          | `sidebarProjectRows`、`sidebarFolderOrder`、`sidebarProjectRowIds`                                                                                         | 将项目放入 folder、散项目与 No project；空的新 folder 仍可见；manual 排序为 folder 与其项目连续保存。旧 folder 丢失时项目回到散项目。                                                                                                      |
| 查询键            | `projectKeys`、`projectListOptions`、`projectDetailOptions`、`projectActivityOptions`、`projectMembersOptions`、`projectSubscriptionOptions`               | list 包含归档项目，供 issue row、面包屑和 chip 解析；detail 下挂 members/subscription/progress/activity；activity 使用 cursor 分页。                                                                                                       |
| 项目 mutation     | `useCreateProject`、`useUpdateProject`、`useDeleteProject`、`useArchiveProject`、`useRestoreProject`、`useJoinPrivateProject`、`useSetProjectSubscription` | create 对已存在 list 去重追加；update 乐观改 list/detail、失败回滚；delete 成功后取消在途 list read、幂等移除、修正 total、清 detail/recent/surface state；archive/restore 回写项目并失效相关树；订阅同步 cache 并失效 issue subscribers。 |
| 资源查询/mutation | `projectResourceKeys`、`projectResourcesOptions`、create/update/delete hooks                                                                               | 资源列表挂在 project detail 下；创建和更新做缓存 merge；删除等服务端成功、取消在途读取、幂等移除并修正 total。                                                                                                                             |
| 页面持久化        | `projectsPagePrefsFromDoc`、`projectsPagePrefsOf`、`useProjectsPagePrefsSync`                                                                              | 本地 Zustand 先提供即时显示，服务器 `projects_page` 文档保存 layout/group/sort/hidden/filters；未知版本字段保留本机值；search 不跨设备保存。                                                                                               |
| 视图状态          | `useProjectViewStore`                                                                                                                                      | table/board、group、search、sort、hidden columns、status/priority/lead filters；workspace 命名空间持久化，search 仅会话。                                                                                                                  |
| 页签记忆          | `useProjectTabStore`、`defaultProjectTab`                                                                                                                  | 按 project id 记住最后 tab，最多保留 100 个；无 issue 的项目回 Overview。                                                                                                                                                                  |

### Views 入口与真实调用链

#### All Projects

入口：`ProjectsPage`。

1. `projectListOptions` 读取含归档项目；members/agents/pins 提供权限和 pin 状态；view store 提供当前 scope 之外的布局、筛选和排序偏好。
2. 页面先把 archived 从 All/Active/Closed 中剥离，再按 scope、search、status、priority、composite lead 过滤，最后按稳定字段排序。日期为空在升降序中都置底，并以 title 回退。
3. table 由 `CollectionList` 渲染；board 由 `groupProjects` 分桶后交给 `ProjectBoard`。table 隐藏空组；board 保留可投放的空列。
4. 行/card 菜单走 `ProjectRowActions`；状态、优先级、lead 的内联修改走 `useUpdateProject`；删除走 `useDeleteProject`；archive/restore 走共享 toast/dialog hooks。
5. 显示变更通过 persisted wrapper 同步到服务器项目页面偏好；即使实时更新失败，本机 Zustand 仍先更新。

界面层级与尺寸：

- 页面根 `relative flex flex-1 min-h-0 flex-col`，批量操作栏以页面为锚。
- header 含 scope 菜单、三组 filter、search、条件出现的 Reset、display menu、table/board toggle、New project。
- table 固定核心列为 name、status；可隐藏列及源码宽度：priority 116、progress 80、lead 132、start_date 96、due_date 96、last_activity 104、issues 64、created 104；Archived scope 增加宽 160 的 archived/restore 列并替代 created。
- progress ring 为 16×16 SVG，正文显示 `completed/scope`。
- board 列宽 280、card 宽 `280 - 16 - 8 = 256`；列最小落区高 200，列间距 12，拖拽阈值 5；loading 固定 4 列、每列 3 张骨架卡。
- picker 宽 208；状态/优先级菜单宽 176；project chip 最大宽 `min(18rem,100%)`。

失败与恢复：

- update 失败回滚 list/detail；status 变更无论成败都会失效 issue table，因为它同时是 issue 过滤维度。
- delete 不进入 offline queue。成功时取消在途 list read，防止旧响应复活项目；失败保留项目和本地状态并允许显式重试。realtime 已先移除时，mutation 再成功不得二次减 total。
- 批量删除串行执行。若中途部分成功再失败，成功项从页面和缓存删除，dialog 只保留剩余项供重试；断网中断不会在恢复联网时暗放。
- archive 逐项目执行，部分成功仍提示结果并提供 Undo；服务端负责暂停关联 autopilot。

#### Project Detail

入口：`ProjectDetail`，loading frame 是 `ProjectDetailSkeleton`。

调用链：`projectDetailOptions -> role/agent/pin/subscription/project-members context -> ProjectOverviewHeader + ProjectOverviewBody | Activity | IssueSurface`，右侧并列 `ProjectPropertiesPanel` 和 `ProjectInsights`。字段更新交给 `useUpdateProject`；删除、订阅、pin、share 和 workflow 各有独立 mutation/适配器。

界面层级与尺寸：

- skeleton 明确镜像 48px header、3 个 tab 位、正文 reading column 和桌面右栏；正文 `space-y-8`。
- 内容面板最小占 50%；桌面右栏默认 320px，min 260、max 420，可折叠并保存像素布局；mobile 使用宽 320px 的 right Sheet。
- desktop/mobile sidebar state 分离，避免首次 `useIsMobile` 翻转时用打开的 modal sheet 锁住页面。
- Activity 页为 `max-w-3xl`，水平 padding 32px、顶部 32px、底部 64px；feed 普通 gap 16、dense gap 10。
- Overview 的 icon 是 48×48、title 使用 title editor、description 为 1500ms debounce 且卸载 flush。
- tab trigger 撑满 header 高、左右 10px、底边下划线；header title trigger 最大 256px。

状态与权限：

- URL `?tab=` 优先；否则使用本地记忆；无 issue 强制 Overview。tab 变更同时写 URL 和本地记忆。
- breakdown 点击先清 issue filters 与 actor scope，再只设置一个 assignee/label/unassigned 过滤并进入 Issues。
- guest 可看、分享、pin、关注，但项目内容、properties、workflow、archive/delete 都不可改；properties 用 `inert` 和锁标识传达状态。
- 私密项目的 lead 只有实际 access manager 能改；公开项目普通 member 可改 lead。
- 删除仅在 `canDeleteProject` 为真时出现；确认框提供 archive instead。成功才导航回列表；失败保留页面和 detail，dialog 可重试。

#### Access

入口：`ProjectAccessControl`、`ProjectAccessDraftPicker`、`ProjectLeadPicker`。

- 已有项目打开 max-height 90%、`sm:max-w-lg` dialog；可见性两种 radio；私密成员 list `max-h-64`；添加成员用可搜索 popover（`w-80`）。草稿版本使用 `w-96`、最大 70dvh 的 popover。
- 已有项目添加/移除成员立即 mutation；visibility 改动在草稿中累积，公开化前二次确认。新项目成员改动只更新 draft，直到创建。
- 角色和 manager 都从 workspace/project member server state 得到，不能仅凭 lead 推断。guest 无管理权；普通 member 只读；owner/admin 全权；私密项目实际 manager 可管理。
- lead picker 宽 208、列表 `max-h-48`，成员与 agent 分组，支持拼音；归档 agent 不出现。
- 付费功能 locked 时，既有私密项目允许删人/转公开，但禁止增人；公开项目不能转私密，新建项目也不能选私密。服务端 `feature_locked` 应刷新计费状态并把 dialog 切到只读。
- load 失败展示 retry；mutation 失败在 dialog 内展示 server reason；pending 时锁关闭与操作。

#### Resources

入口：`ProjectResourcesSection`。

- section 一次加载 project resources，按 GitHub repo、local directory、unknown 分组；GitHub repo 行、当前机 local folder、其他机 local folder、unknown 行都在同一卡片。folder 不重命名，名称优先级为 top-level label > legacy ref.label > path。
- Add 菜单 `w-72`。repo 搜索 popover 也 `w-72`；local folder 由桌面目录选择器取得路径，进入 `sm:max-w-md` mode 确认 dialog 后才创建。
- Github ref chip 始终显示值或 Default branch；编辑 popover 宽 288。execution mode chip 的 popover 宽 320。资源行 `min-h-11`，chip 高 20；菜单在 hover、focus、打开或粗指针时出现。
- GitHub 的 `resource_ref` 在服务端是整体替换。编辑 ref/mode 时必须 spread 原 ref，清空 ref 时显式删 key；不能只发送变化字段。
- tree 浏览 URL 要拆成 clone URL 与 URL-decoded ref；query/hash 丢弃。直接粘贴普通 clone URL 时清掉旧 ref。scp-like/SSH alias 地址可附加，普通搜索词不能误判为 URL。
- worktree 只在目录确定为 git 且 server 声明校验 capability 时可预选；确定的非 git 或旧 server 禁用；机器能力在保存时由服务端裁决。mode 保存失败保留 popover 与错误。
- local folder 仅桌面可新增；web 可编辑/移除既有项。每台 daemon 最多一个 folder。当前机 folder 置顶且不 dotdim；无 runtime 的旧机器显示 generic name。
- add/update/delete 每个资源各自 pending；同列表不同行可并行删除，同一行重复点击无效。失败 toast 或 inline error，成功 cache 由 resource mutation 维护。

#### Progress、Insights 与日期

- `getProjectProgress` 优先 server progress；旧 server 回退 `issue_count/done_count`，并明确旧 `done_count` 含 cancelled。
- progress summary 用 8px stacked bar；趋势 SVG 280×96，使用 UTC calendar days，绘制 scope、started、completed、forecast 与 due。至少 2 个历史点才画趋势。
- ForecastNote 在完成时不显示；无 due 说明预计日期；有 due 则说明提前、当天或延后，延后加红点。
- Breakdown 有 Assignee/Label 两个 tab；行中 64px mini bar 和 `completed/scope`。只有具名 assignee/label 能跳到 Issues filter；unlabeled row 只读。
- due date 对 completed/cancelled 不判 overdue；7 天内为 soon。日期 picker 空值显示标签，设置显示本地化日历日，清除发 `null`。

#### Archive、Delete 与 Row Menu

- archived 项目仍可解析名称/详情，但从所有非 Archived scope 和普通项目选择器中隐藏；当前已选项例外。
- archive 前若没有 open issue 且没有 active autopilot，可直接执行并给 Undo；否则先说明 open issues/autopilot 影响。批量 archive 部分成功仍给 Undo。
- row menu 统一顺序：leading → rename → open new tab → folder extension → pin → copy link → copy title link → archive/restore → delete。rename 打开 modal，不导航。
- table row 本身可导航；checkbox、菜单和内联控件阻止冒泡。modifier/middle click 优先平台 `openInNewTab`，web 用 `window.open(..., noopener,noreferrer)`。

## 权限矩阵

| 操作                | owner/admin |                      私密项目 manager |                    普通 member | guest |
| ------------------- | ----------: | ------------------------------------: | -----------------------------: | ----: |
| 管理 project access |          是 |                                    是 |                             否 |    否 |
| 改私密项目 lead     |          是 |                                    是 |                             否 |    否 |
| 改公开项目 lead     |          是 |                            按普通字段 |                             是 |    否 |
| 删除项目            |          是 | 仍须 creator/current agent owner 规则 | 仅 creator/current agent owner |    否 |
| 修改项目内容/属性   |          是 |                                    是 |                             是 |    否 |
| 分享、pin、订阅     |          是 |                                    是 |                             是 |    是 |
| 新建/编辑资源       |          是 |                                    是 |                             是 |    否 |

删除权限和访问管理是两个规则，不能先判项目可见性就假定可删。项目 lead 可能是 agent 或空；私密项目的 access manager 是服务端给的人，agent lead 不自动获得管理权。

## 一致性与性能要求

- React Query key 的层级是缓存失效契约。`projectKeys.detail` 下挂成员、订阅、进度、活动和资源；`projectKeys.all` 与 issue keys 的联动保证项目可见性、status 或删除变化能刷新 issue surface。迁移时不能压平 key 或把 issue table 失效寄存在错误 mutation。
- create 对缺失 list 不应制造缓存；delete 成功只能对仍在缓存里的项减一次 total；更新或删除正在读取时先 cancel，以免陈旧响应覆盖新事实。
- 项目列表本身覆盖归档项目，过滤发生在 UI 层；这样 chunk、breadcrumb、filter chip 仍能解析归档项目。
- clients 端过滤和排序是内存操作，server 只负责数据；activity 使用 cursor 分页。角色已能决定权限时不额外查 project members；只有私密项目的普通 member 需要查询 manager。
- runtimes 仅在存在 folder 或可新增 folder 时读取，减少无 desktop 需求页面的请求。
- dialog/popover 的 pending、double-submit guard 和 inline error 是失败恢复的一部分；不能只依赖 toast。
- 没有本次性能基准。以上是源码中可见的请求数、缓存和渲染策略，不代表运行测量。

## AgentTerm 对齐要求

1. 把 project domain 的 query key、权限判断、删除/归档恢复和资源缓存一致性放在 domain/core 层；页面只绑定 store、picker、dialog 和 viewmodel。
2. 用服务端返回的身份事实决定项目 access：角色、`creator_type/id`、agent 当前 owner、私密项目 `manager_id` 都是不同输入。不要仅用 lead 或本地 UI 角色猜测。
3. 删除必须保留以下行为：服务端成功前不移除；离线拒绝且不排队；成功后取消在途读取、幂等更新 list total、清 detail/recent/view state；错误可重试。批量删除记录已完成前缀并只重试剩余项。
4. field update 要提供明确回滚。项目 status 是 issue table 的过滤维度，任何 status 变更还必须失效 issue window，不能等待实时事件补齐。
5. All Projects 的 scope 与 filter 必须分层；Archived 不混入 Active/Closed。board 的空列要保留供拖放，table 空组可以省略。日期为空在双向排序中都置底。
6. 持久化分成三层：workspace 本地 UI 状态、跨设备 display preference、URL/导航。search 只会话；server preference 必须整文档保存，并等首轮读取成功后才允许覆盖。
7. destructive confirmation、partial failure、page unmount 后仍完成的 mutation cleanup、dialog pending 锁定，都应有测试。不要依赖组件仍挂载才处理缓存。
8. picker/access/resource 的 server reason 要可操作地留在原处，尤其 `feature_locked`、旧 server capability、daemon version gate 与无效 Git ref。
9. URL 和本地 memory 都承载 detail tab 时，URL 优先；无 issue 时必须回落 Overview。desktop/mobile sidebar state 分开，避免首帧 modal sheet。
10. 资源 ref 更新要按整个对象替换处理。AgentTerm 若沿用类似 schema，必须明确 wire contract、空值删除字段、失败保留编辑状态。

## 测试断言清单（只读，未运行）

- Core access/archive/deletion：owner/admin、person lead、agent lead、server manager、guest、归档当前选项、creator/agent owner 变化。
- Core mutation：乐观更新与回滚、403/network、离线删除不排队、卸载后结算、realtime 先删、陈旧读、并发删除、duplicate total、不制造缺失 cache、status 触发 issue table 失效。
- Core resource mutation：六种 create/update/delete × success/failure 与 refetch 失败、并发删除、缺失 cache、重复成功、在途陈旧响应、跨 workspace/project 隔离。
- Core prefs/view/tab：未知字段容错、跨设备加载、首读前不写、workspace key 切换、v0 viewMode 迁移、无 issue 默认 tab、100 条上限。
- Detail：tab URL/memory、description flush、properties/insights 顺序、guest/private lead、share/copy、subscribe failure、delete offline/403/network、skeleton 320px/保存宽度/mobile。
- Access：成员筛选/增删、manager 标记、agent lead、公开化确认、feature locked/read-only、server feature_locked、新项目 draft。
- Picker：选中后必关闭、disabled 不可打开、clear 不触发 trigger、搜索/拼音/空态，Enter 不选固定空行但 Arrow 仍可达，重开清 query。
- Board/groups：280px 横滚恢复、空列、拖拽映射、旧 folder 归 No folder、保序与空桶。
- Progress：cancelled 排除、forecast/due、空项目入口、归档/guest、assignee/unassigned/label filter。
- Resources：完整 ref spread、tree URL 拆分、SCP alias、非法 ref、不同行并行 pending、同机一目录、web desktop-only、daemon/runtime 展示、mode 失败 inline error。
- Projects page：scope/filter/search/reset、row navigation/middle-click、group/board、inline update、due 排序、批量权限/部分失败。

这些断言来自文件名和正文，不包含执行结果。发现与修复运行时问题仍需由主控按测试方案执行。

## 待主控分配的调用链文件

以下 import 出现在本范围，但没有被打开。主控可按依赖热度分配后续只读。

### Core 与跨域数据

- `packages/core/api`、`packages/core/api/client`、`packages/core/api/schema`、`packages/core/api/schemas`、`packages/core/types`
- `packages/core/collections/view-store`、`packages/core/drafts/create-draft-store`
- `packages/core/issues/queries`、`packages/core/issues/sidebar-list`、`packages/core/issues/stores/sidebar-tree-store`、`packages/core/issues/stores/surface-view-store`、`packages/core/issues/surface/scope`
- `packages/core/issue-views/preferences`、`packages/core/billing/paid-features`、`packages/core/chat/recent-context-store`、`packages/core/autopilots/queries`
- `packages/core/workspace/queries`、`packages/core/workspace/hooks`、`packages/core/pins`、`packages/core/runtimes`、`packages/core/labels`、`packages/core/issue-workflows`
- `packages/core/platform/storage`、`packages/core/platform/workspace-storage`、`packages/core/query-client`

### Views 组合层

- `packages/views/layout/collection-page`、`packages/views/layout/collection-list`、`packages/views/layout/collection-list/row-context`、`packages/views/layout/object-page`、`packages/views/layout/page-header`、`packages/views/layout/animated-right-sidebar`、`packages/views/layout/feature-intro`
- `packages/views/issues/surface/issue-surface`、`packages/views/issue-views/view-header`、`packages/views/issues/components/pickers/property-picker`
- `packages/views/workflows/project-workflow-sheet`、`packages/views/workflows/project-workflow-row`、`packages/views/workflows/handoff-confirm-dialog`
- `packages/views/extensions`、`packages/views/navigation`、`packages/views/platform`、`packages/views/platform/scroll-restoration`、`packages/views/platform/workspace-storage`
- `packages/views/editor`、`packages/views/editor/extensions/pinyin-match`、`packages/views/i18n`
- `packages/views/common/actor-avatar`、`packages/views/common/date-only-picker`、`packages/views/common/pill-button`、`packages/views/common/context-menu-scope`、`packages/views/common/point-menu`、`packages/views/common/title-link`
- `packages/views/runtimes/components/runtime-machines`

## 文件级账本

源文件范围均来自个人 manifest；`sha256` 为字节哈希，范围是已 ack 的字符区间。全部行均为完整 `0:chars`。

| 文件                                                                            |  字符 | SHA-256                                                            | 已确认范围 |
| ------------------------------------------------------------------------------- | ----: | ------------------------------------------------------------------ | ---------- |
| `packages/core/projects/access.test.ts`                                         |  3154 | `194d072339d46dd98ab5c51dbb9eda04ab6506ae777e92bb1147b97b321f5a00` | `0:3154`   |
| `packages/core/projects/access.ts`                                              |  4205 | `f57facf1fd9259ffe0e692b334463e3f844cd3c8f53496e22d90ad4249c9a45b` | `0:4205`   |
| `packages/core/projects/activity.ts`                                            |   322 | `53406b1579843d5bd52dd2dd5157538bff7956f728e74651a4de23c26e244d53` | `0:322`    |
| `packages/core/projects/archive.test.ts`                                        |   678 | `3b9c568f960fcba90e978c86c9b9175e717d1b029c6d6fe2e417b6fe59d4ca7d` | `0:678`    |
| `packages/core/projects/archive.ts`                                             |   684 | `975d459c2f6ded847af4b1e87c6812aa823024664868e8e0cafb4861df964fd8` | `0:684`    |
| `packages/core/projects/config.ts`                                              |  1993 | `821f8e2979b17a3f53ad961ad6f596a6efc5d816b997c3af2de8ca394cf7a439` | `0:1993`   |
| `packages/core/projects/deletion-permissions.test.ts`                           |  1619 | `2bf14c30216410fcb6b2ea4d3a541c96cce445902725735803cfe9a977829ef6` | `0:1619`   |
| `packages/core/projects/deletion-permissions.ts`                                |   783 | `b0e20dd2f0ab139795d0583d4a0d1b403138429fd1ef220e0de450d187004bb0` | `0:783`    |
| `packages/core/projects/draft-store.ts`                                         |   999 | `2cca5d45b851be8e8c8d72749208cd67266c156a9f64efad3a3af2c08e530cef` | `0:999`    |
| `packages/core/projects/folder-tree.test.ts`                                    |  4108 | `145a4f487377a72c6eb3268643478a8bcefc08bcea029db278f99b17ce34f7d2` | `0:4108`   |
| `packages/core/projects/folder-tree.ts`                                         |  4030 | `e551ab1a20ca1fe7b50f130ba20b1d9e305aa43ea0ab1fc73bb2e0455e490a7c` | `0:4030`   |
| `packages/core/projects/index.ts`                                               |  1207 | `06cbb5caf1fc0c61a8760d3f289171e356db3484c2dea290aa68562182f64106` | `0:1207`   |
| `packages/core/projects/mutations.test.tsx`                                     | 13640 | `851a9ef84c326dd898601ccf7a07e76bd9ca47ba2099867bf11ac692d04dba87` | `0:13640`  |
| `packages/core/projects/mutations.ts`                                           |  7729 | `4a4e6f709f78b9f9f9876d6cb59b1c98b93d80368cdc991b5502a6c995cd17b5` | `0:7729`   |
| `packages/core/projects/page-prefs.test.tsx`                                    |  4106 | `a2c945ea971e667348b5acab0708945104d680672e96f93ec9013e566fee770a` | `0:4106`   |
| `packages/core/projects/page-prefs.ts`                                          |  4007 | `201cc8ebb516d2bd2430a727d022f7b652a2d0740500f4b2919d54141a8be0c6` | `0:4007`   |
| `packages/core/projects/queries.ts`                                             |  3191 | `e5b2427072dab2ea846cee2e2a8b6ba746f7647d6acae62f22bdd1fc3cdbd748` | `0:3191`   |
| `packages/core/projects/resource-queries.test.tsx`                              | 11385 | `0e766d7bacb0cc33ccbd3f94ef57302741dcdab4e28cfe9fecfbe464a551aec4` | `0:11385`  |
| `packages/core/projects/resource-queries.ts`                                    |  3403 | `1fc47a4a7bee478bcc62877a1fb3a3c168c284800cfc4c8f9cc716f959253d75` | `0:3403`   |
| `packages/core/projects/stores/view-store.test.ts`                              |  4909 | `d9aed142e29d78f71aedbcab5fcf958e267b4e7d9c32fa7b96a1ea4440188d38` | `0:4909`   |
| `packages/core/projects/stores/view-store.ts`                                   |  4581 | `f746e4185dff1e67f799d3011146fba79ab4385906afeb754f7bd478f7b22ebd` | `0:4581`   |
| `packages/core/projects/tab-store.ts`                                           |  2305 | `f1a9821a495cbd6213eb487efcf91ea4d091c1e81cdbb4b936dcf03e2fe18599` | `0:2305`   |
| `packages/views/projects/components/github-ref-field.tsx`                       |  4586 | `c9a9335fe80dac34366bc42a3649421d4d2219d47803695ed9f3f4d3356028dc` | `0:4586`   |
| `packages/views/projects/components/index.ts`                                   |   345 | `7a260f6be8491a45047d0273f2c78ff0b211bea61216684dcaf79cfcc2451975` | `0:345`    |
| `packages/views/projects/components/issue-project-picker.tsx`                   |  2388 | `6d70a59efd58e8a0c8ae2c7bebbf199da4f339a9826f421db114868c2335c995` | `0:2388`   |
| `packages/views/projects/components/labels.ts`                                  |  2067 | `dd2b8354a96b377f0245ae3f3e75a0f136a09319245da62658f977f104ea0de9` | `0:2067`   |
| `packages/views/projects/components/local-directory-hint.test.tsx`              |  9297 | `e1c45ca3f6328e2cb31494340acd8902336ea6f2a489db54b537da26e0aba2be` | `0:9297`   |
| `packages/views/projects/components/local-directory-hint.tsx`                   |  4960 | `ecb542616a78f19616e4b0cdf9d78397d3cbff5ee7e373d523f8159cdb6adb7d` | `0:4960`   |
| `packages/views/projects/components/local-directory-label.test.ts`              |  1788 | `cbbf44edef843f08b031c0c7c845a8805990cfe11c24f8c5be864176792b2fb0` | `0:1788`   |
| `packages/views/projects/components/local-directory-label.ts`                   |  1051 | `00c8e2711fcf7ca7781828b854a29b9824184d14dc003e51954611465622f894` | `0:1051`   |
| `packages/views/projects/components/local-directory-mode-options.test.tsx`      |  3388 | `5ed59c9f35cf949d6e34f2222e82246a5859e58fd46d620a5f332a2d1286d6c6` | `0:3388`   |
| `packages/views/projects/components/local-directory-mode-options.tsx`           |  5190 | `3de484a424e3e6fa448c032cf1759acd117c040ffe2a222c789293b791f1dabc` | `0:5190`   |
| `packages/views/projects/components/project-access.test.tsx`                    | 21025 | `a0121514a3cf8a378ebba1df4404b354bccebe274644ef76e36878376591eae6` | `0:21025`  |
| `packages/views/projects/components/project-access.tsx`                         | 16708 | `34d107ea815e11d9955740e9aa83aecdcc55d4224b599244005853d650ce3f47` | `0:16708`  |
| `packages/views/projects/components/project-activity.tsx`                       |  5289 | `c41373e502a31bb1697ddd7555d3768d95386a0d9c812c1357341497b49c4f86` | `0:5289`   |
| `packages/views/projects/components/project-archive.tsx`                        |  9102 | `41700a2b07a00e1b61cc53c062ce287fd711417c0c353ab08aa0c63bcae35dbe` | `0:9102`   |
| `packages/views/projects/components/project-badge.tsx`                          |  3853 | `39f6fd82dc2a617dcbab678c2be1fc08beaaab1ba11aa0903bbfd5ef337c16ba` | `0:3853`   |
| `packages/views/projects/components/project-board.test.tsx`                     |  1819 | `5b110677888fa8520494f96591fcc833f6b9310b2c79b7888fd0313538fea9b6` | `0:1819`   |
| `packages/views/projects/components/project-board.tsx`                          | 10917 | `11483c1abccb60c873e330b974068383f71b3ae5ae6b36439c68bc3b457046fa` | `0:10917`  |
| `packages/views/projects/components/project-chip.tsx`                           |  2402 | `b68062df0adb0ddc6476602402a4923b98898bd8b96a200b8c2ff29d40269cd8` | `0:2402`   |
| `packages/views/projects/components/project-date-pickers.test.tsx`              |  2298 | `d507744db63ca1548cbc8ebf81e6f8d4c5282509cbea946ad4c86782337d96ff` | `0:2298`   |
| `packages/views/projects/components/project-date.tsx`                           |  1536 | `3dfde75119cc7117bb00c7ae3ce8d0aa80008ae3195f842d7b85d676b2c177f1` | `0:1536`   |
| `packages/views/projects/components/project-detail.test.tsx`                    | 29803 | `293f4696a2aa7d9c1212eedd98d6af07dc02313af3916aaab3a7d0028d4ea680` | `0:29803`  |
| `packages/views/projects/components/project-detail.tsx`                         | 28686 | `c7761949ea7eb23f1ef345e49bab37f234282bda58bccfb1f8e3f9760eda343f` | `0:28686`  |
| `packages/views/projects/components/project-due-date-picker.tsx`                |  1466 | `d17d79e0c37d77cb0c18986fd69fd74613021ba4bef697ae958cd898f03a3d46` | `0:1466`   |
| `packages/views/projects/components/project-groups.test.ts`                     |  2743 | `d33a6369c69a03caf9eced0e1bc605a4221349b1fae357a0b4d95ac82856f4fe` | `0:2743`   |
| `packages/views/projects/components/project-groups.ts`                          |  2524 | `755dc4906057dbe06ce073a8109d193eccff2dc6059de60f0fc21bc6f01ce582` | `0:2524`   |
| `packages/views/projects/components/project-icon.tsx`                           |   814 | `816357262bfd473724ec4d38f6df4af5a64146c38868247217e9247eb71727e3` | `0:814`    |
| `packages/views/projects/components/project-insights.test.tsx`                  |  1531 | `920196ba7fe148c4ca2272c933a9e8036de9c7cbca968471560e08cfbe92236d` | `0:1531`   |
| `packages/views/projects/components/project-insights.tsx`                       |  1918 | `fe24eda76536b7a9fcc4e83289f82403622bcfcf6b6194d9fdc75ab01e2c7c64` | `0:1918`   |
| `packages/views/projects/components/project-issue-metrics.ts`                   |   772 | `a85976c30e7163339dcaa60abb9b94959cabb54ee67f6145b1359ba507c34009` | `0:772`    |
| `packages/views/projects/components/project-lead-picker.tsx`                    |  5334 | `ac69804e1ae2df23537824f65d53e28db293f5567ff9fe9cbabed2d80497b1c2` | `0:5334`   |
| `packages/views/projects/components/project-mention-card.tsx`                   |  4127 | `d61e4fc8fc6341007cae74bbbacecfd12953a1cedaf1659b3b57ec4320782245` | `0:4127`   |
| `packages/views/projects/components/project-overview.tsx`                       |  7776 | `e6f5778a2769cc7599049a1010f885ea28051833050691b73dc95ac5df869870` | `0:7776`   |
| `packages/views/projects/components/project-picker.open-state.test.tsx`         | 11522 | `1bcb8874e83c9e301da749776eb6045f13351a30fc17cabb4aecdcee144d7624` | `0:11522`  |
| `packages/views/projects/components/project-picker.test.tsx`                    |  6833 | `a518c12f4e25355c3cd45cbca320440eca5dc6f7361d8e055b6a1468d7e0913d` | `0:6833`   |
| `packages/views/projects/components/project-picker.tsx`                         |  5906 | `f90e7434e4c59a6f5911f14fdddbeff58a46ceb9a38e03d1c43c7146354db913` | `0:5906`   |
| `packages/views/projects/components/project-progress-section.test.tsx`          |  7753 | `377f965d01e8d46f5aa57b6d573a0bede765f92dc65b5f058046b3f668839a46` | `0:7753`   |
| `packages/views/projects/components/project-progress-section.tsx`               | 18100 | `30e1e0c059f40ff300b1cfbfe273b6c8ecc8305ac594d08cb66993432c7b8cd2` | `0:18100`  |
| `packages/views/projects/components/project-properties.tsx`                     |  7294 | `35fb56a59bee6aa5e5ede128bc33cea58a1a7b59de5b0228650263d35c61cf52` | `0:7294`   |
| `packages/views/projects/components/project-resources-github-ref.test.tsx`      | 22784 | `31eb71d1fb6e97419c034f34ae33f9367c291113d8c1abe4a40d096f7a361747` | `0:22784`  |
| `packages/views/projects/components/project-resources-local-directory.test.tsx` | 16839 | `e7ce3bf1a37d5f2e2f2e7a113b1babd3ed883f2c93caa39ee845c3fafbe7f235` | `0:16839`  |
| `packages/views/projects/components/project-resources-section.tsx`              | 44264 | `a1f0ab3cf70e7572f4edbef57f4dcf44ded22947171cffe6340557aebaa1f4b5` | `0:44264`  |
| `packages/views/projects/components/project-row-actions.tsx`                    | 10896 | `a8dc13abcb19db5e41767a05bbcb1037d30cb416f2cabfc6bd5fd8769c1e60e0` | `0:10896`  |
| `packages/views/projects/components/project-start-date-picker.tsx`              |  1663 | `067953db7ca01697d2ae47037c61d6910b1063d386a40fa9a7b80500155e4b32` | `0:1663`   |
| `packages/views/projects/components/projects-intro.tsx`                         |  8021 | `cbbbaaea3827f511d1eeb34593333cc72b591293b12a7de8b517f564b04e5941` | `0:8021`   |
| `packages/views/projects/components/projects-page-delete.test.tsx`              | 15504 | `00d18d4a110bf5497a1ce5850c6f111f92fb9b0491a6037e0972302f45952c6a` | `0:15504`  |
| `packages/views/projects/components/projects-page.test.tsx`                     | 29633 | `0236405099f82e78611cb99e6b2688d78a1dc681398833697b0e7e9608793120` | `0:29633`  |
| `packages/views/projects/components/projects-page.tsx`                          | 36695 | `3a3360b09bd366c3fcbb5057c5a3bd782168e7f910a435d79acc4bed21f0b37c` | `0:36695`  |
