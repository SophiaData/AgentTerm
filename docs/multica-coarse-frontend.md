# Multica 前端功能地图（粗读）

固定HEAD `35b54a3742bb51bdf5ffa688655367ec98044862`；范围仅 `packages/core/` 与 `packages/views/`。本阶段按关键代码行段粗读，不能视为全仓逐字读完。证据保存于 `backups/multica-source-read-20261201/coarse-frontend/evidence.json`：实际行段、原文件SHA256和阅读说明；全文账本保持冻结。已有 projects/foundations/platform 精读复用。测试均未执行，翻译/测试/辅助家族先按索引归类。

## 完整一级模块表

<!-- MODULE_TABLE_START -->

层级按文件互斥计数：**精读**仅复用既有完整账本；**关键段粗读**只覆盖证据行段，不表示该文件读完；**仅索引**看过导出/入口声明而没有确认实现；**待读**只列入Git文件索引，尚未看正文（包含测试、翻译、辅助与配置）。模块职责里的“接口/入口”只描述实际导出契约，不推断调用成功或服务端行为。最后一列批次对应个人evidence.json的精确文件、行段、SHA256。

| 一级模块/根文件组                        | 职责与关键入口/调用                                                                                                         | Git文件 / 测试 | 阅读层级（文件）                     | 证据批次或复用文档                           |
| ---------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- | -------------- | ------------------------------------ | -------------------------------------------- |
| `packages/core/agents`                   | Agent工作集、运行快照、状态与创建草稿契约；queries.ts→api，stores→collection工厂；页面创建见views/agents。                  | 40 / 15        | 精读0；关键段粗读3；仅索引2；待读35  | C001,C003                                    |
| `packages/core/ai-traffic`               | 识别AI访问者与Markdown请求并记录访问；index.ts的identifyAiAgent/prefersMarkdown；仅源码逻辑，无访问执行。                   | 2 / 1          | 精读0；关键段粗读1；仅索引0；待读1   | C001                                         |
| `packages/core/analytics`                | 客户端埋点初始化、身份与异常采集；initAnalytics/identify/captureEvent，API下发配置；余下实现未覆盖。                        | 8 / 4          | 精读0；关键段粗读1；仅索引0；待读7   | C001,C002                                    |
| `packages/core/api`                      | HTTP/WS客户端与响应解析入口；client.ts→fetchRaw→schema，index.ts注册单例；已见请求拒绝/身份过期处理。                       | 34 / 27        | 精读0；关键段粗读1；仅索引1；待读32  | C002,C021,C022,C032,C038                     |
| `packages/core/appearance`               | 主题、字体、尺寸偏好接口；index.ts导出themes、theme-css、installed-themes与字体常量；各主题实现待读。                       | 25 / 8         | 精读0；关键段粗读0；仅索引1；待读24  | C002                                         |
| `packages/core/attachments`              | 附件与交付文件序列接口；index.ts导出collectDeliverableFiles、collectAttachmentSequence；内部提取规则待读。                  | 6 / 3          | 精读0；关键段粗读0；仅索引1；待读5   | C002                                         |
| `packages/core/auth`                     | 认证store注册/代理与next URL接口；createAuthStore/registerAuthStore/sanitizeNextUrl；登录流程正文未读。                     | 5 / 2          | 精读0；关键段粗读0；仅索引1；待读4   | C002                                         |
| `packages/core/autopilots`               | 自动任务列表、触发器与运行记录缓存；queries/mutations→api，乐观变更与回滚见正文。                                           | 7 / 1          | 精读0；关键段粗读3；仅索引2；待读2   | C002,C003                                    |
| `packages/core/billing`                  | 订阅、试用、付费功能及成员/存储/调用限额接口；queries/mutations/recovery导出，计费规则正文未读。                            | 22 / 10        | 精读0；关键段粗读0；仅索引1；待读21  | C002                                         |
| `packages/core/chat`                     | 会话、消息、队列、恢复草稿与recent context；queries/mutations/message-cache，store仅入口声明。                              | 20 / 10        | 精读0；关键段粗读3；仅索引2；待读15  | C002,C004,C005,C030                          |
| `packages/core/client-usage`             | 安装标识与客户端用量报告接口；getOrCreateInstallId、ClientUsageReporter/utcDay导出；发送调度待读。                          | 4 / 1          | 精读0；关键段粗读0；仅索引1；待读3   | C002                                         |
| `packages/core/collections`              | collection视图store工厂；复用foundations精读，承接列表偏好与scope持久化。                                                   | 1 / 0          | 精读1；关键段粗读0；仅索引0；待读0   | multica-source-project-foundations.md        |
| `packages/core/command-bar`              | 命令栏上下文、recent visits、搜索store入口；index.ts→context/recent/search stores；行为待读。                               | 5 / 1          | 精读0；关键段粗读0；仅索引1；待读4   | C002                                         |
| `packages/core/composio`                 | Composio工具目录与连接查询接口；composioToolkitsOptions/composioConnectionsOptions，正文待读。                              | 2 / 0          | 精读0；关键段粗读0；仅索引1；待读1   | C002                                         |
| `packages/core/config`                   | 客户端能力/feature配置store入口；configStore/useFeatureEnabled；仅静态代码，不读取真实配置。                                | 1 / 0          | 精读0；关键段粗读0；仅索引1；待读0   | C002                                         |
| `packages/core/connected-apps`           | Apps overview、目录、调用活动、权限请求与影响查询；queries.ts按scope建key→api；写动作主体待读。                             | 3 / 0          | 精读0；关键段粗读1；仅索引1；待读1   | C002,C031                                    |
| `packages/core/constants`                | 上传大小公共常量；upload.ts MAX_FILE_SIZE=100*1024*1024，useFileUpload引用。                                                | 1 / 0          | 精读0；关键段粗读1；仅索引0；待读0   | C039                                         |
| `packages/core/dashboard`                | 仪表盘查询、失败分类、历史限制接口；index.ts→queries/failure-class/history-limit；内部规则待读。                            | 7 / 3          | 精读0；关键段粗读0；仅索引1；待读6   | C002                                         |
| `packages/core/dev-actions`              | 开发动作store入口；useDevActionsStore；注册/执行机制未覆盖，不执行任何开发动作。                                            | 1 / 0          | 精读0；关键段粗读0；仅索引1；待读0   | C002                                         |
| `packages/core/diagnostics`              | 冻结监测、UserTiming限制与开发错误诊断接口；installFreezeWatchdog/installUserTimingCap等导出；实现待读。                    | 10 / 5         | 精读0；关键段粗读0；仅索引1；待读9   | C002                                         |
| `packages/core/dingtalk`                 | 钉钉相关query接口；index.ts导出dingtalkKeys及查询项；绑定与错误契约正文待读。                                               | 3 / 1          | 精读0；关键段粗读0；仅索引1；待读2   | C002                                         |
| `packages/core/docs`                     | 文档树、版本、评论、草稿与realtime接口；queries/mutations→api，solo冲突由views/docs处理。                                   | 12 / 4         | 精读0；关键段粗读2；仅索引1；待读9   | C002,C005                                    |
| `packages/core/drafts`                   | 草稿持久化、上传协调与恢复基础；复用foundations精读，编辑器提交契约见本文。                                                 | 12 / 5         | 精读12；关键段粗读0；仅索引0；待读0  | multica-source-project-foundations.md        |
| `packages/core/@root`                    | core公共入口：index.ts导出useWorkspaceId、createQueryClient、QueryProvider；其余根文件与包配置未读。                        | 12 / 1         | 精读0；关键段粗读0；仅索引1；待读11  | C002                                         |
| `packages/core/feature-flags`            | 功能决策service/provider与分桶接口；FeatureFlagService、StaticProvider、ChainProvider、bucketFor；实现待读。                | 12 / 4         | 精读0；关键段粗读0；仅索引1；待读11  | C002                                         |
| `packages/core/feedback`                 | 反馈类型、提交mutation与草稿store入口；FEEDBACK_KINDS/useFeedbackDraftStore；表单及提交恢复待读。                           | 5 / 1          | 精读0；关键段粗读0；仅索引1；待读4   | C002                                         |
| `packages/core/github`                   | GitHub连接、仓库引用、PR状态、星标与settings接口；index.ts导出对应模块；真实连接流程待读。                                  | 14 / 4         | 精读0；关键段粗读0；仅索引1；待读13  | C002                                         |
| `packages/core/hooks`                    | 文件上传hook；useFileUpload→api.uploadFile→toUploadResult，保inFlight计数并把错误交给宿主。                                 | 2 / 1          | 精读0；关键段粗读1；仅索引0；待读1   | C039                                         |
| `packages/core/i18n`                     | Locale adapter、语言匹配与cookie名称契约；matchLocale/pickLocale、SUPPORTED_LOCALES导出；适配实现待读。                     | 14 / 4         | 精读0；关键段粗读0；仅索引1；待读13  | C002                                         |
| `packages/core/inbox`                    | 收件箱query、mutation与WS投影接口；queries.ts的live/snoozed/archive/cursor/filter；写/重试内部未完整覆盖。                  | 26 / 13        | 精读0；关键段粗读1；仅索引1；待读24  | C002,C031                                    |
| `packages/core/issue-statuses`           | 状态目录查询、归档冲突与创建/编辑接口；useIssueStatuses、archive与mutation导出；实现待读。                                  | 8 / 3          | 精读0；关键段粗读0；仅索引1；待读7   | C002                                         |
| `packages/core/issue-views`              | 保存视图、当前视图、baseline、偏好与侧栏接口；scope查询已见，编辑/重命名store仅导出。                                       | 19 / 6         | 精读0；关键段粗读1；仅索引1；待读17  | C002,C031                                    |
| `packages/core/issue-workflows`          | workflow/handoff查询与变更接口；queries/mutations→api；权限由views/workflows前端判定。                                      | 6 / 2          | 精读0；关键段粗读2；仅索引1；待读3   | C005,C025                                    |
| `packages/core/issues`                   | Issue读写、状态分类、WS投影、视图偏好与wakeups入口；mutations已见move/partial batch回执，查询规划实现待读。                 | 119 / 55       | 精读0；关键段粗读1；仅索引1；待读117 | C025,C037                                    |
| `packages/core/labels`                   | label目录与资源关联查询；resource_type/id分键，create/update/delete导出；mutation正文待读。                                 | 4 / 1          | 精读0；关键段粗读1；仅索引1；待读2   | C025,C031                                    |
| `packages/core/lark`                     | 飞书安装查询接口；larkInstallationsOptions；查询实现及绑定错误待读。                                                        | 3 / 1          | 精读0；关键段粗读0；仅索引1；待读2   | C025                                         |
| `packages/core/markdown`                 | Mention shortcode预处理与边界识别接口；preprocessMentionShortcodes/isMentionBoundaryAfter；算法待读。                       | 4 / 1          | 精读0；关键段粗读0；仅索引1；待读3   | C025                                         |
| `packages/core/modals`                   | 单槽modal状态与独立limit recovery；store.ts→registry，退出动画由view宿主保retained快照。                                    | 2 / 0          | 精读0；关键段粗读1；仅索引1；待读0   | C016,C025                                    |
| `packages/core/navigation`               | 导航store和rail排序接口；useNavigationStore/resolveRailOrder；本组仅索引，平台分册另述。                                    | 5 / 2          | 精读0；关键段粗读0；仅索引1；待读4   | C025                                         |
| `packages/core/notification-preferences` | 通知偏好query/mutation、patch与自动归档preset接口；index.ts导出；规则正文待读。                                             | 8 / 3          | 精读0；关键段粗读0；仅索引1；待读7   | C025                                         |
| `packages/core/onboarding`               | 引导步骤、问卷与来源补填、Mika bootstrap接口；saveQuestionnaire/ONBOARDING_STEP_ORDER/bootstrapMika导出；完整流程待读。     | 11 / 3         | 精读0；关键段粗读0；仅索引1；待读10  | C025                                         |
| `packages/core/paths`                    | workspace路径、路由空间、tab展示与认证后去向接口；paths/resolvePostAuthDestination等；本组仅入口。                          | 19 / 9         | 精读0；关键段粗读0；仅索引1；待读18  | C025                                         |
| `packages/core/permissions`              | Agent分配/编辑与当前member/guest权限接口；canAssignAgentToIssue/canEditAgent/useCurrentMember；规则实现待读。               | 7 / 2          | 精读0；关键段粗读0；仅索引1；待读6   | C025                                         |
| `packages/core/pins`                     | 置顶列表、增删与排序接口；pinListOptions/useCreatePin/useDeletePin/useReorderPins；实现待读。                               | 3 / 0          | 精读0；关键段粗读0；仅索引1；待读2   | C025                                         |
| `packages/core/platform`                 | 宿主adapter、storage namespace、workspace rehydrate、logout及平台能力；复用platform精读，不重复正文。                       | 19 / 8         | 精读19；关键段粗读0；仅索引0；待读0  | multica-source-platform.md                   |
| `packages/core/plugins`                  | 插件query/mutation入口；index.ts导出queries/mutations；安装、授权、失败恢复正文待读。                                       | 4 / 1          | 精读0；关键段粗读0；仅索引1；待读3   | C025                                         |
| `packages/core/projects`                 | 项目数据、查询、变更、集合偏好与关联逻辑；复用projects精读。                                                                | 22 / 8         | 精读22；关键段粗读0；仅索引0；待读0  | multica-source-projects.md                   |
| `packages/core/properties`               | 属性目录与usage查询接口；includeArchived/includeUsage分键，CRUD导出；表单实现待读。                                         | 4 / 1          | 精读0；关键段粗读1；仅索引1；待读2   | C025,C031                                    |
| `packages/core/quick-actions`            | 快捷动作目录、正文构造及CRUD接口；quickActionListOptions/includeArchived；buildQuickActionBody仅导出。                      | 5 / 1          | 精读0；关键段粗读1；仅索引1；待读3   | C025,C031                                    |
| `packages/core/realtime`                 | WS provider/hooks与缓存同步；useRealtimeSync定向消息/pending投影及重连失效；provider内部待读。                              | 13 / 9         | 精读0；关键段粗读1；仅索引1；待读11  | C025,C028,C029                               |
| `packages/core/runtimes`                 | runtime访问、health/profile/model/usage与删除撤权mutation；access.ts及queries/mutations→api；commands仅入口。               | 29 / 9         | 精读0；关键段粗读3；仅索引1；待读25  | C009,C025                                    |
| `packages/core/search-index`             | 本地搜索索引同步与清理接口；useLocalSearchIndexSync/forgetLocalSearchIndex；存储算法待读。                                  | 15 / 4         | 精读0；关键段粗读0；仅索引1；待读14  | C025                                         |
| `packages/core/search`                   | 聚合搜索已取消项降级排序；cancelled-rank.ts稳定分区与直接命中豁免；服务端排序不作断言。                                     | 2 / 1          | 精读0；关键段粗读1；仅索引0；待读1   | C039                                         |
| `packages/core/security`                 | Agent输出显示脱敏fallback；redactSecrets顺序正则替换；不是完整安全保证，未读实际密钥。                                      | 2 / 1          | 精读0；关键段粗读1；仅索引0；待读1   | C039                                         |
| `packages/core/session-prompt`           | 会话角落卡片及开发提示store契约；CornerCard/useSessionPromptStore/useDevPromptStore声明；调度正文待读。                     | 1 / 0          | 精读0；关键段粗读0；仅索引1；待读0   | C025                                         |
| `packages/core/shortcuts`                | 快捷键动作定义、平台配置与用户store接口；SHORTCUT_ACTIONS/configureShortcutPlatform/useShortcutStore；冲突解析待读。        | 6 / 2          | 精读0；关键段粗读0；仅索引1；待读5   | C025                                         |
| `packages/core/skills`                   | Skill frontmatter与打包归档接口；index.ts→frontmatter/pack-archive；内部解析和安装未读。                                    | 8 / 3          | 精读0；关键段粗读0；仅索引1；待读7   | C025                                         |
| `packages/core/slack`                    | Slack安装查询接口；slackInstallationsOptions；实现待读。                                                                    | 2 / 0          | 精读0；关键段粗读0；仅索引1；待读1   | C025                                         |
| `packages/core/squads`                   | Squad视图store出口；index.ts→stores；实体聚合查询见workspace，store实现未读。                                               | 4 / 1          | 精读0；关键段粗读0；仅索引1；待读3   | C025                                         |
| `packages/core/star-prompt`              | 星标提示资格、时点store与claim接口；starPromptDue/claimStarPromptShowing声明；完整条件正文未读。                            | 2 / 1          | 精读0；关键段粗读0；仅索引1；待读1   | C025                                         |
| `packages/core/telegram`                 | Telegram安装查询接口；telegramInstallationsOptions；实现待读。                                                              | 2 / 0          | 精读0；关键段粗读0；仅索引1；待读1   | C025                                         |
| `packages/core/types`                    | Issue/Agent/Workflow/Workspace等实体类型出口；storage.ts复用精读，其余types仅barrel定位。                                   | 41 / 2         | 精读1；关键段粗读0；仅索引1；待读39  | C025 / multica-source-platform.md            |
| `packages/core/vcs`                      | VCS查询出口；index.ts→queries；未看函数体，不细化provider或错误语义。                                                       | 2 / 0          | 精读0；关键段粗读0；仅索引1；待读1   | C025                                         |
| `packages/core/voice`                    | 语音设置、历史、词汇修正、热词、模型选择与录音接口；pickVoiceModel/voiceHotwords等导出；实现待读。                          | 10 / 3         | 精读0；关键段粗读0；仅索引1；待读9   | C025,C026                                    |
| `packages/core/wecom`                    | 企业微信安装查询接口；wecomInstallationsOptions；实现待读。                                                                 | 2 / 0          | 精读0；关键段粗读0；仅索引1；待读1   | C026                                         |
| `packages/core/weixin`                   | 微信安装、登录待定/验证及冲突接口；schema/errors相关导出；正文待读。                                                        | 6 / 2          | 精读0；关键段粗读0；仅索引1；待读5   | C026                                         |
| `packages/core/whats-new`                | 版本比较、可见/未读release与已读上报接口；visibleReleases/unreadReleases/markWhatsNewSeen声明；正文未覆盖。                 | 2 / 1          | 精读0；关键段粗读0；仅索引1；待读1   | C026                                         |
| `packages/core/workspace`                | workspace/member/agent/squad/skill/invite/MCP聚合查询与mutation出口；queries.ts实际key与条件见本文。                        | 16 / 8         | 精读0；关键段粗读1；仅索引1；待读14  | C026,C031                                    |
| `packages/views/agents`                  | Agent列表/详情及选择runtime→manual/AI创建页面；提交→api.createAgent→cache→导航，失败保稿。                                  | 154 / 66       | 精读0；关键段粗读6；仅索引1；待读147 | C006,C007,C010,C026                          |
| `packages/views/apps`                    | Apps目录/账户与详情入口；AppsPage→overview/catalog/权限请求，request/withdraw回执已见；connect-return仅导出。               | 25 / 5         | 精读0；关键段粗读1；仅索引1；待读23  | C026,C027                                    |
| `packages/views/@root`                   | 仅Git索引：assets/css类型声明与package/TypeScript/ESLint/Vitest配置；不包含已确认业务页，配置正文由主线程负责。             | 10 / 1         | 精读0；关键段粗读0；仅索引0；待读10  | Git路径索引；正文未读                        |
| `packages/views/attachments`             | 附件预览页接口；index.ts导出AttachmentPreviewPage，加载/下载/授权实现待读。                                                 | 5 / 2          | 精读0；关键段粗读0；仅索引1；待读4   | C026                                         |
| `packages/views/auth`                    | LoginPage、CLI callback校验/重定向与useLogout入口；本组只看导出，平台分册承接退出清理。                                     | 5 / 2          | 精读0；关键段粗读0；仅索引1；待读4   | C026                                         |
| `packages/views/autopilots`              | 自动任务列表→详情→触发器/运行/订阅者；useRunAutopilotNow→trigger，业务status决定回执。                                      | 57 / 24        | 精读0；关键段粗读4；仅索引0；待读53  | C013,C017                                    |
| `packages/views/billing`                 | 付费升级、试用/存储限额提示与BillingReturnPage入口；index.ts导出，支付/恢复实现待读。                                       | 18 / 8         | 精读0；关键段粗读0；仅索引1；待读17  | C026                                         |
| `packages/views/chat`                    | ChatPage/FloatingChat共享控制器；先accepted再清稿，停止/队列与durable restore分层恢复。                                     | 93 / 39        | 精读0；关键段粗读4；仅索引1；待读88  | C011,C012,C026,C030                          |
| `packages/views/common`                  | 跨页面身份头像、presence、transcript等组件家族；ActorAvatar/AgentStatusDot关键段及task-transcript导出；其余辅助实现待读。   | 123 / 53       | 精读0；关键段粗读1；仅索引1；待读121 | C040                                         |
| `packages/views/dashboard`               | DashboardPage入口契约；index.ts→components/dashboard-page，图表/查询/刷新机制待读。                                         | 14 / 3         | 精读0；关键段粗读0；仅索引1；待读13  | C026                                         |
| `packages/views/dev-toolbar`             | DevToolbar入口；index.ts→dev-toolbar，开发控制能力正文未读。                                                                | 16 / 5         | 精读0；关键段粗读0；仅索引1；待读15  | C026                                         |
| `packages/views/dingtalk`                | DingTalkBindPage绑定页入口；index.ts→bind-page，确认/冲突/回执实现待读。                                                    | 2 / 0          | 精读0；关键段粗读0；仅索引1；待读1   | C026                                         |
| `packages/views/docs`                    | 文档树→正文→历史恢复与评论面板；solo草稿/live分流、版本冲突保稿；hooks→core/docs→api。                                      | 37 / 16        | 精读0；关键段粗读4；仅索引1；待读32  | C017,C018,C024,C026                          |
| `packages/views/editor`                  | Markdown编辑、共享schema、上传门禁、提交与只读显示接口；ContentEditor/useComposerSubmit实际正文，ReadonlyContent仅入口。    | 220 / 100      | 精读0；关键段粗读4；仅索引2；待读214 | C019,C020,C026,C035                          |
| `packages/views/extensions`              | 项目文件夹扩展接口；getProjectFoldersExtension导出，扩展执行机制未读。                                                      | 2 / 0          | 精读0；关键段粗读0；仅索引1；待读1   | C026                                         |
| `packages/views/i18n`                    | 视图翻译/locale/相对时间hooks入口；useT/useLocale/useTimeAgo；格式及回退规则待读。                                          | 6 / 1          | 精读0；关键段粗读0；仅索引1；待读5   | C026                                         |
| `packages/views/inbox`                   | 收件箱分tab列表与详情，归档lookup、手动未读、重试入口；失败与空态分开，查询按scope恢复。                                    | 60 / 22        | 精读0；关键段粗读1；仅索引1；待读58  | C026,C027                                    |
| `packages/views/invitations`             | InvitationsPage邀请页入口；index.ts→invitations-page，接受/拒绝动作正文待读。                                               | 4 / 1          | 精读0；关键段粗读0；仅索引1；待读3   | C026                                         |
| `packages/views/issue-views`             | AllViewsPage入口；index.ts→all-views-page，视图管理页实现待读；surface如何消费saved view已见。                              | 10 / 2         | 精读0；关键段粗读0；仅索引1；待读9   | C026                                         |
| `packages/views/issues`                  | IssuesPage→IssueSurface→controller/data/actions→core mutations；list/board/table/swimlane/Gantt分源，拖动与批写回执见正文。 | 370 / 173      | 精读0；关键段粗读5；仅索引0；待读365 | C027,C033,C034,C036                          |
| `packages/views/labels`                  | Settings里的issue/skill标签目录管理；LabelManager→labelListOptions与mutation，成功关窗、失败留输入toast。                   | 3 / 1          | 精读0；关键段粗读1；仅索引0；待读2   | C040                                         |
| `packages/views/lark`                    | LarkBindPage绑定页入口；index.ts→bind-page，动作实现待读。                                                                  | 3 / 1          | 精读0；关键段粗读0；仅索引1；待读2   | C026                                         |
| `packages/views/layout`                  | collection页面/list层复用foundations精读；AppRail/AppShell等仅导出，平台壳由主线程分册负责。                                | 101 / 45       | 精读11；关键段粗读0；仅索引1；待读89 | C026 / multica-source-project-foundations.md |
| `packages/views/locales`                 | Locale资源映射出口RESOURCES；各语言正文/键一致性未逐读，属于翻译索引家族。                                                  | 221 / 4        | 精读0；关键段粗读0；仅索引1；待读220 | C026                                         |
| `packages/views/members`                 | MemberProfileCard/MemberDetailPage入口；成员页正文、权限与动作待读。                                                        | 4 / 1          | 精读0；关键段粗读0；仅索引1；待读3   | C026                                         |
| `packages/views/modals`                  | registry单槽宿主与创建/运行/handoff弹窗；核心提交门禁、部分成功、卸载后错误提示已见；其它弹窗待读。                         | 43 / 20        | 精读0；关键段粗读5；仅索引0；待读38  | C016,C023,C042                               |
| `packages/views/my-issues`               | MyIssuesPage入口；页面正文未读，通用IssueSurface已见my scope relation过滤处理。                                             | 3 / 0          | 精读0；关键段粗读0；仅索引1；待读2   | C026                                         |
| `packages/views/navigation`              | NavigationProvider/Adapter、AppLink、路由预热与back-or-replace入口；本组只索引，主线程平台分册补实现。                      | 18 / 5         | 精读0；关键段粗读0；仅索引1；待读17  | C026                                         |
| `packages/views/onboarding`              | OnboardingFlow、CLI安装说明、cloud waitlist、来源补填入口；完整引导与bootstrap恢复未读。                                    | 37 / 13        | 精读0；关键段粗读0；仅索引1；待读36  | C026                                         |
| `packages/views/platform`                | 跨宿主平台provider与适配UI；复用platform精读，滚动恢复等不重复展开。                                                        | 14 / 2         | 精读14；关键段粗读0；仅索引0；待读0  | multica-source-platform.md                   |
| `packages/views/plugins`                 | PluginPanelSection/SurfaceFrame、hook/modal活动与MCP approval接口；仅导出契约，iframe隔离/审批正文待读。                    | 18 / 9         | 精读0；关键段粗读0；仅索引1；待读17  | C026                                         |
| `packages/views/projects`                | 项目列表、详情、属性、文档与关联Issue流程；复用projects精读；workflow侧栏见本文。                                           | 47 / 16        | 精读47；关键段粗读0；仅索引0；待读0  | multica-source-projects.md                   |
| `packages/views/quick-actions`           | 快捷动作创建/编辑Dialog；QuickActionDialog→onSubmit/mutateAsync，成功关窗、失败toast保表单；发布权限前端owner/admin。       | 2 / 1          | 精读0；关键段粗读1；仅索引0；待读1   | C040                                         |
| `packages/views/rich-content`            | RichContent、富内容fence识别与流式闭合接口；computeClosedFences等导出，渲染/安全机制待读。                                  | 26 / 14        | 精读0；关键段粗读0；仅索引1；待读25  | C026                                         |
| `packages/views/runtimes`                | runtime列表、machine/detail/settings及删除/撤权确认；影响集合expected IDs与409重新确认，成功才导航。                        | 84 / 27        | 精读0；关键段粗读6；仅索引1；待读77  | C008,C010,C026                               |
| `packages/views/search`                  | SearchCommand命令搜索入口；index.ts→search-command，实体聚合/导航正文未读；core排序辅助已见。                               | 32 / 6         | 精读0；关键段粗读0；仅索引1；待读31  | C026                                         |
| `packages/views/settings`                | personal/workspace/device导航、tab布局与自动保存；Account/Workspace实际保存已见，其余tabs仅入口。                           | 96 / 36        | 精读0；关键段粗读5；仅索引1；待读90  | C015,C016,C024,C026                          |
| `packages/views/skills`                  | SkillsPage/SkillDetailPage入口，列表聚合skill/agent/member/runtime；文件编辑、导入/安装失败恢复未读。                       | 34 / 14        | 精读0；关键段粗读1；仅索引1；待读32  | C026,C027                                    |
| `packages/views/slack`                   | SlackBindPage绑定页入口；实现待读。                                                                                         | 2 / 0          | 精读0；关键段粗读0；仅索引1；待读1   | C026                                         |
| `packages/views/squads`                  | SquadsPage/SquadDetailPage入口；列表多态成员预览与archive回执已见，详情写流程待读。                                         | 9 / 2          | 精读0；关键段粗读1；仅索引1；待读7   | C026,C027                                    |
| `packages/views/star-prompt`             | StarPrompt星标提示入口；正文与资格交互未读。                                                                                | 4 / 1          | 精读0；关键段粗读0；仅索引1；待读3   | C026                                         |
| `packages/views/telegram`                | TelegramBindPage绑定页入口；实现待读。                                                                                      | 3 / 1          | 精读0；关键段粗读0；仅索引1；待读2   | C026                                         |
| `packages/views/test`                    | README说明Views CI两个隔离shard按提交权重分配，snapshot只影响调度；算法正文未读、未运行测试。                               | 9 / 2          | 精读0；关键段粗读1；仅索引0；待读8   | C041                                         |
| `packages/views/voice`                   | Composer语音输入、录音UI、模型与词汇入口；useComposerVoice/VoiceHud/useVoiceModels，录音执行与错误恢复未读。                | 9 / 1          | 精读0；关键段粗读0；仅索引1；待读8   | C026                                         |
| `packages/views/wecom`                   | WecomBindPage绑定页入口；实现待读。                                                                                         | 3 / 1          | 精读0；关键段粗读0；仅索引1；待读2   | C026                                         |
| `packages/views/whats-new`               | WhatsNewDeck更新说明卡片入口；展示/已读流程正文未读。                                                                       | 13 / 4         | 精读0；关键段粗读0；仅索引1；待读12  | C026                                         |
| `packages/views/workflows`               | Settings/项目workflow编辑、权限与迁移映射UI；permission→draft→mutation→mapping plan或成功导航。                             | 21 / 7         | 精读0；关键段粗读4；仅索引0；待读17  | C014                                         |
| `packages/views/workspace`               | NoAccessPage不可访问workspace入口；workspaceListOptions+logout/navigation；只确认入口，不推断未见的cookie清理实现。         | 10 / 5         | 精读0；关键段粗读1；仅索引0；待读9   | C040                                         |

