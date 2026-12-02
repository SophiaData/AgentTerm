# Multica 平台外壳、组件与仓库设施参考

## 阅读边界

- 源码基线：`C:/Users/Administrator/.multica/server`，`35b54a3742bb51bdf5ffa688655367ec98044862`。
- 2026-12-01，主线程负责 `apps/`、`packages/ui/`、其余包与仓库设施；前端业务和服务端由另外两路阅读，总并发不超过3。
- 本文是源码研究。全文查看、关键段粗读、仅索引分别记录；不增加既有逐字账本的 ack，不代表运行通过、视觉达标或 AgentTerm 已实现。
- 可复核文件、范围与 SHA 见 `backups/multica-source-read-20261201/coarse-platform/evidence.json`。前轮已读的样式 token、导航与详情机制复用 [总实现参考](multica-implementation-reference.md)，不伪造为本轮新读。

## 1. 已确认的页面外壳

### Web 与桌面共用业务页面，平台负责导航和原生能力

Web 工作区入口 `apps/web/app/[workspaceSlug]/layout.tsx` 先核身份，再按 slug 解析工作区；`undefined` 是尚无权威列表、显示加载，`null` 才表示列表确认不存在。子页面在工作区解析前不挂载。平台 workspace 在 render 同步，并用当前 pathname 防止旧 Next layout 覆盖新工作区。未登录和未完成 onboarding 分别有重定向 effect；不能把这两条 effect 说成同步阻断所有子组件。

Web `(dashboard)/layout.tsx` 组合共享 `DashboardLayout`、搜索、通知桥、浮动聊天与更新提示；业务页面并非每页重造一套菜单。`apps/web/platform/navigation.tsx` 把 Next 路由包装成统一 NavigationAdapter，hash 单独订阅；生产预取使用 FULL。编辑器中的修饰键链接只能通过 window.open 打开浏览器前台标签，不能许诺网页有桌面后台标签语义。

桌面 `components/desktop-layout.tsx` 的实际层级：

1. 整窗 SidebarProvider/AppShellProvider。
2. 左侧 AppRail，常量宽56px；顶部主栏高40px，给原生工具条留位。
3. MainCanvas 中 SpacePanel 与正文共用一个圆角画布、细线分隔；正文 `min-w-0/overflow-hidden`，滚动留给具体内容。
4. 页面内部挂 TabContent、导航进度、浮动聊天；全局 ModalRegistry/SearchCommand/WindowOverlay 位于统一外壳。

是否显示导航依赖“slug 仍在工作区列表内”，不能只看一个非空本地变量。无有效工作区时正文显示加载幕；TabContent 仍需挂载，避免用于解析工作区的路由永远启动不了。顶部侧栏开关由桌面工具条统一提供，页面不再重复画第二个。

### 标签和路由只有一个写入口

`platform/navigation.tsx` 修改 tab store，`platform/tab-coordinator.ts:1–355` 负责投影到单一路由。普通跳转、固定标签另开、工作区切换、通知深链均经过这条路径。跨工作区链接优先交给已打开该工作区的窗口；普通切换回工作区可恢复上次标签，深链必须定位具体地址。

`components/tab-content.tsx` 只挂当前标签，key 为 tabId + generation。切换前 coordinator 同步采集将被卸载页面的滚动位置；恢复由新页面拉取，虚拟列表通过 initial offset 恢复。记录以 tab + pathname + containerKey 区分，零位置也保存，iframe 提供单独的外部滚动源。刷新只标记当前活跃 queries 失效并重挂，不全局清缓存。

coordinator 有 pending token 和最多5次恢复分支；本轮只读其实现，没有证明所有异步竞态均已解决。`WorkspaceRouteLayout` 用实例 Symbol 标记 workspace singleton 所有者，旧页面卸载不能清掉同工作区新标签刚取得的上下文；删除中的工作区不得重新写回。旧工作区标签由权威列表校验清理，而非强行把组内路由跳成 `/`。

