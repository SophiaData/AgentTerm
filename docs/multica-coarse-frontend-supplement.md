# Multica 前端写入流程补充分册

固定源码 `C:/Users/Administrator/.multica/server`，HEAD `35b54a3742bb51bdf5ffa688655367ec98044862`。本组最多涉及12个源码文件，只看关键段；不增加全文ack、不改旧coarse-frontend证据。API服务端效果只按客户端契约描述。后续验收项是供实现阶段执行的清单，本次未运行测试、业务或浏览器。

## 有限选择与阅读层级

所有路径相对上述源码根。每批实际行段与SHA256保存在独立 `backups/multica-source-read-20261201/coarse-frontend-supplement/evidence.json`，不是全文件阅读声明。

| 编号 | 文件                                                       | 选择目的/层级                                                                |
| ---- | ---------------------------------------------------------- | ---------------------------------------------------------------------------- |
| F01  | `packages/views/skills/components/create-skill-dialog.tsx` | 关键段粗读：手建、URL/本地导入及结果不确定处理                               |
| F02  | `packages/views/skills/components/skill-detail-page.tsx`   | 关键段粗读：保存文件与版本回执、安装宿主入口                                 |
| F03  | `packages/views/skills/components/skill-list-actions.tsx`  | 关键段粗读：AddToAgentDialog及批量部分失败                                   |
| F04  | `packages/views/issue-views/use-view-actions.ts`           | 关键段粗读：共享Saved view写动作与冲突提示                                   |
| F05  | `packages/views/issues/components/issues-header.tsx`       | 仅定位搜索：Saved view目标词未命中，没有显示正文，不计机制证据；仍占文件上限 |
| F06  | `packages/views/issue-views/view-header.tsx`               | 关键段粗读：真实保存/另存/编辑filter入口                                     |
| F07  | `packages/views/settings/components/plugins-tab.tsx`       | 关键段粗读：发布→预览→同意→安装；配置、启停与卸载                            |
| F08  | `packages/views/settings/components/notifications-tab.tsx` | 关键段粗读：通知及自动归档设置即时写入                                       |
| F09  | `packages/views/settings/components/members-tab.tsx`       | 关键段粗读：邀请、角色、guest项目范围及席位拒绝                              |
| F10  | `packages/views/settings/components/mcp-tab.tsx`           | 关键段粗读：workspace MCP库配置、重命名、删除                                |
| F11  | `packages/views/settings/components/properties-tab.tsx`    | 关键段粗读：属性创建/编辑/归档与限制                                         |
| F12  | `packages/core/api/client.ts`                              | 关键段粗读：本组动作的HTTP路径、字段与响应解析边界                           |

Settings本次选Plugins、Notifications、Members、MCP、Properties；Preferences、Appearance、Shortcuts、Billing完整页、Channels/Code、Tokens、Voice等余项只有前组/本次Git索引，不冒充已看写入正文。原Account/Workspace与核心9链不重复。

## 已确认的写入流程

### Skills：创建不等于安装到Agent

F01手建trim name/description，await `api.createSkill`后seed cache、成功toast、onCreated；URL导入await `api.importSkill({url})`后同样处理。失败只setError并恢复loading，保字段。Root onCreated后关闭Dialog。本地目录/ZIP使用另一套串行逐项处理：上传固定发起workspace slug，返回workspace_id不匹配拒绝；请求失败若为transport/5xx/408，可能已经提交，标结果不确定并允许另查列表核对，不应当作确定未创建立即无条件重传。runtime-local import仅看到子组件入口，内部未读。

F02详情保存构造name/description/content/files（过滤空path），await updateSkill后更新详情并adoptServerVersion(updated,false,sent)，再失效skills/agents。版本历史补查失败只少显示版本号，不能把已成功保存说成失败；版本未变化不声称创建新版本。保存失败toast，不清输入。请求中编辑如何与sent合并由adoptServerVersion内部承担，本批尚未读其完整实现。删除失败会关闭确认弹窗但保留详情，不能统一写成“所有失败均保弹窗”。