<!-- MODULE_TABLE_END -->

## 核心机制与边界

`apps/*`、UI包、服务端与AgentTerm差距由其他分工负责。本表是 Git 一级模块全集，不等于功能实现覆盖；导出声明只可确认入口，不能据此推断函数实现。下列为本批已见机制，所有远端效果均为客户端调用契约。

### 已确认的数据层骨架（C003–C005）

- Agents：`core/agents/queries.ts` 的工作集/任务快照 stale30秒、gc5分钟，activity30d/runCounts stale60秒；任务列表每页200，before游标与AbortSignal下传。availability（online/unstable/offline/archived）与workload（working/queued/idle）是独立维度。视图store复用精读过的collection工厂，scope mine/all/archived，排序lastActive/name/runs/created，持久化名 `multica_agents_view`；迁移和权限实现尚未据该段确认。
- Autopilots：`core/autopilots/mutations.ts` 更新/删除采用缓存快照与失败回滚；删除先取消list查询、乐观移除list与detail，失败恢复list，settled使list失效。触发运行刷新runs/detail；访问授权、trigger CRUD与webhook token轮换刷新detail；replay刷新deliveries/runs。不能据这些调用断言服务端授权或投递幂等性。
- Chat：`core/chat/queries.ts` 多数会话/消息/pending/wakeup查询为stale Infinity，恢复依赖显式失效/实时事件；消息分页默认50，cursor含created_at/id。草稿恢复查询stale0。任务消息要求UUID；纯本地快捷动作pending/failure以enabled:false query承载。合并函数和实时handler的已见实现见后文C028–C030，未覆盖的单session重连键仍明确保留。
- Chat写操作：`core/chat/mutations.ts` 改名、项目绑定、pin、归档、删除先取消查询并保存快照；失败回滚、settled失效。归档即清零本地未读，撤归档不凭空恢复旧计数。批量已读逐会话请求用allSettled汇总，只恢复失败行的旧未读。draft restore consume重试3次、退避上限8秒，但已应用标记必须由调用者先持久化；重试耗尽只日志，下一挂载再调和。快捷动作重生成乐观置messageId pending，错误恢复旧值；订阅层清除机制待读。
- Docs：`core/docs/queries.ts` 树缓存30秒、历史单版本Infinity；404与409分开，409只有revision_conflict/doc_merge_conflict判为版本冲突。mutations成功后刷新树/详情，评论与任务动作settled失效相关查询。页面保存、冲突恢复与历史恢复见后文C017–C024。
- Workflows：`core/issue-workflows/queries.ts` list缓存5分钟、handoff preview stale0/gc30秒；写CRUD在错误时失效list，正常传播依赖实时契约。backlog/done/cancelled不接受handoff。编辑权限见后文；通用状态解析实现未完整覆盖。

