# AgentTerm 首版运行与数据契约

归属：[SPEC-AT-001](agentterm-v1.md)。状态：设计草案，不是现有 API 清单。代码基线 `a36e36f`；所有新增结构、方法和状态须在实现阶段通过兼容与故障验收。

## 1. 分层与所有权

```mermaid
flowchart TD
  A[本地任务 / Teambition / GitHub] --> B[任务与方案]
  B --> C[唯一主任务账本与调度器]
  C --> D[CLI 适配器]
  D --> E[子项 A 的 Agent 与隔离目录]
  D --> F[子项 B 的 Agent 与隔离目录]
  E --> G[结果核对与串行集成]
  F --> G
  G --> H[受信脚本验收运行器]
  H --> I[人工交付确认与交付包]
  J[手动 CLI / DSH ACP] --> D
```

- UI 只发业务命令、订阅快照，不持有调度权，不拼任意 shell 命令。
- 主任务账本是全局占用权威。新子项调度复用该账本，不新建竞争性执行器。
- 任务调度器持有依赖、执行位、重试计数、外部资源锁和进程归属。CLI 只能回报与提出建议。
- 适配器负责与具体 CLI 通信及标准化事件；工作区服务负责目录/分支和集成；验收服务负责版本与证据核对。
- 手动会话使用同一工具注册和进程管理基础，但没有任务票据时不得提交受管任务完成/批准。

首版复用现有 Tauri/Rust/React、原生进程管理与本地日志。暂不引入外部数据库或独立 daemon；需要增加存储依赖时须单独说明可解决的故障和迁移方案。

## 2. 身份与记录

| 对象         | 关键字段                                                                                                  | 不变量                                                                   |
| ------------ | --------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| Task         | taskId、sourceRef、projectId、specRevision、phase                                                         | 同一来源只对应一个主任务；项目登记代次不可被同路径新项目冒用             |
| Plan         | planRevision、planDigest、inputManifestDigest、baseCommit 可空、items、acceptanceContractId               | 批准后不可原地改写；脚本契约变化产生新 revision                          |
| WorkItem     | itemId、role、dependsOn、writePaths、resourceKeys、acceptance、executionMode                              | 属于一个方案；依赖无环；所有依赖与资源在派发前校验                       |
| AgentProfile | agentProfileId、toolId、role、modelPreference、capabilitySnapshot                                         | 配置不是会话；同 CLI 可有不同角色配置                                    |
| Dispatch     | dispatchId、taskId、itemId、generation、planRevision、attemptNo、requestId                                | 一次执行身份；重试换 dispatchId，网络重查保持原 requestId                |
| Session      | sessionHandle、toolId、providerSessionId、processIdentity、state                                          | 句柄与 provider 对话 ID 分开；PID 必须带创建身份/路径                    |
| Workspace    | workspaceId、dispatchId、canonicalPath、kind、baseCommit/branch 可空                                      | 代码用 worktree，非代码用隔离产物目录；不指向用户主工作区                |
| Artifact     | artifactId、dispatchId、relativePath、sha256、size、kind                                                  | 读取/验收再次校验摘要；凭据、越界路径与链接目标不作为产物                |
| Check        | checkId、criterionId、candidateDigest、contractDigest、scriptDigest、inputDigest、result、receipt         | `passed/failed/blocked/not_run`；只有宿主核实的真实脚本执行可生成 passed |
| Advisory     | advisoryId、candidateDigest、agentSession、findings                                                       | 可选模型辅助意见；没有验收 verdict，不参与通过公式                       |
| Approval     | approvalId、kind、taskId、generation、planDigest、candidateDigest、decision、actor、at                    | kind 区分 plan/delivery；只来自人工入口；业务授权不由普通留言产生        |
| Delivery     | deliveryId、candidateDigest、taskDocument、logManifest、artifacts、acceptanceRunId、approval、publication | 文档/日志/脚本/回执均必需；发布状态独立                                  |