F03“添加到Agent”逐目标计算尚缺的skill_ids并await addAgentSkills；全部成功才失效agents、清选择并关窗。中途失败toast、恢复saving且保留选择；已成功目标没有回滚，此catch没有立即刷新agents。后续重试前的状态调和需要验收，不能把循环视作事务。批量刷新不同：逐项catch并继续、最后汇总成功/失败，部分失败关窗但不调用onUpdated，因此保留页面选择。

安装目标的实际前端分组：先排除archived，mine要求非null owner等于当前用户；只有ctx.isAdmin时才列others（包括ownerless）。目标已有全部选中skills时不可再选，部分重叠仍可选。客户端调用是增量添加，服务端是否幂等及权限是否同此规则需要主线程/服务端分工核实，不能据注释宣称验过。

本地导入结果核对更保守：success与uncertain项均不进入下一次eligible上传；checkResults调用严格解析的skills列表，只有列表中**不存在**非空reconciliationName时，才把uncertain改为failed/retry_ready。找到同名仍保持uncertain，不能把同名存在当本次导入成功。owner workspace/slug用ref固定；切workspace、卸载会停止后续项，已在途成功只写owner缓存，跨workspace不以新全局slug重查旧workspace。证据：S001/S013，F01:388、486、566；S014，F12:4274、4344。

### Saved view：原视图保存与另存分开

F06 header把filter/display变化投影为dirty，active view且canManage才给覆盖保存，否则仅“另存”。另存从当前store取definition，经F04 create，默认private、definition_version=1；成功后star、open并进入重命名，失败toast。active view缺失时清active并提示unavailable。编辑请求由edit store转为打开filter；reset回seed并清date filter。F04 update带expected_revision，409专门冲突提示，其它失败save_failed。save同时传query/display；rename只在trim后非空且变化时提交；duplicate复制原query/display/scopeVariant但仍走private创建。页面错误回调没有主动reset输入，mutation内部缓存/回滚未读，不能写成已保证端到端回滚。

F12 create/update解析失败可以返回null，并不抛普通网络失败。F04创建onSuccess看到null直接return，不star/open/rename；更新onSuccess不检查返回值，传了success文案时仍可提示saved。这里不能把2xx+不可解析回执等同确定未保存，更不能据null自动重发创建。需要实现端明确“已发送但实体回执不可用”的恢复流程。保存按钮片段无pending禁用，hook是否防并发未读；后续验收应覆盖双击保存与旧revision。证据：S003/S004/S012，F04:73、100、158；F06:204、252、372、548；S011，F12:5530–5559。

### Plugins：发布、授权安装与配置是不同动作

F07只有owner/admin可管理。上传包publish成功显示名称与版本，失败toast；finally清文件input，修复后重选同一文件能再触发change。选择版本review先取得preview；失败清preview。确认安装提交version_id及preview.scopes，成功才清preview，失败保preview供处理。已有安装的开关、卸载均等待mutation回执后toast，pending禁用。

配置表单只把用户本次输入的非空secret字段加入payload，避免保存普通字段时用空串清除已有值；成功清本地secret输入，失败保留表单。这里只研究源代码变量，没有读取任何真实配置或凭据。插件MCP工具批准由另一个组件负责，本批仅索引调用，不推断安装即获全部工具授权。

### Settings：不同tab有不同失败保留策略

- Notifications（F08）：从query preferences生成checked；toggle写all/muted，默认others_issues=key_updates时删除覆盖字段。普通保存与首次auto_archive_prompt回答使用不同mutation。失败toast；页面没有直接的回滚实现，也未见开关pending禁用，mutation层行为待核。
- Members（F09）：createMember成功才清邮箱/角色/项目选项，失效邀请并提示。限额拒绝刷新member limit；席位不足可能转purchase review/waiting，付款请求接受不等于邀请已发。角色与guest项目范围写成功后刷新；项目dialog失败留在原输入。普通删除、撤邀请、分享链接各有独立回执。完整支付恢复helper未读，不推断支付幂等性。
- MCP（F10）：owner/admin管理workspace库；新增/编辑await mutation，失败toast后重新throw给子dialog。重命名失败保draft与inline error，成功清。删除按钮preventDefault，成功才清deletingServer，失败保确认，pending禁用。新增库条目不等于Agent已绑定；子dialog和Agent绑定实现未读。
- Properties（F11）：owner/admin管理；活跃属性上限20。创建要求非空name，select类型至少一个有效选项；编辑payload不含type。成功关窗、失败toast保draft，保存pending禁用。归档与恢复写archived布尔；归档AlertDialogAction本段没preventDefault，不承诺失败仍保留弹窗。

