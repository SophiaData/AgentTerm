# 外部会话只读发现（任务 77）

- 状态：独立 [PR #260](https://github.com/SophiaData/AgentTerm/pull/260) 未合并、未发布；本任务不自行合并或发布。
- 精确代码 head：`858ff66256c5f047805891ed1207ea7ad5412690`；其下的 Project quality 与 Windows Build packages 验证证据见“验证证据与主审结论”。
- 负责人：执行代理负责隔离工作树实现、测试源码、文档、提交、推送与创建 PR；主会话负责规划、审查和合并决策。
- 分支与基线：`feat/task77-external-session-discovery-20261231`，基于 `origin/main` `f29d7a8d84263088cae8da128f70d7c835ee6e7`（任务 76 / PR #259 已合入）。
- 修改前备份：`backups/task77-external-session-discovery-20261231/`，不提交。
- 共享资源：只操作本任务工作树；不操作其他 checkout、真实 CLI 账号、Cookie、Token、生产数据或 macOS。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。

## 范围

1. 新增桌面后端只读命令 `list_external_sessions`，返回本机当前存活的 Claude Code / Codex 进程候选及字段可用性。
2. 只读取进程/OS API；会话标识仅从显式命令行参数提取，不读取 CLI 历史或 rollout 元数据。Windows 优先：Win32 ToolHelp（含 `szExeFile`）、进程时间、`NtQueryInformationProcess`、`Toolhelp32ReadProcessMemory` 与 `CommandLineToArgvW`；Linux 为 `/proc` best-effort；其它 Unix 明确返回平台不支持。发现过程不启动 `powershell`、`cmd`、`wmic`、`lsof`、`tasklist`、`ps` 或任何外部命令。
3. 通过 `SessionManager` 当前持有的真实进程身份排除 AgentTerm 自有的本地 PTY、ACP 与 daemon 会话：根进程使用 PID + 启动时间（或 daemon 会话 PID + 经会话时间校验的操作系统启动时间），并沿已核对的父子链覆盖 CLI 后代，禁止只按单个 PID 排除。
4. 最小前端只读入口在任何工作区状态均可从侧栏打开，展示与刷新外部会话，不提供 attach、接管、输入、resume、停止或配置文件入口。
5. 只修改本地源码、测试源码与任务文档；不启动或接管外部 CLI。

## 硬边界

- 只读：不发送信号、不打开可写进程句柄、不写入外部进程或 CLI 配置、不修改历史/rollout 文件。
- 不运行外部命令：进程发现只使用进程/OS API 或直接读取 `/proc`；不调用 shell、PowerShell、WMI 命令行、`tasklist`、`wmic`、`ps`、`lsof`。
- 不接管：列表仅供查看；没有 attach、输入、resume、interrupt、stop、kill 或外部会话 register 命令。
- 不记录敏感数据：不返回或记录完整命令行、环境变量、令牌、Cookie、会话正文或终端输出；显式 CLI 会话 ID 仅从已验证的命令行参数提取，完整命令行只在内存中解析后丢弃。
- 不把历史当存活证据：CLI 历史、rollout 全局列表或“最近一次会话”不能证明某进程正在运行，不能据此绑定当前进程。
- 不猜测未知字段：权限不足、PID 复用、无可验证父子关系、无显式会话 ID、显式 ID 冲突或时间近似时，字段设为不可发现并返回固定原因。

## 数据模型

`ExternalSessionDiscovery`：

- `capturedAtMs`：本次只读快照时间。
- `platform`：`windows` / `linux` / `macOs` / `unsupported`。
- `available` 与 `unavailableReason`：整体发现是否可用及固定原因。
- `sessions`：当前外部存活会话，来源固定为 `externalAlive`，按启动时间、PID、工具与可执行文件名稳定排序。
- `excludedManaged`：本次识别并排除的 AgentTerm 受管进程根，以 `runtime` 区分 `localPty`、`acp`、`daemon`，`source` 固定为 `agentTermManaged`，不进入外部会话列表。

每个外部会话至少包含：

- `pid`、`toolId`（`claude` / `codex`）、`executable`（仅文件名）。
- `cwd`；无法可靠读取时为空并带固定 `cwdUnavailableReason`。
- `parentPid`、`parentStartedAtMs`、`parentRelationshipVerified`；缺失父进程、时间倒置或无法核对时标记未验证并带固定原因。
- `terminalWindow` / `terminalSession`；当前 OS API 不能可靠给出时为空并固定返回 `terminalNotReliablyDiscoverable`。
- `startedAtMs`；缺失时带固定原因。
- `sessionIdentifier`：仅从合法且无冲突的显式命令行参数提取，当前固定返回 `kind=sessionId`、`source=commandLineExplicit`；`rolloutId` 与 `cliMetadataUnique` 仅保留在枚举中，当前不读取 CLI 元数据也不产生对应值。
- `source`：`externalAlive`；历史记录使用既有历史入口，绝不出现在本列表中。

受管排除项 `ManagedSessionExclusion` 以 `runtime` 区分本地 PTY / ACP / daemon，包含内部会话 ID、工具、PID 与启动时间；仅记录启动身份已精确核对并实际排除的根，未核对者不列入也不隐藏，不暴露终端内容或完整命令行。

## 可靠关联规则

1. **父进程关系**：父 PID 必须存在于同一进程快照，父进程启动时间不晚于子进程，且 PID 不同；否则 `parentRelationshipVerified=false`。父链任一步不可核对时不能证明受管归属。
2. **AgentTerm 受管排除**：本地 PTY 与 ACP 使用启动时记录的根 PID + 操作系统启动时间；daemon 使用当前会话 PID + 当前操作系统启动时间，并要求该启动时间不晚于 daemon 记录的会话创建时间、且未被复用为新会话。根进程只有 PID 与操作系统启动时间均存在且完全一致时才排除；任一缺失或已知不一致都不排除该根，避免把 PID 复用后的新外部进程隐藏。后代遍历只从已验证根开始，每级父/子启动时间都必须存在且子不早于父，否则该节点及其后续分支不得标记为受管。
3. **CLI 会话标识**：仅接受命令行显式 ID（Claude `--resume` / `-r` / `--session-id`；Codex `resume`）并校验格式。冲突、缺失或非法值一律不绑定。当前不读取 CLI rollout 元数据或历史文件，因此不返回 rollout 标识，也不取最新文件。
4. **历史记录**：既有 `session_history` 历史记录只保留在历史入口，不能提升为 `externalAlive`，也不能作为绑定外部进程的候选来源。
5. **刷新语义**：每次刷新都重新读取进程快照，不缓存旧 PID；已退出进程不会残留，多个结果使用确定性排序。

## 验证证据与主审结论

以下验证均绑定精确代码 head `858ff66256c5f047805891ed1207ea7ad5412690`：

- Project quality：[run 52906160882](https://github.com/SophiaData/AgentTerm/actions/runs/52906160882) 完整成功，覆盖 frontend、Windows Rust 629 项测试、真实 CLI 与 HTTPS/远程验收。
- Build packages：[run 52907832690](https://github.com/SophiaData/AgentTerm/actions/runs/52907832690) 完整成功，5 个 job 全部通过，仅使用 `windows-latest`；未运行 `tui`、`publish-prerelease`、`publish-npm` job，对应 dispatch 参数为 `platform=windows`、`include_tui=false`、`publish_prerelease=false`、`publish_npm=false`。
- 当前主审结论：任务 77 的代码质量门禁与 Windows 打包验收已通过；[PR #260](https://github.com/SophiaData/AgentTerm/pull/260) 仍未合并、未发布，后续合入决策不属于本任务。
- 尚未完成的核实：真实安装态下的 Windows Terminal、沙箱/提权进程和跨用户进程字段可用性仍待人工核实；当前不宣称完成终端窗口与会话映射。
- rollout 限制：当前不读取 CLI rollout 元数据或历史文件，只接受命令行中显式且无冲突的会话 ID；没有显式 ID 的交互会话仍为不可发现。

## 待核实项

- Windows 非本地终端/窗口句柄与 Windows Terminal pane 标识当前没有稳定只读 API 映射，本轮固定 fail-closed 为不可发现；真实 Windows Terminal、Windows 沙箱/提权进程和跨用户进程的字段可用性仍需在真实安装态核实。
- Windows 进程 PEB 读取可能因权限、保护进程或架构限制失败；此类进程的 cwd/命令行/会话标识返回固定不可发现原因，不尝试提权或调用外部命令补齐。
- Linux `/proc` 仅 best-effort；macOS 本轮不伪造进程枚举结果，明确平台不支持。
- CLI 新建交互会话通常只在启动后才生成 session ID，命令行没有显式 ID 时会话标识保持不可发现；当前不读取 CLI 元数据，不能以“最新 rollout”猜测绑定。
- GitHub Actions 与 Windows 打包已在上文按精确 head 验证；真实 Claude Code / Codex 在线账号与真实安装态 Windows Terminal 会话仍待后续人工核实。

## 验收

- `list_external_sessions` 仅使用只读 API/文件读取，不创建子进程，不包含任何外部状态写入命令。
- 测试使用可注入进程快照与受管身份，不实际启动 Claude Code / Codex。
- 覆盖本地 PTY、ACP、daemon 根及其 CLI 后代均被分类为受管并排除；根或后代启动时间缺失、后代启动时间倒置、PID 复用、缺父进程、无显式 ID、冲突显式 ID、权限失败和不可用平台均按固定原因失败关闭且不隐藏外部进程。
- 外部会话按确定性排序；刷新快照不含已退出进程。
- 前端在已有项目和运行会话状态下仍可从侧栏打开只读面板，只能刷新，没有任何 attach/输入/停止/resume 控件。
- README、PRD、架构、测试记录、任务台账、任务日志、CHANGELOG 与本文口径一致；本机不运行任何测试、构建、lint、格式或检查命令。
