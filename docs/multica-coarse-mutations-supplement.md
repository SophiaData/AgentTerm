# Multica 写入中间层补充：G01

状态：本有限批已收束，交接冻结；不是G01全部闭合。基线 `35b54a3742bb51bdf5ffa688655367ec98044862`，源码根 `C:/Users/Administrator/.multica/server`。12个关键文件、18条正文记录；全部标关键段粗读，不增加全文ACK，不运行产品、测试、网络或业务。旧分册和证据保持冻结。未读取AgentTerm产品源码，不编造目标修改文件。

本篇接续 [前端写入补充](multica-coarse-frontend-supplement.md)，复用其中F01–F12已见UI与HTTP调用段；新证据保存在 `backups/multica-source-read-20261201/mutation-evidence.json`。每条记录有实际行段、工作树SHA256、固定Git blob、阅读层级及机制说明。仅定位的依赖不算正文。

## 本批链路与发现

| 家族           | 新见调用链                                                                                     | 回执与恢复事实                                                                                                                                                                                                     | 证据                |
| -------------- | ---------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------- |
| Saved view     | 旧F04/F06保存/另存 → useCreate/UpdateIssueView → api.create/updateIssueView                    | 无乐观写。create只向已有作用域及everywhere列表追加非null实体；成功统一失效workspace视图前缀。null仍进入成功失效，但不seed。409/网络错误在本hook没有onError或onSettled，不主动重新取数；UI提示不能当作cache已更新。 | M002/M003           |
| Plugins管理    | 旧F07 → publish/install/configure/enable/uninstall hooks → api同名调用，已见mutationFn实际语句 | 多数管理写入以onSettled失效plugin前缀，错误也调和；没有乐观快照回滚。preview/invoke不随自动refetch重复，invoke本层不失效，调用方决定。                                                                             | M004/M012           |
| Plugin MCP批准 | PluginMCPApproval → useApprovePluginMCPTools → api.approvePluginMCPTools                       | 发送完整已选名称集合；初选排除drifted。编辑后selected独立于后台数据，失败保选择，成功清回null。错误/加载/空列表分开；pending/权限禁用。注释中的daemon schema拒绝尚未核服务实现。                                   | M005/M012           |
| Notifications  | 旧F08 → useUpdateNotificationPreferences → api.updateNotificationPreferences(patch,捕获slug)   | workspace级scope串行；冻结目标id/slug；按默认值推导最小patch、乐观合并。失败按当前值是否仍等于本次patch逐字段回滚；最后一笔才失效偏好和subscriber。一次性prompt是另一条API/缓存路径。                              | M006/M009           |
| Workspace MCP  | 旧F10 → create/update/deleteWorkspaceMcp hooks → api对应调用                                   | settled刷新库；update/delete另失效agents。Agent绑定用独立add/setEnabled/remove接口，settled刷新agentId下mcp-servers。不能把源码注释“由返回列表更新cache”当实际seed：helper只做失效。                               | M007/M008           |
| Properties     | 旧F11 → create/updateProperty → api对应调用                                                    | 定义修改无乐观写，settled刷新目录，更新另刷新issues。Issue属性值另有乐观单键merge/rollback；实际scope按workspace，非注释中的单issue。最终detail刷新只指向最后settled变量的issue，窗口刷新依赖待核helper。          | M010/M011           |
| Skills草稿     | 旧F02 save成功 → adoptServerVersion → seedFromSkill → draftAfterSave                           | sent与当前draft逐字段合并，baseline与seededKey同步更新；同skill新服务版本且本地dirty时保稿并标冲突。导入helper只认可created/updated且有有效skill.id，其他结果抛错。                                                | M001/M013/M014/M018 |

## 1. 通用回执不能混为成功/失败两态

`core/api/client.ts:1326–1425`（M017）实际展示：网络异常原样抛出；非2xx经`ApiError`保留status/body，因此409可被页面识别。204回`undefined`，其他成功HTTP再执行`res.json()`，无效JSON仍会拒绝。只有特定403 CSRF拒绝且请求体可重放时，本层重发一次；不能概括成网络错误自动重试。全局QueryClient默认retry/离线持久配置本批未读。