这些缓存策略对AgentTerm的实现要求：查询键必须携带正确workspace/session维度；Infinity缓存需要配套重连补偿；批量部分失败必须按回执粒度恢复：Chat有失败会话id，能只还原失败项；Issues只有数量时不能猜成功项，需撤销乐观快照并重查。此处为实现要求，不是AgentTerm现状判定。

### Agent页面与创建流程（C006、C007、C010）

入口 `views/agents/components/agents-page.tsx` 同时取agents/runtimes/members、30天runCounts和workspace级presence/activity，再生成行；单元格不各自请求。scope计数用全量列表，搜索（含拼音）和过滤只改变行；mine按owner，archived跨owner。详情 `agent-detail-page.tsx` 优先复用列表，列表结束仍无目标才查canonical detail；403/404不继续展示旧detail，临时网络错误可保留旧数据。`view` URL恢复work/advanced，旧integrations转换channels。

创建链是 `choose-runtime-page.tsx` → `manual-create-agent-page.tsx` → `use-create-agent-submit.ts` → `api.createAgent` →cacheAgentResponse→replace done。在线runtime才能下一步；复制入口直接进入manual。当前pathname校验避免页面在导航后仍挂载时误退回第一步。创建必须返回id；加入squad是后续动作，失败仅warning，不能让用户误以为agent未创建而重复提交。成功清该flow草稿并后台失效agent列表；409映射name字段，其它错误表单展示，付费锁错误刷新features。