新增必需记录为 TaskDocument（批准修订及可读 task.md）、ExecutionLog（追加事件与封存输出）、AcceptanceContract（冻结脚本与断言）、AcceptanceRun（宿主运行回执与逐项判定），字段与文件契约见[任务文档与脚本验收](agentterm-v1-script-acceptance.md)。

编码约定：UTF-8，时间存 UTC/显示 Asia/Shanghai；Git 提交用完整 OID，文件内容用 SHA-256。JSON 使用 camelCase，磁盘结构含 schemaVersion。字段缺失与空字符串语义分开；未知版本保留文件并报错。

输入上限：首版每方案最多八个工作项、依赖仅限同主任务、最多二十四条验收项。代码写入项一至十二个明确文件路径；只读/分析项允许 writePaths 为空，但必须声明输入来源、输出产物目录和可执行验收契约。这是对现有代码 Plan 限制的扩展目标。目录通配写入先展开为冻结清单；新增路径或验收规则属于方案修订。

## 3. 状态机

### 主任务

`draft → queued → planning → awaiting_plan → executing → integrating → verifying → awaiting_acceptance → delivered`

| 状态/分支                       | 进入条件                                                               | 退出条件                                               |
| ------------------------------- | ---------------------------------------------------------------------- | ------------------------------------------------------ |
| queued → planning               | 主任务占用空闲；持久化领取意图并取得 generation                        | 同一任务身份可重读，失败不能制造第二占用               |
| awaiting_plan → executing       | 人工批准匹配方案/项目/脚本契约；任务文档和子项说明已保存，验收覆盖完整 | 改方案或脚本契约回 awaiting_plan，旧批准标失效         |
| executing → integrating         | 就绪子项产物核对；没有未决旧尝试                                       | 可逐个集成已核实子项，但最终验证必须等待全部必需项完成 |
| integrating → verifying         | 必需产物已集成；候选清单/任务文档/日志可核对；无活跃写入者             | 任一产物或输入变化均使本次验收失效                     |
| verifying → awaiting_acceptance | 受信验收运行器判定全部 required 断言通过，证据完整                     | 人工确认接收该版本或退回；不能覆盖脚本结果             |
| delivered                       | 接受交付已持久化；所有后代进程/外部作业已停止或明确完成                | 释放主任务；发布状态可保持 not_published               |
| blocked                         | 超限、权限/输入缺失、范围变更、检查失败且无法自动修复                  | 记录原因和 returnPhase，满足条件后进入明确阶段         |
| recovering                      | 启动/停止/进程/回执身份无法确认                                        | 沿原 dispatch 核实，禁止自动重派和释放                 |
| paused                          | 用户暂停或受管运行时段结束，且所有执行已确认停止                       | 允许时段核实版本后接回原任务；不重置计数               |
| cancelled                       | 用户取消且所有归属执行已停止/完成，取消记录持久化                      | 释放占用；保留产物与历史，不表示验收通过               |

blocked/recovering/paused 均保留主任务占用。需切换另一主任务时，用户通过明确的结束/取消流程核实资源后释放；仅“暂停”不能让另一个主任务趁机运行。

### 执行尝试

`intent → accepted → running → reported → checked`，异常分支为 `failed/stopping/stopped/unknown`。

- reported 表示收到回报；checked 仅表示回报身份与产物被核实，不等于任务验收通过。
- dispatch 的结果、process 的存活事实、脚本验收状态和模型辅助意见分开记录。完成回报后进程仍活着，不能释放目录或运行额度。
- 每条事件附 taskId、generation、planRevision、itemId、dispatchId 和单调 sequence；重复事件幂等，乱序/旧代次不能覆盖新状态。
- 一个主任务下任何 unknown 执行都阻止新派发；可以接收已运行兄弟项的回报，不能凭超时认定旧进程结束。

## 4. 依赖调度与冲突