合法JSON但结构不符是另一条路径：`core/api/schema.ts:38–54`（M016）实际`safeParse`失败后记录警告并**返回调用者给的fallback**，不抛错误。其警告含`received`，未审logger接线或实际日志，不作脱敏保证。这里仅阅读源程序，没有调用鉴权或读取真实凭据。

| 情形                        | 已见中间层后果                                                                                     | AgentTerm承接要求                                                           |
| --------------------------- | -------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- |
| Saved view结构解析失败→null | create/update promise仍可成功；hook仍失效查询；create不seed，旧UI不导航，update旧UI仍可能显示saved | 分开表达“写请求返回”和“有效实体确认”；保输入，先核原对象/请求，不能自动重建 |
| 409                         | fetch抛带status错误；Saved view hook没有错误失效，旧UI专门提示冲突                                 | 展示原revision与最新版本差异，明确重取/重试入口；不能假定提示后缓存已刷新   |
| 网络断开/5xx                | hooks各自onError/onSettled决定cache；服务端可能已经提交                                            | 先调和持久状态；不能凭错误toast判未落盘，也不能无条件重复创建/安装          |
| 有效JSON但插件MCP列表结构坏 | `listPluginMCPTools`传`{tools:[]}` fallback（M015），页面可走空态而非isError                       | 区分真实无工具、发现失败和解析不兼容；空态不能当撤权确认                    |
| 插件hook结果结构坏          | `invokePluginHook`给fallback `status:"ok",latency_ms:0,attempts:1`（M015），经M016会被返回         | 不能沿用该fallback作为真实执行成功/耗时依据；调用方效果处理本批未读         |

## 2. Saved view：动作链已接通，冲突不自动收敛

旧F06 `view-header.tsx`保存/另存 → 旧F04 `use-view-actions.ts` → M002 `useCreateIssueView`/`useUpdateIssueView` → 旧F12 `api.createIssueView`/`updateIssueView`，对应`POST /api/issue-views`与`PATCH /api/issue-views/{id}`。不是按名字猜链：本批已见mutationFn直接调用，HTTP与UI参数复用旧S003/S004/S011/S012的冻结证据。`expected_revision`明确在UpdateIssueViewInput且随剩余data传入API（38–54）；本层不自行加锁或刷新revision。

create成功先向作用域list和everywhere追加实体，再`void invalidateQueries(issueViewKeys.all(wsId))`。仅当旧列表存在且没有同id才追加；**冷缓存不存在时不会凭空seed列表**。update/delete只在成功时失效，未直接seed响应实体。失效以void触发，不能据此声称调用方toast/导航前一定读回最新列表；也未见onMutate乐观修改或onError回滚。

M003查询键为`["issue-views",wsId,…]`，细分scope/详情/everywhere。everywhere的`scope_type=all`请求在**任意catch**后退到workspace+my两表，不只特定“不支持”错误；fallback没有project查询，因此不能声称该降级列表仍涵盖所有project视图。若fallback也失败仍拒绝，不是统一回空。

`canManageIssueView`（62–69）拒绝无user或guest；本人所有可管，其他人仅workspace可见且角色owner/admin可管。它是UI判定代码，本批未证明服务端采用相同权限或撤权时已清旧缓存。定义序列化、名字输入/可见性控件、缺失视图激活恢复仍保留原缺口。

## 3. Plugins：失败重取与授权选择分别保存

旧F07 Plugins tab的发布/预览/安装/配置/启停/卸载分别调用M004对应hook；原HTTP证据沿用旧S010。预览明确为mutation且无失效；管理写入大多`onSettled: invalidate`，返回失效promise。这里证明会调度服务查询，不证明网络失败时已拿到新状态，也不证明服务端未写。配置表单与安装preview的保留仍由旧F07负责，本hook没有表单重置。`useInvokePluginHook`本层既不自动失效，也不在组件重挂载时自动执行；具体surface调用方留作未读。

M012查得plugin前缀为`["workspaces",wsId,"plugins"]`，安装、包列表、invocations、MCP工具和surface launch都在此前缀下。MCP query明确调用`api.listPluginMCPTools`，staleTime=5000、retry=false；批准settled失效会涉及该工具列表。这里只是查询合同，不调用真实外部MCP。