## 已见客户端方法与HTTP路径

以下HTTP方法/路径来自F12实际请求语句。Skills和Members页面直接调用api；Saved view、Plugins、Notifications、MCP、Properties页面调用mutation hooks，其内部连线、缓存失效/乐观回滚仍未读，不能用同名接口填成已审过的中间层。

| UI动作                   | 页面实际入口                                                     | 客户端方法及请求契约                                                                                                                                                        | 回执/失败关键点                                                                                                            |
| ------------------------ | ---------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| 手建Skill                | F01 submit:88                                                    | createSkill → POST `/api/skills`，name/description                                                                                                                          | 成功seed后关窗；失败保字段                                                                                                 |
| URL/本地导入             | F01 submit:262 / LocalForm:486                                   | importSkill → POST `/api/skills/import` JSON url；importSkillArchive → 同路径multipart file/on_conflict，固定X-Workspace-Slug                                               | 本地传on_conflict=fail；响应交skillFromImportResult，其内部未读；不确定项先核对，不能盲重传                                |
| 保存Skill文件            | F02 handleSave:646                                               | updateSkill → PUT `/api/skills/{id}`；versions → GET `/api/skills/{id}/versions`                                                                                            | 保存成功与补查历史成功分开；保请求中新编辑的完整算法待核                                                                   |
| 安装到Agent              | F03 handleConfirm:279                                            | addAgentSkills → POST `/api/agents/{id}/skills/add`，`{skill_ids:missing}`                                                                                                  | 逐Agent提交；部分成功不回滚，失败保选择；不是安装完成到runtime磁盘的证明                                                   |
| 从来源刷新Skill          | F03 handleConfirm:543                                            | refreshSkill → POST `/api/skills/{id}/refresh`                                                                                                                              | 逐项容错并汇总；部分失败保页面选择                                                                                         |
| 视图另存/复制            | F06 saveAsNew:252 → F04 create:73                                | createIssueView → POST `/api/issue-views`；scope_type/id/variant、private、definition_version=1、query/display                                                              | null回执不导航；缓存重查由未读mutation承担，需验收                                                                         |
| 视图保存/改名/可见性     | F04 update:100/save:158                                          | updateIssueView → PATCH `/api/issue-views/{id}`，expected_revision及变更字段                                                                                                | 409专门冲突；页面不主动reset；不可解析响应null仍可能触发success回调                                                        |
| 发布插件包               | F07 publish:345                                                  | publishPluginPackage → POST `/api/workspaces/{w}/plugins/packages`，FormData bundle                                                                                         | 非2xx抛错；文件input无论成败清空，便于原文件重选；不得据此推断版本不可变的服务实现                                         |
| 预览/确认插件安装        | F07 review:361 / confirmInstall:370                              | previewPlugin → POST `/api/workspaces/{w}/plugins/preview`并设readOnly:true；installPlugin → POST `/api/workspaces/{w}/plugins`                                             | review失败清preview；install提交version_id/granted_scopes，失败保preview，成功清；readOnly是客户端标记，不是本次服务端验证 |
| 插件配置/启停/卸载       | F07 submit:178 / installation:603                                | configurePlugin → PUT `.../plugins/{i}/config`；setPluginEnabled → POST `.../plugins/{i}/enable或disable`；uninstallPlugin → DELETE `.../plugins/{i}`                       | 只发本次非空secret输入；成功后清敏感输入；失败toast，表单/preview按各动作保留                                              |
| 通知偏好                 | F08 save:104 / saveAutoArchive:136                               | updateNotificationPreferences → PATCH `/api/notification-preferences`，`{preferences}`；resolveAutoArchivePrompt → POST `/api/notification-preferences/auto-archive-prompt` | 页面立即提交、失败toast；首次prompt不同接口，是否影响其它workspace只属注释契约                                             |
| 成员邀请/角色/项目       | F09 sendInvitation:652/changeRole:673/handleProjectsConfirm:1096 | createMember → POST `/api/workspaces/{w}/members`；updateMember → PATCH `.../members/{m}`；setMemberProjects → PUT `.../members/{m}/projects`，project_ids                  | 成功才清邀请或关项目dialog；限额与席位购买分阶段；删除member的DELETE同成员路径已见                                         |
| MCP库新增/配置/改名/删除 | F10 handleSaveServer:112/handleRename:151/handleDelete:190       | POST `/api/workspaces/{w}/mcp-servers`；PUT/DELETE `.../mcp-servers/{encoded id}`                                                                                           | 编辑只发config，改名只发name；失败重新throw/保rename/保delete dialog分别处理                                               |
| 属性创建/编辑/归档/恢复  | F11 submit:480/archive:762                                       | createProperty → POST `/api/properties`；updateProperty → PATCH `/api/properties/{id}`                                                                                      | 编辑不变type；archive为true/false。取消按钮未因pending统一禁用，离开时的回执处理应验收                                     |