1. 批准方案时冻结依赖图、路径清单、外部资源和角色。拒绝自依赖、环、跨主任务依赖、未知工作项及范围越界。
2. 派发前在同一主任务锁内核对 generation/revision、剩余容量、依赖产物和资源锁；先记录 intent，再调用适配器。
3. 写入路径按 Windows 大小写不敏感规则规范化。相同文件、父子目录范围、Git 操作锁、端口或外部写对象交叉即冲突，必须串行。只读/只读可并行。
4. 默认两个执行位，所有受管 Agent 进程计入；最终脚本验收开始前等待写入尝试停止。测试进程按项目单 worker 策略执行。
5. 依赖满足采用“子项脚本通过，产物已集成到冻结输入版本”。例如 C 依赖 A，则 C 读取包含 A 的产物/证据快照；不能只把聊天总结当输入。
6. 无依赖的 A/B 从同一冻结输入建立独立目录，代码任务使用 worktree；调度按方案拓扑顺序、同层 itemId 固定顺序处理，结果到达时间不决定集成优先级。
7. 首版不允许未登记的嵌套 Agent 执行。CLI 如无法限制或观测内部委派，不提供受管并行能力，只能用于已验证模式或手动会话。

单主任务策略约束受管任务，不能宣称能阻止用户在其他终端修改文件。手动会话或其他进程造成基线/集成目录变脏时，检查必须拒绝沿用证据并要求核实。

## 5. 工作区与集成协议

- 代码基线是已核实提交，每个写入 dispatch 独立 worktree；非代码基线是带摘要的输入/来源清单，每次尝试独立产物目录，不强制 Git。构建缓存使用项目明确配置的 E 盘位置，不自动共享可写缓存或复制 `.env`。
- 首版受管自动改码沿用并扩展 `structured_patch`：Agent 在独立进程接收冻结输入，返回文本产物；宿主按已批准文件清单校验并写到该 dispatch 工作树，生成提交。该模式不能宣传为 Agent 可自由使用工作区工具。
- `workspace_agent` 是后续可插拔模式：让原生 Agent 在自己的 worktree 使用工具。首版协议预留，但只有该 CLI 的范围、子进程、停止和权限能力均通过专项脚本验收后才启用；不得通过去掉现有限制“顺便打开”。首版核心并行验收采用真实 CLI 的 structured_patch 模式。
- 非代码任务使用 `artifact_task` 目标模式：产出报告/数据/文档和证据清单，由对应脚本验收，不要求源码改动或 commit。调用外部只读工具仍需适配器支持与授权；不支持时明确阻塞，不能伪造查数或检索。生产数据只保存受控引用与脱敏摘要。
- 工作树隔离不是操作系统沙箱；本机模型配置继续使用原有 CLI 能力，凭据不得读取、复制或写入回执。若 CLI 无法满足当前受管模式的执行约束，标不可用。

集成由宿主串行执行。每次记录 `integrationId、candidateBefore、dispatchResultDigest、artifactManifestDigest、candidateAfter`，代码类另记录提交；应用前核对新旧版本，完成后回读。崩溃在应用后、记录前时，先核对原 integrationId 的产物/提交，不重新套同一改动。

不自动处理有歧义的冲突。保留两侧产物与冲突文件，退回对应工作项；不得自动选择 ours/theirs 或覆盖未归属改动。修复生成新尝试与新候选版本，下游从旧输入派生的结果标失效，需要重新执行或明确核实。

子项脚本只证明自身产物与输入。最终主任务脚本必须覆盖全部集成结果；并行各自通过不能代替最终验收。

## 6. CLI 能力与会话管理

拟定适配器接口：`detect、capabilities、start、observe、send、requestStop、resume、readResult`。这是职责契约，不是已实现命令名；实现阶段优先复用现有 tools/sessions/acp/delivery 入口。