M005 `mcpHooks`仅选transport=mcp且triggers含agent。批准面板`selected=null`代表未编辑，跟随server的approved且非drifted工具；第一次操作形成独立数组，后台刷新不悄悄取消用户选择。保存将**完整名称集合**传入`api.approvePluginMCPTools(wsId,installationId,hookKey,tools)`，不是增量。该客户端方法正文在旧S010的4134–4189显示范围内，旧分册未摘录精确HTTP方法/请求体；本轮不重读旧正文，不猜填。M015新补发现请求为GET `/api/workspaces/{w}/plugins/{i}/mcp/{hookKey}/tools`，不能据GET推定批准方法。保存成功清selected回null并toast，失败仅toast、保selected；pending或无canManage禁用checkbox和按钮。仅在非空工具列表分支渲染保存按钮，不能据“空集合参数合法”推断空发现列表时一定能操作撤回。

面板`space-y-2 rounded-md border px-3 py-3`、加载块`h-16`，工具行`space-y-1.5`；本批只给源码class常量，不换算未经主题核对的像素。批准schema摘要与daemon启动拒绝只出现在注释合同；本批没有审服务实现。权限预览、安装批准、工具批准、runtime部署仍是不同事实。

## 4. Notifications：工作区排队、最小patch与有限回滚

旧F08普通开关 → M006 `useUpdateNotificationPreferences` → `api.updateNotificationPreferences(patch,targetWorkspaceSlug)` → 旧F12 `PATCH /api/notification-preferences`，body `{preferences:patch}`。这条mutation的变量捕获workspaceId和slug，防排队后切空间时改用新slug；scope为`notification-preferences:${wsId}`，mutationKey也按空间。并非整份UI对象直接覆盖服务偏好。

M009默认值表驱动diff：例如`others_issues`缺省为`key_updates`，`status_changes`为`muted`，`comments`为`all`。恢复默认时PATCH仍携显式默认值；只在本地cache稀疏化为删key。新增可写字段必须进入默认表，否则derive循环不会发送该字段。服务端默认是否一致仅有注释约束，未在本批核服务。

onMutate取消该空间查询、留previous，并合并patch。onError按字段回滚：只有**当前有效值仍等于本次patchedValue**才恢复旧值，已变为不同值的后续操作不被恢复。代码没有字段代次；“A→B→A”同值场景不能仅凭值比较宣布并发安全，列入待验，不视为已复现故障。ordinary update没有onSuccess把完整响应覆写cache；最后一个空间mutation settled后再失效偏好和全部subscriber，避免前一响应覆盖后续乐观选择。

首次自动归档prompt另走`POST /api/notification-preferences/auto-archive-prompt`；成功set当前wsId响应，settled失效所有空间的偏好root与subscribers。它没有普通patch路径的显式scope/捕获slug变量；切空间在途行为尚未验证。服务端是否跨所有待答空间生效，只保留合同，不在本批认定实现。

## 5. Workspace MCP与Properties：目录、绑定、值修改分开

M007/M008证明Workspace MCP库create/update/delete确实连到旧F12已见POST、PUT、DELETE `/api/workspaces/{w}/mcp-servers[/{id}]`。create settled失效库；update返回Promise.all失效库与`["agents"]`；delete也触发两者但不返回该Promise.all。本层无乐观删行，页面失败保dialog/字段仍复用旧F10，不扩成每种操作都等待刷新完成。

Agent绑定走另一组M015已见接口：POST `/api/agents/{id}/mcp-servers`（server_id）、PUT `.../{serverId}/enabled`（enabled）、DELETE `.../{serverId}`。hook共同settled失效`["agents",agentId,"mcp-servers"]`，没有用返回列表直接setQueryData。API列表解析失败fallback `[]`，但该helper不把此空数组直接seed，因此不能据注释把“已用权威返回列表更新”写成事实。

同文件的workspace创建成功追加列表，失败失效；workspace删除只成功后清slug命名空间和search index，失败取消pending-delete标记，不在此分支清草稿。代码注释“失败意味着workspace仍存在”不覆盖提交后丢回执：本篇不采用该推断。以上清理语句仅阅读，未执行。固定workspace另用整列表快照乐观回滚，不能套用notification的字段级保证；跨请求并发未验。