Ask AI只允许在线非cloud runtime：先createAgentBuilderSession，再saveAgentBuilderDraft，最后replace会话页；任一步失败留在表单显示aiError。builder会话退出不删除，后续可恢复；已不存在的会话返回入口用replace避免后退再进死链接。选择页`max-w-3xl`、manual页`max-w-4xl`仅记录源码类名，不擅自换算UI包像素。

### Runtime页面与确认回执（C008–C010）

`runtimes-page.tsx` 聚合runtime、profile、agent、task snapshot、member为machine/workload展示，监听daemon:register使runtime查询失效。表格harness112、agents56、workload112、status136（源码width）；Mika设置dialog `sm:max-w-[480px]`。bootstrap成功关窗并进入返回的chatSession，失败toast。

`core/runtimes/access.ts` 的前端可用判定：无owner拒绝；用户身份暂未知先允许显示；owner/public或private显式shared_with允许；admin角色不是私人runtime的绕过条件。服务端权限是否一致留另一分工核实。rateLimit stale30秒/轮询60秒，用量stale60秒且days/tz入key。

`delete-runtime-dialog.tsx` 使用缓存active agents形成确认清单：无关联先普通delete，有关联走unbind/delete并携带expectedActiveAgentIds。409 runtime_has_active_agents或runtime_delete_plan_changed时采用响应中的active_agents、取消勾选、展示变化原因，等待再次确认；普通失败toast，提交中不可关闭。实际parser仅校id/name，注释提runtime_id不等于有校验。`runtime-access-editor.tsx` 普通修改遇撤权计划转专用确认dialog；成功toast，锁定错误刷新features。变更bindings/tasks的mutation在settled使runtime、agent与presence查询失效。`runtime-detail.tsx` 删除成功replace到列表/父machine。AgentTerm应实现“用户确认的影响集合”与响应变更重新确认，不能只做一个通用删除按钮。

