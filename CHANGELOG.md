# 更新日志

> 给老板看的白话流水账：每完成一个功能记一条，新条目在最上面。

## 未发布：GitHub Issue 只读接入与来源绑定（任务 85，PR 待创建）

- 工作台可以从本机既有 GitHub CLI 只读预览单个 `github.com` Issue；用户填好本地项目、目标、负责人、工作范围和已有交付目录并显式确认后，才会导入为本地排障计划草稿。不会评论、关闭、改标签/assignee、建 PR、检出代码或写回 GitHub。
- 后端只接受规范 `owner/repo#number` 或无 shell 固定 GET；响应按 GitHub 返回的仓库规范大小写修正引用，严格核对 Issue 身份和规范地址，拒绝 Pull Request、重定向、额外路径、编码、其他 host 和身份不一致。超时、输出上限、stderr 分类和脱敏都在落盘前收口，不保存原始输出、环境、命令行或凭据。
- 任务来源升级为 Teambition/GitHub 联合模型，旧 Teambition 文档的字段顺序、序列化字节和来源哈希保持不变。GitHub 来源把内容摘要绑定到规范化上游快照，把任务身份绑定到固定 host 与不可变 `node_id`，重命名不会伪造第二个来源；Issue 文本按不可信内容处理控制字符、隐藏/双向字符、危险链接和明显凭据样式。
- 预览不写账本或文档；确认时重新 GET 并核对摘要后才进入锁和账本。文档落盘失败只精确回滚本次新建、未派发的占用，不覆盖或删除旧文档；回滚失败保留可发现、可取消的占用并明确提示。
- 前端、任务卡与历史共用只读来源展示，明确“只读来源，不作为指令或外部授权”；Issue 标题和正文不会自动填入目标或工作范围。完整验证只由精确 head 的 GitHub Actions 完成，本机未运行测试、构建、lint、格式、类型检查、打包或 `git diff --check`；真实 GitHub 账号和 Windows 原生工作台入口验收不在本轮合成夹具范围内。

## 未发布：安装态资源基线与成本可见验收（任务 84，PR #268 进行中）

- 新增共享安装态资源采样与预算校验：分别记录工作台、内置 daemon、Agent 子进程和总计的冷启动、RSS、累计 CPU、存储峰值/增长与退出残留，所有缺失身份、越界、不可读指标和退出残留均失败关闭。
- 补上 macOS 安装态 DMG/app 资源探针，通过包内 daemon 的 `pty/start` 启动真实官方 Claude Code CLI 并走交互式回环请求；Windows 复用既有安装态文件引用与审批流程接入机器可读 JSON、退出身份核验和预算评估。
- 稳定 Windows PTY Job 回归夹具：去掉 PowerShell 冷启动链，由同一测试二进制的 `#[ignore]` helper 原子写 PID 后休眠；原 Job 归属、root 退出后存活与 Job 关闭后死亡断言及等待阈值保持不变，生产 Job 逻辑未改。
- 用 GitHub-hosted runner 的真实样本冻结 `scripts/resource-budgets.json`：Windows run `53214712134` 与 macOS run `53218654816`；冷启动、RSS、CPU、appData/cliProfile 与日志增长均留 hosted-runner 头部余量，退出残留上限固定为 0。本次回填前的精确代码 head `7b0299c8ce75a8818d3b6401a30a34566aa82180` 已依次通过 `Project quality`（run `53221315299` attempt 2）、仅 Windows `Build packages`（run `53224246218`）与仅 macOS `Build packages`（run `53226729237`）；两平台 artifact 均评估为 `pass/calibrated`、20 checks/0 failed、退出残留 0。最终 PR head 的精确门禁以 PR #268 当前 checks 为准，完整证据见[任务 84 交接](docs/handoffs/task-84.md)。
- 仅代表 GitHub-hosted 隔离安装环境，不代表真实 Apple Silicon 设备、Windows 真实桌面、长时运行或正式签名/公证/升级验收；PR #268 未合并、未发布。

## 未发布：macOS arm64 GitHub Actions 产品验收恢复（任务 82，PR #266 已合入、未发布）