**AgentTerm 实施约束：**壳层、列表、连续详情、属性栏和独立运行记录需要统一导航；任务切换应保留列表筛选和位置。不能以可见组件都存在替代“点进去、返回、刷新后仍是同一任务”的交互验收。

## 2. 基础组件形成同一套视觉与交互

| 源码与阅读范围                             | 实际机制                                                                                                             | 后续对齐规则                                                                   |
| ------------------------------------------ | -------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ |
| `packages/ui/icons/create-icon.ts` 全文    | 24×24坐标、默认2px stroke、currentColor、统一圆端点；无可访问标签时默认隐藏装饰图标                                  | 控制图标尺寸/笔画/颜色一致，不能用不同风格符号填满导航                         |
| `components/ui/resizable.tsx` 全文         | react-resizable-panels；手柄视觉0宽、点击区8px；拖拽期间统一根节点cursor，结束/卸载清理                              | 栏宽拖动、边界、光标、键盘和窄屏一起核对；宽度持久化由调用者负责               |
| `components/common/submit-button.tsx` 全文 | send/loading/stop三态；busy与禁用原因独立；有原因时仍可聚焦查看提示；防pointer down导致输入失焦                      | 排队、上传、发送中、执行中可停止分别显示；每个禁用动作提供实际原因             |
| `components/ui/data-table.tsx:1–225`       | TanStack Table、可选虚拟行；双轴共用滚动容器；默认虚拟行高41、overscan10；列宽按边界夹取；自动适宽临时解除截断后恢复 | 长列表与可调列宽不能嵌套两层横向滚动；41px只是该组件默认值，不是所有任务行高度 |
| `markdown/sanitize.ts` 全文                | Markdown统一sanitize schema与URL gate；mention/slash及data:image同时过两层允许规则                                   | 聊天/任务/评论共享渲染和安全口径；不能一处支持附件另一处丢失                   |

前轮已读 Button/Dialog/motion，复用其单主动作、语义variant、焦点、safe area、减少动画规则。仍需按页面实际调用核对，组件API存在不代表业务页正确使用。

补读的组件交互：

- `data-table.tsx:224–323,326–449,651–695`：拖动超过4px才提交列宽，先固定各列实际渲染宽度，防剩余空间重分配导致拖动漂移；pointerup/cancel/blur/lostcapture均收尾。键盘左右8px、Shift20px。虚拟行用真实测量兼容短组头；尚未测量时留完整spacer。中键单独走onAuxClick，行内按钮须阻止冒泡。
- `popover.tsx:1–115` 的keepMounted用于浮层内再开确认/日志对话框，避免浮层失焦卸载顺带销毁对话框；不是所有popover永久挂载。`sheet.tsx:1–115` 带safe-area与减少动画，侧滑内容默认3/4宽，sm封顶；实际页面可覆盖。
- `use-mobile.ts` 的移动/紧凑阈值均768px，初值undefined以false返回，effect再读窗口；不能声称首次渲染绝不闪宽版。
- `icon-button.tsx` 统一label、tooltip、快捷键与禁用原因；`error-boundary.tsx` 对章节级渲染异常局部回退，resetKeys变化可重试；它不自动捕获异步请求失败。
- `StreamingMarkdown.tsx` 完整查看：流式按段落/代码/数学块拆分，已完成块按索引+内容hash稳定key，末块随内容更新；停止流式后回普通Markdown。memo比较仅含content/mode/className，未比较链接回调、mention和cdnDomain，后续复用设计时不能把这个局部实现当作所有上下文变化都安全。

## 3. 原生边界与移动端

桌面 `main/navigation-guard.ts` 对 document navigation 验证开发环境origin或打包入口的精确file路径；外部页面不得继承renderer权限。日志仅写被阻止地址的scheme/host。`preload/index.ts:139–230` 展示具名IPC方法与订阅清理、ready状态回报；本段尚不证明所有IPC handler均做输入校验。