旧F11属性定义创建/编辑/归档 → M010 create/updateProperty → 旧F12 POST `/api/properties`、PATCH `/api/properties/{id}`。没有乐观改定义；settled失效property目录，update另失效issue前缀，draft保留由旧页面决定。属性值编辑是独立路径，M010/M011直接调用PUT/DELETE `/api/issues/{id}/properties/{propertyId}`；PUT body `{value}`。

值修改先取消detail/list/flat/children/childrenByParents相关查询，原bag按detail→list→flat→children找，不直接以单键替换全部。失败从**当前bag**只还原触碰键，保其他键；无原bag只失效detail。该代码不会判断同一键是否已被更晚远端写入，所以不能声明同键并发已解决。成功把API的`properties ?? {}`及`issue_revision`交给`onIssuePropertiesChanged`。回执经fallback解析，具体EMPTY值与updater的revision保护未读。

实际scope/mutationKey为`issue-properties:${wsId}`/`["issue-properties",wsId]`，是工作区级，注释“同Issue串行”不精确。最后一笔才调用detail(当前issueId)、usage及`invalidatePropertyWindowQueries`。早先Issue详情是否由成功updater或窗口刷新完整覆盖，本批无法证明；需要按两个Issue连写/一笔失败/WS插入验收。此处是证据边界与后续场景，不是已运行缺陷结论。

## 6. Skills：已保存基线与未提交编辑共存

旧F02 `handleSave`请求PUT `/api/skills/{id}`，先保sent快照，成功进入M001 adoptServerVersion；本批不重读旧639–779正文。M013 `toDraft`只trim名称/描述，正文和文件内容原样保留。`hasLocalEdits`对比seeded baseline而非最新query对象；文件签名按path排序且忽略id，所以服务返回文件顺序变化不会自己制造内容变更。

M001 seedFromSkill以保存响应生成新baseline；如带sent，则M013 draftAfterSave对name/description/content比较“当前值是否等于提交值”：没继续改则采纳saved值，已改则保当前值。文件数组仍为sent引用时采用saved.files；否则保当前文件内容/路径，按当前旧id→提交时path→保存后id重接行身份。它不是文件正文三方合并，也没做服务端冲突判决。

adopt同时更新`${wsId}:${id}@${updated_at}`、conflictPending、draft与baseline；初次/换对象会重置选中文件。同对象新服务版本但本地有改动则保持草稿并置冲突；无本地改动则静默采纳；本地恢复到baseline也会重新触发判定。M018的dirty摘要用id识别重命名并统计新增/删除，选择的文件消失时退到SKILL.md。页面关闭/切workspace持久保稿、保存旧请求迟到时的完整owner保护及冲突按钮范围不在本批新证据中，不宣称已覆盖。

旧F01/F12本地archive上传返回后调用M014 `skillFromImportResult`：先解析导入结构，只允许status为created/updated且skill.id有效；否则普通Error(reason或Import failed)。`remapSkillImportError`仅对ApiError的结构body提取reason优先于error，并保留原status/body；不凭消息文本改为成功。URL导入沿旧F12独立返回Skill的路径，不能因为同HTTP地址就假定也经过此archive结果helper。

2xx但导入状态不匹配/无id不证明服务未提交；复用旧分册的success/failed/uncertain调和约束，不把普通Error自动归为安全可重传。archive串行多文件与添加多Agent的部分成功均在旧UI循环，helper只处理单次结果，没有跨项事务或回滚。旧F03已成功Agent不回滚、catch不立即失效，后续重试仍须先核实际绑定；本批没有加入不存在的恢复逻辑。

## 7. 后续验收清单（设计要求，全部未执行）