### Chat页面与发送回执（C011–C012）

`chat-page.tsx` 桌面ListColumn+conversation，compact是列表/对话二选一；未选会话或新agent时显示中性提示。归档当前会话桌面前进邻近行，compact返回列表。FAB与页面共享`use-chat-controller.ts`；只有当前surface active且app foreground才自动已读。

发送链：ensureSession（single-flight、首发才建会话）→sendChatMessage→按响应message_id/task_id/time预填message及pending cache→发布active session→commitInput。无agent、归档、调用权限撤销、runtime未绑定、已有pending且不支持queue都阻止发送。网络拒绝保留草稿，invocation_not_allowed/agent_runtime_required/runtime_access_denied显示具体提示。steered响应不替换pending task。用户等待中切换会话时仅清已发送的草稿slot，不清当前editor；提前stop在真实task回执后取消。返回attachment_ids缺少已提交附件时单独提示，不能把消息accepted误当附件全部绑定。

AgentTerm应按“接受回执→缓存→导航→草稿提交”顺序实现，并把发送、执行完成、附件绑定三个状态分开。实时缓存upsert、重连补偿、停止后的草稿恢复见后文C028–C030，未覆盖部分仍列为待读。

### Autopilots与Workflows（C013、C014、C017）

Autopilots入口列表→详情（runs+properties+triggers）。列表assignee/trigger144、lastRun112、nextRun128、mode104、creator144、created104（width）。详情`can_write !== false`，管理访问`can_manage_access ?? canWrite`，是兼容旧响应的UI降级，服务端仍需裁决。Webhook payload只在明细slot挂载时查询；订阅者多选先本地draft，关窗后一次写完整列表，避免逐勾提交互相覆盖。

`use-run-autopilot-now.ts`→triggerAutopilot→根据**业务status**提示：issue_created/running成功，skipped警告，failed/未知错误；即便HTTP200也不意味着启动成功。原因映射invoke权限、runtime离线/缺失/访问拒绝、目标不可用、归属、已活跃、配额等；未分类错误使用clientErrorMessage或通用文案。添加schedule trigger先ensureAccepted再序列化cron/timezone；成功关窗清表单，失败保输入。cron校验hook内部仍待补。

Workflows从Settings WorkflowsTab或项目标题菜单进入。`permissions.ts`依据member列表：有role可创建，workflow owner或workspace owner/admin可编辑，project member lead或admin可切换项目workflow；这只是前端判定。`workflow-editor-page.tsx`以draft/baseline计算dirty，非空name、无pending、canEdit且无越权新增状态才可保存。名称最多64、描述256；默认workflow名称只读。保存返回mappingPlan时展示状态迁移选择，不能直接当普通失败。创建成功onOpen新id，删除成功onBack；错误保draft。`project-workflow-sheet.tsx`右侧440px，展示共享影响范围、列handoff、切换与复制到本项目的不同权限。不能把编辑共享workflow误当仅本项目变更。

### Settings与Modal宿主（C015–C016）

`settings-page.tsx`明确三层分组：personal（profile/preferences/appearance/notifications/shortcuts/可用时voice/tokens）、workspace（general/members/开关控制billing，workflows/labels/properties/quick-actions，code/channels/mcp/开关控制plugins）、宿主extraDeviceTabs。guest隐藏workspace；member锁图标本身不执行权限检查，各tab必须另设写门。旧GitHub/repos/channels、Composio返回参数及apps/wakeups迁移由settings-navigation处理，跨版本URL是契约。布局正文56rem，wide64rem；窄屏select、宽屏ListColumn；tab+integration独立恢复滚动，锚点等最多1500ms、高亮1600ms。