移动端不是 Web 缩小版。`apps/mobile/AGENTS.md` 明确 UI、查询、实时缓存独立，只有纯类型/工具允许跨端共享；这是项目规范。实际入口证据：

- `app/_layout.tsx` 使用原生安全区、手势、键盘、主题与 Query Provider；401清理按实例ref去重，依次清认证、工作区、缓存并跳登录；初始化完成及回前台触发续期。
- `app/(app)/[workspace]/_layout.tsx:1–135` 路由slug解析成员工作区，当前workspace通过effect同步，草稿在工作区变化时重置。RealtimeSubscriptions常驻工作区，而非只在收件箱页监听。
- `(tabs)/_layout.tsx` 全文：收件箱、我的任务、聊天、更多；未读来自专用查询，99+封顶；“更多”拦截tabPress打开菜单，不导航到占位页。
- picker统一formSheet，0.6/0.95两档、20px圆角、自绘页头；冷启动深链以tabs作为返回底座。

**用户范围保留：**手机继续使用GPT/WorkBuddy已有入口；移动端源码纳入架构理解，不因此另造一款手机App。

## 4. 协作编辑不是把文本各存一份

`apps/collab/src/config.ts/index.ts/server.ts` 已看全文：Hocuspocus +共享文档codec的独立进程；默认5秒防抖、最长30秒存储周期，关闭最多等15秒。配置注释明确当前内存文档设计按单副本部署，多副本需要额外协调。

连接票据绑定文档、工作区和actor；过期前请求新票据，撤权后限定15秒重新证明权限，每5秒检查。epoch不匹配要求客户端重置，避免旧副本盲目接回。内部 write/edit/flush/revalidate 使用独立鉴权，正文读取限制8MiB；接口区分不存在、合并冲突、版本冲突、编辑失败与内容过大。超过读取限制抛错后的HTTP状态取决于具体handler catch，不能泛称所有过大请求均返回413。

后补 `documents.ts:211–280,306–440`：服务端编辑先将已存在的现场改动persist，再在单文档Promise队列中write/edit；disconnect放在队列外，避免其store hook互锁。整体写入带base_content时进行三方合并，restore带旧base_revision则拒绝；无base_content的普通写入不能据此宣称防覆盖。持久化失败返还贡献者并重新标dirty；数据库冲突尝试reconcile，最多首次加两次重试。双方同块冲突保留两份并加说明。load、codec、mergeDocuments实现未在本组闭合，不宣称完整协作可靠性已证明。

## 5. 扩展、文档和测试设施

