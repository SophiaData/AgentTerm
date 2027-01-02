# 任务 86：外部会话历史只读发现与受控恢复

- 负责人 高廷凯 / 任务 86 执行代理
- 分支 `feat/task86-external-session-resume-20270102`
- 基线 `origin/main` `b9565324edeb0d74ee9b6d7c451d3aef322a1090`（任务 85 / PR #269 合入后）
- 状态 已实现并经精确代码 head `c5e353d9c5449b64e176645af21ecfeea264d4c8` 的 GitHub Actions 验收，未合并、未发布。`start_session` 外部历史受控恢复入口与 external-verified reservation 的完整参数组合校验、本次只读 preflight、共享预占核心、受管状态重核和原恢复门禁复用均已接入；前端外部历史受控确认与正常 `launcher.start` 接线也已完成。尚未实现 live attach/接管，未宣称已证明任意版本兼容性或外部 CLI 并发竞态；README 不宣称已发布 UI。本机未运行本地测试、构建、lint、格式、类型检查或 `git diff --check`，完整验证走 GitHub Actions。Windows reparse 分支已实现，但当前测试只实际覆盖 Unix symlink；真实 Windows junction/reparse 夹具仍待后续原生验证。真实 Codex 0.180.0 安装态探针生成了合法 rollout，但首行 `session_meta` 含较大的 `base_instructions`，超过旧 16 KiB 首行上限，因此当前将固定首行上限调整为 256 KiB；仍仅读取并限制第一行，不读取第二行或正文。
- Claude 只读边界 仅读取受信任根与已登记项目映射目录的直接目录项和 stat 元数据，即只读文件系统元数据；未打开或解析 transcript、sessions-index.json 或 history.jsonl；已登记项目对应的 Claude 映射目录不存在时按该项目无历史跳过并继续其余映射，权限拒绝、其他访问错误、非预期类型或 symlink/reparse 仍使 Claude provider 整体失败关闭；Claude 记录无可靠 `startedAtMs`/`updatedAtMs`；编码项目目录名超过 200 字符固定返回 `projectPathUnsupported`；Claude JSONL 内部格式未来变化与任意版本兼容仍未验证。
- 前端只读边界 打开与刷新分别无参数调用 `list_external_sessions` 和 `list_external_session_history`；两路 loading、error 与数据独立，任一路失败不清空另一路，固定中文提示不展示原始异常；请求代次忽略关闭、卸载和重读后的迟到响应，任一读取在途时禁用刷新。面板只展示外部存活与 CLI 历史两个区域，历史不进入 externalAlive 计数，且按钮集合仍只有刷新与关闭。
- 当前实现范围 后端双 provider 只读发现、无参数 Tauri command、独立前端历史只读区、仅只读的 resume preflight 后端 command、`start_session` 外部历史受控恢复入口、external-verified reservation、前端记录选择/只读预检/显式确认/失效重置与正常 `launcher.start` 接线及隔离测试、本任务交接/状态文档；尚未实现 live attach/接管，未宣称已证明任意版本兼容性或外部 CLI 并发竞态。
- 共享资源 无生产数据、真实 CLI 账号、凭据、外部终端或发布资源占用。未经用户显式确认，不写任何外部状态，不启动恢复进程。

## 精确 head GitHub Actions 验收