`use-auto-save.ts`默认650ms防抖且请求串行；正在保存时只保留最新queued值，收到旧响应不抢最新状态。status仅在该值仍为最新且启用时置saved；错误置error并回调，无同值自动重试。卸载清timer不flush（与Docs策略不同），调用者需用flush/saveNow处理离开。尚未查看所有tab实际onSave，不能声称每项设置都共用此hook。

`core/modals/store.ts`是单modal+data，另有独立limitRecoveryWorkspaceId/reason。`views/modals/registry.tsx`保留retained快照直到关闭动画完成；sessionKey区分重新打开，旧关闭回调不能清新弹窗。manual/agent创建Issue共用CreateIssueDialog根，内部切mode。其余登记关联/复制/删除/运行/handoff等modal；每个动作仍以自身权限、pending和错误机制为准，不由registry统一兜底。

### Docs与Editor（C017–C020）

`doc-page.tsx`从DocsGate→detail→live会话信息settled→DocEditor；404专页，其它加载失败有refetch。live正文由共享文档保存，title独立API；solo才启用useDocDraft，模式未定只读显示防双写。正文max-w-4xl；评论面板动画宽360px/0.22秒，reduced motion为0秒；`?thread=`打开指定讨论。

`use-doc-draft.ts`草稿以workspaceId:docId为key，保title/content/baseRevision与base内容；1500ms静默保存，提交带baseRevision。响应到达前后均检查当前workspace/user，防退出后恢复旧草稿；保存成功更新baseline并保留请求中产生的新编辑，标题保留用户输入的尾空格。409显示conflict、404刷新detail；reload先取最新，再把旧输入存为只读backup；setAside用于从旧solo稿切live。error/conflict不自行反复保存。卸载微任务flush且成功后继续保存未提交的后续编辑，StrictMode重挂载不会误flush。

`content-editor.tsx`由Tiptap+markdown管线编辑，ReadonlyContent另负责显示。onUpdate带实际采纳过的baseMarkdown；默认300ms、卸载默认不flush，描述类宿主可显式开启，避免已提交/取消草稿复活。外部value应用emitUpdate:false防保存回环，保持并clamp光标；uploading或dirty时跳过同步，而且不会自动重放被跳过的value，宿主切文档需在安全时adoptContent。collaboration模式忽略value/defaultValue。

上传占位符的uploadId必须与草稿clientUploadId同一标识；门禁来自document节点attrs.uploading，监听transaction而非markdown change（失败移除占位符可能markdown完全不变）。挂载初次强制发布上传状态，避免旧实例pending卡死；提交还需即时hasActiveUploads复核。onReady在DOM commit后发；focus意图可等待实例ready。extensions只构造一次、editorProps memo、shouldRerenderOnTransaction:false，大markdown走chunk入口。以下补充提交门禁；ReadonlyContent安全实现仍待读。以上是AgentTerm编辑器与草稿基础设施的实现要求，非运行验证。

### 实际 API 调用与接受边界（C021–C022、C032）

具体方法均来自 `packages/core/api/client.ts`。API 服务端实现属于另一分工；这里只确认客户端发送的方法、路径、字段与响应处理。

| 页面动作                     | 客户端 API 契约                                                                                                               | UI/调用层回执要求                                                                                                  |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| Agent列表/详情/创建/更新     | GET `/api/agents`（workspace_id、include_archived）、GET `/api/agents/{id}`、POST `/api/agents`、PUT `/api/agents/{id}`       | 创建必须返回id后才清稿导航；加入squad是后续独立动作                                                                |
| Agent归档/恢复/取消任务      | POST `/api/agents/{id}/archive`、`/restore`、`/cancel-tasks`                                                                  | 取消回执区分0与数量；归档/恢复成功才提示并刷新                                                                     |
| Runtime列表/修改/删除        | GET `/api/runtimes`、PATCH/DELETE `/api/runtimes/{id}`                                                                        | 删除影响集合变化必须重新确认                                                                                       |
| Runtime解绑删除/撤工作区访问 | POST `/api/runtimes/{id}/unbind-agents-and-delete`、`/revoke-workspace-access`                                                | 分别携expected_active_agent_ids，或expected_nonowner_agent_ids/expected_task_ids/shared_with；不能把确认时集合丢掉 |
| Chat建会话/发消息            | POST `/api/chat/sessions`、POST `/api/chat/sessions/{id}/messages`                                                            | queue不为true时请求设steer:true；响应schema失败直接抛错，不能当accepted                                            |
| Chat停止/队列操作            | POST `/api/tasks/{taskId}/cancel`                                                                                             | 队列操作需sessionId，传expected_status=queued、chat_session_id、queue_action；能力header协商durable restore        |
| Docs创建/读取/修改           | GET/POST `/api/docs`、GET/PATCH `/api/docs/{id}`                                                                              | baseRevision/actionRef映射base_revision/action_ref；保存必须与版本冲突流程配套                                     |
| Workflow创建/修改/handoff    | GET/POST `/api/issue-workflows`、PATCH `/api/issue-workflows/{id}`、PUT `/api/issue-workflows/{id}/handoffs/{encoded status}` | 修改明确dry_run:false；handoff可携copy_for_project_id；client的“Admin only”注释与页面owner/admin判定需服务端核实   |
| 项目切workflow/预演          | POST `/api/projects/{id}/workflow`；GET `/api/issues/{id}/workflow-handoff`                                                   | 真写dry_run:false；预演请求dry_run:true并标readOnly；预演不等于已应用                                              |
| Autopilot创建/修改/删除/运行 | POST `/api/autopilots`、PATCH/DELETE `/api/autopilots/{id}`、POST `/api/autopilots/{id}/trigger`                              | trigger每次调用新建Idempotency-Key；按业务status判断结果，不推断跨重试复用同一key                                  |
| Autopilot runs/triggers      | GET `/api/autopilots/{id}/runs`及单run；POST/PATCH `/api/autopilots/{id}/triggers[/{triggerId}]`                              | 刷新runs/detail与保存trigger分别处理；服务端调度/投递幂等性未读                                                    |
| 个人资料/Workspace资料       | PATCH `/api/me`、PATCH `/api/workspaces/{id}`                                                                                 | 个人资料回写auth user；workspace只patch实际编辑字段                                                                |

`fetchRaw` 在运行时组装当前workspace slug与身份头。401先比较发请求时身份与当前身份，过期请求不能清掉新会话；仅匹配特定CSRF拒绝的403且body可重放时重建headers重试一次。非2xx抛ApiError（结构body、Retry-After），204返回undefined。没有读取任何运行时凭据值或发送请求。消息分页只有首屏404兼容旧全量接口，已有cursor的404继续报错，避免把分页缺失伪装成成功。

### Chat实时投影、取消与输入恢复（C028–C030）

`core/realtime/use-realtime-sync.ts` 为特定事件定向更新缓存，`task:message`流式帧不走通用全量失效；pending汇总750ms合并。`chat:message`只在user且有message_id时先upsert，再失效消息/pending；done先写assistant消息，再只移除该task的pending，保留其余队列，并失效session list。重连调用workspace级查询失效（已见workflow/catalog/docs/chat等）；单session所有键的恢复未完整阅读，不能声称所有离线缺口已覆盖。quick_actions只确认调用apply入口，内部实现仍待读。

`core/chat/message-cache.ts`按id合并，只补旧对象undefined字段，不用缺字段事件覆盖已有完整字段；无变更保持引用。分页已有消息原位合并，新消息只加page0；全量/分页cache同步更新。WS默认不seed缺失缓存，发送回执显式seedIfMissing:true，避免后台事件无界建cache。

`views/chat/components/use-chat-task-actions.ts`停止前cancel pending查询、保存快照、乐观移除目标task；失败回滚并失效。自动推导的queued edit遇409才回退普通stop，用户显式选择的queue edit/remove不会绕过409。同步cancel响应只有restore_to_input且session匹配才恢复。send-queued-now先prioritize并核对返回taskId，再cancel当前active；后一步失败不回滚已成功提交的排序。