- `packages/ee/README.md/index.ts`：商业功能通过 views 扩展槽注册，当前项目文件夹；该目录许可证独立，不能按普通开源组件直接复制。本文仅记录架构，不作法律判断。
- `packages/plugin-sdk/README.md` 及 `index.ts:83–255`：SDK经私有MessagePort请求宿主，按id关联response；15秒超时从ready后发请求开始，不能理解成“未连宿主也会15秒失败”。文档规定iframe只开scripts、无same-origin、独立内容源、固定发布版本、权限为用户权限与插件获批scope交集。后端与host实现需对应另一阅读分工，不能只凭README声明已验证权限。
- `apps/docs/source.config.ts`：Fumadocs按content/docs生成站点，同时保留处理后的Markdown给llms/.md入口；共享标题处理防重复目录项。
- `apps/storybook/.storybook/main.ts`：React/Vite+Tailwind展示stories，dedupe React；是组件展示环境，不是产品持久链验收。
- `.github/workflows/ci.yml` 本轮只读取job索引及frontend-quality尾段；包含SQL生成校验、前端构建/分片、backend/agent、Windows执行环境、macOS进程树、脚本/图片预算等。尚未审所有job条件与断言。
- `.github/workflows/release.yml:516–578`：桌面Linux/Windows矩阵，安装器含Go执行部分；构建与发布步骤存在，不代表签名或实际安装已验。
- `turbo.json` / `pnpm-workspace.yaml` 已看全文：共享依赖catalog；mdx/typegen显式串联防并发改生成目录，test通过cache-inputs边把依赖源码计入缓存；CI工作流本身参与全局hash。缓存命中不能替代本次改动真正受该hash覆盖的证据。
- `.github/actions/frontend-quality/action.yml` 已看全文：脚本测试、UI导出/圆角/transition/focus检查、跨包测试输入、依赖catalog、knip。`check-ui-focus-outlines.mjs:1–100` 展示class按元素与条件variant分组，防outline reset吞掉focus宽度；本轮未读完解析器，不把静态脚本视为视觉检查。
- `playwright.config.ts` 已看全文：单worker、零重试、不自动启动服务，性能用例单独配置。`e2e/issue-sidebar-containment.spec.ts` 已看全文：1440×520窗口中构造超长侧栏，断言绝对定位标签归属侧栏且祖先滚动高度不增长。这是测试设计，本轮没有运行。
- `deploy/helm/multica/templates/collab.yaml` 已看全文：单副本、Recreate、30秒终止宽限、health探针；与源码的内存文档/15秒关闭预算对应。Chart声明frontend/backend/Postgres体系，未读取真实部署Secret。
- Web features索引中主要为landing/auth；已读 `use-dashboard-cta.ts` 的身份/工作区就绪导航规则：加载时用可点回退地址，权威列表返回后走统一落点。官网、下载说明、文档、story不计入业务页面已经实现的范围。
- scripts、deploy其余模板、examples、性能与其它e2e、文档主题只完成部分目录索引，仍待粗读，不标全仓完成。

补充设施与产品文档的证据层级：

- `packages/eslint-config/base.js/react.js`、`packages/tsconfig/base.json`、`packages/vitest-setup/web-storage.ts` 已看全文：统一图标导入、依赖声明、减少动画hook、icon可访问名称和React hooks检查；严格类型；测试环境必要时换内存Storage。因此内存测试通过不是磁盘持久性证明。
- `scripts/check.sh:1–130` 会读环境、准备数据库和迁移，再执行检查并按需起服务；本轮只读，没有运行它。不能把它当无副作用的查看命令。
- `scripts/motion/checks.mjs:1–105` 以逐帧矩形轨迹校单向移动、动画帧数、减少动画的即时切换及最终对齐；默认0.5 CSS px容差只是该检查器策略。
- `e2e/perf/README.md:1–85` 描述真实页面+合成HTTP/WS的输入/虚拟列表性能场景，不能借此宣称后端分页、真实Agent或原生窗口已验。
- `apps/docs/content/docs/how-multica-works.zh.mdx` 已看全文，把Issue、Agent配置、单次Run、Runtime分开讲，并区分运行结束与任务完成；`run-path-demo.tsx:1–95,141–240` 是交互SVG说明，按钮只切本地步骤，不能算真实派发实现。
- `apps/web/components/web-providers.tsx` 已看全文，确认Cookie/旧token迁移入口、同源WS推导、locale资源、共享CoreProvider→导航→滚动恢复的真实装配；没有读取任何运行中的认证值。
- `packages/plugin-sdk/protocol.ts` 已看全文：MessagePort协议v2；类型guard只做少量外形检查，未完整检查status/data/theme或HTTP method集合，不能把TypeScript断言视为端到端输入校验。

仓库范围导航（文件数为Git索引，不是已读数）：web 318、desktop 266、mobile 384、docs 585、collab 13、storybook 56；packages包含core 753、views 2100（另两路）、ui 139、ee 22、plugin-sdk 6、eslint-config 14、tsconfig 3、vitest-setup 2。主线程粗读已进入这些平台/基础包的代表实现；不因读了入口而将其所有子文件标为全文覆盖。脚本82、deploy 9、examples 23、e2e 79依功能家族继续补。锁文件、翻译、生成图标/资源、商业代码、真实凭据配置分别保留分类。

### 后补平台边界