成员撤邀请、分享链接创建/撤销：页面已见revokeInvitation/createShareLink/revokeShareLink，但本批没有补这些方法的HTTP段，不填写猜测路径。发布包删除的DELETE `/api/workspaces/{w}/plugins/packages/{packageId}`已见；MCP工具批准UI及surface bridge只在本次import/调用中定位，不扩展正文读取。

## 后续修改职责与验收清单（未执行）

这里定位的是Multica参考实现及AgentTerm需要承接的职责；未读取AgentTerm产品源码，不编造目标修改文件路径。主线程可把以下编号接到逐页差距表。

| 编号/页面            | 参考修改位置与应实现职责                                                    | 后续可执行验收条件                                                                                                                                                             |
| -------------------- | --------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| SK-01 创建/URL导入   | F01 ManualForm/UrlForm；字段草稿、提交门、回执后导航                        | 空name/url不发；400/409/网络失败保输入；成功只建一次；同tick双Enter与输入法Enter不重复/误提交（manual已见IME guard，URL对应段未见）                                            |
| SK-02 本地导入       | F01 LocalForm、F12 importSkillArchive/listSkills；逐项状态与owner workspace | 注入提交后断网/5xx/408，显示uncertain且不可直接重传；严格列表失败不能当“没创建”；同名存在仍保uncertain；明确不存在才可重试；导入中切workspace不写入新workspace                 |
| SK-03 添加到Agent    | F03 partitionAgents/AddToAgentDialog；目标权限、missing集合、部分回执       | 非admin只见自己的active Agent；已有全部skills不可选；A成功B失败后不报全成功、不清选择；重试前调和已提交目标，避免依赖陈旧cache；Agent绑定与runtime实际安装完成分开呈现         |
| SK-04 内容保存       | F02 handleSave/adoptServerVersion调用；提交快照与版本提示                   | 保存成功但history读取失败仍显示已保存；内容相同不虚称新版本；保存期间继续输入不能被旧回执覆盖；400/409保草稿；采用merge算法前需补读adoptServerVersion内部                      |
| SV-01 另存/编辑      | F06 IssueViewHeader、F04 actions；scope/query/display与可见性               | 新建默认private；复制workspace共享视图不意外共享新副本；非canManage不能覆盖原view但能按产品规则另存；reset恢复baseline且清临时date                                             |
| SV-02 冲突/空回执    | F04 update、F12 create/updateIssueView；revision与不确定结果                | 两客户端旧revision保存返回409时保用户改动且给刷新/重试选择；2xx坏响应不得自动重建或假定没写入；检查当前更新success toast对null的处理；连续保存不能静默覆盖                     |
| PL-01 发布/安装      | F07 publish/review/confirmInstall；包版本与授权预览                         | 被拒包修复后可重选同一路径；预览失败清旧preview；安装失败保版本/scopes；只发送用户审阅的version_id与scopes；非管理者所有写控件不可用；安装不等于MCP工具已批准                  |
| PL-02 配置/启停/卸载 | F07 ConfigForm/InstallationCard；敏感输入与独立pending                      | 不编辑secret时请求不发空串清旧值；成功清本地secret输入，失败保草稿；启停/卸载失败不显示成功；检查mutation回滚与重新查询，不能只验toast                                         |
| ST-01 Notifications  | F08 save/saveAutoArchive；即时设置与首次prompt分路                          | 快速连切两个开关不能丢另一个改动；失败toast且可重试，最终checked与服务端一致；默认others_issues不残留覆盖；首次prompt失败不能被当普通偏好成功                                  |
| ST-02 Members        | F09 sendInvitation/changeRole/projects/seat状态；邀请与席位分阶段           | 限额并发填满时刷新限制且保邀请；付款请求接受但尚未确认时不显示已发邀请；guest范围失败保项目选择；角色/删除的自己、最后owner边界由前后端共同验收（最后owner菜单完整禁用段未读） |
| ST-03 MCP            | F10 save/rename/delete；库条目与Agent绑定分离                               | 新增库项不自动绑Agent；重命名失败保输入且不变id；保存失败子dialog必须保待提交内容（子dialog未读）；删除失败保确认且不自动关闭；服务端关联删除语义另核                          |
| ST-04 Properties     | F11 submit/archive/restore；类型稳定与选项编辑                              | 达20活跃项不能再创建；非空name/有效select选项门禁；编辑不允许改类型；失败保草稿；保存中取消、归档失败、恢复超过限额时反馈可恢复，不能沿用MCP对话框行为假设                     |