`use-chat-draft-restore.ts`只给visible/enabled的当前session呈现offer，本地尚无服务端副本的持久恢复队列优先。切session释放显示slot但不丢队列；durable row未applied才offer，应用先写本地ledger，再consume，失败下次fetch继续调和。它防同一客户端重复应用，不能推断两客户端全局exactly-once。已有输入时延迟应用由ChatInput承接，实际应用段仍待核实。AgentTerm需保留“已恢复到编辑器但消费确认失败”的独立状态。

### 弹窗真正提交与退出（C023）

`views/modals/run-confirm.tsx`单项走updateIssue，批量走batchUpdate；部分成功会关闭但不调用onApplied，保留选择供重试；成功仅代表状态更新回执，运行启动由后续正常状态投影体现。revision_conflict单独提示，提交中禁止关闭。`workflow-handoff.tsx`先关闭再发updateIssue，promise catch负责错误反馈，避免依赖卸载组件回调。

`quick-create-issue.tsx`键盘提交同样复核actor、version、source preview与上传门禁；Qoder附件不支持有显式拒绝。来源子任务走createCommentSubIssue并带capture_token，普通走quickCreateIssue；仅提交正文引用附件。422的agent_unavailable/daemon_version与存储复制拒绝保输入并分别提示。accepted后先flush待发debounce，再仅在当前draft引用等于submittedDraft时clear，保留请求期间新增输入。Dialog手机最大宽calc(100% - 1.5rem)，过渡200ms，expanded用h-5/6，mode使用max-w-xl/2xl/4xl；没有依据UI主题换算这些类名的像素值。

### Docs历史与Settings真实保存（C024）

DocsHome按parentId选择folder树，并预热首doc；History restore带当前baseRevision、action:restore、actionRef版本号，成功跳详情，失败toast并refetch。恢复旧版本仍是一次基于当前版本的写入，不能绕过冲突检查。

AccountTab调用updateMe后setUser；自动保存要求有user、name非空且description前端长度不超过2000 UTF-16 units；头像尺寸64。WorkspaceTab只提交本地edited字段，避免覆盖远端其它字段；issue_prefix确认后失效全部issue查询。删除workspace等待成功再导航、失败保留dialog；离开workspace则先导航再请求，两条流程顺序不同。workspace消失时使用可空currentWorkspace，避免throwing hook阻断回退。未读其它tab保存实现，不扩推统一权限或保存策略。

### 辅助页面与查询家族（C027、C031）

| 家族                            | 实际已见入口与数据流                                                                                                                                                                      | 错误、恢复与未覆盖部分                                                                                                                                                                                                         |
| ------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Inbox                           | `views/inbox/components/inbox-page.tsx` + `core/inbox/queries.ts`；live/snoozed透传AbortSignal，archived用cursor和normalized filter键；只有同workspace保placeholder                       | 初始失败与empty分开，刷新失败保数据。选中archive不在当前页时先按filter lookup，再无filter区分被过滤与不存在；手动未读设guard防自动已读覆盖，失败撤guard。lookup/pagination retry:false；summary随focus启用。服务端分组算法未读 |
| Connected Apps                  | AppsPage feature门→overview/catalog与viewer/team权限投影；catalog stale5分钟，activity/impact/request以scope分键                                                                          | request/withdraw成功失败各toast；tab/category恢复滚动。App详情、凭据持久化及授权后端实现未读                                                                                                                                   |
| Skills                          | SkillsPage聚合skills/agents/members/runtimes；workspace查询中skill版本缓存Infinity                                                                                                        | 编辑/导入/安装动作未读，不据页面名称推成功条件                                                                                                                                                                                 |
| Squads                          | SquadsPage展示agent/member多态预览，最多3项；archive调用deleteSquad                                                                                                                       | 成功失效查询、关窗、toast；不推断服务端硬删或软归档                                                                                                                                                                            |
| Labels/Properties/Quick actions | labels分resource_type/id；properties list的includeArchived和includeUsage分键；quick-actions includeArchived入key                                                                          | C040补LabelManager和QuickActionDialog成功关窗、失败toast保表单；属性编辑与批量写失败机制仍待读                                                                                                                                 |
| Workspace聚合                   | workspace/member/agent/squad/skill/invitations/sharelink/MCP query factories；agents带include_archived:true，agent detail retry:false，squad member status stale30秒，邀请stale30秒/focus | agents轮询尾部未读；不能填造轮询周期。MCP workspace/agent key分离，未读取真实配置                                                                                                                                              |
| Saved views                     | issue-view scope列表/detail query；everywhere先尝试all scope                                                                                                                              | fallback中间请求未看全，不将其描述为完整跨scope容错                                                                                                                                                                            |

### Issue页面的过滤、拖动与批量回执（C033–C034、C036–C038）

入口是 `views/issues/components/issues-page.tsx` → `surface/issue-surface.tsx` → `use-issue-surface-controller.ts` → data/actions。workspace变化重挂内容；saved view仅适用于workspace/my/project，按自身偏好key切store，不覆盖内置surface。清筛选回到saved baseline；guest前端禁止创建。单surface每10秒轮询wakeup summaries，卡片取cache，不各自轮询。

controller组合scope query plan与view store，搜索250ms防抖。my scope不再重复应用relation筛选，project scope去掉固定维度重复条件；只有用到my_agents/subscribed时才加载其依赖。属性catalog未成功返回时保留持久筛选，成功后才剔除失效property；失效属性排序降为position。list与status board用status branches，非status board与swimlane用group branches，table交由服务端query spec；仅Gantt加载scheduled窗口再按有日期及done/closed类别过滤。工作中计数与实际canvas行使用同规则；其它视图用server facet，不能为一个计数又全量拉取所有Issue。

UI优先级为过滤依赖失败（附retry）→loading→filtered empty/真正empty→内容；不能把依赖失败显示成没有Issue。PeekHost包住这些状态，切视图的短暂loading不关闭侧peek。selection key包含scope、mode与影响成员集合的筛选，不含排序和实时运行集合，既防筛选后批量作用旧选择，也避免任务完成把用户选择清空。

actions的普通更新用mutateAsync，catch随请求而存在，组件卸载后仍能提示错误。拖动传move_intent的before_id/after_id；core mutation把乐观position去掉，发POST `/api/issues/{id}/move`；普通更新发PUT `/api/issues/{id}`。同步乐观更新在同tick发生，失败rollback并失效相关列表/详情；revision_conflict有明确提示。回滚helper和全部并发合并内部未逐读，不声称并发算法已完整验证。

批量走POST `/api/issues/batch-update`，body含issue_ids/updates/labels/properties。已见core mutation在updated少于请求数量时恢复快照并refetch，因为数量不足以判定哪些Issue成功。client保留unconfirmed响应；携labels/properties但响应缺results时抛BatchOpsUnsupportedError，防旧服务器忽略操作却用count制造假成功。评论删除不是乐观删：运行时capability决定keepReplies，成功后才映射tombstone或移除子树；服务端真实删除行为仍需另一分工核实。

### Editor提交、解析成本与schema约束（C035、C039）

`use-composer-submit.ts`实际读取editor markdown→normalize→非空/同步inFlight ref检查→即时uploadGate→await onSubmit。只有返回true才onAccepted；false或throw保草稿，错误提示由宿主负责。ref防同tick双Enter重复发。编辑器在请求期间仍可输入，所以清稿必须由宿主校提交快照；此hook不替宿主判旧稿。afterAccepted在下一frame处理refocus/blur；卸载取消frame，refocus先判断焦点仍属于composer，不抢用户已移到别处的输入。若宿主决定不清当前稿，afterAccepted应返回none。

`parse-markdown-chunked.ts`常量阈值8000、目标chunk4000（JS字符串长度计数，不是字节上限）。仅在fence外空行且累计达到chunkSize时切，超长段落/代码块可能超过目标；逐块parse后拼doc节点。源码注明松散列表跨边界可能拆为相邻列表，这是保留的展示边界。源码注释里的耗时与复杂度测量未经本任务验证，不作为性能承诺。