`apps/desktop/src/renderer/src/stores/tab-store-storage.ts` 全文：窗口写入前按workspace组比较自身baseline与最新stored，自己的改动优先，未改组取其他窗口最新副本；空注销状态直接写。没有跨进程CAS，不应扩大成无条件并发无损。

`renderer/src/App.tsx:356–539` 展示主窗口与独立issue窗口的不同职责：只有主窗挂daemon退出/过期回调、工作区桥与更新提示；配置错误有阻断页面。`main/index.ts:826–869` 的open-issue核发送窗口及请求结构，外链交给统一URL校验入口。`renderer-web-preferences.ts` 实际显式sandbox=true、webSecurity=false、plugins=true；不能因注释称安全基线就照搬关闭Web安全到Tauri。Node隔离等未显式配置项应结合Electron版本/调用处核实。

本地 `LICENSE` Part I 明确与Apache Part II合为一套条款，涉及UI衍生的品牌、分发及服务条件；商业ee另有条款。后续实现若直接复用源码必须先确定适用范围并保留要求的通知；当前只是记录文件事实，没有把该仓库当作纯Apache/MIT可任意换名的素材。

### 桌面故障、退出与更新的实际边界

本段补读 `main/renderer-recovery.ts`、`daemon-recovery.ts`、`daemon-quit.ts`、`update-install-gate.ts`、`auth-session-coordinator.ts`、`window-state.ts`、`renderer/platform/session-teardown.ts` 及 `daemon-manager.ts` 对应装配段，完整范围见粗读证据。

- **页面故障不等于任务失败。** renderer崩溃、OOM等退出弹重新加载；无响应默认延迟1500ms再提示，恢复后清掉本次hang标记。preload失败只提示，不写依赖preload才能取回的标记。用户选reload才重载页面；这组函数没有重新派发任务。诊断上下文获取异常回退空对象，不能因此推断所有诊断数据都已脱敏。
- **执行器恢复有限额，而且只在桌面主进程存活时工作。** `DaemonRecoveryPolicy` 连续3次stopped才确认；15秒、30秒、2分钟、10分钟退避；持续running一分钟重置失败阶梯，但30分钟内5次自动启动的预算另存。预算耗尽显示`recovery_paused`，不是无限悄悄重启。此状态在本进程内存，不能当系统服务或跨桌面重启的持久限额。
- **先判断谁管理这个进程。** 已见异OS执行器（如WSL）不被native替换。恢复每个关键await后核对运行意图/profile；普通短health超时后再长探针确认，PID不存在只认ESRCH。PID无法确认时分三次、30秒间隔延后，之后交CLI新health/端口绑定裁决；不是凭旧pid直接杀进程。后台维护忙时可让下一次poll重试，人点的start/stop则进串行队列等待；禁止在同一操作内再排前台操作造成自等。
- **退出要表达影响。** `daemon-manager.ts:1640–1715` 对当前运行数未知也保守认为忙，确认后才强停；外部执行器不接管。停止失败可取消退出并恢复窗口，且抑制renderer重建自动启动。autoStop关闭时不会走这条停机流程；不能说任何关窗都停止Agent。
- **更新不只看health消失。** 安装准备先关恢复意图、暂停poll；未允许中断且有任务时返回busy。stop后同时看health与原PID是否消失，防Windows仍锁可执行文件；默认15秒总预算，超时中止排队中的stop。初始probe失败或外部管理会直接ready，这是实际边界，不是无条件证明本机所有进程退出。取消更新另恢复原意图。
- **UI会话过期与主动退出不同。** 两者都同步通知主进程、清标签和overlay；只有主动退出尝试清daemon身份并stop，两步失败被吞下。因此“退出已尝试清理”不能写成“保证所有后台工作已停”。主进程用解析后的user id协调窗口，账户改变关闭其它窗口；没有把认证值跨renderer传播。
- **窗口布局恢复也是独立状态。** 几何恢复默认1280×800、最小900×600，再按当前显示器可用区夹取；断开的屏幕不沿用坐标。多窗口按workspace去重，保留旧单窗格式。窗口状态文件直接write、失败静默回退，不能当任务账本的原子持久化范本。

