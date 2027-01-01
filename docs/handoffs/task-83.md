# 任务 83：macOS 外部会话只读发现

- 负责人：高廷凯 / 任务 83 执行代理
- 工作树：任务 83 独立 worktree（文档不记录本机绝对路径）
- 分支：`feat/task83-macos-external-discovery-20270101`
- 基线：`origin/main` `8f02e5d8ce43e3990723a857000063d6827d7a1d`（任务 82 / PR #266 合并后）
- 状态：[PR #267](https://github.com/SophiaData/AgentTerm/pull/267) 已合入 `main`、未发布。最终 head 为 `f13321b95020f6ec9075f9f58cc2279e30bbebf8`，合并提交为 `9dd621bdeaac5de64af536423df16567fd109677`；精确代码 head 为 `c31c41c689d4f561203546c7ab632c689cf8de7b`，打包验证 head 为 `dad922413fd290e7428268c780b9b57b947b04d7`，后续文档提交只补充记录，不改变代码实现或其绑定关系。
- 修改范围：`src-tauri/src/sessions/external_discovery.rs`、`src-tauri/src/resource_usage.rs`、`src-tauri/src/resource_usage/platform.rs`、任务 83 交接、任务台账、测试记录、任务日志、更新日志、README、PRD 与架构说明。
- 边界：只补齐 macOS 只读进程发现；不接管外部会话，不读取 CLI 历史或 rollout 元数据，不启动外部命令，不修改外部进程或配置，不降低既有 Windows/Linux 的失败关闭规则。
- 验证状态：本机仅进行源码阅读、编辑和 diff 审查，未运行测试、构建、lint、格式或类型检查，也未安装或打包；本地审查输出不作为验证证据。完整验证使用独立 PR 精确代码 head 的 GitHub Actions。

## 问题

任务 77 的外部会话只读发现把 macOS 固定标记为 `platformUnsupported`。macOS arm64 质量门和未签名预览包已由任务 82 恢复，但本机外部 Claude Code / Codex 进程仍无法在只读面板中展示。

## 实现

1. `discover_from_parts` 仅对真正的未实现平台返回 `platformUnsupported`，允许 `macOs` 进入既有分类、受管排除和固定原因组装流程。
2. macOS 平台模块只使用系统进程 API，不启动任何外部命令：
   - `proc_listallpids` 枚举进程；返回数量达到缓冲区上限时整体 `processLimitExceeded`，不静默截断。
   - `proc_pidinfo(PROC_PIDTBSDINFO)` 读取 PID、父 PID、启动时间和状态，跳过僵尸进程。
   - `proc_pidpath` 读取可执行路径并仅保留文件名，失败时回退 `pbi_name`/`pbi_comm`。
   - 只对 Claude Code / Codex / Node 等候选进程，使用 `proc_pidinfo(PROC_PIDVNODEPATHINFO)` 读取 cwd，并使用 `sysctl(KERN_PROCARGS2)` 读取、解析 `argv`。
3. `KERN_PROCARGS2` 解析严格按 `argc` 和有界参数区读取；截断、非 UTF-8、控制字符、参数数量不符时返回 `None`，由既有逻辑降级为 `commandLineUnavailable`，不猜测会话标识。
4. macOS `resource_usage::process_birth` 改为直接读取 `PROC_PIDTBSDINFO`，与外部快照共用 `macos_process_started_at_ms` 毫秒换算，不再因额外的 `PROC_PIDTASKINFO` 失败而丢失受管身份。已沿 `SessionManager::managed_process_identities()` 核对：本地 PTY 与 ACP 在启动时保存 `process_birth(child_pid)`，daemon 在发现时调用 `process_birth(pid)` 并要求不晚于会话创建时间；PID 复用或启动时间缺失仍不隐藏进程，不伪造时间。
5. 复用现有候选过滤、显式会话 ID 提取、父链校验、受管根及后代排除、确定性排序和固定不可用原因；不新增终端窗口/pane 猜测，仍返回 `terminalNotReliablyDiscoverable`。
6. 新增 macOS 平台解析回归、真实子进程 `process_birth` 与外部快照启动时间一致性回归，以及 `MacOs` 分类/受管排除回归，测试不启动真实 Claude Code 或 Codex。

## 保持不变

- 外部会话发现只读，不提供 attach、输入、resume、停止、终止或配置写入入口。
- 完整命令行、环境变量、凭据、令牌、终端输出不序列化、不写日志。
- 历史记录与 rollout 元数据绝不作为当前存活证据。
- PID 与启动时间无法精确核对时不隐藏外部进程；字段缺失、权限不足和解析失败按固定原因失败关闭。
- Windows/Linux 现有行为与前端只读面板不变。

## 验证

- 本机仅做源码阅读、编辑和 diff 审查，未运行测试、构建、lint、格式或类型检查，未安装或打包；本地审查输出不作为验证证据。
- 精确代码 head `c31c41c689d4f561203546c7ab632c689cf8de7b` 的 [Project quality run `53178657356`](https://github.com/SophiaData/AgentTerm/actions/runs/53178657356) 全绿：`changes`、`frontend`、`rust-windows` 与 `quality (macos-latest)` 全部成功，macOS job 实际执行。
- macOS job 的 Rust workspace checks 通过，`agentterm` lib 为 `640 passed; 0 failed; 8 ignored`；新增的 `managed_process_birth_matches_external_snapshot_start_time` 与 `macos_process_snapshot_is_available_and_keeps_managed_exclusions` 均明确通过；同 job 的真实 macOS CLI steering/session resume 验收通过。
- 最终文档验证 head `dad922413fd290e7428268c780b9b57b947b04d7` 的 [Project quality run `53180890089`](https://github.com/SophiaData/AgentTerm/actions/runs/53180890089) 全绿，`quality (macos-latest)` 实际执行通过；该 head 相对精确代码 head 仅增加文档。
- 同 head 的仅 macOS [Build packages run `53182374068`](https://github.com/SophiaData/AgentTerm/actions/runs/53182374068) 最终全绿（attempt 2）：`desktop (macos-latest)` 与 `tui (macos-latest)` 均成功，Windows、npm 与发布 job 均 skipped。首次 `desktop (macos-latest)` 未分配到 runner、排队 15 分钟后被取消，同 run attempt 2 重跑成功；未修改代码、超时或断言，也未发布。
- 尚未在真实 Apple Silicon 设备上核实受保护进程、系统权限差异及真实安装态外部 CLI 字段可用性；不宣称完成终端窗口/pane 映射。

## 待核实项

- macOS 受 SIP、权限或进程状态限制时，cwd/命令行读取失败应返回固定原因；真实设备字段可用性仍需后续人工核实。
- macOS 与 Windows 一样，当前不读取 CLI rollout 元数据，只接受命令行显式且无冲突的会话 ID。
- 真实 Claude Code / Codex 登录账号和外部终端中的进程不由本任务启动或接管。