`schema/index.ts`把editor与协作codec的节点/markdown扩展约束集中；不含React/CSS/browser模块的目标来自注释，当前index的依赖列表与factory已读，所有依赖内部未完整审计。heading配置1–6，禁underline以免写出展示层不理解的标记；markdown列表缩进3空格；每次createMarkedInstance创建独立Marked，避免共用全局tokenizer注册。协作field为default。UI扩展factory只读前66行imports/说明，不认作编辑/只读所有扩展一致性已验证。

上传公共常量为100*1024*1024字节。`core/hooks/use-file-upload.ts`按inFlight计数finally递减；upload抛错，uploadWithToast经宿主onError后返回null（没有宿主callback就无此处toast）。markdown链接优先服务端markdown_url，再附件id下载路径，再原url；这只是响应字段选择，不验证链接在服务端永不过期。

## AgentTerm实现交接矩阵

以下是实现要求与客户端契约，AgentTerm当前源码映射由主线程补，不声称已做产品对比。

| 页面入口                        | 状态与关键动作                                                     | 接受/失败后应保留什么                                                       | 已闭合证据与边界                                                     |
| ------------------------------- | ------------------------------------------------------------------ | --------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| Agents→choose runtime→manual/AI | 在线runtime、flow草稿；create id→cache→replace；AI先session再draft | 失败保表单；创建成功而squad失败不重建Agent                                  | C006–C010/C021；AI builder协议和后端创建事务待读                     |
| Runtimes→detail/settings        | bindings、任务快照、expected影响集合确认                           | 409更换清单并清确认；pending不可退出，普通失败保对话                        | C008–C010/C021；runtime可用性前端判定已见，跨workspace服务端裁决待读 |
| Chat→conversation               | single-flight建session；accepted→cache→active→commit               | 拒绝保稿，切session不清当前稿；cancel失败回滚、durable restore应用/消费分开 | C011–C012/C028–C030；ChatInput非空稿最终应用与quick_action apply待读 |
| Autopilots→detail               | trigger/schedule/subscriber draft；run-now业务status               | skipped警告，failed/未知错误；trigger失败保输入                             | C013/C017/C032；cron校验及服务端调度/投递待读                        |
| Workflows→editor/project sheet  | role/owner/project lead门、draft、migration plan                   | 不能保存越权新增状态；映射失败展示计划；共享与复制区分                      | C014/C023/C038；服务端权限/自动推进规则待读                          |
| Settings→Account/Workspace      | 650ms串行autosave、edited字段patch、独立tab滚动                    | error不自动同值循环；delete成功再导航；leave先导航再请求                    | C015–C016/C024/C032；其余tabs保存实现待读                            |
| Docs→doc/history                | solo1500ms草稿与live互斥、baseRevision、restore action             | 冲突保稿；reload保只读backup；workspace/user双guard                         | C017–C024；协作服务内部、权限完整链待读                              |
| Editor→composer                 | 300ms编辑回调、上传transaction门、提交同步ref                      | accepted仅清提交快照，保新输入；dirty跳过外部value需宿主再adopt             | C019–C020/C035/C039；富内容iframe/HTML/下载安全内部待读              |
| Issues→Surface/modal            | 过滤依赖、各模式数据源、move intent、partial batch                 | 依赖失败不当empty；未知成功集合回滚后重查；旧server unsupported明确拒绝     | C023/C033–C038；虚拟化、拖动碰撞、Gantt布局及全部cache并发helper待读 |

### 与主线程/服务端分工的接口边界

- **Workflow推进**：主线程提供的产品口径是“run结束不自动推Issue，需状态修改触发handoff”。本组已见 `views/modals/workflow-handoff.tsx:37` 的确认回调调用 `updateIssue({id,status,...stop_previous_assignee_runs})`，经core mutation走Issue PUT；这支持“前端handoff入口是状态变更”。本组读到的chat done处理是消息/pending/session缓存，不足以证明全服务端不存在自动推进；服务端分工需核状态写入、handoff与run完成路径。不得把任务完成提示当Issue已进入下一状态。
- **Runtime任务数量**：主线程已在平台分册核desktop daemon-runtime-card/use-desktop-runtime-context。其runtime按daemonId关联，task snapshot是当前workspace且缺失默认为[]，不能当跨workspace权威影响集合。本组不重复读取desktop，仍要求删除/撤权接口以expected集合及409变更回执确认；两者证据来源分开。
- **权限**：workflow client注释Admin only与UI owner/admin兼容性待server核实；runtime前端admin不绕过私人runtime；Autopilot can_write缺省放行是UI兼容，并非服务端权限证明。
- **主线程拥有的范围**：`apps/*`路由/平台adapter、`packages/ui`真实token/组件尺寸与AgentTerm源码差距均不在本组。本文仅记录可见常量，不把Tailwind类名自行换算像素。

## 本批闭合范围、待读家族与冻结点

“闭合”仅指上述页面入口到状态/动作/客户端API/回执的关键链已能作为实现参考，不表示模块全部源码或测试读完。完整一级表覆盖116组，Git索引2853文件。测试数量按文件名含`.test.`计算；不是执行数。此前精读127文件来自三个冻结lane，本批粗读不增加其ack。

| 状态          | 家族                                                                                                                                                                                                                   | 交接含义                                                                                              |
| ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| 复用精读      | projects；collections/drafts/collection layout；core/views platform与storage.ts                                                                                                                                        | 复用各精读文档与原个人manifest，不改原账本；platform主账本合并由主线程处理                            |
| 关键链闭合    | Agents、Runtimes、Chat发送/停止/恢复、Autopilots、Workflow编辑/确认、Settings Account/Workspace、Docs保存/冲突/历史、Editor提交门、IssueSurface关键动作                                                                | 本文给交互/失败/权限/性能常量及API契约；每个模块未读子家族仍在矩阵最后一列                            |
| 部分关键段    | Inbox、Apps、Skills列表、Squads列表、Labels/QuickActionDialog、Workspace聚合、上传/搜索排序/显示脱敏                                                                                                                   | 可指导局部流程；详情写入、完整授权与恢复不能据此扩推                                                  |
| 只有入口/接口 | Billing、Dashboard、Auth登录、Onboarding、Invitations、Members、Saved-view管理页、Plugins、Voice、各IM绑定、GitHub/VCS/Composio、Notification preferences、Feature flags、Pins、快捷键、搜索索引、RichContent/附件预览 | 一级表已列实际导出/入口；实现行为待读，未据文件名推结果                                               |
| 家族索引      | 翻译资源、绝大多数测试、各模块未选辅助文件、包配置                                                                                                                                                                     | 不逐条追测试；测试只在已精读文档中描述“测试断言，未执行”。本批仅额外读Views测试README说明，不执行命令 |

证据与复查入口（绝对路径，均为本组产物）：

- [原始粗读证据及保守层级修正](/E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-frontend/evidence.json)：confirmed批次的实际文件、起止行、原文件SHA256、具体机制note；classificationOverrides只降级，不改原行段与说明。
- [逐片段证据表](/E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-frontend/viewed-ranges.tsv)与[全文件阅读层级](/E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-frontend/files.tsv)：未读文件不填写假哈希；精读引用原文档和原manifest。
- [模块职责数据](/E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-frontend/module_roles.json)、[静态自检脚本](/E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-frontend/verify_delivery.py)、[个人状态](/E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-frontend/status.json)。
- 复用文档：[Projects](/E:/AgentTerm/delivery-work/docs/multica-source-projects.md)、[Foundations](/E:/AgentTerm/delivery-work/docs/multica-source-project-foundations.md)、[Platform精读](/E:/AgentTerm/delivery-work/docs/multica-source-platform.md)。主线程平台粗读与AgentTerm映射见[平台分册](/E:/AgentTerm/delivery-work/docs/multica-coarse-platform.md)，其正文不计入本组阅读记录。

本批终点是本文与个人证据静态自检通过后冻结，交主线程整合。未运行产品测试、CLI业务、浏览器或实际API，未更改产品、其他lane、共享主账本或提交Git。没有根据源码注释推断服务器实现或把测试文件存在说成测试通过。