| 编号   | 具体场景                                                                                | 必须核对的结果                                                                            |
| ------ | --------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| MU-SV1 | create/update收到2xx合法JSON但实体无效；冷cache与热cache各一次                          | null不自动重复创建；重查原列表可发现已提交实体，UI不提前认有效保存；冷cache不假称已经seed |
| MU-SV2 | 两端用同revision修改，第二次409；随后手动重取                                           | 旧输入仍可比较，实际重新获取revision；toast不冒充自动调和完成                             |
| MU-SV3 | everywhere全域查询失败但workspace/my成功                                                | project项缺口可见，不能把降级列表当全域完整集合                                           |
| MU-PL1 | 安装/配置已提交后丢回执，settled重取再失败                                              | preview/字段保留；未知状态不重复副作用，不把失效调用当服务读回成功                        |
| MU-PL2 | MCP schema漂移、编辑中后台refresh、批准409/网络失败、全量清选                           | drifted不默认批准；保当前选择，成功后按权威列表；GET坏JSON结构不能误报真实空列表/已撤权   |
| MU-PL3 | invoke合法JSON结构不符                                                                  | 不采用fallback ok或latency0报告真实成功；不因重挂载重放hook                               |
| MU-N1  | 同workspace快速切不同字段及同字段A→B→A，前一请求失败；在途切workspace                   | 后续意图不被回滚，PATCH发送到捕获slug；最终偏好及subscriber回读一致                       |
| MU-N2  | 首次prompt回执丢失/切workspace/另一空间同时回答                                         | 普通偏好与一次性prompt分开核；不凭root失效认所有空间已应用                                |
| MU-M1  | MCP库更新失败、绑定成功但响应结构坏                                                     | 库与Agent投影分别调和；库创建不报Agent已绑定；错误回执不把空fallback当真实解除            |
| MU-P1  | 两个Issue排队改值，早笔失败、后笔成功，期间WS写别键/同键                                | 别键保留；同键不覆盖更晚权威值；两Issue详情及排序/筛选窗口最终一致                        |
| MU-SK1 | 保存中继续改字段、文件改名/新增/删除；服务返回重排与新id                                | 保存响应成为baseline，新增编辑仍dirty；当前行内容不被迟到响应吞掉；旧id正确接回           |
| MU-SK2 | archive返回created无id、updated有效实体、非成功status、JSON坏、提交后断网；多项部分成功 | 有效实体才确认；未知先核原身份，不盲重传；成功项不回滚或重复；权限/部署完成另证           |

## 8. 已闭合与未闭合依赖

已补齐本批前端链：Saved view UI→mutation→API及查询/权限镜像；Plugins管理→settled失效、MCP发现/批准→API；普通通知偏好→patch/串行/回滚；Workspace MCP库与Agent绑定的独立API；属性定义与值修改mutation；Skill提交后draft adoption和archive回执helper。HTTP/UI旧证据与本批新中间层分别标注，不称重新全文阅读。

以下只由实际import/调用定位，**正文未读/本批未补**，不继续追：

- `core/issues/ws-updaters.ts`中的patchIssueProperties/onIssuePropertiesChanged/invalidatePropertyWindowQueries，`cache-helpers.ts`/`cache-coordinator.ts`；关系到revision、跨页与多Issue最终恢复。
- `core/issue-views/definition.ts`、`views/issue-views/view-name-input.tsx`及visibility菜单；序列化与交互余边仍在原分册。
- `core/api/schemas.ts`中本批响应schema和EMPTY常量；解析器已读，但每个schema宽松度/EMPTY实际字段未核。全局QueryClient配置及跨组件mutation重试/持久队列未读。
- `views/plugins`surface桥、运行侧schema摘要验证与下次claim；`pluginSurfaceLaunchOptions`本批只有查询合同，不能当bridge授权实现已核。
- `views/agents/components/tabs/mcp-server-dialog.tsx`、`core/workspace/queries.ts`、pending-delete/sort-workspaces及存储清理的内部本批未补；先前平台分册可复用但本篇不新增覆盖。
- Skills pack-archive/runtime-local import/refresh dialog，以及切workspace的完整提交保护仍待核；源码部署/服务端幂等/多Agent绑定事务不在此组证明范围。
- Members原页面直接调用API，**没有经本次workspace mutations的成员hook**；不虚构中间层已覆盖。seat-invite-purchase和成员邀请后续依赖、未选Settings tabs仍按原分册留缺口。
- 所有服务端鉴权、事务、409裁决、重试幂等和持久落盘，均只记客户端合同；测试正文未追加阅读，测试、浏览器、业务与产品均未运行。