AgentTerm应分别呈现页面加载失败、任务排队、执行器离线、恢复尝试、恢复耗尽和审批等待；刷新界面、恢复连接、重试某次执行不能是同一个含混的“重新运行”。这些是后续实现要求，本轮没有启动或中断任何执行器。

### 输入、插件示例与外围设施补读

| 家族与源码                                                | 关键机制                                                                                                               | 对齐时须保留的边界                                                                            |
| --------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| `ui/command.tsx:1–145`                                    | cmdk统一搜索输入和分组；弹层默认上方1/3，输入Home/End留给光标，不被列表导航截获                                        | 可访问标题/说明与键盘行为一起实现，不能只有搜索图标                                           |
| `ui/field.tsx:1–155`、`input-group.tsx:1–150`、`tabs.tsx` | 字段响应式按容器宽度切横竖；同输入组共享focus/invalid边框；addon防先blur触发提交；tab指示条只动位置/尺寸且尊重减少动画 | 这些是组件规则，不代表所有业务页都已遵守；调用者可覆盖props                                   |
| `common/file-upload-button.tsx`                           | 只选文件并逐个回调，清input value允许重选同一文件                                                                      | 上传、失败重试和提交门禁由宿主承担，不能把选择完成当上传完成                                  |
| `collab/src/merge.ts`、`edits.ts`                         | 按顶层块序列化Markdown做三方合并；相邻等数量修改可逐块拆开；冲突保双方；替换未变块保留live属性及上传占位               | 格式归一化不算变化；文本编辑顺序应用，找不到/多义/空匹配返回错误；不是任意并发写都无损        |
| `main/voice/index.ts:1–160`                               | 原生utilityProcess引擎、模型下载与本地历史独立；转写检查模型/引擎/Float32样本大小，返回具体失败原因                    | 本轮仅核入口，未读完引擎、模型校验和历史存储；文档承诺不当实现验收                            |
| `examples/plugins/release-checklist/ui/main.js`           | 通过MessagePort读任务上下文、服务存储；勾选按条目文字存，失败回滚；显式按钮提交签核评论                                | 源码没有“勾完自动签核”；strict仅前端禁用/handler判断，评论未绑测试SHA；不能替代我们的上线审批 |
| `examples/plugins/schedule-pulse/server/handler.mjs`      | 校时间窗与签名，短期内存防重放；按delivery_id读上次持久计数再写                                                        | 只存最近delivery且读改写非CAS，不证明并发/乱序投递exactly-once；例子不等于生产任务队列        |
| `examples/plugins/deploy-sentinel/README.md`              | 说明skill、HTTP hook、MCP批准和任务面板的组合                                                                          | README所称测试用Go替代端点，非这些Node服务实跑；本组只读说明，不据此证明所有hook实现          |
| `examples/themes/night-sky/{manifest.json,theme.css}`     | 声明可调选项，CSS通过语义token和主题class改背景/玻璃效果                                                               | 不是另造业务布局；主题加载和CSS隔离实现未在本组闭合                                           |
| `deploy/.../{backend,frontend,ingress}.yaml`              | API启动探针给迁移时间，readiness用healthz、liveness用health；上传PVC与配置checksum；前端与API分服务及入口              | 只读模板；未连集群/读取Secret/部署。后端多副本迁移锁仅见注释，实际锁由服务端分工核查          |
| `scripts/ci-scope.mjs`                                    | 事件和路径filter必须明确true/false；选中job须success，未选中须skipped，新增依赖未声明scope拒绝                         | 条件CI不能用“没有失败job”当通过；本轮没有运行CI                                               |

产品文档交叉参考：`desktop-app.mdx:1–150`描述桌面标签、语音、daemon与更新；`workflows.mdx`明确run结束不自动移动issue，下一步骤依赖成员/agent改状态；切换项目workflow本身不触发handoff。`self-host-quickstart.mdx:1–125`区分服务与执行电脑，允许同机；默认selfhost拉发布镜像，源码checkout不等于正在运行版本。以上属于产品说明，具体实现以对应源码为准。