| 能力             | 语义                           | 不支持时                                 |
| ---------------- | ------------------------------ | ---------------------------------------- |
| manualPty        | 原生终端输入输出及原 CLI 审批  | 禁用手动终端启动                         |
| structuredResult | 能输出并校验版本化结果         | 不承担自动交付角色                       |
| structuredPatch  | 返回文本改动，由宿主校验写入   | 不能承担首版自动改码                     |
| nativeChat       | 存在结构化对话协议             | 使用原生终端，不用正则伪造聊天           |
| resumeExact      | 按明确 providerSessionId 延续  | 显示“新尝试接续产物”，不调用 --last 代替 |
| followup         | 可确认消息投递到指定活跃尝试   | 保存为下一轮输入快照，提示尚未投递       |
| stopOwned        | 可核实结束本次归属进程树       | 保留 unknown，不启用受管派发             |
| workspaceAgent   | 工具操作、范围和生命周期均已验 | 不开放原生自动工作区模式                 |

工具注册保存绝对可执行路径、版本、适配器版本、检测时间和能力结论。启动使用参数数组和已登记模板；不接受前端任意 shell 字符串。`toolId`、`agentProfileId`、`sessionHandle` 与 `dispatchId` 分开。

本机配置/登录由 CLI 自身管理。工具存在、可启动、账号可用是不同状态；首次受控请求才证实的能力标“待验证”，单个探针失败不能自动提示重新登录。模型/推理参数按 provider 能力选择，记录请求值和实际回读值；没有实际回读时显示未知。

手动会话无需创建任务，可同时保留多个标签。任务输出的快捷入口指向已有会话/执行记录，不重复启动。运行中的手动会话不能被受管任务直接收编；首版通过新受管会话接续明确上下文。

关闭窗口留在托盘时应用仍可运行。彻底退出时先停止受管执行并确认身份；无法确认则提示并保留恢复记录。机器重启后不能声称同一进程存活，按明确会话 ID 或新尝试恢复。升级前沿用现有待确认和恢复流程，不建设第二套更新器。

讨论按 taskId 和 requestId 幂等保存；运行前冻结 discussionMessageIds。保存成功不表示 Agent 已读，投递成功不表示接受了新范围。修改目标/文件/验收条件要生成新方案，不能通过留言跳过批准。权限请求与业务方案/交付批准使用不同记录。

## 7. 脚本验收与交付确认契约

候选身份统一使用 `candidateDigest`，由 planDigest、输入/来源快照、产物 manifest、任务文档修订及封存日志清单形成；代码任务追加 candidateCommit，非代码任务允许为空。验收报告不放入自己的输入摘要。

- 验收契约在执行前冻结每项 criterionId/checkId、脚本与依赖摘要、基准/阈值、必需证据、运行环境、超时和覆盖要求，详见[专门契约](agentterm-v1-script-acceptance.md)。缺脚本或未覆盖必需要求时禁止派发。
- 宿主从 worker 不可修改的受信位置运行脚本，采集实际退出码、输出和日志。退出码 0 还需逐项断言通过、身份匹配、证据完整、候选验前验后不变，才能生成 acceptance.json。
- 模型不参与验收判定。模型可起草脚本、解释失败、提供 advisory；模型 PASS、评分或脚本包装的模型判断都不能放行。辅助意见若揭示规则缺口，要修订契约并重跑，不直接改判。
- CI 结果必须匹配候选输入、脚本版本、运行环境及 required 集合。skipped/neutral/cancelled/超时/回执不明或覆盖缺失均不能通过。
- 改产物、来源输入、验收脚本、阈值或依赖后，旧结果和交付确认失效；脚本变更还要新契约审批。执行 Agent 不得降低阈值或删除断言使任务变绿。
- 任务文档、子项说明、执行日志、冻结契约、脚本定位、运行回执、逐项结果和产物清单都是交付必需件；缺件不交付。人工确认只能在脚本通过后发生，不覆盖 failed/blocked。
- 人工确认绑定当前 task/generation/revision/摘要；重复相同决定幂等，不同决定冲突需显式撤回。权限提示批准、普通评论、来源状态不构成交付确认。
- 失败退回相应产物子项或验收环境处理。每个工作项含首次最多三次自动执行，换 Agent/重启/修订不得悄悄清零。验收脚本重跑另按 checkId 和候选批次记录预算，默认同样最多三次；网络重查不计新运行。超限需人工显式授权新的预算批次。