## 9. 证据与自检口径

`mutation-evidence.json`为18条正文实际行段；`mutation-viewed-ranges.tsv`与`mutation-files.tsv`为交接展开表；`mutation-status.json`记录静态自检与冻结摘要。没有主manifest修改或全文ACK。短文件即使显示完整，也仍记“关键段粗读”。M001在首次定位时显示的100–104与旧证据重叠5行，明确保留，不当新增覆盖；其余已读旧正文复用旧记录，没有为了填数量重读。

阅读脚本最初两次请求1–100超出69/70行边界而拒绝，未生成记录；修正为实际文件尾后才显示/确认。首次中文stdout编码异常只影响控制台显示，之后强制UTF-8；证据文件始终UTF-8，收尾检查替换字符与note可读。以上是资料核对，不是产品测试、独立评审或cc门禁。

本篇到此冻结。后续补读另建批次，不改本批证据来覆盖遗漏。

## 附录：本批实际文件与SHA256

| 文件（相对源码根）                                       | 实际显示行段                                                            | SHA256                                                             | 层级/证据                  |
| -------------------------------------------------------- | ----------------------------------------------------------------------- | ------------------------------------------------------------------ | -------------------------- |
| `packages/views/skills/components/skill-detail-page.tsx` | 100–104、114–250、450–550、551–638                                      | `0b1cd9f525172dbd703bdb7cfa85efe4b883e94652420c5522b7c2fc0a4399c0` | 关键段粗读；M001,M013,M018 |
| `packages/core/issue-views/mutations.ts`                 | 1–69                                                                    | `33f1d72eb1797027b15556ecf3b9351b97d6d87b1badd78d3a75ebbfe1353ab3` | 关键段粗读；M002           |
| `packages/core/issue-views/queries.ts`                   | 1–70                                                                    | `2b6655a4a197b94323490d90033ac488f963399bb08ed65bc7bdd0bf42eac2a4` | 关键段粗读；M003           |
| `packages/core/plugins/mutations.ts`                     | 1–138                                                                   | `39043585c4db9a91c3531e1f0791b879c437d2e2320719913d4d573b9ed7f08a` | 关键段粗读；M004           |
| `packages/views/plugins/plugin-mcp-approval.tsx`         | 1–145                                                                   | `62fb687923d171aa46c97ee800a172688cf42a3ec69a570c8bd4c95b4aaeb7d7` | 关键段粗读；M005           |
| `packages/core/notification-preferences/mutations.ts`    | 1–192                                                                   | `85b62a20ccb14ed09c09f14f183eb53295a26599167c4478747d973b24781563` | 关键段粗读；M006           |
| `packages/core/workspace/mutations.ts`                   | 1–155、156–198                                                          | `60a1aeafa116c843bcb20498d95cab83a80f3e06eeeabcae11cd319e292e7a5e` | 关键段粗读；M007,M008      |
| `packages/core/notification-preferences/patch.ts`        | 1–122                                                                   | `5a5bfc6003f14246b43f4748a21d1effed6e8c6d13d296e76a207c2b1f7b146d` | 关键段粗读；M009           |
| `packages/core/properties/mutations.ts`                  | 1–150、151–207                                                          | `1331a13e5745050258a1dcbea6ca95b2f967320f59dd7a12da7669e05114d9a0` | 关键段粗读；M010,M011      |
| `packages/core/plugins/queries.ts`                       | 1–82                                                                    | `423c97fd1aada5b05ab69af879ee86568723d1d828980c642f65be22bfacce84` | 关键段粗读；M012           |
| `packages/core/api/client.ts`                            | 337–337、845–925、1326–1428、3890–3928、4070–4095、4105–4133、5435–5454 | `232c3792394894f6a6bae80c3a1ec5d7a5658dfaff28e7f9ad4c5c54526df4b8` | 关键段粗读；M014,M015,M017 |
| `packages/core/api/schema.ts`                            | 1–55                                                                    | `81283c7d2f00cb2e7443b2c70ef27e271f84344794e8c646137a0d1f7419d7d4` | 关键段粗读；M016           |