后补桌面入口的直接依赖：

- `daemon-manager.ts:1103–1146`确认update传入的AbortSignal在真正exec前复核，已执行的stop不由这个signal撤回。exec回调不论错误仍广播`stopped`，但Promise保留success/error；消费方必须核实际回执，不能仅看该临时状态认定进程已停。
- `updater.ts:203–377`把启动/手动/定时检查合到一个in-flight请求；所有窗口共享下载状态，关闭自动检查会清计时器。**上层安装流程实际只分支处理busy，未阻止timeout，异常catch也继续安装；确认中断后的第二次prepare结果未检查。** 因而下层PID等待的存在不能证明最终更新绝不碰运行中进程。后续AgentTerm安装门禁须按自己的要求实现和验证。
- `cli-bootstrap.ts`全文：缺失managed CLI时取平台发布包、取checksum并核对、解压后替换；`ensureManagedCli`对已有文件只判断存在，能否运行要看上层probe。下载使用latest地址，不能当锁定到当前桌面版本；替换为先移除再rename，不能说该函数提供保留旧包的原子回滚。这里只读源码，未执行其中文件操作。
- `voice/engine.ts`全文：按请求id等worker回执，默认120秒超时会停止worker并拒绝其余在途请求，空闲5分钟释放；后续请求重新fork。available只看原生模块存在，实际可加载需运行回执。`voice/model-store.ts:69–215`下载可Range续传，最后核大小和SHA，普通失败保partial供再试，主动取消清partial；启动只比marker revision认ready，不重新哈希所有文件。模型、引擎、录音历史三者应分别展示状态。
- `.github/ci-paths.json:1–100`把跨端共享包、runtime契约和SQL生成依赖显式纳入不同检查范围；`check-image-budget.mjs:1–90`对新增/变大的位图执行300KiB预算，缩小旧超限文件可过，PR正文有明确exemption也可过。这是资源/路径策略，不代替截图质量或运行正确性。

入口补充：`apps/web/app/api/upload-file/route.ts`只把POST/OPTIONS交给`platform/upload-proxy.ts`；proxy流式传multipart，不整包缓存，透传AbortSignal、清hop-by-hop及失真的长度/编码头，不自动跟随重定向；未配置后端503、非取消的网络失败502。鉴权、文件类型和大小仍依赖后端，不能从proxy存在推完整附件契约。

`desktop/renderer/components/daemon-runtime-card.tsx`全文把不同状态对应到实际动作：running提供日志、停机/重启；stopped/recovery_paused提供启动；缺CLI提供重新安装；鉴权过期提供恢复身份；启动/停止中禁用重复动作。影响任务由daemonId映射runtime集合，再筛当前workspace snapshot的running/dispatched；查询缺失默认空数组，不能把其停机确认当跨工作区权威影响清单。外部管理时隐藏停机/重启并说明归属。`use-desktop-runtime-context.ts`在平台内存保留最后机器身份，路由重挂或daemon停机仍映射同一机器；不是磁盘持久化，也没有因此证明账户切换时身份已清除。

`apps/docs/app/[lang]/[...slug]/page.tsx`及`llms.mdx/[[...slug]]/route.ts`全文确认人看的MDX页面与机器可读Markdown来自同一source；找不到返回404，按lang生成路径、canonical和目录。该文档服务不是业务页API，不把静态站点页面数量计为AgentTerm功能数量。

最后补入的平台家族：