- 验收代码 head：`c5e353d9c5449b64e176645af21ecfeea264d4c8`。任务仍未合并、未发布。
- `Project quality` run [`53328256119`](https://github.com/SophiaData/AgentTerm/actions/runs/53328256119) 全绿，`changes`、`frontend`、`rust-windows`、`quality (macos-latest)` 均 success。
- 仅 Windows `Build packages` run [`53329540092`](https://github.com/SophiaData/AgentTerm/actions/runs/53329540092) attempt 2 的全部必需 job 成功，包括 `desktop (windows-latest)`、`windows-codex-reference` 与 `windows-data-workbench`。命令态与安装态覆盖包括真实外部 Codex 历史只读发现 → 显式确认 → 受管 resume → 重新发现，以及安装态工作台的 Claude/Codex 路径。attempt 1 的 `windows-data-workbench` Codex 安装态按钮未找到，经同 run `rerun --failed` 后通过；该失败定位为既有探针 flake，未修改断言。发布 job skipped。
- 仅 macOS `Build packages` run [`53342506344`](https://github.com/SophiaData/AgentTerm/actions/runs/53342506344) attempt 2 成功，`desktop (macos-15)` 与 `macos-resource-baseline` 均 success。attempt 1 的 `macos-resource-baseline` 因 `runner_id=0` 未分配被 job timeout 取消，经同 run `rerun --failed` 后成功。发布 job skipped。
- 完整验证由 GitHub Actions 串行执行；本机未运行测试、构建、lint、格式、类型检查或 `git diff --check`。上述验收不等同于已实现 live attach/接管，也不代表已证明任意 CLI 版本兼容性或外部 CLI 并发竞态安全。

## 产品目标

在现有“外部会话只读发现”之外，增加一个独立的“CLI 历史记录”只读视图。历史来源仅限 Claude Code 与 Codex 自己拥有的索引或 rollout 元数据，只抽取完成发现和受控恢复所需的最小身份、规范项目路径、时间与状态信息。接口、内存模型和前端均不读入、保留或返回会话正文、提示词、消息、工具输出、附件或终端内容。

用户可以从历史列表明确选择一个可用记录，在确认界面看到目标 provider、规范项目路径和 session ID。界面必须明确说明此操作会新建一个 AgentTerm 受管会话并调用官方 CLI 原生 resume，不是 attach 或接管现有终端。只有用户显式勾选确认后，才允许通过正常 `start_session` 新建受管会话。刷新列表、打开应用或发现错误都不得自动恢复。

历史元数据只证明“CLI 曾经记录过该会话”，不证明会话当前存活。历史列表中的记录永远不能进入 `externalAlive` 列表。当前存活与 AgentTerm 受管归属只认 OS 进程快照。

## 非目标

- 不实现 live attach、终端接管、向外部终端输入、向外部进程发送信号、停止或杀死外部进程。
- 不自动恢复、后台恢复、启动时恢复或在刷新后恢复最近会话。
- 不从会话正文、消息事件、标题猜测身份、项目、时间或存活状态。
- 不运行 `claude`、`codex`、shell、PowerShell、WMI、`ps`、`lsof` 或任何外部命令来辅助枚举历史。
- 不写 CLI 索引、rollout 文件、项目文件、用户配置、环境变量或其他外部状态。
- 不接受前端传入的任意根目录、provider、命令、参数、环境变量或原始元数据。
- 不把其他 CLI 或 AgentTerm 历史记录伪装成 Claude Code/Codex 外部历史。
- 不在本设计中宣称已经证明 CLI 版本兼容性或并发排他性。

## 源码已定位的复用入口与当前边界

### 存活发现与受管排除

- `src-tauri/src/sessions/external_discovery.rs` 当前提供 `list_external_sessions`，只基于 OS 进程快照返回外部存活 Claude Code/Codex 进程。Windows、Linux 和 macOS 都有进程只读实现，其他平台返回 `platformUnsupported`。
- `ExternalSessionDiscovery.sessions` 只承载 `externalAlive`。现有 `SessionSource::HistoryRecord` 仅用于明确历史记录不属于存活列表，不能被提升为当前外部会话。
- `SessionManager::managed_process_identities` 汇集 Local PTY、ACP 与 daemon 的受管进程根。`external_discovery::classify_managed` 只在 PID 与 OS 启动时间精确一致时排除受管根，并沿已核对启动时间的后代链排除 CLI 后代。
- 任务 86 必须继续复用这套 OS 进程快照、PID 加启动时间核对和受管后代排除逻辑，禁止从元数据推导存活或受管归属。

### CLI 元数据与历史 ID

- `src-tauri/src/sessions/cli_history.rs` 已定位受信任根目录来源，包括 `CLAUDE_CONFIG_DIR`、`CODEX_HOME` 以及用户目录下的 Claude/Codex 默认目录，并提供 `normalize_comparable_path`、Claude 项目目录编码和 Codex rollout 候选收集。
- Codex 现有解析只读取 rollout 第一行的 `session_meta` 元数据，并抽取 `payload.id`、`cwd` 与 `timestamp`。这类仅含身份和项目的元数据可以硬化后复用。
- Claude 现有受管会话补齐逻辑会读取 transcript JSONL 的前若干行以核对 `sessionId` 与 `cwd`。该路径可能触达消息记录，且现有目录遍历没有覆盖本任务要求的完整符号链接、重解析点、重复与越界约束，因此不能直接暴露为本任务的只读历史枚举。
- 若 Claude Code 目标版本没有可安全验证的官方索引或纯元数据入口，该 provider 必须返回固定不可发现原因，不得退回到读取 transcript 正文。

### 受管启动、会话登记与原生恢复

- `src-tauri/src/sessions/mod.rs` 的 `start_session` 负责项目登记校验、会话 reservation、受管 PTY 或 daemon 启动、`SessionRecord` 登记和退出记录。`ProjectStore::with_registered_project` 会先规范化并核对已登记项目。
- `build_tool_launch_args` 已有 resume 分支，`start_session` 已接受恢复模式与明确 CLI session ID。实现前必须核对目标 CLI 版本的官方参数，本文件不把任何具体 resume 参数写成已确认事实。
- `SessionManager::reserve_start` 已通过 `starting` 表、当前存活会话和 AgentTerm 历史记录约束同一 CLI session ID 的并发恢复。`recovery_source_id` 的现有语义专用于 AgentTerm 尚未确认结束的历史记录，任务 86 不应把外部历史直接塞入该字段。
- `src-tauri/src/session_history.rs` 的 `SessionRecord`、`SessionHistory` 和 `is_valid_cli_session_id` 可作为新建受管会话登记、进程身份保存和 ID 校验的复用入口。
- `src-tauri/src/codex_sessions.rs` 连接现有 Codex app-server 并查询或控制本地会话轮次，不属于本任务的只读历史枚举或新建受管 PTY 恢复路径。

### 前端入口

- `src/ExternalSessionsDialog.tsx` 已分别无参数读取 `list_external_sessions` 与 `list_external_session_history`，以“外部存活”和“CLI 历史记录”独立区域展示。历史记录可人工选择，选择只调用只读 `preflight_external_session_resume`；确认框默认未勾选，只有预检通过且用户显式勾选后，才通过 App 传入的现有项目/工具/`launcher.start` 发起受控恢复。刷新、切换记录、snapshot revision 变化、历史错误、面板关闭及项目/工具匹配变化都会重置选择/确认并使旧预检失效；启动使用同步 ref 防双击/重入，控件在途禁用。仍是发现只读，唯一写入是用户显式确认的独立新建受管会话动作。
- `src/terminal/useLauncher.ts` 的 `start` 已通过正常 `start_session` 创建 AgentTerm 会话，并支持恢复所需参数。`App.tsx`、`WorkspaceStartView.tsx` 已有显式恢复 AgentTerm 历史的交互与迟到响应保护，可复用其请求时序和导航 epoch 思路。
- 现有相关测试位于 `src-tauri/src/sessions/external_discovery.rs`、`src/ExternalSessionsDialog.test.tsx`、`src/terminal/useLauncher.test.ts`、`src/App.recovery.test.tsx` 与 `src-tauri/src/sessions/mod.rs`。本机未运行这些测试，完整验证由 GitHub Actions 串行执行。

## 历史发现数据模型

建议使用独立于 `ExternalSessionDiscovery` 的只读历史快照，防止历史项误入存活列表。每条可用历史记录只包含以下最小字段。

- `provider`，仅允许 `claude` 或 `codex`。
- `canonicalProjectPath`，由受信任元数据中的项目路径经平台文件系统规则规范化后得到。
- `sessionId`，按对应 provider 的严格格式校验。
- `startedAt`、`updatedAt`，仅在 CLI 元数据给出可靠数值时返回，否则明确标记不可用。
- `historyState`，固定表示来自 CLI 历史元数据。不得返回 `running`、`managed` 或 `externalAlive`。
- `unavailableReason`，使用固定机器可读原因，不返回原始 OS 错误、命令行、文件正文或环境值。

发现快照还应返回固定 `revision`，它只绑定本次已校验的历史元数据集合与候选身份，不绑定 OS 进程快照时间。任何候选字段、集合或目标项目解析变化都必须使旧 revision 失效。

## 关联规则与失败关闭

- 唯一关联键为 `provider + canonical project path + session ID`。三部分必须全部存在、格式合法且相互一致，禁止仅凭最近修改时间、最近记录或项目目录唯一文件进行猜测。
- provider 根目录只来自后端受信任环境或既有默认规则。显式设置 `CLAUDE_CONFIG_DIR` 或 `CODEX_HOME` 时不回退到其他目录。
- 根目录、项目目录和候选元数据文件必须是预期类型的真实目录或真实文件。发现符号链接、junction、重解析点、规范化后越出已验证根目录、路径长度越界或控制字符时，整次 provider 历史发现失败关闭。
- 所有递归和读取必须有固定上限，至少覆盖目录深度、文件数、单条元数据字节数、字符串长度和候选数量。Codex `session_meta` 首行固定上限为 256 KiB，以容纳真实 CLI 首行内的固定指令元数据（`base_instructions` 等）；仍只读取第一行，不读取第二行或正文。达到或超过任一上限时返回固定不可发现原因，不截断后继续假装完整枚举。
- 任一记录出现缺字段、类型错误、畸形 JSON、未知 schema、非法 session ID、非法项目路径或无法解析的时间时，provider 历史发现失败关闭，不返回混合了正常项与异常项的局部结果。
- 同一 provider 与 session ID 出现多个项目、同一 `provider + project + session ID` 出现多条记录、同一项目出现无法消歧的重复身份，或者索引与 rollout 元数据冲突时，失败关闭。相同重复项也不能静默去重。
- 目标项目必须能映射到恰好一个已登记且当前仍可规范化的项目目录。路径别名、Windows verbatim 前缀、大小写差异、符号链接或重解析点导致映射不唯一时，拒绝恢复，不把字符串前缀相等当作同项目。
- 所有拒绝使用固定错误码和简短中文说明，不把原始路径、OS 错误文本、元数据原文或正文返回前端。

## 存活、冲突与恢复前置条件

历史列表只展示历史元数据。是否允许恢复必须在用户确认后的 preflight 和 `start_session` 启动前重新核对当前状态，不能复用历史列表阶段的存活判断。

### 必须拒绝恢复的冲突

- 同一 provider 与 session ID 存在任一当前外部存活进程。
- 同一 provider 与 session ID 已被 AgentTerm 受管会话、ACP 会话、daemon 会话或正在启动的 reservation 占用。
- 目标项目存在同一 provider 的存活外部进程，但其 session ID 缺失、无效或冲突，导致无法排除它就是待恢复会话。
- OS 进程快照不可用、平台不支持、受管身份不可用、权限不足或父进程与启动时间无法可靠核对。
- 历史候选在发现后发生变化、被删除、变成重复或冲突，或者目标项目登记状态、规范路径与当前可用性发生变化。
- 目标项目不唯一、未登记、已移除、规范路径不一致，或者工作树映射使实际启动目录偏离候选的规范项目路径。
- 传入任意不在固定契约内的 provider、CLI 参数、额外环境变量或路径覆盖。

只要存在一个无法核实的同 provider 占用，就不能假定“没有冲突”。实现必须返回固定阻断原因，并让前端重置确认。

## Resume preflight 只读后端（已实现）

- 新增 Tauri command `preflight_external_session_resume`，仅接受 `provider`、`canonicalProjectPath`、`sessionId` 与 `expectedHistoryRevision` 四个参数；不接受根目录、命令、参数、环境变量、原始元数据、reservation 或 `start_session` 参数。
- 每次调用先只用后端刚重算的历史 collection 完成 provider 唯一可用、snapshot revision 精确、目标 provider/path/session 唯一匹配与 session ID 格式校验。无效或过期输入在触碰前端传入路径对应的项目校验、受管状态和 OS 进程前返回固定拒绝，不回显输入或原始错误。
- 只有历史选择通过后，才把后端记录中的 `canonicalProjectPath` 交给 `ProjectStore` 做登记与规范化校验；项目通过后才读取受管 `list_live`、`starting` pending、未结束 AgentTerm 历史与 OS 外部进程快照。受管 live 与未结束历史保留 `cliSessionId=None` 项，不允许通过过滤未知项放行；pending 只对已有 CLI ID 精确阻断，`None` pending 不猜测。全程不读缓存，不写 reservation、会话记录或文件，不调用外部 CLI，不启动进程，不自动重试。
- 成功响应只回填后端本次重算的 `provider`、`canonicalProjectPath`、`sessionId` 与 `historyRevision`，其中 `provider` 保持历史接口的 `claude` 或 `codex` 字符串。失败响应固定 `canResume=false`，不回显任何输入路径、session ID、revision 或原始错误。
- 只读 preflight 是时间点检查，不代表跨应用排他保证；当前 `start_session` 执行入口已在创建 reservation 时重核 AgentTerm 受管状态，外部 OS 与 CLI 并发竞态仍在。

固定拒绝原因：

- `selectionUnavailable`：provider 不在 `claude`/`codex` 内；目标记录不存在、项目不匹配或 session ID 格式非法。
- `providerUnavailable`：目标 provider 没有历史快照，或历史发现不可用。
- `historyChanged`：provider 快照重复、revision 与预期不一致、记录集合含其他 provider 或目标 session ID 重复。
- `projectUnavailable`：已通过历史选择后才校验，项目未登记或已变化、规范路径为空，或后端记录路径与当前登记规范化路径不一致。
- `sessionStateUnavailable`：已通过选择与项目校验后，受管会话历史、pending 或存活快照读取失败。
- `agentTermManaged`：同 provider 的受管 live 缺失 CLI session ID、与目标 ID 相同或无法证明是不同有效 ID；pending 存在与目标相同的已有 CLI session ID；同 provider 同项目的未结束历史缺失 CLI session ID 或与目标 ID 相同。
- `externalAlive`：同一 provider 与 session ID 命中当前 OS 快照中的外部存活进程。
- `unknownExternalIdentity`：同 provider 外部进程的 session ID 缺失、非法、冲突、类型不是 session ID，或无法排除其身份；异项目未知身份同样保守阻断。
- `externalDiscoveryUnavailable`：OS 进程发现不可用、平台不支持，或受管身份排除不可核实。

已添加同文件隔离测试，覆盖双 provider 成功、错误 revision、provider 不可用、记录不存在或重复、项目未登记或路径变化、受管 live/pending/未结束历史冲突、缺失 CLI session ID 的 live 与同项目未结束历史阻断、可证明不同有效 CLI ID 的 live 不冲突、`None` pending 不猜测、外部精确冲突与可验证的不同 session ID、未知或无效外部身份、异项目未知身份保守拒绝、跨 provider 不冲突、外部发现不可用、失败不回显输入 sentinel，以及 preflight 不修改输入或 `SessionManager` 状态且不创建历史文件。装配边界测试使用局部 `Cell` 闭包断言无效 provider/revision/selection 不调用项目校验、受管读取和外部发现；有效选择时确认项目访问只收到后端记录中的规范路径。测试不使用线程全局注入，不触碰真实 OS 进程或 CLI。

前端回归覆盖默认未勾选、选择只调用 preflight 不调用 start、预检拒绝不可确认、启动载荷携带准确 `externalHistoryRevision` 且不传禁止字段、仅启动一次并在途禁用、未登记项目/未匹配已安装工具 fail-closed、刷新/切换/revision/error/close 重置且旧响应不能触发启动，以及 App 通过现有 launcher 增加新标签的装配路径。测试夹具均为合成路径与合成 revision，不读取本机私有路径、真实 CLI 或凭据。

## 后端受控恢复执行入口（已实现，已通过精确 head GitHub Actions 验收）

- `start_session` 在现有参数末尾新增可选 `external_history_revision`，前端未来以 `externalHistoryRevision` 传入。省略时继续走原普通启动与 `reserve_start` 路径；只有该参数存在才进入外部历史恢复模式。
- 外部模式先要求 `resume=true`、明确 `cli_session_id`、provider 由受控 `tool_id` 仅取 `claude`/`codex`，并拒绝 `recovery_source_id`、`worktree_id` 与 `model_override`。参数组合校验和本次只读 preflight 均完成后，才进入原有 `with_registered_project` 授权及启动流程；preflight 不是可信任标记，历史身份、revision、项目与运行状态全部由本次 preflight 重算。
- preflight `canResume` 不为 true 时返回固定拒绝，不创建 reservation、不签发启动能力、不启动 CLI。预占阶段新增仅供本模块调用的 external-verified 路径，由 `start_session` 外部模式使用；普通模式绝不调用该路径。
- 普通与外部验证预占复用同一核心检查：重新检查 `starting` pending、Local PTY/ACP/daemon 存活会话、同 provider 与 CLI session ID 的未结束 AgentTerm 历史；pending 无 provider 元数据时仍按相同 CLI ID 保守阻断，`None` pending 不猜测。VerifiedExternalHistory 对同 provider 任一 live 的缺失或非法 CLI ID 固定按受管存活冲突拒绝，对同 provider、同规范化项目的未结束历史缺失或非法 ID 也固定拒绝；精确同 ID、不同 provider 与不同有效 ID 规则保持，普通 AgentTermHistory 路径沿用原行为。外部历史没有匹配 AgentTerm 历史时才可签发 reservation；已有已完成 AgentTerm 历史继续调用原 `session_recovery_gate`，任一未结束记录继续拒绝。
- reservation 成功后完全复用现有 daemon/local 启动、参数构造、工具安全选项、MCP/调度 bridge、`SessionRecord` 登记、事件和失败清理；外部模式实际启动目录固定为项目自身目录。Claude/Codex 仍分别只生成 `--resume <精确 id>` / `resume <精确 id>`，不新增 `--last`、任意用户参数或模型覆盖。失败只依赖现有新建受管子进程/daemon 清理，不触碰原外部终端或进程。
- 已添加隔离单元测试，覆盖普通 resume 缺少 AgentTerm 历史仍拒绝、外部验证预占在无历史时允许、pending/精确 live/未结束历史阻断、已完成历史复走原门禁、其他 provider 与不同 session 不误伤、外部模式全部非法参数组合，以及 preflight 拒绝时不进入 reservation/CLI 启动后续闭包。测试不读取真实 CLI 历史、不调用外部进程、不真实 spawn。
- 预占只在 AgentTerm 进程内提供基于当前快照的排他约束；外部 OS 发现与 preflight 是时间点检查，外部 CLI 或另一应用仍可能在重核后并发恢复同一 session。本实现不宣称跨应用原子排他，保持 TOCTOU 说明。

## 显式确认与受控原生恢复流程

1. 用户打开外部会话面板，历史区只读列出通过全部校验的 CLI 历史记录。打开、刷新或发现成功都不调用 `start_session`。
2. 用户明确选择一条历史记录。界面显示 provider、规范项目路径、session ID、可用时间与“新建 AgentTerm 受管会话并调用官方 CLI 原生 resume”的说明，同时明确这不是接管现有终端或外部进程。
3. 用户显式勾选确认框。确认框默认不勾选，按钮在未勾选或请求在途时禁用。
4. 用户提交后，通过正常 `start_session` 新建一个全新的 AgentTerm session ID。后端在接受请求时重新枚举受信任元数据并核对历史 revision，再抓取当前 OS 进程快照、受管进程身份、AgentTerm pending reservation 与目标项目登记状态。
5. 仅当历史身份仍唯一、目标项目仍唯一且无任一存活或不确定占用时，后端才创建 AgentTerm reservation，构建官方 CLI 原生 resume 调用，并在候选的规范项目目录启动全新的 AgentTerm 受管 PTY 或既有受管 daemon 会话。
6. 启动成功后，`SessionRecord` 记录新的 AgentTerm session ID、provider、规范项目路径、目标 CLI session ID、OS PID 与启动身份。之后该新进程由既有 `managed_process_identities` 路径识别并从外部存活列表中排除。
7. 新受管会话显示为正常 AgentTerm 终端标签。旧外部终端、外部进程和 CLI 历史文件保持不变。

外部历史恢复模式必须与 AgentTerm `recovery_source_id` 语义分离。当前 `start_session` 以可选 `externalHistoryRevision` 标识外部历史恢复请求，后端重新验证全部身份与当前快照，不接受前端伪造的“已验证”标记，也不让外部历史复用 AgentTerm 未结束记录的确认路径。

## 失败清理与无副作用

- 历史枚举和 preflight 必须纯只读。不得创建目录、锁文件、缓存、任务记录、会话记录或临时 CLI 文件，不得调用外部 CLI，不得修改文件时间或外部状态。
- 用户确认前不得创建 AgentTerm session、`SessionRecord` 或 reservation。
- 项目校验、元数据复核、OS 快照或冲突检查失败时，不启动进程，不写会话记录，不留下 pending reservation。
- 新进程启动失败时，只清理本次新建的 AgentTerm 子进程树或 daemon 会话，撤销本次签发的调度或 MCP 能力，移除本次 pending 状态。不得向原外部进程发送信号。
- 新进程已启动但受管登记、PID 加启动时间采集或会话历史写入失败时，必须按同一范围清理本次新建会话，不留下半会话、孤儿标签或幽灵历史。若无法确认清理完成，返回固定“清理待核实”错误并保留可审计恢复入口，不能伪装成功。
- 重复点击、并发请求、迟到响应、面板关闭或切换选择时，旧请求结果不得创建新会话，也不得覆盖当前 UI 状态。

## UI 与确认重置

- “外部存活”区继续只提供刷新和关闭，不增加 attach、输入、resume 或停止入口。
- “CLI 历史记录”区只展示最小元数据。缺少可选时间时显示固定不可用原因，不显示正文、摘要、标题猜测或最近消息。
- 确认界面必须明确标注“新建受管恢复，不是接管”，并显示当前 provider、规范项目路径和 session ID。
- 选择不同记录、provider、目标项目或 session ID 时重置确认。
- 历史 `revision` 变化、项目登记变化、刷新、错误、关闭并重新打开面板、请求失败或迟到响应时重置确认。
- 请求在途时锁定重复提交。一个确认只允许发起一次 `start_session`，不自动重试，不自动重发。
- 恢复成功后只保留新建的 AgentTerm 受管会话，历史列表不新增或修改外部记录。

## 验收计划

下列项目保留为验收范围和边界；GitHub Actions 已覆盖的部分见上方精确 head 验收记录，未被覆盖的平台、版本和竞态不能视为已经通过。

### 正常枚举

- 使用隔离临时目录和合成 Claude 索引/元数据与 Codex `session_meta` rollout，准确返回 provider、规范项目路径、session ID、可靠时间和固定历史状态。
- 响应和序列化结果不含任何正文、提示词、消息、工具输出、附件、完整命令行或环境变量 sentinel。
- 结果排序稳定，重复刷新不依赖文件系统遍历顺序。
- 数量、深度、单条读取字节和字段长度在上限内正常返回，超过上限失败关闭。

### 拒绝访问与路径安全

- 根目录不存在、不可读、权限拒绝、根类型错误或显式覆盖目录不可用时，返回固定不可发现原因，且不回退到其他根。
- 根、子目录或候选文件是符号链接、junction 或重解析点，或规范化后越出受信任根时，失败关闭且不跟随打开。
- 畸形 JSON、缺字段、类型错误、未知 schema、控制字符、非法 session ID、非法绝对路径与路径映射冲突均失败关闭。
- 单条元数据超长、文件过多、目录过深、路径过长或扫描超限时失败关闭，不返回截断结果。

### 重复、冲突与受管排除

- 同一 provider 与 session ID 对应多个项目，或同一 `provider + canonical project path + session ID` 出现重复记录，包括完全相同的重复项，均失败关闭。
- 索引与 rollout 元数据字段冲突、目标项目解析到多个已登记项目或规范路径不唯一时，拒绝恢复。
- Local PTY、ACP、daemon 根及其核对过的 CLI 后代继续被 `managed_process_identities` 排除出外部存活列表。
- PID 复用、启动时间缺失或不一致时不得错误隐藏外部进程，也不得据此放行恢复。
- 同一 provider 与 session ID 存在外部存活、受管存活或 pending reservation 时，`start_session` 必须拒绝。
- 目标项目存在同一 provider 但 session ID 不可核实的存活进程时，必须按不确定占用拒绝。

### 历史非存活与无预览写入

- 只有历史元数据时，该记录不出现在 `externalAlive`，不标记为运行中。
- OS 进程消失或文件仍旧存在时，历史记录仍只表示历史，当前冲突状态以最新 OS 快照为准。
- 历史枚举、刷新和 preflight 不创建或修改任何文件，不新增 AgentTerm `SessionRecord`，不创建进程，不调用外部 CLI，不修改 CLI 索引或 rollout。

### 显式确认、preflight 与 UI 重置

- 未勾选确认时无法提交，界面文案明确“新建受管恢复，不是接管”。
- 切换记录、provider、目标项目或 session ID，或者 revision、刷新、错误、面板重开变化时，确认立即重置。
- 发现到确认之间出现元数据变化、重复、项目登记变化、OS 快照不可用或任一存活占用时，`start_session` 在启动前拒绝，UI 重置确认并显示固定原因。
- 并发点击只产生一次 `start_session`，迟到响应不打开新会话，不在关闭面板后修改状态。
- 现有外部存活区的操作仍只有刷新与关闭，不出现 attach、输入、resume 或停止按钮。

### 原生 resume 参数与成功启动

- 实现前先核对 Claude Code 2.1.358 与 Codex 0.180.0 官方参数，不能凭记忆。测试只断言核对后的固定参数、候选规范项目 cwd 与精确 session ID，拒绝任意附加参数或环境覆盖。
- 成功确认后生成新的 AgentTerm session ID 和新的受管进程，并在 `SessionRecord` 中记录 provider、项目、CLI session ID、PID 与启动身份。
- 新受管进程随后可被 OS 进程快照识别为 AgentTerm 受管并排除。任何测试都不得向真实外部终端输入、attach 或停止真实外部进程。

### 失败清理

- 项目校验失败、preflight 失败、参数核对失败、spawn 失败、会话登记失败或历史写入失败时，不留下 pending reservation、终端标签、存活表项或半条 `SessionRecord`。
- 仅允许清理本次新建的 AgentTerm 子进程树或 daemon 会话，并撤销本次签发的调度与 MCP 能力。不得触碰原外部进程。
- 清理结果无法确认时显示固定待核实错误，不能宣称恢复成功或已清理。

## 待核实项与未解决风险

- 固定 resume 参数与历史元数据已按目标版本实现，但任意其他 CLI 版本、官方历史索引/元数据字段或状态语义变化仍未验证。
- 跨应用无法原子阻止外部 CLI 同时 resume 同一 session。AgentTerm 只能在自身 `start_session` 内持有 pending reservation 并立刻重核，外部终端或另一 CLI 进程仍可能在我方重核后并发打开同一会话。该竞态本设计未解决，界面与文档不得宣称已接管或已实现排他保证。
- Claude Code 与 Codex 是否对同一 session ID 的并发 resume 提供官方锁或拒绝语义尚待核实。若没有，AgentTerm 无法仅靠只读发现证明外部独占。
- 元数据读取与打开之间仍存在文件系统竞态。现有实现不能保证所有平台都能原子固定同一文件对象，Windows、Linux 和 macOS 上的句柄校验、重解析点识别、ACL 与 TOCTOU 防护仍未全量验证。
- 各平台路径等价规则尚未完全统一。Windows 大小写、verbatim 前缀、junction 与 8.3 名称，macOS 大小写敏感/不敏感卷，Linux bind mount 与 mount namespace 都可能影响“规范项目路径”唯一性，需要平台专项验收。
- OS 进程快照可能因权限、受保护进程、容器 namespace、PID 复用精度或进程瞬时退出而不完整。快照不可完整核实时必须阻断恢复，但“何时算完整”仍需分平台明确。
- 本机 PTY、ACP 与 daemon 会话的进程身份登记和失败清理路径不同；当前复用既有路径，尚未证明任意失败场景下 spawn 与登记原子一致或清理均可证明完成。
- `is_valid_cli_session_id` 当前规则是否覆盖目标 CLI 版本的全部合法 session ID 尚未核实。扩大格式前必须有版本化契约与负向测试，不能放宽到任意字符串。
- 真实 CLI 账号、真实用户仓库和任意版本安装态历史数据未全面覆盖。现有 Windows 验收覆盖真实外部 Codex 历史只读发现 → 显式确认 → 受管 resume → 重新发现，以及安装态工作台 Claude/Codex 路径，但不代表任意 CLI 版本或任意平台全面兼容。真实 Codex 0.180.0 安装态探针已生成合法 rollout，并确认其首行 `session_meta` 因较大的 `base_instructions` 超过旧 16 KiB 上限；当前固定首行上限为 256 KiB。
- 当前已完成双 provider 只读发现、前端 CLI 历史只读区、只读 resume preflight 后端、`start_session` 后端受控恢复执行入口与前端显式确认/launcher 装配，并已通过精确代码 head `c5e353d9c5449b64e176645af21ecfeea264d4c8` 的 GitHub Actions 验收。尚未实现 live attach/接管，也未证明任意版本兼容性或外部 CLI 并发竞态；README 不宣称 UI 已发布。本机未运行测试、构建、lint、格式、类型检查或 `git diff --check`；上述未决边界均不能写成已经解决。