## 缺口与交接终点

本组已补到UI写动作与客户端回执分支；仍未核的直接依赖清楚保留：

- Skills：`core/skills/pack-archive.ts`、`views/skills/components/runtime-local-skill-import-panel.tsx`、`refresh-skill-dialog.tsx`、F02的完整draft adoption、F12引用的skillFromImportResult/remap helper。未证明runtime磁盘部署完成。
- Saved view：`core/issue-views/mutations.ts`（cache/错误refetch）、`queries.ts`内canManageIssueView规则、`definition.ts`序列化细节、`view-name-input.tsx`和visibility菜单交互。本次F04虽全部行已显示，仍只列粗读，不补全文ack。
- Plugins：`core/plugins/mutations.ts`、`views/plugins/plugin-mcp-approval.tsx`及surface桥。不能把页面pending和toast当授权/缓存策略已验。
- Settings：`core/notification-preferences/mutations.ts`、`core/workspace/mutations.ts`、`core/properties/mutations.ts`、`views/agents/components/tabs/mcp-server-dialog.tsx`与seat-invite-purchase辅助；它们只由实际imports/调用定位，正文未读。未选tabs保持仅索引，不能用本批代表全部Settings。
- 所有服务端权限、入库原子性、幂等、付费/部署行为都不在本组证明范围；全部测试源码本组未读，测试未运行。

本批只涉及12个源码文件（11个已显示正文关键段，1个定位搜索无命中）。达到交接点后停止扩读；只写本补充分册及独立证据目录，不改原冻结分册、主账本或产品。

证据入口：[个人账本](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-frontend-supplement/evidence.json)、[逐段行号/SHA](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-frontend-supplement/viewed-ranges.tsv)、[12文件层级清单](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-frontend-supplement/files.tsv)、[个人status](E:/AgentTerm/delivery-work/backups/multica-source-read-20261201/coarse-frontend-supplement/status.json)。status记录静态自检和文档hash；不代表运行验收通过。