- `main/theme-folder.ts`全文：只读主题允许的文件类型，单包1MiB/64文件、20入口、4层递归；150ms合并监听事件。支持符号链接指向独立主题仓库，读取边界不是“绝不离开主题目录”。写入校相对路径段且新建目录拒绝覆盖，失败可能留下部分目录；CSS/ZIP内容验证仍在renderer依赖，不能由这一层推出完整隔离。本轮没有调用主题读写或改变链接。
- `voice/history-store.ts:73–204`：重启把transcribing改interrupted；保留期限与条数上限独立；已删除项的晚到结果不再写回。history索引先取快照、串行写tmp再rename；音频、retention和索引不是共同事务，不能按此保证崩溃后零孤立文件。未选保留期时不按年龄过期，文档“默认30天”需由前端调用选项兑现，不能把这段store本身说成硬编码30天。
- `ui/time-input.tsx`全文：HH/MM分段键盘输入，2秒内组合两位，保留第一位原值防父组件夹取打乱输入；blur清组合；方向键在段范围内循环，左右切段，删除回默认。hourOnly实际去掉分钟段；端点范围由hourMin传入。原生onChange为空，不据此宣称已覆盖粘贴/所有移动输入法。它不持有时区、任务调度或夜间禁跑规则。
- `ui/calendar.tsx:15–110,183–222`：基于DayPicker和统一按钮/颜色/尺寸token，月份格式跟locale，选中/区间/焦点分别有状态；日按钮按focused modifier取得焦点。日期与时区业务转换不在所读段，不能拿日历存在当08:00–23:00执行规则已实现。

本批资料仍区分关键段、说明文档和仅索引：语音worker、历史条目解析、安装器全链、各UI包装器、外围脚本与剩余e2e没有逐个闭合。用户允许粗读不改变功能全面对齐目标，未读家族保留在后续清单，不能把全文账本改成全仓已读。

## 6. AgentTerm 当前对应点（源码粗读，非实机结论）

`E:/AgentTerm/delivery-work/src/App.tsx:1379–1480`：SessionWorkspace常驻，会话与recordsPage切换；TeambitionDelivery以renderLocalTask嵌入TaskWorkbench或LocalTaskHistoryDetail，另有manual页。可见任务身份使用taskId/generation，不能笼统说“没有任务身份”；但页面导航仍由各局部state串接。

`src/TeambitionDelivery.tsx:2151–2300,2421–2525`：配置、查单、任务详情在同一个inspector分支；详情已经有正文、讨论入口和独立属性aside，列出状态、负责人、本机CLI、项目、阶段。页面仅显示这些标签不证明任务已派发、CLI可用或讨论已被agent消费。

| 已看到的对应点                       | 与参考应接上的行为                            | 不能提前宣布的结论                   |
| ------------------------------------ | --------------------------------------------- | ------------------------------------ |
| recordsPage + renderLocalTask        | 工作区/列表/详情的统一路由身份和返回记录      | 尚未证明跨项目/重启保留所有页面状态  |
| delivery-detail-content + properties | 同一壳的栏宽、阅读列、属性开合和滚动边界      | 本轮未浏览器实测，不报视觉接近程度   |
| 配置/查单与业务详情同inspector分支   | 全局设置、搜索、新建、任务详情各有稳定入口    | 未读所有调用点，不直接认定某功能缺失 |
| 本机CLI检测/最近执行者标签           | agent身份、runtime健康、任务领取和单次run分层 | 检测到可执行程序不等于已接单         |

对应代码保持原状，本轮只形成后续改造输入。

## 7. 对齐时必须补的验证场景（尚未执行）

1. 同尺寸窗口下核应用栏、项目栏、列表、阅读列和属性栏；长标题/空态/错误态不可让布局换成另一套。
2. 点击任务、返回列表、切换项目、重新打开标签及刷新，选中对象/筛选/滚动不串；失效任务有明确返回入口。
3. 创建/发送失败保留输入；排队和执行状态有真实来源；停止按钮只在可停止的运行出现。
4. 拖动列宽到边界、窄窗折叠、键盘焦点及减少动画；不能只测DOM存在。
5. 本机IPC与已有CLI登录复用、重新连接、终态回执持久性，继续以AgentTerm实际运行证据验证。

本文仍在补全。主线程接续先看证据清单的范围，再补待读模块；勿重复把旧全文读数当新增进度。