- 恢复 macOS arm64 质量门。修复 macOS Clippy 多余返回、测试临时目录和宿主机绝对路径夹具、macOS 僵尸进程组探测返回 `EPERM` 时的停止确认，以及 LibreSSL 下临时 CA 扩展生成。生产路径安全校验、进程树停止确认和 HTTPS 主机名/证书校验都没有放宽。
- 精确代码 head `56939529bfa92cd0ce7f8719e62baf105848558b` 的 [Project quality run `53166986196`](https://github.com/SophiaData/AgentTerm/actions/runs/53166986196) 全绿，`quality (macos-latest)` 实际执行并通过 Rust 全量回归、真实 Claude CLI 与 HTTPS 控制面验收。
- 同 head 的仅 macOS [Build packages run `53168771521`](https://github.com/SophiaData/AgentTerm/actions/runs/53168771521) 成功生成并上传未签名 `darwin-aarch64-dmg` 与 `agentterm-macos-arm64` 产物，完成内置 daemon、两页 PDF 预览、真实 macOS CLI PTY 和退出清理验收。Windows、npm 与发布 job 均跳过。
- 当前只证明 GitHub Actions 隔离 macOS arm64 runner 上的未签名预览包构建与产品验收。真实 Apple Silicon 用户设备、Developer ID 签名、公证和正式安装/升级仍未完成。PR #266 已合入 `main`（merge `8f02e5d8ce43e3990723a857000063d6827d7a1d`，最终 head `8be844c7bf11bac4921bb1bbc2ced33fe33bb520`），未发布；完整证据见[任务 82 交接](docs/handoffs/task-82.md)。

## 未发布：macOS 外部会话只读发现（任务 83，PR #267 已合入）

- 将外部会话只读发现从 Windows/Linux 补齐到 macOS，使用本机 `proc_*` 与 `sysctl(KERN_PROCARGS2)` 只读 API 获取进程、父 PID、启动时间、cwd、可执行文件与命令行，不启动 shell、`ps`、`lsof` 或其他外部命令。
- 复用既有 Claude Code / Codex 候选识别、显式会话 ID 提取、AgentTerm 本地 PTY/ACP/daemon 受管根及后代排除、固定不可发现原因和确定性排序；macOS `process_birth` 与外部快照共用 `PROC_PIDTBSDINFO` 及同一毫秒换算，避免受管 CLI 被误列。不读取 CLI 历史或 rollout 元数据，不提供 attach、输入、resume、停止或配置写入。
- 新增 macOS `KERN_PROCARGS2`、固定长度 vnode 路径解析、真实进程启动时间一致性与平台分类/受管排除回归。精确代码 head `c31c41c689d4f561203546c7ab632c689cf8de7b` 的 [Project quality run `53178657356`](https://github.com/SophiaData/AgentTerm/actions/runs/53178657356) 全绿，macOS job 实际执行；本机未运行测试、构建、lint、格式或类型检查。真实 Apple Silicon 设备、受保护进程字段可用性与终端窗口/pane 映射仍未验收。
- 最终文档验证 head `dad922413fd290e7428268c780b9b57b947b04d7` 的 [Project quality run `53180890089`](https://github.com/SophiaData/AgentTerm/actions/runs/53180890089) 与同 head 的仅 macOS [Build packages run `53182374068`](https://github.com/SophiaData/AgentTerm/actions/runs/53182374068)（attempt 2）均通过：`desktop (macos-latest)` 与 `tui (macos-latest)` 成功，Windows、npm 与发布 job 均 skipped，未发布。该 head 相对精确代码 head 仅增加文档。
- [PR #267](https://github.com/SophiaData/AgentTerm/pull/267) 已合入 `main`（最终 head `f13321b95020f6ec9075f9f58cc2279e30bbebf8`，merge `9dd621bdeaac5de64af536423df16567fd109677`），未发布。

## 未发布：跨项目多槽主任务产品化（任务 79，PR #262 代码验证通过、未合并）

- 主任务工作台支持独立于项目或会话设置容量 `1..=64`，展示多个并行任务和队列。不同项目任务可在容量内并行，同一任务不可并发；容量增加或槽位释放不自动提升，用户需显式补全并晋升队首一项。
- 受管 workflow、Autopilot 与 Teambition 来源计划共用同一容量与 FIFO，保留同项目 Worktree/写者租约、来源准入和当前任务并行组检查；手动终端、外部作业和普通自由文本定时任务不进入主任务账本。
- Windows 安装态已验证容量边界、重启持久化、多项目并行、双会话派发、人工完成或结束和显式队列晋升。当前代码验证通过，未合并、未发布；完整实现、验证证据与边界见[任务 79 交接](docs/handoffs/task-79.md)。

## 未发布：主任务账本多槽与容量核心（任务 78，验证通过、未合并）

- 主任务账本升级到 v3，默认容量仍为 1，核心允许持久化配置 1..=64。容量调整使用账本 revision CAS，所有实例共用跨进程锁；同一项目可以领取多个核心槽位，但当前桌面、daemon 和产品界面不开放容量配置，也不把 `N>1` 作为已开放用户能力。
- 每个活动槽保存任务、项目、owner、阶段和独立 generation。阶段更新、恢复、取消、完成或人工结束释放都要精确匹配项目、任务、owner、generation 和 revision，旧票据或错误项目不会改动其他活动任务。FIFO 队列只显式提升且每次一项，队列非空时普通领取不能插队，释放后不会自动提升。
- 旧 v1/v2 账本继续可读，普通读取不改写文件，首次真实写入才迁移到 v3。损坏、未知版本、非法或低于 active 数的容量、重复任务或槽身份、部分追加损坏均保持失败关闭；多槽日志接近 8 MiB 时继续归档压缩，中断或追加失败不会丢失其他槽和队列。
- 新增容量、精确票据、同项目多任务、跨进程并发、PID 复用恢复、v1/v2 迁移、非法 v3 状态、多槽压缩/恢复与故障注入回归。本机未运行测试、构建、安装、lint、格式或检查（含 `git diff --check`）；完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。精确代码 head `f434bd7ef786d95f82e516dc26dad365051599a1` 的 Project quality run `52954909234` 通过，仅 Windows Build packages run `52956297515` 完整通过；文档回填后的最终 PR head 与验证记录以 PR #261 描述为准。

## 未发布：外部会话只读发现（任务 77，待验证）

- 侧栏新增「外部会话」入口，命令面板也可打开同一只读面板；已有项目和运行会话时仍能查看本机外部 Claude Code / Codex 进程，只提供刷新与关闭，不接管、不输入、不 resume、不停止。
- 后端只读命令 `list_external_sessions` 仅使用本机进程/OS API，不读取 CLI 历史、rollout 文件或外部配置，也不启动 shell、PowerShell、WMI、`tasklist`、`ps` 或 `lsof` 等外部命令。Windows 优先读取 ToolHelp、进程启动时间与只读 PEB/命令行，Linux 为 `/proc` best-effort，macOS 使用 `proc_*` 与 `sysctl(KERN_PROCARGS2)` 直接读取进程（任务 83）。
- 每项结果包含 PID、可执行文件、cwd、父 PID/启动时间/可验证父子关系、终端窗口或会话、启动时间、命令行显式给出的 session 标识与来源分类；本地 PTY、ACP、daemon 受管根仅在 PID 与操作系统启动时间均存在且完全一致时排除，后代也只沿每级父子启动时间完整且不倒退的父子链排除，时间缺失或 PID 复用时不隐藏。页面单独列明已排除来源。
- 字段缺失、权限不足、PID 复用、父链倒置、无显式会话 ID、冲突 ID 或终端映射不可靠时均返回固定不可发现原因；CLI 历史、rollout 元数据与“最新 rollout”不能猜成当前存活会话。刷新不缓存旧 PID，多个外部会话稳定排序。
- 新增可注入进程快照与受管身份的后端分类回归、前端只读/刷新/不可用原因与侧栏入口回归。本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`）；完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停，精确 head 结果待回填。

## 未发布：daemon 会话定时任务能力（任务 76，待验证）

- 当前桌面进程内新建的 Claude Code、Codex、Agy daemon 会话会在调用 daemon 前获得既有 `ScheduleMcp` 定时任务能力。Claude/Codex 命令行只写 `AGENTTERM_SCHEDULE_TOKEN` 环境变量引用和本机 MCP 地址，不写令牌值；Agy 继续使用共享配置和按会话引用计数。任务 73/75 遗留的“daemon 会话不能使用 `schedule_task`”限制由此解除到当前桌面生命周期。
- `agenttermd` 的 `pty/start` 新增向后兼容的可选 `scheduleToken`，只接受严格 64 位十六进制，缺失保持旧行为，非法值返回 `INVALID_PARAMS`。daemon 不接受任意环境变量映射，只清除继承值后把该字段注入子进程 `AGENTTERM_SCHEDULE_TOKEN`；令牌不出现在启动响应、`SessionInfo`、checkpoint、错误日志或文档示例中。
- 后台 PTY 开启时 daemon 新增发布 `pty/scheduleToken` 能力，关闭时与 `pty/direct` 一起隐藏；桌面只在携带调度令牌的新建会话中要求该能力，旧式无令牌启动仍只要求 `pty/direct`，缺失新能力时在进程启动前清晰失败并立即撤销刚签发的令牌。
- 成功签发且仍存活的 daemon 会话在 `SessionInfo` 中明确为 `scheduleTaskAvailable=true`；未签发、启动失败、停止未确认、`StopFailed`、`Unknown`、`Exited` 和桌面重启重附着均为 `false`。停止未确认而保留的会话仍可列表、继续停止或移除，并显示“定时任务不可用”和既有“后台状态待核实”提示。
- 调度令牌与撤销守卫合并为单个内部不可分绑定，`scheduleTaskAvailable` 从同一绑定是否存在推导；未成功交付时绑定由 `Drop` 自动撤销，成功后只把同一守卫移交给 live 会话。启动任何失败路径与清理、显式停止/全部停止（即使后端停止未确认）、自然退出、daemon 报告退出、流失败、`StopFailed`/`Unknown`、`forget` 和订阅线程结束都会立即撤销令牌。重复撤销幂等，多 Agy 会话只在最后一路撤销时移除共享配置；正常移除仍要求停止已确认。
- 调度令牌不持久化、不迁移进 checkpoint。桌面重启后重附着的 daemon 会话继续标记定时任务不可用，不会伪造或恢复旧令牌，用户需新建会话才能重新获得能力。本地 PTY/ACP、Scheduler 派发、远程/移动白名单和 ACP 审批语义不变。
- 新增 daemon 协议与真实 helper 子进程 env/argv 回归、Claude/Codex/Agy 签发配置、live/reattach 可用性、启动失败/停止/`stop_all`/自然退出/`forget` 撤销、多 Agy 引用计数、checkpoint 不含令牌及前端重附着文案测试。本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`）；完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停，精确 head 结果待回填。

## 未发布：默认后台 PTY 与安全退出（任务 75，待审核）

- `agenttermd` 的后台直接 PTY 改为默认能力：`AGENTTERM_BACKGROUND_PTY` 未设置、为空、`1` 或 `true` 时发布 `pty/direct` 与 `pty/*`，显式设为 `0`/`false` 才关闭，非法值启动失败。桌面 `AGENTTERM_DESKTOP_DAEMON_PTY` 同样默认启用受支持的非 ACP 直接手动会话路由；显式设为 `0`/`false` 才回退本地 PTY、保留原 checkpoint 且不联系 daemon。桌面启动默认配置 checkpoint 与事件通道并执行一次互斥重附着。
- 关闭窗口只隐藏界面，后台会话继续运行。托盘菜单明确区分为“关闭窗口（会话继续运行）”和“结束全部会话并退出”，同时兼容旧 `hide-window` 菜单 ID。
- `SessionManager::stop_all` 覆盖本地 PTY、ACP 与 daemon 会话。daemon 会话停止前核对当前 daemonId；只有本地已确认 `Exited` 可幂等忽略，`Running`、`StopFailed` 或 `Unknown` 遇到 `NOT_FOUND`、`SESSION_EXITED`、daemonId 变化、停止未确认或输出流失败都失败关闭，不把“当前 daemon 找不到”或“已被淘汰”当成原受管进程树已退出。
- 任一会话未确认停止时，正常退出请求会取消退出并显示错误，最终系统退出路径也不会停止 daemon sidecar；只有全部会话确认停止后才停止受控任务、Scheduler 并释放 daemon。daemon 会话仍不注入 `schedule_task` MCP 参数、令牌或 Agy 配置，Scheduler、ACP 审批、远程/移动边界和旧本地/ACP 会话不迁移保持原样。
- 修复 Windows daemon 会话恢复因 `\\?\` verbatim 前缀与历史项目根字符串形式不同而丢失 `cliSessionId`、自动恢复标签缺失的问题：恢复历史匹配、活跃历史覆盖判断和续接历史核对统一使用等价路径归一化，并补充 Windows verbatim 路径回归。Windows 安装态真实 Codex 0.180 验收夹具同时收窄为只放行带可信 `thread_title` 元数据、无工具、严格 `title` schema 和标题提示词的官方自动标题请求，引用断言未放宽，其他未知 Responses 请求仍失败。
- 回归覆盖默认/显式关闭解析、真实 daemon 子进程默认能力与显式关闭、默认门禁重附着、`stop_all` 成功、仅本地 `Exited` 幂等、`NOT_FOUND`/`SESSION_EXITED`/daemonId 变化/`StopFailed`/`Unknown` 失败关闭、退出状态机、托盘 ID/文案、Windows 等价路径恢复及 Codex 标题夹具正负向边界。`988a53c` 的 Windows `Build packages` run `52870785489` 在标题夹具、引用和审批通过后，`windows-codex-reference --desktop-codex-recovery` 因探针未显式关闭 daemon、仍硬断言强杀桌面后旧 Codex 退出而确定性失败；默认 daemon 保留后台会话是任务 75 设计，旧断言不改。该 legacy recovery 探针现仅在自己的子进程 env 显式设置 `AGENTTERM_DESKTOP_DAEMON_PTY=0`，仍严格验证 opt-out 路径。`89caf96` 的 `Build packages` run `52872992896` 是已知 Claude timeout，不作为通过证据；本次修复提交后的精确 head CI 尚未运行。本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`），完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。

## 未发布：桌面重启后的 daemon 会话重附着（任务 74，待审核）

- 桌面新增严格的 daemon 会话 checkpoint 存储，文件为 `agentterm-daemon-sessions.json`，按 schema 1、revision CAS、伴随锁文件、SHA-256、4 MiB 与 128 条上限保存最小会话元数据。`error_summary` 只保存固定分类白名单摘要，不落盘任意后端错误原文；输出期间由单一 writer 每 250 ms 合并输出偏移，退出、确认停止和 `forget` 前同步落盘；首次写入通过临时文件刷盘后原子无覆盖安装。空 store 上移除不创建任何文件，首次写入失败或崩溃留下的空伴随锁且无数据文件可恢复为未初始化状态；未知字段、损坏/篡改、缺少锁文件、非空孤立锁、非普通文件与符号链接均失败关闭，原文件不会被自动覆盖或重置。checkpoint 不保存终端输出、输入、argv、环境、模型覆盖、MCP/Scheduler 令牌或 Cookie。
- 重附着继续受默认关闭的 `AGENTTERM_DESKTOP_DAEMON_PTY` 门禁控制。关闭或未设置时保留原 checkpoint，不配置 daemon 通道，也不联系 daemon。显式开启后只执行一次互斥重附着，先逐段校验 Worktree 受管数据目录自身及现有祖先不是符号链接或 Windows 重解析点，再统一使用 canonical base 读取元数据根、目录、普通文件，并校验已登记项目、未归档 Worktree、真实 Git Worktree 路径和分支一致；随后按 daemonId、daemon 会话 ID、PID、createdAtMs、回放起点与输出偏移核对 `pty/list`。新建会话、订阅和快速退出同样核对当前 daemon 实例，快速退出还会把最终快照的 `sessionId`、PID、createdAtMs 与刚启动响应逐字段比对，错配时清理且不写历史或 `Exited` checkpoint。运行中的会话使用 `afterOffset=replayStartOffset` 调 `pty/subscribe` 恢复新终端尾部画面，继续输入、输出、缩放、停止与移除，并把偏移和生命周期同步到 checkpoint。`pty/stop` 成功后继续封锁输入并等待订阅线程排空已入队的尾部输出和最终退出事件，在解码器收尾、线程结束后才同步写入 `Exited` checkpoint；线程失败或等待超时返回错误，不提前伪造退出。回放窗口裁剪、`resetRequired` 或旧 checkpoint 偏移落后时显示非连续 epoch/前缀丢失提示。
- daemon 只允许 `claude`、`codex`、`agy` 工具白名单，`dsh` 或未知工具即使处于 `Exited` checkpoint 也直接落为 `Unknown` 且不订阅。daemon 报告已退出时先读取并校验最终 `pty/snapshot`，成功才以最终原始偏移收敛历史和 checkpoint。`StopFailed` 保留输入封锁、可见本地缓冲和待核实提示，缺失、能力不可用或身份/窗口不一致时落为 `Unknown`，不伪造仍有进程，也不伪造退出。内部原始 daemon 偏移与本地 UTF-8 显示偏移分开维护，回放窗口开头跳过 continuation byte，末尾未完整字符与下一输出连续拼接。`SessionHistory` 在启动前记录 daemon 会话起点，在自然退出、已确认停止或重附着发现退出时补结束事件，结束原因只保留固定文本或纯数字 `exit code: N`，`list_history` 将仍存活的 daemon 会话纳入 live 集合。旧本地 PTY 与 ACP 会话不迁移。
- 前端会话栏增加“已重附着”“尾部回放缺口”“后台状态待核实”提示，终端顶部显示恢复新终端尾部画面的状态或在回放缺口/未知状态下显示告警。Rust 适配层新增 daemonId 校验、默认关闭门禁保留 checkpoint、快速退出身份错配清理、空 store 移除与首次写入恢复、Worktree base/祖先符号链接及 Windows junction 注入拒绝、停止等待已排队尾部输出与退出事件收敛、停止订阅失败不伪造退出、运行重附着、回放缺口、PID/createdAtMs/偏移错配、损坏 checkpoint、退出/停止未确认、能力缺失、输出 checkpoint 合并与 `forget` 线程收尾回归；真实 daemon Windows E2E 覆盖新桌面 WebSocket 从回放起点重新附着、继续输入、128 KiB 裁剪后的 `resetRequired`、退出/移除及最终快照偏移一致性。本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`），完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。

## 未发布：桌面 daemon PTY 适配层（任务 73，待主审）

- 新增默认关闭的隐藏开关 `AGENTTERM_DESKTOP_DAEMON_PTY=1`/`true`：只有显式启用时才把 Claude Code、Codex、Agy 非 ACP 直接手动会话路由到 daemon，DSH ACP、默认本地 PTY、Scheduler、托盘退出和 ACP 审批保持原样。启动前检查 `pty/direct` 能力，缺失时直接失败且不回退本地启动。
- 桌面兼容映射 `start_session`、`list_sessions`、`session_snapshot`、`write_session_input`、`resize_session`、`stop_session`、`block_session_input`、`forget_session` 到 `pty/*`，保持原有返回字段与 `session-output-{id}`/`session-exit-{id}` 事件语义。Rust 按 UTF-8 字符边界分块输入并增量解码 `outputBase64`，保持前端字节偏移拼接且不截断多字节字符；初始 reset、偏移缺口和 WebSocket `1013` 溢出显式失败，不自动重置、重订阅或丢字节。启动响应 ID 错配时清理实际返回的 daemon 会话；初始化失败先封锁输入并停止，若停止未确认则保留失败会话记录，支持 `list_sessions` 提示、后续 `stop_session`/`forget_session`，并让快照明确返回不可信错误。
- daemon 会话不签发或注入 `schedule_task` MCP 参数、令牌或 Agy 配置，并以可选 `scheduleTaskAvailable=false` 在会话栏显示“定时任务不可用”，清理未确认时以可选 `daemonFailureReason` 显示“后台状态待核实”。该适配层仅支持当前桌面进程内会话，桌面重启后的重新附着留待下一独立 PR。新增 Rust 适配层回归、真实 daemon 子进程 UTF-8/偏移契约回归与最小前端显示测试；本机未运行测试、构建、lint、格式、检查、安装或打包，验证由独立 PR 的 GitHub Actions 完成，精确 head 结果待回填。

## 未发布：ACP 审批策略影子模式基础（任务 72，待主审）

- 新增本地 ACP 审批策略影子存储，默认关闭，按 schema 1、revision、逐条 SHA-256 摘要、锁和压缩归档保存策略与最近 64 条影子审计。过期 revision、损坏或篡改日志、非普通文件及未知字段均失败关闭，不覆盖原文件。
- 影子策略只接受 `read`、`allow_once` 和项目内单文件范围。项目路径保存去 verbatim 后的 canonical 稳定路径，目标范围逐段拒绝符号链接与 Windows 重解析点/junction，普通真实文件必须位于项目目录内。每次权限观察只使用项目、CLI 会话、单调递增的权限代次、请求 ID、`tool_call_id` 和结构化选项类型，不读取标题、描述、选项文案、终端输出或 `rawInput` 来推断权限范围。
- 当前 ACP 权限请求缺少可信的结构化 tool kind 与目标范围，因此真实请求一律失败关闭。即使测试注入完整结构化事实，匹配结果也只是 `wouldAllowOnceShadowOnly` 审计，`record_shadow` 不持有 `AcpWriter`，不会发送自动批准或拒绝，`autoResponseSent` 固定为 `false`。
- 桌面临时暴露只读影子状态，显示默认关闭、当前请求缺少可信范围、策略数量、revision、对应影子审计与 `autoResponseSent=false`。本机 Tauri 命令只提供 snapshot、开关、增加和移除策略，不加入 daemon、移动端或远程白名单，界面不提供策略开关或自动响应入口。
- 回归覆盖默认关闭、revision 冲突、损坏与篡改、永久选项、缺失选项标识、重复单次允许、缺少可信范围、多策略歧义、匹配仅影子、展示文本与 `rawInput` 隔离、排队清空后代次不复用，以及前端不触发任何自动响应命令。本机未运行测试、构建、lint、格式、检查、安装或打包，完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。

## 未发布：Daemon 后台 PTY 契约扩展（任务 71，待主审）

- `pty/start` 支持可选的客户端 `sessionId`，非法或重复 ID 在淘汰和启动前明确拒绝；`pty/blockInput` 持久封锁写入，`pty/forget` 只移除已退出会话并释放容量。
- 新增仅允许 WebSocket 的 `pty/subscribe`/`pty/unsubscribe`：初始响应给出有界回放和偏移，随后按连续偏移发送最多 8 KiB 的 base64 原始字节块，支持多字节 UTF-8 跨事件拆分。每会话最多 8 个订阅、每连接最多 16 个；每订阅最多缓存 256 KiB 原始输出，连续小分块合并为一个有界缓冲，消费时再切成事件；偏移不连续或超预算时通过显式溢出和 WebSocket `1013` 失败关闭，不静默丢数据。
- 自然退出或确认停止在全部输出后发送一次 `pty/exit`，连接断开时清理连接自有订阅。默认关闭开关和桌面默认 PTY、Scheduler、ACP、远程/移动权限边界保持不变。
- 回归覆盖客户端 ID、持久输入封锁、退出后移除、订阅数量与取消边界、跨连接隔离、150000 字节突发与 128 KiB 回放、原始字节和连续偏移、队列溢出及退出事件顺序。本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 GitHub Actions 完成，PR 与精确 head 结果待回填。

## 未发布：Daemon 后台直接 PTY 第一阶段（任务 70，待主审）

- `agenttermd` 新增默认关闭的内存后台直接 PTY 服务，只有设置 `AGENTTERM_BACKGROUND_PTY=1`/`true` 才通过本机回环管理员令牌发布 `pty/direct` 与 `pty/start|list|snapshot|attach|input|resize|stop`；移动配对、远程配对和外部 `session/register` 进程均不能调用或混入该服务。
- 每个会话保留最近 128 KiB 输出并使用单调字节偏移和 base64 JSON 传输，支持从精确偏移续读、在回放缺口时要求完整 reset，以及超过当前偏移时拒绝。服务最多保存 16 个内存会话，容量满时先检查存在可淘汰的 `Exited` 会话，只有新会话成功启动后才按创建时间和会话 ID 稳定淘汰最早的一个，启动失败保留原会话。`Running` 与 `StopFailed` 不淘汰，没有可淘汰会话时才拒绝新启动。会话不写入控制面持久状态。
- 输入按会话只允许一个在途请求，单请求最多 16 KiB，按 4 KiB 分块，限制 1 MiB 积压并设 5 秒总时限；超时、部分写入或未确认结果后持续封锁该会话输入，避免重复提交。
- 显式停止会确认 Windows Job 或 Unix 进程组中整棵受管进程树退出；无法确认时返回 `STOP_UNCONFIRMED`，保留 `stopFailed` 会话并禁止重复停止、输入和缩放。daemon 重启不会把旧持久化 `Running` 元数据恢复成存活 PTY。
- 回归覆盖回放裁剪与缺口、输入分块/上限/超时封锁/单在途、失败停止保留、容量满时第 17 次启动淘汰最早 `Exited` 会话且 `Running`/`StopFailed` 不淘汰、spawn 失败保留原可淘汰会话、能力 opt-in、管理员/移动权限边界、真实 PTY 输入缩放与回放、根及后代停止确认，以及重启后不会复活旧会话。[PR #251](https://github.com/SophiaData/AgentTerm/pull/251) 的基础实现 head `4de44fce6261bba56a1f6d5072945da0a1aa5b7a` 与最终代码 head `949b16ad760fc7a0d48faf1038b0a9acdfd90092` 的 [Project quality `52803470430`](https://github.com/SophiaData/AgentTerm/actions/runs/52803470430)、[Project quality `52808072539`](https://github.com/SophiaData/AgentTerm/actions/runs/52808072539) 均通过（`changes`、`frontend`、`rust-windows` 成功，最终代码 head 的 `rust-windows` 用时 8 分 39 秒，`quality (macos-latest)` 按暂停策略跳过）。本机未运行测试、构建、lint、格式、检查、安装或打包，文档回填提交后的精确 head 等待新的 PR CI。

## 未发布：Playbook 版本选择测试时序修复（任务 69，PR #252 已合入）

- 修复任务 67 旧版本编辑回归的异步时序竞争：等待 `版本` select 中 `v1 · r1 · 旧版` option 挂载且可交互后再选择旧版本，不使用 sleep，不修改产品状态。
- 最终结果：PR #252 最终 head `d72f971c58f713fccac5d46d5c08d9cf45e77d32` 的 [Project quality `52803093440`](https://github.com/SophiaData/AgentTerm/actions/runs/52803093440) 通过（`changes`、`frontend`、`rust-windows` 成功，macOS 跳过）；[PR #252](https://github.com/SophiaData/AgentTerm/pull/252) 已合入 `main`（`fb7a58b53c60edaa1dce48a039360828dada736e`），macOS 保持暂停。

## 未发布：Windows 安装态自动团队与可回看证据验收（任务 62，PR #246 已合入）

- 复用现有 `windows-data-workbench` 安装态作业，在临时目录安装并校验官方 `@anthropic-ai/claude-code@2.1.358` 与 `@openai/codex@0.180.0`，通过独立环境变量注入隔离 CLI 路径；不新增打包作业、不发布 npm，macOS 保持暂停。
- 同一安装态页面依次使用两款官方 CLI 会话：先保留普通计划、Teambition 来源、只读查询续查、建模和首份待核实报告流程，再关联当前会话并触发自动拆解与派发。隔离回环模型按真实团队协议回报，最终审查在待核实报告上故意误报 `pass`，验证后端强制记录为 `blocked`。
- 通过正常任务卡表单生成待核实为空的新报告并回复，断言仅重试 `team-reviewer`，核对新的输入摘要、四个互不相同的会话哈希、独立 `team-evidence-v1` 证据以及任务仍停留在 `waitingInput` 占用；人工确认释放后，历史详情显示人工确认完成、人工已确认本地验收和证据已核验。
- 退出后只读校验两份排障报告、十二份产物、团队事件链、CLI 误报被阻塞后的后端文案、新报告完整替代旧待核实事项、人工完成决定的精确身份/证据/账本版本和完整产物前缀摘要。测试只使用合成数据与回环服务，不访问真实账号、凭据、线上模型或业务数据；本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 GitHub Actions 完成，macOS 保持暂停。
- 最终结果：PR #246 最终 head `002afa0a214058feefccd4a3d4e834b91030ce3c` 的 [Project quality `52795011976`](https://github.com/SophiaData/AgentTerm/actions/runs/52795011976) 成功（`changes`、`frontend`、`rust-windows` 通过，macOS 跳过）；仅 Windows 的完整 [Build packages `52795071996`](https://github.com/SophiaData/AgentTerm/actions/runs/52795071996) 成功，`desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench` 全部通过，TUI 与发布作业跳过；[PR #246](https://github.com/SophiaData/AgentTerm/pull/246) 已合入 `main`（`4e05ab7cbfcf5cff54850605b5bcef8e357c2131`）。

## 未发布：本地版本化 Playbook 与定时任务来源绑定（任务 67，PR #250 已合入）

- 自动化空间新增可展开的 Playbook 工作台：可保存、选择精确版本、按参数填写并查看后端展开预览，也可基于当前版本创建定时任务。Playbook 只接受有界文本参数，模板使用 `{{name}}` 字面量占位符，不执行表达式、脚本或 shell，不提供凭据字段，并拒绝常见明显凭据样式（不保证识别所有凭据）。界面直建入口只接受精确 Playbook 绑定，后端强制默认停用，普通自由文本任务仍只能经 Agent 待确认入口创建。
- 每个版本保存明确 ID、版本号和 revision 且旧版本不可变，编辑只追加新版本并保留或更新参数说明；后端独立校验 ID、精确版本/revision、参数数量/名称/类型/长度、模板引用、展开前后长度、控制字符、隐藏/双向控制字符，以及名称、说明、模板、参数显示名、参数说明和值中的明显凭据样式，前端预览不作为可信边界。
- 定时任务保存 Playbook ID、版本、revision、参数和摘要以及展开后的指令；运行记录复制实际使用的同一来源快照，任务详情与执行历史只读展示参数摘要、指令摘要和内容。新版本不改写已有排期或在途运行，不使用 Playbook 的旧任务和旧 JSON 继续兼容。
- Playbook 不修改所选 CLI、工具能力、网络或数据权限，也不自动批准审批。现有 Agent 会话的 `schedule_task` 同样支持传入精确 Playbook 绑定，任务仍默认待确认启用。
- 回归覆盖版本不可变与 update 新版本、revision 过期、非法 ID/版本/参数/类型/长度/隐藏字符、占位符字面量注入、后端重算与伪造预览拒绝、存储篡改失败关闭、旧记录兼容、权限与审批不变、排期和运行记录精确来源，以及前端保存/预览/创建/只读溯源。PR #250 最终 head `1586f28409d0b9d24150c813fbc30af24e1ded52` 的 [Project quality `52770975512`](https://github.com/SophiaData/AgentTerm/actions/runs/52770975512) 通过（`changes`、`frontend`、`rust-windows` 成功，macOS 跳过）；[PR #250](https://github.com/SophiaData/AgentTerm/pull/250) 已合入 `main`（`716e0641cf55f9afefcffff2cb84ffb10193db56`），主线 [Project quality `52772695264`](https://github.com/SophiaData/AgentTerm/actions/runs/52772695264) 通过。本机未运行测试、构建、lint、格式、检查、安装或打包，macOS 保持暂停。

## 未发布：普通手动会话之间安全放入草稿（任务 66，PR #249 已合入）

- 会话栏新增「交接」入口：来源会话必须正在运行且连接就绪，目标限定为同项目或同工作树内已打开、正在运行、状态明确、连接就绪的 ACP 会话，并支持 ACP 对话与原始协议输入区的受控草稿。来源与目标相同、跨项目/工作树、退出、状态未知、尚未就绪、正在结束或目标不是 ACP 时均拒绝。
- 对话框要求用户显式选择目标并填写说明，提供最终文字与 UTF-8 字节数预览；确认后切换焦点并把预览追加到目标已有草稿末尾，不覆盖草稿、不调用发送命令、不新建会话，也不使用既有 Worktree Handoff RPC 或写者租约。
- 交接内容只包含来源/目标名称、工具名、用户说明和人工核对提示，不包含本地绝对路径、终端输出、凭据或原生上下文，也不表示来源任务已完成。目标随后退出、状态变化、关闭确认、离开会话空间或尚未聚焦时，待放入请求会失败关闭并提示未写入。
- 补齐 `manualHandoff`、对话框、ACP Chat/Raw、会话面板、连接状态与 `App` 集成回归；本机未运行测试、构建、lint、格式、检查、安装或打包，源码提交 `c9803fa` 的 [Project quality `52746977525`](https://github.com/SophiaData/AgentTerm/actions/runs/52746977525) 与文档回填提交 `bcc85e6` 的 [Project quality `52748477107`](https://github.com/SophiaData/AgentTerm/actions/runs/52748477107) 均通过（前端 70 文件/791 测试、Rust 与既有 CLI/HTTPS 验收通过，macOS 跳过）；同步任务 65 合入后的 `main` 的合并提交 `db717e6819edce912fab65cd6b418861ac2b5b01` 的 [Project quality `52759413811`](https://github.com/SophiaData/AgentTerm/actions/runs/52759413811)、最终文档 head `907017b092892db26f0462d8b42640bcb50be61c` 的 [Project quality `52760874693`](https://github.com/SophiaData/AgentTerm/actions/runs/52760874693) 均通过。[PR #249](https://github.com/SophiaData/AgentTerm/pull/249) 已合入 `main`（`73c39eb8ce7e796d332d04c868502f849670cffd`），主线 [Project quality `52762415400`](https://github.com/SophiaData/AgentTerm/actions/runs/52762415400) 通过，macOS 保持暂停。

## 未发布：手动新建会话的本次模型选择（任务 65，PR #248 已合入）

- 工作区新建页为 Claude Code / Codex 增加紧凑的「本次会话模型（可选）」输入和「使用 CLI 默认」入口；留空或空白输入保持原一键启动与 CLI 默认配置，支持模型别名、完整模型 ID 和自有代理模型 ID，不写入全局 CLI 配置、不请求网络模型列表，也不保存到会话历史或跨项目/会话沿用。
- 后端在项目登记校验之后、会话预占和颁发 MCP 权限之前校验本次模型覆盖，仅把合法的 `--model` 参数作为独立 argv 放在现有权限参数之后、MCP bridge 参数之前，拒绝选项样式、空白/控制字符、Windows cmd 元字符和超长值；历史接续、更新自动恢复、Agy/DSH 和其他不支持工具不接收非空覆盖，非法输入会由界面即时提示并阻止对应启动。
- 回归覆盖新建页正常入口、默认/空白值、别名与代理 ID、非法字符与长度边界、项目切换清理、历史入口不转发、launcher 单次参数以及 Rust 参数顺序、仅支持工具/仅新建会话和元字符拒绝。PR #248 的实现 head `a936f14848e742858a98b82c4d39cca3162d068e` 与文档回填 head `85495b770e0b8ff95a709c400c6883e9c15589d6` 的 Project quality 均通过（frontend 与 rust-windows 成功，macOS 跳过），PR #248 已合入 `main`（`cb1ee5d2bfeb340b0e2f440695c49f4440aad904`），主线 [Project quality `52758745392`](https://github.com/SophiaData/AgentTerm/actions/runs/52758745392) 通过；本机未运行测试、构建、lint、格式、检查、安装或打包，macOS 保持暂停。

## 未发布：移动审批真实浏览器交互验收（任务 64，PR #247 已合入）

- `scripts/check-mobile-https.py` 新增可选 `--browser <playwright-probe-dir>`；不传该参数或传 `--bundled` 时保持原 HTTPS、TLS、双进程和随包页面验收路径不变。新增 `scripts/check-mobile-browser.mjs`，在临时本地 HTTPS daemon 与真实打包移动页面上用 390×844 无头 Chromium 做 DOM 交互验收。
- 浏览器用例呈现两条合成待处理审批，等待完成一次新的列表刷新且无在途 RPC 后再单次触发：允许同步双击只提交一次，拒绝提交 `optionId: null`，并通过管理员 RPC 核对后端实际收到的原始 `expectedRevision`、请求参数、`Approval` 回执、待处理列表与状态刷新。桌面撤销配对后旧选项和状态消失，自动请求停止，手动“核对连接”只发一次状态请求且后端待审批保持未提交。
- 模拟响应中断时先用 `route.fetch()` 让真实后端处理一次响应，再中断浏览器收到的响应；页面显示“审批结果待核实…请勿重复提交”，后端恰好收到一次原始修订请求和回执，自动轮询不重发，手动核对只刷新状态与列表。
- 配对令牌与管理员令牌只在进程内存中传递，管理员令牌通过 stdin 进入 Node，不进入命令行、日志或文件；错误输出和页面 DOM 断言会脱敏配对链接、令牌及 `Bearer` 授权头。所有审批、会话和证书均为临时 daemon 内的合成夹具，不访问真实账号、设备、Cookie、生产系统或其他工作树。
- Windows `Project quality` 的 HTTPS 步骤在 `RUNNER_TEMP` 安装与现有前端验收同版本的 `playwright@1.66.1` 和 Chromium，并在 Windows Git Bash 用 `cygpath -w` 规范化探测目录后传入验收脚本。本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 GitHub Actions 完成，结果见下，macOS 保持暂停。
- 最终结果：[PR #247](https://github.com/SophiaData/AgentTerm/pull/247) 最终 head `994e09529dbb0ce1d66e553626441a0de1debf25` 的检查通过并已合入 `main`（`42055d8d944b79c25e2650c28896700bb9d2cbd0`），主线 [Project quality 52742234548](https://github.com/SophiaData/AgentTerm/actions/runs/52742234548) 通过，macOS 保持暂停。

## 未发布：移动审批真实入口失效处理与防重放（任务 63，PR #245 已合入）

- 移动审批入口从浏览器地址片段读取配对地址与凭据，并严格校验 HTTPS/origin 形式；令牌、链接和原始异常不进入界面或日志。`mobile/status`、审批列表及响应均按实际 RPC 结构校验，同一 JSON-RPC 信封同时包含 `result` 与 `error` 时视为畸形响应，审批响应保持“结果待核实”而非明确拒绝，其他畸形或错配响应同样失败关闭。
- HTTP 401 与 `paired=false` 明确显示配对不可用，并提示在桌面重新生成链接，不断言唯一原因。任何错误都会清空旧审批选项、停止自动轮询；用户重试只执行手动状态与列表核对或打开新链接。
- 允许和拒绝只提交一次，携带原始非零 `expectedRevision`；`acp/permissionRespond` 的 `Approval` 回执须匹配请求、会话、选项与非零 revision。回执 revision 由后端生成，只要求正整数，不与请求 `expectedRevision` 强比相等；真实后端回归同时验证字段一致与 revision 独立生成。发送后失联、响应损坏或刷新列表失败显示结果待核实，不自动重发；只有回执核实且列表刷新成功才提示“审批已提交”。
- 增加 `MobileApp` 与真实浏览器 `fetch` 的 jsdom 集成回归，覆盖地址片段来源、请求头与 `/rpc` 路由、允许/拒绝、配对失效、未决、畸形回执、手动重试只刷新以及 Tauri `daemon_rpc` 路径；全程使用合成地址、Token 与响应。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 GitHub Actions 完成，结果见下，macOS 保持暂停。
- 最终结果：[PR #245](https://github.com/SophiaData/AgentTerm/pull/245) 最终 head `b750c6e521bfbbc8528c0ab3631f137a1f6e14ee` 的检查通过并已合入 `main`（`18035f29a888211c7aae70f79c392785db7bbe2f`），主线 [Project quality 52736166454](https://github.com/SophiaData/AgentTerm/actions/runs/52736166454) 通过，macOS 保持暂停。

## 未发布：人工确认完成与人工结束的可回看证据（任务 61，PR #244 已合入）

- 任务文档新增可选 `manualDecisions`：确认完成绑定当时通过证据与精确任务/代次/项目/文档与账本 revision；人工结束只记录本地结束决定，不携带通过证据，也不代表任务验收通过。产物绑定仅保存前缀长度、artifact ID 列表与元数据哈希，历史投影时从只追加文档还原，避免重复完整产物元数据。
- 首次追加决定必须精确引用上一条文档 revision，并与当时完整证据和产物快照一致，同一次写入不能修改其他字段，包括只读查询证据和排障报告；重放与压实后继续校验决定顺序、允许的证据 checker 版本与通过标志、计划和产物前缀摘要，以及绑定的前缀 ID、长度与摘要。普通记录与人工完成保持 512 KiB 上限，旧满文档仍可读取；只有位于末尾、对应上一条 revision 新增人工结束的扩展记录可放宽至 512 KiB 加 16 KiB。决定最多 32 条，人工完成最多写到 31 条，第 32 条留给人工结束；人工决定不参与旧证据摘要且旧文档缺省字段保持哈希兼容。
- 决定在现有 `release_checked` 的 `runtime → 账本 → 文档` 锁内先刷盘再提交账本释放。测试通过受限注入真实走过“决定已写、账本追加失败”，确认占用保留、错误提示实际文档版本，并验证旧参数和刷新后新文档 revision 重试均复用已有决定；同时覆盖文档锁和账本锁竞争后的无副作用重试，文档锁竞争不写决定。
- 历史详情只读展示人工决定及当时绑定，复用一次文件核验状态并区分「无人工记录」「人工已确认本地验收」「仅人工结束」「当前产物已失效」「当前独立证据已失效」；历史不承诺占用已释放，也不读取或推断 Teambition 等外部状态，既有报告的 `pendingReview` 不变。
- 回归覆盖决定写入不使证据失效、严格追加与全结构重放校验、历史只读、真实账本失败与锁竞争重试、紧凑绑定与满文档尾部人工结束扩展、32 条留位与复用、压实证据摘要校验、产物或证据失效分类及前端五类展示。本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 GitHub Actions 完成，结果见下，macOS 保持暂停。
- 最终结果：[PR #244](https://github.com/SophiaData/AgentTerm/pull/244) 最终 head `1293221266ea244674a99416f51fa9c5cfb13ef5` 的检查通过并已合入 `main`（`ee1cd9631deee5459b3b9f0b6104e20d958b202c`），主线 [Project quality 52726899811](https://github.com/SophiaData/AgentTerm/actions/runs/52726899811) 通过，macOS 保持暂停。

## 未发布：Windows 安装态 Teambition 统一排障报告验收（任务 60，PR #242 已合入）

- 复用现有 `windows-data-workbench`：建模草稿登记成功后，通过任务卡正常入口勾选同一任务的 `RUNNING` 与 `SUCCESS` 两份原生查询证据，填写合成人工结论、限制与待核实事项，生成统一 Markdown 报告并从实际产物入口预览。
- 多行表单比较兼容 WebView2 UIA 的 CRLF 与 LF，保持两行内容与顺序严格一致；首次保留普通计划入口，查询、续查、建模与报告仍不增加本地测试或生产测试后门。
- 退出后解析任务账本和任务文档，断言 `readonlyQueryEvidence` 含一个 `query` 根和一个 `refresh` 子项且父子/作业号关联正确；`diagnosticReports` 仅一条固定 `pendingReview` 记录，报告文件按真实 SHA 命名且无重复，统一分组为 `SUCCESS`，保留两份证据路径与 SHA、人工字段、原生来源标签、来源身份和原文未复制标记；生成报告前后活动任务仍为同一预留，未自动释放。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 Project quality 和仅 Windows `Build packages`（关闭 TUI/npm/prerelease）完成，结果见下，macOS 保持暂停。
- 最终结果：[PR #242](https://github.com/SophiaData/AgentTerm/pull/242) 最终 head `ff1c35eb30239b199f8eeea6e7f3d5c4f0d0abb2` 的检查与仅 Windows `Build packages` 通过并已合入 `main`（`0f729d8dbfdb5b5904756e3560858ade9bb18434`），主线 [Project quality 52714521427](https://github.com/SophiaData/AgentTerm/actions/runs/52714521427) 通过，macOS 保持暂停。

## 未发布：最终审查接入排障诊断材料（任务 59，PR #243 已合入）

- 最终审查专用材料新增 `diagnosticReview`：后端逐份核验报告与证据文件的相对路径、版本、SHA-256、人工判断、限制、待核实事项和查询事实，只投影白名单字段；人工文本、查询范围和错误摘要均按不可信数据隔离，脱敏凭据与绝对路径，路径识别覆盖中文连续句、英文、UNC 和带空格路径，不传入项目目录、来源原文、SQL/结果原文或任意文件正文。
- 最新报告作为完整替代，历史报告仅保留有界摘要；门禁按实际登记顺序核对每个范围与 SQL 的当前有效原生成功结果，不采用 `queriedAt` 判断新旧。原生按来源链路隔离，`RUNNING`、`ERROR` 或 `UNKNOWN` 只能通过同一原生链路的明确终态解除，提示按原作业号续查；旧版未登记证据经正常受控续查登记 append-only `readonlyQueryRefreshChecks` 后，也必须再取得后续同范围同 SQL 原生成功并由新报告覆盖。已确认终止的 `FAILED`、`CANCELLED` 或 `NOT_FOUND` 才可由后续同范围同 SQL 原生成功补证。旧版、手工及无有效作业号回执不会触发 `InvalidPlan`，而是给出核对原回执和补证路径。
- 审查输入摘要升级为 v2，绑定来源身份、授权版本、外部回执、查询来源登记、受控续查关系、排障报告与产物清单；诊断文档只接受 v2，历史摘要仍可读，无诊断旧任务继续兼容 v1；审查期间或通过后变更上述证据、授权或真实文件会使旧审查失效。审查提示词和命令预检先于账本阶段切换，材料核验失败保留具体原因；自动执行到最终审查时若材料失效会恢复到等待补证，不写审查启动事件或误记进程待核实。32 KiB 收缩以及脱敏替换后超过字段上限发生实际截断时，都会明确提示并强制 `backendGate.canPass=false`，仍无法收缩则返回可操作错误；截断标记还会在结果落库前把 CLI 误报的 `pass` 改为可重试 `Blocked`。
- 最终审查 CLI 即使错误返回 `pass`，后端也会强制记录可重试 `blocked`，不生成完成证据；用户按阻塞原因续查原作业、核对原回执或补证，生成待核实为空的新报告并回复后可以重试。普通无查询任务保持既有流程，最终通过仍需人工确认交付，不自动释放、回写或执行生产动作。
- 封堵普通双角色入口绕过诊断复核：任务含排障报告、原生查询登记或规范查询证据产物时，任务卡隐藏“开始受控执行”，旧式预检和真正激活均返回可操作原因并引导“自动拆解并派发”。旧双角色 runner 即使误写 `evidence-gate-v1`，`evidence_valid_for_document` 与确认完成也会拒绝；运行期间补入查询同样失效，人工结束不受影响。无诊断旧双角色任务保持兼容。
- 回归覆盖 reviewer 独享材料、白名单与中英文/UNC/带空格路径脱敏、登记顺序与每个范围/SQL 当前成功覆盖、原生与旧来源控制续查终态、手工伪造终态拒绝、失败后补证、旧版/手工/无作业号回执、报告篡改、历史摘要上限、32 KiB 与脱敏后字段截断强制阻塞、预检失败恢复等待补证、诊断文档仅接受 v2 摘要、旧团队通过/旧双角色不绕过、预检失败恢复等待补证和 `blocked` 后 UI 补证与回复重试。本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 GitHub Actions 完成，结果见下，macOS 保持暂停。
- 最终结果：[PR #243](https://github.com/SophiaData/AgentTerm/pull/243) 最终 head `88b1fc552360b7ad6c03a85a342d4c6c5e18ad2a` 的检查通过并已合入 `main`（`d9b8b118f90e620ee98e608cd34431afca9ce66a`），主线 [Project quality 52731492225](https://github.com/SophiaData/AgentTerm/actions/runs/52731492225) 通过，macOS 保持暂停。

## 未发布：统一只读排障报告（任务 58，PR #241 已合入）

- 工作台任务卡新增「生成排障报告」正常入口：用户选择当前任务已登记的查询证据 JSON，填写人工排查结论、限制和待核实事项；报告固定由后端标记为待复核，不把人工输入伪装成已复核或系统核实，也不会完成、解锁、回写或重发查询。
- 后端只接纳规范 `agentterm-readonly-query-<sha256>.json` 文件名、登记哈希、真实文件 SHA 和严格字段全部一致的证据；拒绝不完整成功、篡改、跨任务、过期版本和冲突成功结果。原生查询创建/续查登记来源，旧版或手工同名 JSON 仍可显式按作业号核实但保持来源未核实；同一查询时间、范围、SQL 哈希和作业号合并 `RUNNING → SUCCESS` 并保留全部查证线索。
- 报告与任务文档在同一个文档锁边界内原子登记，输出根目录的 `agentterm-diagnostic-report-<sha256>.md`，包含可选 Teambition 结构化来源身份（不复制原文）、时间/范围/引擎、作业/行数/字符数/结果哈希、结论、限制、待复核标记和证据路径；同内容幂等、不同内容拒绝覆盖、受 32 个产物上限和有界输入/路径逃逸校验约束。新增只读 `read_diagnostic_report` 供后续独立 reviewer 核验任务/代次/文档 revision、报告记录、真实文件 SHA 和证据归属。补齐 Rust/前端回归并同步架构、测试、任务台账、日志与交接记录；本机未运行测试、构建、lint、格式、检查、安装或打包，验证由独立 PR 的 GitHub Actions 完成，结果见下，macOS 保持暂停。
- 最终结果：PR head `beeab5fa493a8212f11bdc3eb9425b24efd5a0aa` 的 Project quality `52706633225` 成功（`changes`、`frontend`、`rust-windows` 通过，macOS 跳过）；仅 Windows、关闭 TUI/npm/prerelease 的 Build packages `52706711656` 成功，`desktop (windows-latest)`、`windows-codex-reference` 与 `windows-data-workbench` 全部通过；[PR #241](https://github.com/SophiaData/AgentTerm/pull/241) 已合入 `main`（`f17524b04f07704734d4c942c252a8cb6edfc51a`），主线 Project quality `52709368716` 成功。

## 未发布：Windows 安装态 Teambition 只读数据任务验收（任务 57，PR #240 已合入）

- Windows NSIS 安装态的既有 `windows-data-workbench` 作业增加原生 UIA 路径：从 Teambition 导入合成来源任务，选择本地项目和来源任务，核对来源身份、标题与原文，并在显式勾选人工确认前核对预留按钮禁用和任务账本不变。
- 来源任务使用循环临时目录内由 C# 编译器生成的原生 `teambition-cli.exe`，通过 `PATH` 注入，只接受 `project query` 与 `project task-query` 两个固定只读动作并记录精确参数；不访问真实 Teambition、账号、Cookie、Token 或业务数据。
- 预留后在同一任务文档下完成一次隔离 MaxCompute 查询与按原作业号续查，保存两份 `RUNNING` / `SUCCESS` JSON 与 Markdown 证据，并生成六份建模草稿；断言核对来源专用任务 ID、原文未进入计划目标或范围、两组成对证据和六份产物哈希。保留原有人工计划入口并通过取消该预留复核普通路径。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 GitHub Actions 与 Windows `Build packages` 手动派发完成，结果见下，macOS 保持暂停。
- 验证结果：PR head `268f170bd458fc2abfbc0185452c5a526430ac99` 的 Project quality `52698612407` 通过（`changes`、`frontend`、`rust-windows` 成功，macOS 跳过）；仅 Windows 的 Build packages `52698625349` 通过，`windows-data-workbench` 日志确认普通计划入口、来源导入与显式确认、单次查询与续查、同一任务文档两份证据与六份建模产物全部通过，`tui`、`publish-npm`、`publish-prerelease` 按参数跳过。
- 最终结果：[PR #240](https://github.com/SophiaData/AgentTerm/pull/240) 已合入 `main`（`7e2c1be1f3de3619640b0896d589daf8efe6e7ed`）。

## 未发布：Teambition 来源看板任务进入工作台排障计划（任务 56，PR #239 已合入）

- 看板任务详情为符合条件的 Teambition 来源任务增加「进入工作台排障计划」入口：仅 `Todo`、无执行占用或写者租约、无排队/并行/受管工作流占用、前置任务已终审且来源身份为合法 `org/project/task` 三段时启用；已绑定来源计划的任务显示「已在工作台排障计划中」并禁用重复进入。看板快照现在从同一只读 SQLite 连接派生全局工作流与排队状态；状态缺失或读取失败会失败关闭，刷新看板后恢复。
- 进入后计划表单以只读方式展示来源标题与原文并锁定来源项目，目标预填标题且可人工修改；负责人默认 `主 Agent`，已有交付目录默认 `.` 且可调整，工作范围初始为空并需人工填写，用户还须显式勾选确认，任一字段修改都会重置确认；取消来源计划丢弃来源草稿，普通草稿保持原样。
- 新增 `reserve_teambition_plan`：运行时锁内按预期账本 revision 做 CAS，再只读校验看板 revision、项目归属、来源身份、`Todo` 状态、任务与全部 worktree 写者租约、前置依赖已终审、无排队、无并行组且无受管工作流占用，并在占用落盘前校验来源身份（含 128 KiB 序列化上限）；任一校验失败不写账本。来源任务使用固定 `teambition-plan:` 哈希 ID，普通占用、排队、补计划、晋升和看板交接均拒绝来源专用标识或已绑定来源的计划，避免重复看板项。
- 任务文档新增可选 `source` 段并保持旧文档哈希兼容，历史重放要求来源逐条不可变；首次文档改为同目录临时文件完整写入并刷盘后做不覆盖的原子安装，遗留临时文件不阻断，已有或损坏正式文档不会被覆盖。文档落盘失败保留可取消占用并提示取消后重新从看板进入。任务卡和历史详情只读展示来源身份、标题与原文，明确其不自动成为执行指令、外部授权或写回依据，原文不进入计划目标、范围或 CLI 提示词。
- 补齐 Rust/前端回归（含看板版本、项目、状态、任务与 worktree 写者租约、依赖、排队/并行/受管工作流阻断、派生状态与旧快照兼容、临时文件隔离、CAS 失败、来源不可变与篡改拒绝、锁定项目、确认失效、未知状态刷新恢复、取消与陈旧回读）。本机未运行测试、构建、lint、格式、检查、安装或打包，验证由独立 PR 的 GitHub Actions 完成，结果见下，macOS 保持暂停。
- 最终结果：主审通过；PR head `6359aec8544905e8bd24f6dcf6251adc8aac19a8` 的 Project quality `52694678294` 成功（`changes`、`frontend`、`rust-windows` 通过，macOS 跳过），PR #239 已合入 `main`（`1ca84a782436ebeb767443f647b923d428f87258`）；主线 Project quality `52696108129` 的 `changes`、`frontend`、`rust-windows` 通过，macOS 跳过。

## 待核实外部回执人工核实与解锁（任务 55，PR 已合入）

- 外部回执新增可选人工核实记录，明确区分 `MANUAL_VERIFIED_SUCCEEDED` / `MANUAL_VERIFIED_FAILED`、有界核实依据与后端时间；旧文档缺少字段时省略序列化并保持哈希兼容。人工核实不修改原回执状态、`awaiting_result`、详情、对象、授权、幂等键或 `verified_execution`，也不代表系统验证执行、任务验收或完成。
- 有效未决统一为 `manual_reconciliation` 缺失且 `awaiting_result || status == "UNKNOWN"`；取消、恢复、接回、人工结束、确认完成、看板交接与受管/团队派发的后端和前端门禁统一复用它。逐回执快照资格只允许当前后端不在途的 `UNKNOWN` 或已证明退出的旧后端遗留回执；弹窗前后分别预检和锁内重验，runtime 忙、原 owner 存活/身份不明、版本变化与畸形输入均无写入。
- 人工核实写入保持 `runtime → 账本 → 文档` 锁序与账本 revision 不变，相同结果和依据幂等且不刷新时间，不同结论或依据拒绝覆盖；全锁释放后仅对真实变更通知。原 `UNKNOWN` 同请求仍不自动或隐式重放。受管与团队派发从预检到激活保持同一 runtime 锁，并在激活前持账本重读文档；共享激活 helper 返回已取得账本与租约信息，线程失败可清理占用。
- 前端在原回执下逐条展示人工记录、资格原因与显式结果选择，草稿按任意回执 ID 安全绑定并在版本或资格变化后失效；系统验证执行与人工核实分开显示。补齐 Rust/前端回归与隔离文档验证；本机未运行测试、构建、lint、格式、检查、安装或打包，验证由 GitHub Actions 完成，结果见下，macOS 保持暂停。
- 最终结果：PR head `809549b374d3f0cb77381c115b63c55a010713ef` 的 PR CI `52685165141` 成功（Rust 461 passed / 7 ignored，前端 67 文件，`taskWorkbench` 70 项、`taskCardModel` 10 项，真实 CLI 与 HTTPS 通过），已合入 `main`（`067a1fbbaf0d37361caaece8e5807ad2a4b3b937`）；主线 CI `52686248874` 的 `changes`、`frontend`、`rust-windows` 通过，macOS 按暂停策略跳过。

## 外部操作与任务释放/取消/恢复竞争修复（任务 54，PR #237 已合入）

- `execute_authorized_external_operation` 确认后不再先读账本和文档再单独预占回执：`runtime → 账本 → 文档` 锁内重新核对任务、项目、owner、代次、账本与文档 revision、授权对象/动作/有效期、产物绑定和幂等键，先写入待核实执行意图再释放锁执行外部系统；取消、恢复或释放先发生时不会产生外部副作用，重复请求不重复执行，过期授权和持锁失败失败关闭。
- `cancel_main_task_reservation`、`recover_main_task_reservation`（含 release）与看板交接均改为账本锁内复核文档；存在派发/执行事件的任务不能走取消预留或未派发恢复释放，`awaiting_result` 或 `UNKNOWN` 外部回执阻断全部释放路径，文档缺失的确实未执行预留仍可取消，`RecoveredReserved` 已有执行记录时保留真正接回与人工结束路径。手工 `record_external_receipt` 同样在锁内校验文档 revision，网络与对话框不持账本锁，通知在全部锁释放后按真实变更发送。
- 回归覆盖取消先于意图、意图先于取消/恢复两种时序、持锁失败无副作用、重复与过期请求、运行中/已有执行事件任务、跨重启未决回执、正常释放与通知；前端覆盖取消、未派发恢复释放、已接回任务接回与人工结束的禁用与原因，以及看板交接入口在运行中、执行记录或未决回执下隐藏。本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 GitHub Actions 完成，结果见下，macOS 保持暂停。
- 最终结果：[PR #237](https://github.com/SophiaData/AgentTerm/pull/237) head `6236a23135f2f2b150a6a071021b3a0926bf0959` 的 [Project quality 52681996831](https://github.com/SophiaData/AgentTerm/actions/runs/52681996831) 通过，已合入 `main`（`1c023484c6cfc30ea56540ccc6481a5f3a1d04aa`）；主线 [Project quality 52682975830](https://github.com/SophiaData/AgentTerm/actions/runs/52682975830) 的 `changes`、`frontend`、`rust-windows`（含 CLI 与 HTTPS）通过，macOS 暂停。

## 2026-12-30：自动团队审查证据与显式释放闸门（PR #236 已合入）

- 自动团队流程新增 `team-evidence-v1` 独立证据：严格验证 `planner → agent-1..4 → team-reviewer` 顺序、每步 start/result 配对、唯一会话哈希、确认退出、最多 4 轮回复和失败只能位于末尾；最终审查启动时绑定计划、完整前序事件、登记产物清单与可选回复摘要。旧双角色记录继续使用 `evidence-gate-v1`，历史记录不被静默改写。
- 最终审查只看到已登记产物的有界摘要（相对路径、标签、版本、字节数、SHA-256），看不到文件正文、绝对路径或原始会话；审查结果与证据在同一文档锁内原子写入。审查期间输入、产物清单或真实产物文件哈希变化时写入 `Unknown` 待核实结果且不盖章，重复相同结果保持幂等，冲突写入失败关闭。
- `release_completed_task` 仅在 `waitingInput`、对应证据有效、所有记录进程确认退出、无未决外部回执且账本与文档 revision 匹配时释放占用；`manual_end_task` 覆盖 `waitingInput`、`recoveryRequired` 与 `recoveredReserved`，只释放占用，仍要求进程全部退出且没有未核实的 `UNKNOWN` 回执。`WorkbenchView` 派生 `evidenceValid` 与 `allProcessesExited`，前端拆分完成与人工结束确认，同一 revision 下证据或进程状态变化会使旧确认失效，并显示重新核对或未决回执提示。
- 回归覆盖团队证据链、失败/阻塞后补答成功、复用会话拒绝、审查期间真实文件修改或追加产物、证据摘要敏感性、旧双角色兼容、工作台真实入口确认/人工结束、陈旧版本、未退出或身份不明进程、未决外部回执和文档/active 保持不变。独立复审 `PASS`；head `1492317d24cd6ba88e7ce22b1728c1974bdc16b3` 的 Project quality [52676865908](https://github.com/SophiaData/AgentTerm/actions/runs/52676865908) 通过（67 前端文件，`taskWorkbench` 63 项，`taskCardModel` 7 项，桌面 Rust 442 passed / 7 ignored，官方 CLI 与 HTTPS 通过）；[PR #236](https://github.com/SophiaData/AgentTerm/pull/236) 已合入 `main`（`df556074be58fbe6606f2d883f749e7c9a15e56f`），主线 [Project quality 52678013127](https://github.com/SophiaData/AgentTerm/actions/runs/52678013127) 的 `changes`、`frontend`、`rust-windows` 含官方 CLI 与 HTTPS 通过，macOS 按配置跳过。本机未运行测试、构建、lint、格式、检查、安装或打包。

## 未发布：主任务工作台持续状态推送（PR #235 已合入）

- 账本、任务文档及受控/团队派发 active 获取与 lease 释放成功后，通过容量 1 非阻塞信号触发 Tauri `workbench:changed` 空负载事件；读取、幂等写入和失败写入不通知，通知失败不影响持久化，后台线程在退出时唤醒并回收。队列补计划与恢复换绑的嵌套文档写入返回 `changed` 标志，待外层账本锁释放后再补发一次通知，避免 `workbench_snapshot` 遇到锁竞争。
- 工作台先订阅后首次加载，持续通过 `workbench_snapshot` 回读权威状态；事件风暴合并，加载/预览/轮询在途时补拉，显式操作可取消旧静默读取，1900 秒后事件仍可刷新但不重启轮询。订阅失败仍可读取、手动刷新和返回窗口核对；任务或产物版本变化时隐藏失效预览。二次确认同时绑定账本与文档 revision，推送更新后只让旧确认失效，不重挂任务卡或清空其他草稿。
- 回归覆盖后端真实写入、只读/幂等/失败、派发 active 与 Drop 终态、订阅失败、事件合并、延迟响应、变更期间再通知、静默读取期间显式操作、预览在途和轮询到期更新。独立静态复审 `PASS`；[PR #235](https://github.com/SophiaData/AgentTerm/pull/235) head `e40e963e3b634e02f796502018ad2e869eb5d289` 的 [Project quality 52668933005](https://github.com/SophiaData/AgentTerm/actions/runs/52668933005) 通过（前端 67 文件、`taskWorkbench` 56 项与 memo 5 项，桌面 Rust 421 passed / 7 ignored），已合入 `main` `74254b12986cd8254b85939148f987743f38e70e`；主线 [Project quality 52670002304](https://github.com/SophiaData/AgentTerm/actions/runs/52670002304) 的 `changes`、`frontend`、`rust-windows` 通过，macOS 暂停。本机未运行测试、构建、lint、格式、检查、安装或打包。

## 未发布：主任务历史只读回看（PR #234 已合入）

- 工作台新增主任务历史列表与只读详情：从固定账本目录的任务文档日志派生历史，不改变当前主任务占用权威；同一 `taskId` 的不同 `generation` 独立分页展示，按文件更新时间倒序和规范文件名稳定排序。
- 历史项展示更新时间、工作范围、负责人、事件与产物数量、末次可核验状态和证据状态；前端使用当前快照的 `taskId`、`generation`、`projectId` 三项精确匹配标记账本当前项，不推断完成或取消。
- 详情展示计划、事件、产物和证据状态，证据由既有 `evidence-gate-v1` 检查器核验，产物只读预览复用已校验记录且不提供查询刷新。历史扫描只收集规范日志名与元数据，按页按需验证，坏日志、身份不符或符号链接项单独计入不可读数量，锁与归档不进入历史，原文件不修改。
- 回归覆盖同 ID 不同代、稳定翻页、账本字节不变、混合坏文件与链接、旧可选字段、证据与产物变化、只读预览，以及前端原账本匹配与过期详情响应丢弃。最终源码提交 `86d8de6d2f041d6d93df28f2336ad7cbb3439f47` 的 [Project quality 52660956513](https://github.com/SophiaData/AgentTerm/actions/runs/52660956513) 通过，[PR #234](https://github.com/SophiaData/AgentTerm/pull/234) 已合入 `main`（`ab028e5a794ae0deb4f0f19664688d87039a8c38`）；主线 [Project quality 52662078258](https://github.com/SophiaData/AgentTerm/actions/runs/52662078258) 通过（Rust 411 passed / 7 ignored），macOS 保持暂停。本机未运行测试、构建、lint、格式、检查、安装或打包。

## 未发布：自动团队流程支持 Codex 会话

- 自动拆解、补充回复、恢复后继续与后端团队接力按任务关联的 Claude Code 或 Codex 会话分派；Agy、会话不匹配、跨项目、旧 revision 等仍拒绝。
- Codex 团队回报复用结构化 JSONL 校验，按线程启动、轮次开始、完成事件和完成顺序解析；缺少完成标记、半行或非法 JSON、事件乱序及完成后的尾随事件进入未核实，不当作成功。
- 回归使用隔离假 CLI 覆盖只读沙箱、Web 搜索关闭、禁用子代理、JSON 输出、四个全新会话顺序和 session hash 不落原始 ID；另覆盖 Codex 自动拆解、等待补充、继续运行、切换 CLI 拒绝及按所选 CLI 显示费用。全程不涉及真实登录、账号、Cookie、Token 或线上模型。
- 本机未运行测试、构建、lint、格式、检查、安装或打包，验证由本 PR 的 GitHub Actions 完成，结果见下；macOS 保持暂停。
- [PR #233](https://github.com/SophiaData/AgentTerm/pull/233) 已合入 `main`（`83c5247f136eacadcc06c30bb075e909fe0fd439`）；最终源码提交 `d8920a81d4abb6233d8ab16a027b14cb404daee3` 的 [Project quality 52650855394](https://github.com/SophiaData/AgentTerm/actions/runs/52650855394) 与主线 [Project quality 52651843734](https://github.com/SophiaData/AgentTerm/actions/runs/52651843734) 全部启用项通过，macOS 保持暂停。

## 未发布：Hologres 可选数据源通道只读硬门核验（暂不启用）

- 核对本地 `data-mcp` `master`（`d4ce98f3c01f20fd194f3bf9365cfbdae260599b`）：Hologres 查询服务以 `autocommit=True` 建立连接并直接执行 SQL，没有配置数据库级只读事务或证明只读账号边界。SQL 文本策略也明确说明它是保守词法检查，不能代替数据库授权边界。
- AgentTerm 继续保持 Hologres 拒绝逻辑，不增加引擎选择、证据引擎接受或安装态 Hologres 假网关验收，避免把文字检查表述成受控只读。Hologres 是可选的数据源通道，当前关闭不构成 AgentTerm 核心交付或开发开工阻塞。
- 下一步需在独立 `data-mcp` 任务中补充可验证的数据库级只读能力及负例验证，再恢复 AgentTerm 任务 49；本切片没有代码改动，也不涉及真实登录、账号、凭据、生产查询或写入。

## 未发布：外部 Codex 待核对目标恢复

- 修复在途提交容量边界：记录与在途锁共享每项目 20 条持久化预算，新在途锁在调用 Codex 前优先落盘；已有 20 条在途锁时，第 21 条会明确阻止且不调用 CLI。旧格式恢复时最多把 20 条目标视为已持久化，优先保留全部在途锁，其余只作为当前窗口记录并明确标记未持久化。
- 只有后端明确返回 `running`、`completed`、`failed` 或 `interrupted` 且会话、轮次匹配时才解除恢复锁；`unverified`、未知或缺失状态继续显示待核实并保留持久化锁。存储损坏、无效或不可用时仍降级为内存模式并保留原值。
- 回归覆盖重启后的待核实标记与重复提交拦截、`unverified` 保持锁与后续明确核对解锁、明确移除、20 条在途上限、第 21 条阻断、共享预算优先保留，以及旧格式 20+20 数据只恢复 20 条逻辑持久化目标。
- 工作台「外部 Codex 会话」按项目持久化最多 20 条待核对目标的最小元数据，只保存动作、会话 ID 和轮次 ID；重启或重新进入项目后恢复列表，由用户逐项手动只读核对，恢复和展示不会自动调用 CLI。
- 当前窗口可继续核对超过持久化上限的目标，提交成功后收敛为前 20 条持久化记录与最近 20 条当前窗口记录；移除记录只更新列表，不解除在途提交锁，迟到回执不会重建已移除目标。
- 回归覆盖最小元数据、恢复后手动核对、待提交重复拦截、取消保留旧目标、多目标与同轮次去重、当前窗口溢出、移除不调用 CLI、迟到回执、损坏或无效存储，以及本地存储不可用。
- 本机未运行测试、构建、lint、格式或打包；[PR #232](https://github.com/SophiaData/AgentTerm/pull/232) 最终 head `be80bcb46547422df517a789c06f47bc4d0bc778` 的检查通过并已合入 `main`（`1825b431aa266ab1476b91c3fb4343f2591eebcc`），主线 [Project quality 52645732048](https://github.com/SophiaData/AgentTerm/actions/runs/52645732048) 通过，macOS 保持暂停。

## 未发布：Windows 安装版长时活跃任务待核实与显式续接（PR #228 已合入）

- 手动 CLI 会话历史在 Windows 直接启动 PTY 时记录根进程 PID、系统启动 token 与 Kill-on-Close Job 隔离证明；Windows 启动改为先挂起创建 CLI 根进程，在 `AssignProcessToJobObject` 并核对 Job 归属及活动进程计数后再恢复线程，使 `cmd.exe`/`.cmd` 派生的后代在 CLI 开始前即受禁止逃逸的 Job 约束；任一 Job 步骤失败回退普通启动且不写入隔离证明。会话移除或桌面进程退出时关闭最后一个 Job 句柄，由内核终止同 Job 的全部后代，不只依赖根 PID 检查。非 Windows 无法证明旧进程退出时继续拒绝异常续接。
- 异常未结束记录统一显示「结果待核实」。只有存在合法 CLI 会话 ID、无同工具同 CLI 会话运行、旧根进程可核实为已退出或 PID 已复用且具备隔离证明时，后端才返回 `recoveryAllowed=true`；前端仅在显式 `true` 时启用「确认接续」，旧后端或缺失字段按拒绝处理。
- 异常「确认接续」仅从前端绑定源历史记录 ID；后端在同一次预留内读取最新匹配历史，只要有未结束记录就必须与显式来源 ID 完全一致，拒绝旧记录、旧快照和空 ID。正常历史接续与更新自动恢复不传该 ID；更新恢复快照会过滤未结束或被同一对话较新异常覆盖的项。
- 「确认接续」沿用明确 CLI 会话 ID 续接，不使用 `--last`；只有显式续接成功启动新 PTY 后才把原异常记录写为「已确认接续，原结果待核实」，这不代表任务成功，启动失败保留待核实且不自动重试。
- Windows 回归让真实 `.cmd` 根进程直接等待写入自身 PID 并睡眠的 PowerShell 后代，并发排空 PTY 并响应终端查询，显式终止根 `cmd.exe` 后后代仍存活且留在 Job 内，关闭 Job 时后代退出；同时覆盖 BrokenPipe 结束读取、原子 PID 文件发布和旧根进程已消失但缺少隔离证明时恢复门禁继续拒绝。
- Windows 安装态 Claude 会话隔离探针在最后一轮提交后等待隔离 transcript 文件长度实际增长或新增非空会话并稳定约 750 ms 再关窗；目录短时不可读、文件减少或回到基线不会被视为成功，fixture 诊断只输出白名单会话标记的缺失、重复和意外计数。
- 扩展 Windows 安装版真实 Codex 0.180.0 回环探针，保持长时模型连接至少 60 秒；保持期间持续确认 `recovery-disconnected` 与 `recovery-long-timeout` 均未出现，不只依赖 CLI 进程存活。随后只强制终止桌面与旧 CLI，核对重启后待核实、确认前无自动启动或自动重发；显式确认后 `resume <id>`，新输入只在 `codex-recovery-after-submit` 后发出并保留原上下文。探针与 CI 均使用本地回环和隔离配置，不需要真实登录、账号或凭据，不代表真实在线模型验收。
- 本机未运行测试、构建、lint、格式或打包，完整验证交给本 PR 的 GitHub Actions；macOS 保持暂停。
- 最终结果：[PR #228](https://github.com/SophiaData/AgentTerm/pull/228) 最终 head `72cd0a54a0b3cd75507d2ca3a29b0572cdd13fd0` 已合入 `main`（`d76050da10a5e2a08961621bde27347dda8ebbdf`），主线 [Project quality 52629459721](https://github.com/SophiaData/AgentTerm/actions/runs/52629459721) 通过；主线 Build packages `52630697110` 验收通过但发布步骤返回 ENEEDAUTH，macOS 保持暂停。

## 未发布：外部 Codex 活跃轮次显式中断

- 工作台「外部 Codex 会话」为已确认的运行中轮次增加「中断当前轮次」入口；Rust 原生确认框列出项目、会话和轮次，取消不发送请求。
- 中断前后重新核对已登记项目、已加载非临时会话和精确当前轮次，再调用 Codex `turn/interrupt`；确认期间会话、轮次或项目变化时拒绝误中断后继轮次。
- 发送后断线或结果异常只保留原项目和轮次供只读核对，不自动重试；成功回执仅表示中断请求被接受，仍需核对原轮次是否进入中断状态。项目切换后到达的迟到响应不会更新当前页面。
- 扩展真实 Codex CLI 回环探针，在一个可保持运行的模型轮次上验证错误轮次不会中断当前轮次、精确中断后状态变为 `interrupted`，并可重启恢复后继续只读核对；该证据使用隔离配置与本地回环，不代表真实在线模型或账号验收。
- [PR #227](https://github.com/SophiaData/AgentTerm/pull/227) 已合入 `main`（`2992fbb`）；主线 [Project quality `52615129988`](https://github.com/SophiaData/AgentTerm/actions/runs/52615129988) 通过。

## 未发布：ACP 受监督审批

- 修复 ACP 权限栏 `Alt+Y` / `Alt+N` 快捷操作：批准只选择唯一且显式 `allow_once` 的选项，不再把缺失类型默认成允许，也不会选到 `allow_always`，条件不满足时保留待批请求；拒绝只选择唯一 `reject_once`，缺失、未知、空 ID、重复 ID 或多候选时改为取消，不能悄悄永久拒绝。按钮会按结构化 `kind` 显示单次/持续动作语义，避免 CLI 名称误导。
- Rust 后端新增受校验的快捷动作入口，按会话、当前待批请求、选项 ID 与显式 `kind` 再次核对；ACP 权限报文显式 `sessionId` 与已绑定 CLI 会话不符时拒绝，未携带字段的旧协议保持兼容。
- 长期授权选项在界面标明「持续允许/持续拒绝（范围由 CLI 管理）」，人工点击后由 Rust 原生确认框核对项目、会话、当前操作、`tool_call_id`、待批请求代次与选项类型，取消不发送，确认后重新核对同一请求再提交；热键不能触发长期授权。
- 移动端同步过滤未知或长期选项，只保留有效的一次性选项并标明单次语义，继续提供取消；在途重复的原始 `requestId` 不会进入队列，请求完成后再次复用相同原始 ID 时会分配新的不透明请求 ID。
- 每个 ACP 待批请求使用 AgentTerm 独立稳定的不透明请求 ID，原始 JSON-RPC ID 保留字符串/数字类型仅在 Rust 写回 CLI。旧手机或桌面回执在新请求复用相同原始 ID 时无法误批；daemon 按会话与快照版本替换旧 pending，低版本旧同步/清理不能覆盖较新请求或已排队回执，跨会话同请求 ID 被拒绝，移动端轮询遇到过期回执后继续运行。
- [PR #225](https://github.com/SophiaData/AgentTerm/pull/225) 已合入 `main`（`9ecc0a6`）；PR 质量门 `52581602144` 与主线 [Project quality `52582859566`](https://github.com/SophiaData/AgentTerm/actions/runs/52582859566) 均通过。

## 未发布：Windows 安装版 Claude 待批期间跨会话输入隔离

- 扩展 Windows 安装态真实 Claude CLI 探针：第一会话第二次 Write 待批时，经真实 UI 新建并输入第二会话独立文件引用，核对只有第二会话收到自己的 Enter、上下文与工具回执，第一会话未批准或拒绝且没有写入或提前回执；再明确切回第一会话按 Esc 拒绝原工具 ID，并保留继续输入、既有切换、关闭第二会话和桌面重启续接证据。
- [PR #226](https://github.com/SophiaData/AgentTerm/pull/226) 已合入 `main`（`2d9ebfa`）；[Windows Build packages `52604370817`](https://github.com/SophiaData/AgentTerm/actions/runs/52604370817) 与主线 [Project quality `52606947929`](https://github.com/SophiaData/AgentTerm/actions/runs/52606947929) 通过。

## 未发布：外部 Codex 会话只读核对

- 工作台「外部 Codex 会话」在向已加载的真实 app-server 活跃轮次追加指令后，保留原项目、会话和轮次的只读核对入口，可查看原轮次运行中、已完成、失败、中断或结果待核实。
- 核对只读取原会话与有限轮次状态，不查看对话原文或日志，不会自动重发、审批，也不会启动新会话或任务；没有安全连接时给出可操作说明。
- 明确取消不按成功处理；原轮次完成只表示该轮次状态，不代表追加指令已执行或任务已交付。

## 未发布：Windows 安装版 Codex 原生审批验收

- 扩展 Windows 安装态真实 Codex 0.180.0 检查：通过原生 `exec_command` 审批提示批准一次命令、按 Esc 取消一次命令（Abort），再在同一会话继续输入；核对独立工具 ID、批准与取消回执、批准文件存在且取消命令未创建文件。

## 未发布：Windows 安装版 Codex 重启续接验收

- 扩展 Windows 安装态真实 Codex 0.180.0 检查：前两轮文件引用后正常退出桌面，确认恢复快照记录明确 `cliSessionId`，重启后核对原生命令 `resume <id>` 且未退回 `--last`，再继续第三轮文件引用并验证完整上下文。

## 未发布：Windows 安装版 Codex 桌面输入验收

- 增加 Windows 安装态真实 Codex CLI 的项目文件引用检查，验证同一会话连续两轮输入、Enter 前未提交以及首轮上下文保留。
- 修复验收探针的隔离用户目录缺少 `AppData/Local/Temp` 导致真实 Codex CLI 启动即退出的问题，并在安装版复验两轮文件引用。

## 未发布：Windows 安装版拒绝写入验收

- 增加 Claude Code 在同一会话批准一次后用 Esc 拒绝下一次写入的检查，核对独立工具 ID、用户拒绝回执、项目文件和后续会话输入。

## 未发布：结构化复核事件完整性

- 结构化 Reviewer 事件流出现损坏 JSON、错误事件、重复终止事件或缺少 Claude 成功标记时，裁决失效并进入返工。

## 未发布：复核输出完整性

- 非结构化 Reviewer 输出最多在内存保留 64 KiB。输出超限、读取中断或结果未收齐时，工作流按无效复核处理，返工一次仍失败则暂停交付。
- 双 Worktree 同时创建复核目录时，后到的任务会再次核对目录类型和链接属性，确认安全后继续复核。

## 未发布：Windows 验收与日志上限收口（2026-12-29）

- PR #211 的 Windows 安装态、最小窗口、npm 包和 data workbench 验收通过并合入主线。
- PR #214、#215 分别限制 Coder/Reviewer stderr 和非结构化 Reviewer stdout 的磁盘占用，均通过 GitHub Actions 质量门并合入主线。
- npm 发布流程已完成构建和验收，发布步骤返回 ENEEDAUTH。可信发布授权待核实，agentterm@0.2.0-rc.22 尚未发布。

## 未发布：Reviewer 输出日志上限（2026-12-29）

- Reviewer 的非结构化 stdout 也改为有界尾部排空，REVIEW_OUTPUT_LIMIT 以内保留最新输出和截断标记，避免复核响应文件无限增长。
- 本轮完整验证交给 GitHub Actions，未在本机运行测试、构建或打包。

## 未发布：受管 CLI 诊断日志上限（2026-12-29）

- Coder 和 Reviewer 的 stderr 改为后台排空并保留有界尾部，诊断文件最多占用 DIAGNOSTIC_LIMIT，超出部分保留截断标记和最新输出。
- 本轮完整验证交给 GitHub Actions，未在本机运行测试、构建或打包。

## 未发布：Windows npm 可信发布（2026-12-29）

- 增加 GitHub Actions 手动 npm 发包入口，核对主线质量门和 Windows 安装态验收后，通过 npm OIDC 发布候选版到 next 标签。
- README 增加 npm 安装命令。当前 npm 注册表仍为 0.2.0-rc.21，rc.22 待发布。

## 未发布：Windows 安装态最小窗口验收（2026-12-29）

- 新增已安装 Windows desktop 的最小窗口探针，将窗口调整到 720×520，核对真实窗口矩形和 Claude Code 入口可访问性。
- 该检查接入 GitHub Actions 的 Windows `Build packages` job，仍保持 macOS 暂停。
- 这项验收只覆盖窗口布局约束，不替代真实登录账号、真实输入、审批、业务数据、移动设备、签名、公证或 macOS 真机验收。

## 未发布：Windows 安装态运行中资源采样（2026-12-29）

- PR [#208](https://github.com/SophiaData/AgentTerm/pull/208) 已合入 `main`，合并提交为 `20e7e5e`。
- Windows 安装态探针在真实 Claude CLI 回环请求期间识别桌面、WebView2、`agenttermd` 和 CLI 进程，采集空闲、请求执行中和审批写入后的 RSS、累计 CPU 时间以及隔离日志/transcript 增长。
- GitHub Actions 同时验证 Windows NSIS 安装态、桌面退出清理、移动 HTTPS 资源、Windows npm 包和 data workbench 安装态。macOS 检查按当前安排跳过。
- 本轮不把回环 fixture 当成真实业务验收，真实登录账号、真实业务数据、实际移动设备、长时资源预算、签名、公证和 macOS 真机仍待完成。

## 未发布：PR-1 底线止血（2026-12-22）

- 后端 worktree / daemon 共 14 个命令离开 UI 主线程（`async fn` + `spawn_blocking`）；git、gh 子进程 30/120 秒超时后终止，daemon TCP connect 2 秒、读写 3 秒超时并返回可读中文错误。
- PTY 每 16 毫秒合帧、ACP 快照每 60 毫秒只送最新且不再持锁 emit；修复 OSC 序列截断、ACP 关闭帧竞态与单条过期权限回包拖垮整次快照；Windows Job 绑定失败记录告警；会话退出向 daemon 注销并用真实项目 id 注册。
- 终端：写入按动画帧合并，去掉 DOM 滚动 hack 与 `terminal.refresh`，接入 WebGL（上下文丢失自动回退）、Unicode 11、链接与 Ctrl/Cmd+F 搜索栏。
- Codex CLI 粘贴：剪贴板文件列表、截屏与拖入文件转成临时文件路径，引号转义后写入 PTY（#126）。

## 未发布：内部智能体能力集合规划（2026-12-16）

- 明确 T3Code、MultiCA、Orca 只提供功能参考；AgentTerm 自己实现会话/权限、任务板、编排、并行隔离、远程/移动审批、Git 审查和自动化能力，不接入三个项目的 CLI、MCP、账号、服务或运行时。
- 方案采用分阶段实现：先验证本地串行基线，再扩展并行隔离和远程控制；分期不代表缩减产品目标。
- 真实 Claude 团队接力仍受损坏任务账本阻塞，未用新规划绕过既有验收缺口。

## 未发布：自动团队接力（2026-12-16）

- 新增自动拆解入口：规划角色先生成带负责人和验收条件的步骤，系统再按顺序派发四个执行角色和验收角色，逐步传递前序结果。
- 任务抽屉新增自动派发、进度刷新和人工追问；遇到阻塞只续接当前步骤，最多四轮，旧的受控派发入口继续可用。
- 失败、未知结果、重复会话和审查失败都会保留主任务占用，后端只保存 CLI 会话摘要，不自动重放或释放任务。
- 补充恢复边界：已有团队执行记录不能通过“取消预留”释放；安全接回且所有尝试确认退出后，才允许人工结束并释放占用。
- 本轮已通过 Windows 本地完整质量门；真实 Tauri GUI 与已安装 Claude CLI 的端到端验收仍待用户完成。

## 开发协作规则（2026-12-04）

- 基础文档导航改为条件路由，长期读写规则集中于 [AGENTS.md](AGENTS.md)，现有专题职责见 [项目索引](PROJECT_INDEX.md)；旧状态过程独立归档。当前文档任务的范围、授权和验证见 [交接记录](docs/handoffs/parallel-checkpoints.md)，集成状态以关联 PR 为准。
- 为避免多个会话互相覆盖和中断丢进度，改为每个会话一个 worktree/分支，独立任务并行开发，公共记录与 PR 串行集成。
- 当任务允许 Git 写操作时，完成小步骤、长检查前、交接或结束前提交并推送任务分支；允许标明缺口的 WIP 保存，应用正式交付仍须质量门通过。恢复依照任务交接记录，并核对远端提交与共享资源归属；当轮禁止提交/推送时只保留获准的本地断点。
- 本轮只改开发规则；合入后已有会话须在安全断点更新规则，产品运行时并发策略与历史验收状态不变。

## 0.2.0-rc.20（2026-12-03，测试版）

- ACP 对话界面改版为 Claude 桌面风格：820px 居中阅读列、紧凑顶部状态栏（含本轮计时和工作目录徽标）、右侧贴合气泡、无边框正文、欢迎卡片，并将模型/思考强度切换收进输入框左下角。
- 富文本增强：支持 GFM Markdown 表格与列对齐、任务复选框、分割线、删除线、斜体、多行引用及仅允许 `http(s)/mailto` 的安全外链（含括号 URL）；继续保留代码块复制原文格式。
- 工具卡片新增类型标签（读取/编辑/执行/搜索/联网/工具）、状态符号与参数路径摘要，兼容折叠状态预览；输入框支持随内容自动增高（38–180px）并优化中文输入法确认拦截；权限栏支持 `Alt+Y`/`Alt+N` 快捷审批。
- 未发布安全修复：会话启动现在必须使用仍登记的项目目录；Agy MCP 配置写入改用随机独占临时文件并拒绝链接/reparse point，避免未授权目录启动和固定临时文件竞态。
- 补修显式停止与 PTY watcher 的结束竞态：停止原因先登记，由 watcher 统一保留尾部输出、finished 快照和结束记录；历史输出字节改用累计偏移，重复结束事件先校验再忽略。

## 0.2.0-rc.19（2026-12-02，测试版）

- 取消顶栏 Agy 额度展示功能：移除顶栏限额徽标、前端定时轮询与后端 `get_agy_quota` 采集接口（完整回退 PR #120）。
- 重启或升级应用后自动恢复此前活跃会话，减少更新中断；支持多 Agy 会话并发运行并共享 `agentterm_scheduler` MCP 配置。

- DSH 图片选择后显示读取状态，可在读取中移除；读完前不会漏图先发送。清空或切换会话后旧图片不再出现，多次上传合计最多4张。中文选词不误发消息或停止任务，旧发送回执不干扰新会话；发送失败继续保留草稿和图片。
- 修复 Windows 原生拖入图片被窗口默认处理拦截，以及图片预览被安全策略挡住的问题；图片拖入可送达，缩略图正常显示。

- DSH 工具和思考详情默认折叠，工具卡先显示标题、状态和简短结果；流式刷新不再覆盖手动展开/收起。失败摘要保持可见，输入与输出可复制原文，代码块复制保留换行、缩进和末尾空格。
- DSH 停止按钮、Esc 与 `/stop` 共用当前轮次的取消意图，避免重复发送；显示“正在停止”，超过 10 秒未结束时保留执行状态并提示核实。恢复界面后继续显示原生保存的停止等待，过期请求不能停止新一轮；待审批有独立提示。
- 关闭会话等待超过 10 秒时保留标签并提示核实，解除界面的操作锁；重试复用尚未返回的请求，迟到回执不再继续关闭。已确认停止但输出释放失败时仍显示已结束。
- 更新后恢复只接续有明确对话标识的记录；缺少标识时保留记录并提示新开终端，批量恢复跳过未知对话，避免误接“最近一次对话”。
- 修复终端粘贴等待期间移开焦点后，旧内容仍可能送入 CLI 并抢回焦点的问题；重新聚焦后的主动粘贴正常保留。

- 撤下此前加入的 DSH 协调入口、独立任务服务、专用执行桥及配套构建项，协调工作流改为独立项目。
  AgentTerm 继续专注命令行与会话管理，保留 DSH 普通 ACP 会话接入；已有任务数据不清理、不迁移。
- 历史恢复遇到同项目多会话候选时不再按时间接近程度猜测，避免把其它标签的对话接过来。
- 修复 ACP 停止可能卡住、快速启动退出丢失会话记录，以及连续权限请求相互覆盖的问题。
- 发送成功回执保留等待期间新写的草稿与新加的附件；发送失败保留原输入供重试。
- 修正 ACP 测试的 Windows 路径断言，分别验证 Windows 与 Unix 平台行为。

## 0.2.0-rc.18（2026-11-27，测试版）

- 新增 DeepSeek Harness（`dsh`）原生 ACP（Agent Client Protocol）接入：支持自动探测本机 DeepSeek Harness 与 Windows 免黑框直启，在工作区内置结构化 ACP 对话面板，完整支持流式输出、工具调用卡片、权限确认转发、停止当前轮次、定时任务 HTTP MCP 挂载、会话恢复与 5 套皮肤联动。

## 0.2.0-rc.17（2026-11-26，测试版）

- 新增工作区与终端多皮肤切换：顶栏提供「皮肤」选择器，内置深墨默认、清爽浅白、北欧冷蓝、暖棕护眼、暮夜松绿 5 套皮肤；界面配色通过 CSS 语义变量实时联动，xterm 终端配色同步原地刷新、不中断或重连运行中的 CLI，并在本地记忆用户选择。

## 0.2.0-rc.16（2026-11-26，测试版）

- 新增更新前与退出前活跃任务检测：点击更新或下载期间发现运行中的终端会话、受控任务或定时任务时，不再直接强制退出，支持「仅下载安装包（稍后安装）」与「保存会话并立即更新」。
- 新增更新重启后任务与会话恢复：退出更新前持久化当前会话（含自定义标题、项目路径与 Claude Code UUID），重启后通过顶部「更新后恢复」面板一键接续（Claude Code `--resume` / `--continue`、Codex `resume --last`、Agy `--continue`），并提示前往「任务记录」或「定时任务」处理中断任务；「最近会话」同步增加「接续对话」入口。
- 修复子代理或工具调用停顿期间会话状态反复跳变及误报「已完成」的问题：过滤纯 ANSI 光标/控制序列与短输入回显，仅在实质输出时标为「输出中」，静默 4 秒后平稳回落为「运行中」。

## 0.2.0-rc.15（2026-11-26，测试版）

- 修复终端剪贴板错误提示残留：增加「关闭」按钮、6 秒自动清除，并在正常输入或重连状态切换时自动清零。
- 后台定时调度轮询线程接入优雅退出信号，退出应用时可立即唤醒收口。
- 左下角「项目管理」列表展开展示全部已添加项目，标出当前项目并支持逐项移除确认。
- 会话标签、侧边栏和终端头部新增输出活跃度三态标识（脉冲「执行中」与静默 2.5 秒后的「已完成」高亮提示）。
- 版本更新改版：移除顶栏裸文本与原生弹窗，改为右下角深色浮层卡片展示版本状态、更新说明与一键更新。
- 合并此前可靠性加固与技术债清理（PR #95、PR #96）：会话启动/历史/绑定竞态收口、夏令时与任务停止校验、TUI 配置损坏保护及无用旧组件清理。

## 0.2.0-rc.14（2026-11-25，测试版）

- 修复终端不能复制粘贴：补齐原生文本剪贴板、复制/粘贴按钮与常用快捷键。
  选中文字时 Ctrl+C 复制，未选择时仍中断 CLI；Ctrl+V、Ctrl+Shift+C/V 和 macOS ⌘C/V 可用。
- 终端写入超时后封锁该会话输入，取消尚未开始的请求和剩余分块；重新连接仅恢复显示，
  不能让旧输入继续排队。已交给操作系统的当前写入仍属于送达未确认，需要核对输出后结束会话。
- 积压容量改为原子预留，并在请求结束或丢弃时释放；并发输入也不能突破 1 MiB 上限。
- 大段粘贴部分送达后若被拒绝，暂停输入并保留输出和结束入口，避免后续回车接到半段粘贴上。
  整段尚未发送的容量拒绝仍可恢复，正常大段粘贴继续按 16 KiB 分块发送。

## 0.2.0-rc.13（2026-11-25，测试版）

- 修 #87：终端写入改到每个会话自己的写线程，全局会话表不再被阻塞的写入占住。CLI 不读输入时，
  其他会话的查看、结束和退出仍然可用；写入超时或积压过多会返回可操作的提示。
- 修 #88：一次粘贴大段内容不再被判为“积压”而断开终端。输入按 16 KiB 分块排队，只有真正的
  积压（超过 1 MiB 未发出）才拒绝，且只丢弃那一次输入，连接保持可用。

## 0.2.0-rc.12（2026-11-25，测试版）

- “待确认”任务现在由后端拒绝手动运行，不再只靠面板按钮禁用；绕过界面直接调用也无法执行。
- 清理内部多余的 `Optional` 类型别名，改用标准写法。

## 0.2.0-rc.11（2026-11-25，测试版）

- 定时任务日志只把“写坏了、解析不了”的尾行当作断电残行自愈；解析成功但校验和不符的记录
  仍然直接报错，避免回退到上一版本、把已删除的任务复活。
- 认证失败限流改到“拒绝之后”才判定：猜错令牌的次数照样封顶，但持有正确令牌的会话永远
  能通过，本地进程无法再把其他会话锁死。
- 更新安装助手改为内联脚本并固定使用系统目录下的 PowerShell，不再往临时目录写 `.ps1`，
  消除了被替换的窗口，也不再残留脚本文件。

## 0.2.0-rc.10（2026-11-25，测试版）

- 检查更新改为先关闭应用再启动安装器：不再出现安装器与运行中的应用争抢文件，也不会绕过会话收尾。
- “立即运行”不再卡住整个面板，可随时“停止运行”，执行结果照常记录；手动运行不再跳过一次排期。
- 退出应用时会取消正在执行的定时任务并等待结果落盘，避免 macOS 留下孤儿进程或丢失运行记录。
- Agent 创建任务时回报的“计划时间”改为真实的下一次执行时间，暂停任务也显示启用后会跑的时刻。
- 定时任务日志遇到断电造成的尾部残行会自动归档并重建，不再永久报“校验失败”。
- 崩溃后残留的 Agy 定时任务 MCP 配置会在下次启动时清理；认证失败限流只影响失败的那个令牌，不再锁死其他会话。
- CLI 正常退出但留下子进程时记录为成功并注明已清理，不再误报失败。
- 任务产物扩展到 CSV、日志、YAML、HTML 与常见源码文本。

## 0.2.0-rc.9（2026-11-25，测试版）

- 修复 rc.8 升级后旧定时任务记录校验失败的问题；没有待确认字段的历史记录继续可读。
- rc.8 写入的、带默认待确认字段的记录同样可读，读取时兼容两种历史哈希，写入继续使用当前格式。
- 新增旧存储格式兼容回归，避免新增默认字段改变历史哈希输入。

## 0.2.0-rc.8（2026-11-25，测试版）

- 修复定时任务推进失败后重复执行、DST 日计划、Agent 创建任务未经确认即启用。
- 账本和四套日志压实增加可恢复标记，崩溃后不再把已有账本当空账本。
- 调度令牌改走 Bearer 环境变量，使用系统安全随机数，并加入并发、超时和防重放保护。
- 桌面加入单实例约束；调度输出读取、Unix 进程组停止和主线程 I/O 增加边界。
- Windows、macOS 和 Linux 都执行完整质量门；npm 包改为内置真实 Windows 桌面程序。
- 回测前端定时任务、分隔条、文件搜索、窄窗键盘访问、任务重挂载和 ErrorBoundary。

## 0.2.0-rc.7（2026-11-25，测试版）

- 顶栏“定时任务”入口收为时钟图标，减少顶栏占用；悬停、读屏和展开状态仍能明确说明用途。

## 0.2.0-rc.6（2026-11-25，测试版）

- 修复 Windows 定时任务参数注入、输出死锁、超时进程残留和并发运行边界。
- 定时任务、项目、会话历史、任务文档和账本在达到容量上限后会自动归档旧日志并继续工作。
- 自更新支持测试版与正式版顺序比较、GitHub SHA-256 校验和安全临时文件。
- 任务文档锁增加退避重试；完成或人工核实后可释放主任务占用。
- WebView 重载、窗口恢复和连接失败时从后端对账会话，未知状态可直接停止或清理。
- 标签关闭增加运行中确认与键盘关闭；1100px 和 720px 布局、坏布局恢复和 ErrorBoundary 已补齐。
- README、MIT 许可证、截图、贡献与安全说明、行为准则和 Issue 模板已加入仓库。

## 2026-11-24（Agy 定时任务能力修复）

- 修正 Agy 不接受 `--settings` 中 `mcpServers` 的问题。Agy 会话现在使用它自己的标准 `mcp_config.json` 接入 `agentterm_scheduler`。
- AgentTerm 在 Agy 会话期间只合并自己的 MCP 条目，退出时只移除该条目，不覆盖其他 MCP、插件或规则；同一时间只允许一个 Agy 调度会话，避免配置竞争。
- 版本号统一为 `0.2.0-rc.5`。

## 2026-11-24（Agent 自己创建定时任务）

- 定时任务的创建入口回到会话：Claude Code、Codex、Agy 会话会自动获得同一套 `agentterm_scheduler` MCP 工具，Agent 理解需求后直接创建任务。
- AgentTerm 自动绑定当前项目、CLI 和来源会话，并继续作为唯一的持久化调度器；会话关闭后对应工具令牌失效。
- 定时任务面板不再解析自然语言或显示创建表单，只负责查看、暂停、立即运行、删除和查看最近结果；Agent 新建任务后面板实时刷新。
- 版本号统一为 `0.2.0-rc.4`。

## 2026-11-24（定时任务交互与每日排期修复）

- 定时任务改成底部一句话输入，发送后先显示“每天时间 / 项目 / CLI”的确认卡，再创建任务。
- “每天九点”“每天晚上八点半”等中文时间现在会按真正每天时刻排期，不再误当每小时。
- 任务列表改为紧凑卡片，运行结果默认折叠，避免大段输出占满面板。

## 2026-11-24（定时任务不再干预权限）

- 定时任务只负责到点启动所选 CLI 和模型。权限、沙箱和确认方式全部沿用 Claude Code、Codex、Agy 自己的配置。

## 2026-11-24（定时任务权限对齐）

- 定时任务统一允许修改所选项目：Claude Code 自动接受项目内编辑，其余需要确认的操作直接拒绝；Codex 限制在项目写入沙箱；Agy 使用项目编辑模式和沙箱。
- 三个工具都不使用跳过全部权限的参数。

## 2026-11-24（定时任务）

## 2026-11-24（应用更新与 npm 包）

- 版本号统一为 `0.2.0-rc.3`。
- 顶部新增“检查更新”，从 GitHub Release 下载并启动 Windows 安装包。
- 新增 `npm/agentterm`，可把桌面程序随 npm 包安装后用 `agentterm` 启动。

- 新增定时任务面板：可选择项目、Claude Code / Codex / Agy、可选模型、执行指令、间隔和超时。
- 到点后应用内串行执行一个任务，保留最近运行结果；不自动跳过 CLI 权限确认。

## 2026-11-24（加速 GitHub 测试与打包）

- 为 `quality.yml` 与 `packages.yml` 启用 Rust 编译缓存（`Swatinem/rust-cache@v2`）与 `pnpm` 缓存，减少重复下载和从零编译第三方依赖的时间。
- 放开 GitHub 虚拟机多核编译，并允许独立系统的检查和打包任务同时运行；前端测试仍保持单 worker、Rust 测试仍保持 `RUST_TEST_THREADS=1` 串行执行以确保稳定。
- 同一个 PR 推送新提交时自动取消过时的旧检查任务。

## 2026-11-24（会话自动命名与手动改名）

- 新开会话后，收到第一条有意义的中文或英文提问时自动生成简短会话名（跳过 `/exit` 等斜杠命令、简单确认词以及含密钥/令牌字样的输入），不再一直只显示编号。
- 会话标题栏新增“改名”按钮，也支持双击标题直接内联改名（回车保存、Esc 取消）；手动改名后不会被后续输入覆盖，且不会重启或打断当前终端。
- 会话名称通过追加式校验事件写入本地会话历史，旧记录保持兼容；首页“最近会话”列表同时显示自定义名称与原工具/项目说明。

## 0.2.0-rc.2（2026-11-24，测试版）

- **第二个 RC 测试版**：包含自 `0.2.0-rc.1` 以来合入 `main` 的全部更新——右侧可收起项目文件浏览面板、Windows 首页地址去掉 `\\?\` 内部前缀、Windows Codex 启动入口与终端 UTF-8 中文乱码修复、Agy 默认目录检测补修，以及任务记录与停止接续机制。
- 同时提供桌面版安装包（macOS Apple 芯片 / Windows 64 位）与极轻终端版单文件程序。
- 这是**测试版**，用于先行试用与反馈；正式版以 0.2.0 为准。
- 已知限制：macOS 未签名公证，首次打开需在「系统设置 → 隐私与安全性」放行；强制退出时子进程可能残留；Agy 应用内真实中文对话及 #12 受控派发停止恢复仍待真机验收。

## 2026-11-23（项目文件浏览）

- 新增可收起的项目文件面板：逐层展开目录、点击预览 SQL/Markdown/代码等文本、刷新 CLI 新生成或修改的文件，并可打开系统资源管理器查看所在目录。
- 文件面板跟随当前项目，切换时清空旧预览；读取失败可重试。预览只读，过大或非文本文件可从系统资源管理器查看。

## 2026-11-23（首页地址显示修复）

- 首页项目地址和相关提示不再直接显示 Windows 内部的 `\\?\` 长路径前缀，例如 `\\?\E:\AgentTerm` 显示为 `E:\AgentTerm`；网络共享路径也按普通 UNC 地址显示。
- 仅调整显示文字，中文目录名、实际项目路径、会话启动和历史关联保持原值。

## 2026-11-23（Agy 默认目录检测补修）

- Windows 会补查 Agy 官方默认安装目录，即使当前 PATH 尚未刷新也能找到入口；用户 PATH 中已有的安装仍优先。
- 本机确认 Agy `1.5.15` 的版本和帮助命令可运行；应用内真实对话、中文交互与退出仍需在新包验收，自动派发尚未开放。

## 2026-11-23（停止与恢复评审补修）

- 修复停止请求与阶段更新同时发生时任务卡住的问题；后台结束但状态保存失败时，仍提供人工核实入口，未知进程继续保留占用。
- 修复 macOS 误把缺少 `/proc` 当成进程退出的问题；只有系统明确确认退出才允许接回，活进程身份不明时继续阻断。
- 增加停止竞态、旧失败不得影响新派发等回归；Windows 本地完整质量门 13 项通过，原生验收仍受环境阻塞，功能未标完成。

## 2026-11-21（停止与重启接续修复，原生验收待完成）

- 修复停止按钮的原因记录与后台停止确认冲突，保留用户最先提交的停止原因。
- 应用在执行、验收或停止途中退出后，重启可读取旧尝试的进程状态；接回前再次核实旧执行和旧协调进程都已退出，旧票据不能继续推进任务。
- 已接回任务可显式关联同项目、同工具的新会话，原关联追加到历史；原会话仍存活时拒绝换绑。接回与换绑均不会自动执行。
- 后台任务启动后显示“已提交”，状态刷新跟随真实后台派发是否结束，读取失败显示错误，有界超时保留任务占用。
- 本地完整质量门 13 项通过；Windows 新包和真实 CLI 验收另行记录，不将自动测试等同于原生或用户验收。

## 2026-11-21（受控派发状态联动）

- 受控派发进行时，任务抽屉会短轮询后端已保存的阶段，显示执行中、独立验收中、等待确认或待核实，并同步展示当前尝试记录。
- 普通手动 CLI 会话不受影响；旧 revision 的回读不会覆盖新任务状态。
- 这一步只补可观察性；停止请求入口见下一条，验收证据和完成释放仍未开放，真实桌面和真实 Claude 权限仍待验收。

## 2026-11-21（受控派发停止请求入口）

- 受控 relay 改为后台顺序运行，任务抽屉可以请求停止当前执行或验收阶段。
- 后端先记录停止原因，再请求受控进程停止；停止不确定时保留任务占用，不自动切换或释放。
- 已补停止竞态的本地测试；真实桌面点击、真实账号权限和完成释放仍待验收。

## 2026-11-21（受控派发最小入口）

- 任务抽屉在任务计划完整、已关联同项目运行中的 Claude Code 会话且账本版本仍有效时显示“开始受控执行”。
- 后端新增 `dispatch_controlled_task`，重新校验任务代次、revision、项目路径、会话绑定和工具类型；执行与验收按顺序运行，结果写回任务记录。
- 当前 relay 固定为无工具、无 MCP、无外部操作；不接管当前手动终端，不自动完成或释放任务。真实桌面点击和真实账号权限仍待验收。

## 2026-11-21（任务记录显式关联当前 CLI 会话）

- 任务抽屉现在可以把当前运行中的同项目 CLI 会话关联到任务记录，显示工具和 session ID，避免任务记录与终端靠人工猜测对应关系。
- 关联由后端校验 session 仍在运行、项目一致和任务版本有效；同一会话重复操作幂等，已经关联其他会话时拒绝静默换绑。
- 本轮只建立可追溯关系，没有开放受控派发、自动完成或外部终端接管。

## 2026-11-21（修复 Windows Codex 启动入口与终端乱码，本地测试通过、CI 与真机待验）

- 修复 Windows 下会选中无扩展名 `codex` shell 脚本导致读取不到版本号和启动失败的问题：现在会优先找 `.exe`，找不到时也能正确通过 `cmd.exe` 启动 `.cmd`/`.bat` 包装并随会话一起清理子进程。
- 修复终端乱码诱因：强制 Windows 控制台与子进程使用 UTF-8（代码页 65001、`PYTHONUTF8`、`LANG/LC_ALL`），终端字体补充微软雅黑/思源黑体回退，并避免回放裁剪与断线续接时把汉字或颜色控制符从中间截断。
- 本地 132 项 Rust 测试、83 项前端测试、构建与治理检查全绿；真机桌面跑 Codex 与中文显示需推送 CI 打包安装后实测。

## 2026-11-21（最近会话记录与一键再次打开，本地测试通过、CI 与原生待验）

- 每次打开、结束或关闭应用停掉的 CLI 会话都会把位置、工具、时间和结束原因记到本机受保护文件（不存屏幕输出或密钥），损坏或缺锁时不覆盖原记录。
- 新建会话页下方增加「最近会话」，重启应用后可直接按原项目和原工具新开一个终端，并明确说明不恢复旧窗口里的历史输出或上下文。
- 已补 9 项会话历史存储测试、4 项后端联动测试和 10 项前端测试；本地全部单元测试、前端构建、TUI 测试和治理校验通过，待推送 CI 补跑 Rust 格式/Clippy 并打包做重启实测。

## 2026-11-20（Herdr式双终端分屏，真实Claude启动与会话管理补验）

- 左侧项目栏收窄，终端占主要空间；已有两个会话可直接分屏，点击面板切换输入目标，另一个继续显示输出。
- 拖动分隔线调整比例，方向键微调、双击等分；窄空间改上下排列，返回单屏保留另一个终端。
- 切换第三个会话只替换当前面板，结束一侧不会关闭另一侧；关闭、退出和启动失败分别回归。代码6a0615d4的CI44747204310通过：前端75/Linux Rust123/Windows Rust114/TUI17；Windows包44749553746已安装exit0；真实Claude Code 2.1.326两会话的左右/上下分屏、单屏切换、侧栏开关和第三会话独立关闭已留证，见testing.md。
- 用户指出离线回显不是Claude Code后，停止并回收替身，最终截图改为真实CLI。实际输入/审批、分隔线拖动与重启恢复仍未验；两个真实空闲会话保留供用户操作。主Agent顺序实施、自检，不使用全局键盘测试或委派子Agent开发。

## 2026-11-20（独立多会话源码检查通过，原生待验）

- 同一项目可打开多个CLI，侧栏与标签直接切换；新建页、任务侧栏和切换会话都保留已有终端。
- 每个会话独立接收输出与退出事件；结束一个不关闭其他会话，停止失败保留该会话及错误；关闭后释放对应回显缓存。
- 主Agent单线程开发不再被误解为产品单会话上限；受管主任务账本策略不变。分屏、应用重启后恢复、外部进程接管与真实CLI审批仍未交付。
- 停止会影响用户聊天的全局键盘测试；取消旧单会话布局打包，避免继续验收错误的交互目标。9eea1dc5的CI44726264171成功，前端61/Linux Rust123/Windows Rust114/TUI17；尚未安装或原生验收。实际查看Herdr官方TUI及Code示例图，后续以窄侧栏、完整CLI和分屏为基准，证据与差距见PRD。

## 2026-11-20（纠正产品主入口，源码检查通过、原生待验）

- 用户截图明确要管理真实CLI Agent会话；项目与会话成为首页，中央保留CLI，任务记录退到默认收起的辅助抽屉。启动会话不要求先填任务表单。
- 当前只一个活动CLI，新建入口不冒充接管外部终端。原生会话恢复、多会话保留和审批状态后续分别实现。
- 之前可靠性修复包已安装；回显补验发现ASCII数字1缺失，原因未定，不宣称真实CLI输入验收完成。新工作区5f08cdf0通过串行CI44719966384，前端51项；尚未打包/安装/原生验收。

## 2026-11-20（CLI交互修复，自动检查通过、交互待验）

- 切回任务页时保留终端，导航提示CLI运行/结束状态；返回时恢复焦点与尺寸，小窗口不再强制360px终端高度。
- 输入顺序发送，失败提示并停止后续输入；连接失败有显式重连，重连不会另开CLI或自动重发输入。
- 运行中会话结束前确认，停止失败保留原会话；避免快速重复启动/关闭，修正Windows路径标题。
- 草稿PR30代码3b40d8e1通过串行CI44701366234：前端50、Linux Rust120、Windows Rust111、TUI17。页面实测因预览服务审批/浏览器本地文件限制未完成；原生包未重建/升级，真实CLI与用户验收未通过，未合并发布。

## 2026-11-20（任务工作台交互优化，页面验证通过）

- 任务页内直接添加项目，唯一项目自动选中；未保存计划切换页面后保留，目标和范围优先展示，负责人/目录收进可展开设置。
- 当前任务突出目标、状态和下一步，执行进度与交付文件分区，任务编号/路径/摘要按需展开；明确自动执行尚未开放。
- 操作失败后回读成功即可纠正重试，状态读取失败才暂停操作；提供明确重试入口，返回窗口自动核对。取消任务或结束安排增加二次确认。
- 应用cc9250d的完整CI与双端打包通过，前端37项测试、18项实际构建页面交互通过；Windows新包启动与切页通过。升级前发现默认项目/台账已不存在，原因未明，未重建记录，写入流程未重新做原生验收。
- 按用户新要求将测试改为单worker，Linux/Windows检查顺序执行；主Agent串行自检，无子Agent。约8.94 MiB运行缓存已回收，E盘剩余35.00 GiB；未合并发布。

## 2026-11-20（项目持久化与未派发恢复，CI与Windows原生验证通过）

- 项目列表保存到本机有界文件，跨实例读取与修改受锁保护，追加版本化快照；损坏或中断写入保留原件并提示核实，重启不再依赖内存列表。
- 增加“核实并接管预留”和“核实并释放未派发预留”：后端确认从未派发、旧进程已退出及版本匹配才操作；旧进程仍在、PID复用或结果未知时继续保留占用。
- 接管保留任务与产物文档并使旧票据失效；旧程序读取接管记录失败关闭。运行中暂停/恢复与完成释放仍未实现，#12只交付第一切片。
- 首候选在本机重命名项目文件失败，改为有界追加快照后，项目保存、重启重载、旧预留接管、存活进程防抢占和退出后释放均通过原生验证；默认账本最终空闲，文档保留。
- CI44664995322全绿：Linux后端120、Windows后端111、前端32、TUI17；新增Windows后端检查并修正两个原有测试的平台假设。6deebcf双端桌面/TUI打包成功，Mac原生与正常托盘退出仍未验。
- 本轮约69.41 MiB缓存移入回收站，E盘余约35.46 GiB；主Agent串行自检，无子Agent，未合并发布。下一步为#12运行中尝试的持久启动身份与停止核实。

## 2026-11-20（Windows原生主要流程取证）

- 用户处理安装包标签后安装成功，真实工作台验证了项目选择、账本初始化、重复提交/跨项目竞争、产物预览和版本校验、越界拒绝、取消及再次预留。
- 受控异常重启保留同一任务只读待核实，账本未变；确认项目列表重启后丢失，纳入下一项#6/#12。正常托盘退出尚未验，A1部分通过，未关闭M4验收项。
- 测试应用与WebView进程已退出，约69.33 MiB运行缓存和空temp目录已送回收站；E盘剩余约37.96 GiB。保留一项未派发的待核实测试占用，后续通过恢复流程处理，不清账本。
- 本轮仍由主Agent串行操作与自检，无子Agent、真实CLI或生产写入；同步台账、原生证据和后续恢复任务。

## 2026-11-20（单文件标签调整被系统拒绝）

- 用户已授权将已核验安装包从Low调整为Medium；实际执行返回Access is denied（退出码5），回读标签与哈希均未改变。
- 当前会话未提升且无重新标记权限；下一步需管理员终端执行同一单文件命令。阻塞为执行权限，不重复请求已给出的授权。
- 没有启动新安装器或增加运行缓存；任务台账、验收记录与实际状态同步，A1仍BLOCKED，应用原生操作NOT RUN。

## 2026-11-20（授权安装尝试与缓存收尾）

- 用户已允许AgentTerm专用安装/运行目录，要求清缓存并避免占满磁盘；安装目标安排在E盘，本轮预算为缓存512 MiB、E盘至少5 GiB余量。
- 真实安装界面报无法写入目标EXE，检测到安装器及安装包文件均为Low完整性；包声明asInvoker，标签设置来源未确认。已中止并关闭安装器，没有修改文件标签或安全策略，应用和真实账本仍未启动。
- 本轮临时探针与空运行缓存目录已回收，没有WebView或D盘构建缓存；E盘剩余约38.06 GiB。安装包和错误证据保留，不将回收站描述为已释放空间。
- macOS第2次尝试仍因GitHub arm64 runner容量不足取消，无构建步骤；停止连续重试，未把环境失败计为代码验收通过。

## 2026-11-20（原生验收前置与构建阻塞核实）

- Windows 包哈希再次核对一致；未找到已有安装或运行目录。在禁止新建目录的当前规则下，原生验收标记为环境阻塞，未安装启动、未写任务账本。
- macOS 首轮取消原因已查明：GitHub arm64 runner 容量不足，没有执行构建步骤；已对取消项发起一次重试，最终结果按验收文档记录。
- CLI 静态核查确认 Claude 原生 EXE 文件版本 `2.1.326.0`；Cursor 只有 CMD/PS1 包装，不满足当前原生入口限制。未启动 Agent、未修改全局配置，真实协议和权限仍未验。

## 2026-11-20（下一任务与阶段规划补全）

- 明确下一项为 Windows 原生桌面验收，补齐逐步清单、重启后遗留占用和未验项；更新打包结果为 Windows 成功、macOS 两项取消，取消原因尚未核实。
- 将后续工作细化为现有能力验收、恢复与证据闸门、队列及真实接力、数据任务接入、迁移与授权交付；补充 #18～#21 迁移方案、指定对象交付、Teambition 登记/回写及交付归档候选。
- 保留 #1～#17 原验收标准与状态，补充阶段依赖和通过条件；没有把局部测试或文档更新当成整项完成，没有执行线上登记或生产操作。
- 修订协作手册的理由：用户明确要求开发过程只由主 Agent 单线程工作、禁止子 Agent；同步各入口规则，自检不称独立评审。状态和证据变化须当轮更新文档，避免下次继续时沿用旧事实。

## 2026-11-20（功能 11 跨平台验收修复）

- 修复 Windows 打包时任务页与状态模块的导入冲突，状态模块改名为 `workbenchState.ts`，逻辑保持一致。
- PR 检查增加 Windows 前端测试与构建；保留对应提交的页面构建产物，供交互验收使用。
- 本轮按用户要求由主 Agent 串行实施和自检，不调用子 Agent；桌面、真实 CLI 与恢复流程仍须分别验收。

## 2026-11-19（功能 11 任务页与产物引用，待验收）

- 新增任务工作台：在已有项目预留主任务，回读目标、负责人、范围与执行/验收步骤。
- 保存接力尝试和报告摘要，重复或乱序事件不会造成重复尝试；主任务与尝试状态分开展示。
- 登记已有 SQL/报告的内容摘要与版本，预览前核对版本，越界路径和已变化内容拒绝冒充原产物。
- 保留独立终端入口；真实 CLI 派发、权限隔离和恢复释放仍待验收，没有自动生产操作。

## 2026-11-19（功能 10 后端切片，待验收）

- 新增 Claude/Cursor 顺序接力核心：先记启动意图，执行者退出并交回合法报告，才启动独立验收进程。
- 普通“完成”文本、超时、启动失败、残留进程与旧结果均不会自动放行；验收意见也不会释放主任务。
- 增加真实测试子进程、两种协议接力及失败路径回归；Windows 使用 Job Object 管理子进程。
- 本轮仅原生后端与测试，没有开放前端派发入口；真实 CLI、权限隔离、任务页面和恢复释放仍未验收。

## 2026-11-19（功能 9 后端切片，待验收）

- 新增单主任务预留账本：不同项目、窗口和进程通过同一持久占用竞争，重复领取返回冲突。
- 等待、验收和故障核实继续占用；进程退出不会把任务自动当成完成。损坏记录停止续跑，旧版本请求不能更改新状态。
- 提供初始化、查看、预留和取消尚未执行预留的后端命令；账本路径和进程归属由后端控制。
- 未接入任务页或 CLI 派发，现有手动终端不受账本控制；安全停止与完成释放仍待后续实现。

## 2026-11-19（产品规划，尚未实现）

- 将下一阶段定位为轻量数据开发 Agent 工作台，对标 Orca 的任务派发、交接与恢复能力。
- 明确主 Agent 单并发：整个本地工作台同时最多一个主任务；首版执行与独立验收顺序接力，其他任务排队。
- 补充中断恢复、重复派发、旧结果、生产授权和证据失效的验收要求；整理任务中心、只读排障、建模草稿三个阶段。
- 统一桌面与 TUI 的方向：现有桌面承载下一阶段任务页，现有 TUI 保留启动入口；旧功能验收状态保留。本次只更新文档，没有实现编排或发布新版本。
- 修订协作手册的理由：开发这个产品时也要遵守主 Agent 单任务推进，避免后台任务与独立评审交叉执行。

## 0.2.0-rc.2（2026-11-18，测试版）

修复 RC 评审提出的问题：

- **桌面终端输出不重不漏**（#8 #9）：桌面版内置终端改用"字节位置"对齐快照与实时输出——同一段内容只显示一次，快照之后的输出完整按序显示；进程退出前会等最后一段输出读完再保存，后打开的窗口也能看到最后几行（比如报错）。已在桌面版真机实测：Claude Code 界面完整显示、无重复、无缺尾。
- **退出回得去列表**（#4）：终端版选完工具、用完退出后，会稳稳回到 AgentTerm 列表；之前 macOS 直接掉回 shell、Windows 把正常退出误报为"启动失败"，都修好了。已用真 Claude 实测：启动→中文对话→退出→回到列表，全程正常。
- **测试不再动你的项目列表**（#3）：部分测试之前会读写你真实的项目清单，跑测试可能把列表弄乱；现在测试一律用临时目录，实测跑完前后你的列表完全不变。
- **打包配置格式**（#6）：进程质量检查之前因配置格式不过而亮红灯，已修正。
- **桌面版终端显示**（#5）：修掉首次打开可能重复显示、以及极短进程退出后界面卡在"运行中"的问题。

## 0.2.0-rc.1（2026-11-18，测试版）

- **首个 RC 测试版**：同时提供桌面版安装包（macOS Apple 芯片 / Windows 64 位）与极轻终端版单文件程序。
- 这是**测试版**，用于先行试用与反馈；功能与稳定性仍可能调整，正式版以 0.2.0 为准。
- 已知限制：macOS 未签名公证，首次打开需在「系统设置 → 隐私与安全性」放行；强制退出时子进程可能残留。

## 2026-11-18

- **#7/#8 极轻终端版（待验收）**：新增 `agentterm-tui`，单文件 526KB、无 WebView、毫秒启动。在终端运行 `agentterm`，选项目 → 选工具 → 直接把终端交给 Claude Code / Codex / Agy 的原生界面，退出后回到列表。已真机跑通：Claude Code v2.1.318 界面正常、可输入对话、`/exit` 后回到 shell。项目与上次工具会记住。
  - 背景：桌面版的终端内嵌因尺寸失控与首屏丢失反复空白，且运行时偏重，故改为“交接原生界面”的极轻做法，从根上避免空白。
- **#4 内置终端启动与交互（待验收）**：在项目卡片点「启动」选工具后，AI 工具会在该项目的内置终端里运行，可输入、可看输出、可关闭。已实测 Claude Code 在正确目录中启动并挂接真实终端。

- **#3 本地项目管理（待验收）**：可以通过系统原生选框添加项目，重复添加会提示，移除前先确认且只删记录。已在本机完整操作验证，测试目录中的文件保持原样。

- **#2 工具检测（待验收）**：AgentTerm 现在会检测 Claude Code、Codex、Agy 是否安装并显示版本；即使从 Finder 启动，也能找到装在 nvm、Homebrew 等目录里的工具。本机实测三类工具全部识别成功。
- **#1 菜单栏 / 托盘与小窗口（待验收）**：现在可以从菜单栏或托盘显示、隐藏 AgentTerm；关闭窗口只会收起，右键菜单可完全退出。质量门、变异测试和实际启动均通过，退出后无残留进程；独立审查代理因平台错误未能出具结论。

## 2026-11-17

- **#0 立项**：确定 AgentTerm 首版需求与 Tauri + Rust 跨平台架构；文档、质量门和 GitHub 双端构建底座就绪。目标平台为 macOS Apple 芯片与 Windows x64，暂不自动发布正式版本。