返工范围不变且预算未用尽时，失败项回待执行，受影响下游失效；无关产物仅在输入/契约匹配时记录复用依据。修改接口、文件范围、输入或验收标准回 awaiting_plan；返工结果重新集成并脚本验收，不存在 blocked 直接跳 delivered 的路径。

第一版只自动生成本地产物和交付包。来源评论、PR、合并、发布等外部写入各自核对授权；DataWorks 仍由用户发布。“接受交付”不自动授权这些操作。

## 8. 持久化与故障核实

采用现有日志/文件方案的扩展：一个宿主持有任务状态写锁，worker 只写自身产物，报告经宿主校验后入事件日志。每个新事件含 sequence、摘要、身份和 schemaVersion，写入完成需落盘确认。

主任务账本与任务日志不是跨文件事务。采用“保存意图→取得/核对占用→保存关联→执行”的可恢复步骤；任一步结果不明时保留占用，禁止启动。不能宣称文件锁提供跨文件原子性或恰好一次外部执行。

启动、集成和外部写入均使用稳定 operation/request ID。重启按 ID、进程身份、回执与产物核实；结果未知不得换新 ID 重发。接收到旧 generation、planRevision 或 dispatchId 的消息仅进入历史异常记录，不能推进当前阶段。

| 故障                      | 必须行为                                                                    |
| ------------------------- | --------------------------------------------------------------------------- |
| 创建/启动回执丢失         | 按原 requestId 查询；未知保持 recovering；不得第二次启动                    |
| 进程退出但缺结果          | 保存退出事实，任务待核实，不自动判 pass                                     |
| 结果通过但进程未知        | 保留占用，不释放目录/执行位、不启动下一主任务                               |
| 停止一个 worker           | 只停止其归属树；兄弟项可继续，依赖它的下游等待                              |
| 停止主任务                | 禁止新派发，停止全部受管后代和可取消的外部作业；核实后进入 paused/cancelled |
| 外部作业不能核实停止      | 原任务 recovering，列出 job 标识和核实入口，不能用本地退出证明它结束        |
| 磁盘满/锁失败/未知 schema | 保留原件，禁止新副作用，给出恢复入口                                        |
| 夜间 23:00–08:00          | 对既有 Teambition 受管任务沿用停止/补查策略；次日核实原尝试后接续           |
| 应用休眠/断网             | 记录观测时间；不能把无心跳当退出；唤醒后核原身份                            |

定时器与 Teambition 扫描仍复用现有源。会修改受管工作目录的定时任务也必须申请资源，不可绕过主任务锁；旧自由会话定时任务保留，但冲突时排队或明确拒绝，不能悄悄并行改同目录。

## 9. 容量、清理和迁移

日志展示分页、流式有界；记录容量按 dispatch/task 分层限制，界面标明省略范围。尚未交付的产物与未决回执不自动清理。达到预算时阻止新增任务/执行，用户可归档已完成任务；查询历史不触发修复或压缩。

目录只在解析绝对路径、确认归属、确认没有活跃执行后才可归档，优先移到可恢复目录。禁止为了整理自动删除分支、用户文件、凭据或原会话记录。

旧串行任务按旧引擎继续核实，旧记录只读兼容。新任务使用 v2 状态；升级备份、存量读回、旧安装回退限制分别验收。改变存储引擎、引入 daemon 或放开 workspaceAgent 均不是本次文档已批准实施的动作。
