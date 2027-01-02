# AgentTerm

AgentTerm 是一个本地优先的桌面 Agent 会话工作台。它把 Claude Code、Codex
和 Agy 放进统一的项目、标签页和文件工作区，并让 Agent 在对话中创建可管理、
可定时执行的本地任务。

当前版本是**公开测试版**。Windows x64 已有可安装包；macOS Apple Silicon
仍是构建预览，当前发布页未提供经过同等强度真机验收的 macOS 安装包。安装包未签名或公证，
Windows 首次运行时可能出现 SmartScreen 提示。
截至 2026-12-30，Windows NSIS 安装态的桌面启动、daemon、移动资源、数据工作台、
真实 CLI 回环、会话恢复和运行中资源采样已由 GitHub Actions 验证。任务 57 的 Windows
安装态 Teambition 来源导入、显式确认、只读查询与续查、六份建模产物验收已在 Build packages
通过并随 [PR #240](https://github.com/SophiaData/AgentTerm/pull/240) 合入 `main`；任务 58 的统一只读排障报告
也已通过 [PR #241](https://github.com/SophiaData/AgentTerm/pull/241) 合入。任务 65 的手动新建会话模型选择已通过
[PR #248](https://github.com/SophiaData/AgentTerm/pull/248) 合入 `main`（merge `cb1ee5d2bfeb340b0e2f440695c49f4440aad904`，主线
[Project quality 52758745392](https://github.com/SophiaData/AgentTerm/actions/runs/52758745392) 通过）；任务 66 的手动会话草稿交接已通过
[PR #249](https://github.com/SophiaData/AgentTerm/pull/249) 合入 `main`（merge `73c39eb8ce7e796d332d04c868502f849670cffd`，主线
[Project quality 52762415400](https://github.com/SophiaData/AgentTerm/actions/runs/52762415400) 通过）；任务 62 的 Windows 安装态
Claude Code 与 Codex 自动团队验收已通过 [PR #246](https://github.com/SophiaData/AgentTerm/pull/246) 合入 `main`（最终 head `002afa0a214058feefccd4a3d4e834b91030ce3c`，merge `4e05ab7cbfcf5cff54850605b5bcef8e357c2131`，Project quality `52795011976` 与仅 Windows 完整 Build packages `52795071996` 通过）。
截至 2027-01-01，macOS arm64 GitHub Actions 隔离 runner 的质量门、真实 Claude CLI、HTTPS 控制面、未签名 DMG、内置 daemon、PDF 预览与 TUI 已通过
[PR #266](https://github.com/SophiaData/AgentTerm/pull/266) 合入 `main`。当前发布页仍未提供正式 macOS 安装包，真实 Apple Silicon 真机、
Developer ID 签名、公证和正式安装/升级尚未验收。

[下载最新测试版](https://github.com/SophiaData/AgentTerm/releases) ·
[查看当前开发状态](docs/tasks.md) ·
[参与贡献](CONTRIBUTING.md) ·
[安全说明](SECURITY.md)

![AgentTerm 项目与会话工作区](docs/images/agentterm-agents.png)

## 现在能做什么

| 已支持                                                     | 尚未支持                              |
| ---------------------------------------------------------- | ------------------------------------- |
| Windows x64 安装与更新检查、NSIS 安装态验收                | 外部会话接管（仅支持只读发现与历史）  |
| 同一窗口保留多个 Claude Code / Codex / Agy 会话            | 把任意 CLI 原生对话断点恢复为受管会话 |
| 项目文件树、只读文本预览和资源管理器入口                   | 文件编辑、删除、重命名                |
| WebView 重载或窗口恢复后对账存活 PTY                       | macOS 原生实机验收、签名和公证        |
| Agent 通过会话工具创建定时任务，工作台管理、暂停和立即运行 | 任意 `.cmd` / `.bat` 静默调度         |
| 多槽主任务账本、跨项目并行、统一 FIFO 与显式释放           | 外部生产作业撤销                      |
| MaxCompute 只读数据任务、建模草稿、任务回执和移动审批流程  | 真实业务系统写入和实际移动设备验收    |
| Windows/macOS 安装态资源基线与 data workbench 验收         | 真实设备长时资源预算和签名/公证       |

侧栏「外部会话」和命令面板可在任意项目/会话状态下打开只读面板。面板同时展示两个
独立区域：「外部存活」列出本机外部 Claude Code / Codex 进程、工作目录、父进程关系、
启动时间、命令行显式给出的会话标识，以及 AgentTerm 本地 PTY、ACP 与 daemon 受管根和
后代的排除结果；「CLI 历史记录」列出 Codex 自有元数据与 Claude 路径项元数据。历史记录
只证明 CLI 曾保存过该会话，不代表当前存活，也不能据此接管外部进程，不计入“外部存活”
数量。该入口不接管、不输入、不 resume、不停止外部会话；恢复历史和接管外部进程仍未实现。
进程 PID 与启动时间无法精确一致时不隐藏进程，字段缺失、权限不足、显式标识冲突均按固定
原因标记不可发现。Windows、Linux 与 macOS 的进程发现均使用本机只读接口，不启动外部命令。

自动化空间还提供本地版本化 Playbook：模板与有界文本参数保存为不可变版本，可精确选择
ID、版本和 revision，预览后端展开结果，再把该来源绑定到定时任务。每次运行记录同时保留
实际使用的版本、参数摘要、展开后指令摘要和内容；新版本不会改写既有排期或在途运行。

![AgentTerm 三栏工作区](docs/images/agentterm-workspace.png)

终端内可用 Ctrl/Cmd+F 搜索输出；截屏或复制文件后在终端粘贴、或把文件拖入终端时，会把转义后的临时文件路径送进 CLI（Codex CLI 可据此读取附件）。

Windows 安装版会在手动 CLI 异常退出后保留「结果待核实」记录；Windows PTY 会在 CLI
真正开始前把挂起的根进程加入禁止逃逸的 Kill-on-Close Job 并向恢复记录写入隔离证明。
只有旧进程已退出或 PID 已复用、具备该隔离证明且没有同会话运行时，才能由用户显式点击「确认接续」。
异常记录的「确认接续」会绑定源历史记录 ID，后端在同一次预留内核对最新匹配记录，拒绝旧记录、
旧快照或空 ID 绕过；正常历史接续和更新自动恢复不传该 ID。更新恢复快照只保留正常结束且未被
同一对话较新异常覆盖的项。新 PTY 启动只表示用户已确认发起，原结果仍待核实；启动失败保留
待核实记录，不会自动续接或自动重发原请求。

工作台「外部 Codex 会话」可为已加载真实 app-server 的活跃轮次追加指令，或在原生确认后请求中断当前精确轮次。中断前后由 Rust 核对已登记项目、非临时会话、已加载状态和指定轮次；发送后断线或异常只保留原轮次待核实，不自动重试。成功回执也只代表中断请求被接受，仍需只读核对原轮次是否停止。

待核对目标按项目最多持久化 20 条最小元数据，只包含动作、会话 ID 和轮次 ID；提交前会先持久化在途锁，容量不足时在调用 Codex 前直接阻止。重启或重新进入项目后，标记「发送结果待核实」的目标不会自动调用 Codex，只有后端明确返回可核实状态且会话、轮次匹配，或用户明确移除后才能再次提交；`unverified` 或未知、缺失状态继续显示待核实并保留锁。旧格式中的记录与在途锁共享 20 条持久化预算，并优先保留在途锁。当前窗口最多保留 40 条，超过持久化预算的部分会明确标为未持久化并在重新载入后不恢复。用户可逐项手动只读核对或从列表移除记录，移除操作不会向 Codex 发送指令。查询不会重发指令、启动新会话或任务，也不读取原文或日志，不能确认追加指令已执行或任务已交付。没有安全连接时会给出可操作说明。

任一已就绪的手动会话可从会话栏打开「交接」，在同项目或同工作树内显式选择一个已打开且就绪的 ACP 会话，填写说明并预览后，只把交接文字追加到目标会话已有草稿末尾，由用户切至目标会话人工核对并发送。不会覆盖已有草稿、自动发送、启动新会话、复制终端输出/凭据/原生上下文或继承 Worktree 权限；目标非 ACP、跨工作区、已退出、状态未知、尚未就绪、正在结束或用户切离目标时均拒绝放入。

`agenttermd` 默认发布直连后台 PTY 服务。未设置 `AGENTTERM_BACKGROUND_PTY`，或设为空、`1`、`true` 时，daemon 发布 `pty/direct`、`pty/scheduleToken` 与 `pty/start`、`pty/list`、`pty/snapshot`、`pty/attach`、`pty/input`、`pty/blockInput`、`pty/resize`、`pty/stop`、`pty/forget`、`pty/subscribe`、`pty/unsubscribe` 能力；显式设为 `0` 或 `false` 可关闭该服务，非法值使 daemon 启动失败。这些能力只能由本机回环管理员令牌调用。`pty/start` 可接受客户端指定的 `sessionId`，按 ASCII 字母数字、连字符和下划线校验且最长 80 字节；重复 ID 返回 `SESSION_EXISTS`，不会淘汰原会话。`pty/start` 还接受向后兼容的可选 `scheduleToken`，只允许严格 64 位十六进制值，省略时保持旧行为，非法值返回 `INVALID_PARAMS`；daemon 不接受任意环境变量映射，会清除继承的 `AGENTTERM_SCHEDULE_TOKEN`，仅在字段存在时把该值注入子进程同名环境变量，令牌不进入响应。`pty/blockInput` 将输入封锁状态持久保存在会话写入端并保持幂等；`pty/forget` 只移除 `Exited` 会话，`Running` 返回 `SESSION_RUNNING`，`StopFailed` 保持 `STOP_UNCONFIRMED`。服务最多保存 16 个内存会话，容量满时先确认存在可淘汰的 `Exited` 会话，只有新会话成功创建并准备插入时才按创建时间和会话 ID 稳定淘汰最早的一个，`Running` 与 `StopFailed` 会话不淘汰，没有可淘汰会话时才返回 `LIMIT_EXCEEDED`。启动失败不会先删除已有已退出会话。每会话保留 128 KiB 有界回放，以单调字节偏移恢复输出。单次输入不超过 16 KiB，按 4 KiB 写入并限制积压，超时或部分失败后持续封锁输入。显式停止会确认 Windows Job 或 Unix 进程组内整棵受管进程树退出，无法确认时保留 `stopFailed` 会话并禁止重复停止、输入和缩放。

`pty/subscribe` 与 `pty/unsubscribe` 只允许在 WebSocket 上调用，订阅响应先返回有界回放、偏移区间与 `resetRequired`，随后通过 `pty/output` 按最多 8 KiB 的原始字节块发送 base64 输出，每个事件携带连续的 `startOffset`/`endOffset`，不按 UTF-8 截断多字节字符。每会话最多 8 个订阅，每连接最多 16 个订阅；每订阅最多缓存 256 KiB 原始输出，连续小分块合并为一个有界缓冲，消费时再切为事件，偏移不连续或超过预算时明确标记溢出并移除订阅。daemon 以 WebSocket `1013` 和原因 `PTY stream queue full` 关闭连接，不会静默丢字节或自动重放。自然退出和已确认停止在全部输出后只发送一次 `pty/exit`；连接断开时取消该连接持有的订阅。该服务不恢复持久化 `Running` 元数据、不纳入外部 `session/register` 进程，不改变 Scheduler 或 ACP 语义及远程/移动白名单，也不支持外部终端会话接管。桌面适配层默认把受支持的非 ACP 直接手动会话路由到 daemon，显式关闭后可回退本地路径。

桌面端默认把 Claude Code、Codex、Agy 等非 ACP 直接手动会话路由到 daemon，DSH ACP 会话保持原 ACP 路径。`AGENTTERM_DESKTOP_DAEMON_PTY` 未设置或设为空、`1`、`true` 时启用，显式设为 `0`/`false` 时回退本地会话，非法值使桌面启动失败。启动前必须先确认 daemon 已发布 `pty/direct`，缺失时直接失败，不回退到本地启动，因此不会造成双启动；携带 `scheduleToken` 发起的定时任务会话还必须在 `pty/start` 前确认同一 daemon 已发布 `pty/scheduleToken`，缺失时直接失败且立即撤销刚签发的令牌，不启动进程。`start_session`、`list_sessions`、`session_snapshot`、`write_session_input`、`resize_session`、`stop_session`、`block_session_input`、`forget_session` 分别映射到对应的 `pty/*` 能力；输入在 Rust 中按 UTF-8 字符边界切到 16 KiB 以内，`outputBase64` 的原始字节由 Rust 增量解码，再以原有 `session-output-{id}` 和 `session-exit-{id}` 语义转发，保持与前端一致的字节偏移且不截断多字节字符。偏移不连续、初始 `resetRequired` 或 WebSocket `1013` 溢出都会显式失败并提示核实和停止会话，不会静默重置、重订阅或跳过输出。`pty/stop` 成功后会继续封锁输入并等待订阅线程排空已入队的尾部输出和最终 `pty/exit`，在解码器收尾后再同步写入 `Exited` checkpoint；等待线程失败或超时返回错误，不提前伪造退出。启动失败会先封锁输入并尝试停止实际创建的 daemon 会话；若 `pty/stop` 未确认，则保留可发现的失败会话记录，供 `list_sessions` 提示、`stop_session`/`forget_session` 继续处理。任务 76 解除了任务 73/75 遗留的 daemon 定时任务限制：当前进程内新建的 Claude Code、Codex、Agy daemon 会话在调用 daemon 前签发既有 `ScheduleMcp` 能力，Claude/Codex 命令行只引用 `AGENTTERM_SCHEDULE_TOKEN` 环境变量，Agy 继续使用共享配置和按会话引用计数，令牌通过固定 `scheduleToken` 字段交给 daemon。成功启动且仍存活的会话返回 `scheduleTaskAvailable=true`；未签发、启动失败、停止未确认、`StopFailed`、`Unknown`、`Exited` 与桌面重启重附着均为 `false`。适配层用单个不可拆分的绑定保存令牌与一次性撤销守卫，启动失败、显式停止/全部停止、自然退出、流失败、`forget` 和启动清理都立即撤销令牌；重复撤销幂等，多 Agy 会话只在最后一路撤销时移除共享配置。停止未确认而保留的会话仍可列表、继续停止或移除，并显示“定时任务不可用”和既有“后台状态待核实”提示。

桌面会将已登记的 daemon 会话身份、项目/Worktree、时间戳和原始输出偏移写入 `agentterm-daemon-sessions.json`，不保存终端输出、输入、argv、环境、模型覆盖、`scheduleToken`、`AGENTTERM_SCHEDULE_TOKEN` 或任何其它令牌。存储采用 schema 1、revision CAS、伴随锁文件、SHA-256、4 MiB 和 128 条上限，拒绝未知字段、非普通文件和符号链接；损坏数据文件、缺少锁文件和非空孤立锁失败关闭并保留原文件。空 store 上 `remove` 不创建任何文件；首次写入通过临时文件刷盘后原子无覆盖安装，首次写入失败或崩溃留下的空伴随锁且无数据文件视为可恢复未初始化状态，snapshot、重新配置和后续首次写入仍可恢复。`error_summary` 只保存固定分类白名单摘要，不落盘任意后端错误原文；输出期间 checkpoint 由单一 writer 每 250 ms 合并写入，退出、确认停止和移除前同步落盘。跨桌面重启重附着默认启用；显式 `AGENTTERM_DESKTOP_DAEMON_PTY=0`/`false` 时不触碰原 checkpoint、不配置 daemon 通道，也不联系 daemon。新建会话、订阅和快速退出同样核对当前 daemonId；快速退出还会把最终快照的 `sessionId`、PID、createdAtMs 与刚启动响应逐字段比对，错配时清理且不写历史或退出 checkpoint。调度令牌不持久化、不迁移进 checkpoint，桌面重启后重附着的 daemon 会话固定标记 `scheduleTaskAvailable=false`，不会伪造或恢复旧令牌；用户新建会话后才会重新签发。

桌面重启后只执行一次互斥重附着：先逐段确认 Worktree 受管数据目录及其现有祖先不是符号链接或重解析点，再使用 canonical base 读取元数据目录和普通文件，同时按 checkpoint 的 daemonId、daemon 会话 ID、PID、createdAtMs 与偏移核对运行会话，任何一项不匹配都落为“待核实”，不会按碰巧相同的 PID/createdAtMs 接管新 daemon 的会话。仅白名单工具 `claude`、`codex`、`agy` 可恢复，`dsh` 或未知工具即使出现在被篡改的 checkpoint 中也直接落为 `Unknown` 且不订阅。Windows 上 daemon `SessionInfo.projectPath` 可能保留 `\\?\` 前缀，桌面恢复会统一去除 verbatim 前缀并规范化分隔符后再匹配 daemon 历史、筛选被较新异常覆盖的对话和核对续接历史，避免因字符串形式不同清空 `cliSessionId` 或漏掉自动恢复的会话标签。运行会话以 `replayStartOffset` 为 `afterOffset` 调 `pty/subscribe` 恢复新终端的尾部画面并继续输入输出，原始 daemon 偏移与本地 UTF-8 显示偏移分开维护；回放窗口开头落在 UTF-8 continuation byte 时会跳过无法独立解码的前导字节，末尾不完整字符则与下一输出块连续拼接。回放窗口已裁剪、`resetRequired` 或存在非连续 epoch 时明确提示前缀丢失。桌面重启重附着不会恢复任务 76 的调度令牌或自动重新签发，重附着与 `Unknown` 会话固定为 `scheduleTaskAvailable=false`，需要用户新建会话。daemon 报告已退出时先读取并校验最终 `pty/snapshot`，失败落为 `Unknown`，成功才以最终原始偏移收敛历史和 checkpoint；停止未确认和无法核实的会话保留输入封锁及待核实状态，不伪造运行或退出。历史结束原因只保留固定文本或纯数字 `exit code: N`，历史列表将仍存活的 daemon 会话视为 live，旧本地 PTY 与 ACP 会话不迁移。关闭窗口只隐藏界面，后台会话继续运行；托盘“关闭窗口（会话继续运行）”执行同一语义，“结束全部会话并退出”依次停止本地 PTY、ACP 与 daemon 会话，只有全部确认停止后才停止受控任务、Scheduler 和 daemon sidecar。任一 daemon 会话处于 `Running`、`StopFailed` 或 `Unknown` 且出现 `NOT_FOUND`、`SESSION_EXITED`、daemonId 变化或停止未确认时都失败关闭，取消退出并提示用户；仅本地已确认 `Exited` 的会话可幂等忽略。Scheduler、ACP 审批和远程/移动权限边界不变。

Windows 安装态真实 Codex 0.180 验收夹具只放行同时具备可信 `thread_title` 元数据、无工具列表、严格 `title` schema 和标题提示词的官方自动标题请求；引用断言未放宽，其他额外 `/v1/responses` 请求仍按失败关闭。`988a53c` 的 Windows `Build packages` run `52870785489` 在标题夹具、引用和审批通过后，`windows-codex-reference --desktop-codex-recovery` 因探针未显式关闭 daemon、仍硬断言强杀桌面后旧 Codex 退出而确定性失败。默认 daemon 保留后台会话是任务 75 的设计，旧退出断言不改；legacy recovery 探针现仅有这一处显式 `AGENTTERM_DESKTOP_DAEMON_PTY=0`，仍严格验证 opt-out 路径。`89caf96` 的 `Build packages` run `52872992896` 是已知 Claude timeout，不作为通过证据；本次修复提交后的精确 head CI 尚未运行。

工作台 ACP 权限栏的 `Alt+Y` / `Alt+N` 只发送由 Rust 后端再次校验的一次性动作：批准只接受唯一且显式标注 `allow_once` 的选项，条件不满足时不发送批准并保留待批请求，由用户人工核对；拒绝只接受唯一 `reject_once`，缺失、未知、重复或存在歧义时发送取消，不会悄悄永久拒绝。每个待批请求在 AgentTerm 内使用独立且稳定的不透明请求 ID，原始 JSON-RPC ID 只在 Rust 写回 CLI，因此复用同一原始 ID 的过期手机或桌面回执无法命中新请求。按钮会按结构化 `kind` 补全「单次允许/单次拒绝/持续允许/持续拒绝」动作语义，避免 CLI 文案误导。`allow_always` / `reject_always` 等长期选项会明确标注「范围由 CLI 管理」，人工点击后仍须在 Rust 原生确认框中核对项目、会话、当前操作、`tool_call_id` 与真实选项类型；取消不会发送结果，确认时会再次核对同一待批请求代次。

ACP 权限栏同时只读展示审批策略影子状态。本地策略存储默认关闭，只记录结构化请求事实与影子结论，任何匹配都不会调用 `AcpWriter` 发送自动批准或拒绝。当前 ACP 权限请求缺少可信的结构化 tool kind 与目标范围，所有匹配统一失败关闭。桌面页展示策略数量、revision、对应影子审计与 `autoResponseSent=false`，不提供自动响应入口，也不扩大到移动或远程白名单。

当一个会话正在等待审批时，可以切到其他会话继续输入，原待批请求仍只属于它自己的会话。

移动审批页面从桌面生成的 `/?mobile=1#endpoint=...&token=...` 链接进入，地址与配对凭据只保存在传输层闭包，不渲染到界面或写入日志。移动令牌只能读取状态、待审批并提交审批；HTTP 401 或 `paired=false` 统一提示配对不可用，须在桌面重新生成链接。任何读取、响应或回执校验失败都会清空旧选项并停止自动请求，只保留手动核对或新链接；发送后失联、响应结构异常或回执字段不匹配时显示结果待核实，不会自动重发。允许与拒绝各只提交一次并携带原始非零 revision，只有服务端 `Approval` 回执匹配请求、会话、选项与非零 revision 后才提示“审批已提交，待处理列表已刷新”，不代表业务动作完成。Tauri 仍走本地 `daemon_rpc`，不增加远程管理能力。GitHub Actions 的 Windows 质量门还在临时双 daemon 上用隔离无头 Chromium 以 390×844 移动视口加载真实打包页面，用合成审批核对待处理呈现、允许/拒绝原始 revision、桌面撤销后选项失效且停止自动请求，以及响应途中断开时的待核实状态和不自动重发；验收不访问真实凭据、设备或生产数据。

工作台「主任务历史」只读固定账本目录中的任务文档日志，主任务占用仍以当前账本为准。列表按文件更新时间倒序、规范文件名升序稳定分页，同一 `taskId` 的不同 `generation` 分别展示；工作台用当前快照中的 `taskId`、`generation` 和 `projectId` 三项精确匹配标记账本当前项。详情展示计划、事件、产物、证据状态和人工决定，产物预览复用已校验日志并保持只读。确认完成和人工结束会把本地人工决定追加到任务文档，记录精确任务、代次、项目、文档与账本版本、后端时间及当时证据和产物绑定；产物绑定只保存前缀长度、artifact ID 列表与元数据哈希，历史投影时从只追加文档还原，避免重复完整元数据。决定第一次追加必须精确引用上一条记录的 revision，并与当时完整证据与产物快照一致，不能借同一次写入修改其他字段；日志重放与压实后继续校验决定顺序、允许的证据 checker 版本与通过标志、计划和产物前缀摘要，以及绑定的前缀 ID、长度与摘要。详情按一次文件核验结果区分「无人工记录」「人工已确认本地验收」「仅人工结束」「当前产物已失效」「当前独立证据已失效」，不把决定当成占用释放或 Teambition 等外部状态。锁、归档及非规范名称不进入历史；规范候选中的链接、损坏日志或文件名身份不符项会被拒读并计入不可读数量，原件保持不变。历史读取不写账本、不启动 CLI、不调用数据工具，也不推断任务完成或取消。

主任务工作台提供独立于项目或会话的容量入口，默认容量为 1，可按账本 revision 调整为 1..=64。跨项目最多同时运行 `capacity` 个受管主任务，同一任务不可并发；同项目写冲突仍由 Worktree 写者租约阻断。主任务 FIFO 由共享账本统一持有，SQLite 工作流队列只保存投影载荷；容量增加或槽位释放不会自动提升，用户需从对应入口显式晋升队首一项。受管 workflow 与 Autopilot 使用同一账本和容量，手动终端、外部作业及普通自由文本定时任务不进入主任务账本。

主任务工作台在账本、任务文档或受控/团队派发状态成功变化后接收空负载 `workbench:changed` 通知，并继续通过 `workbench_snapshot` 权威回读；通知会合并，加载、预览、轮询或显式操作在途时不会并发覆盖较新快照。实时订阅不可用时仍可手动刷新或返回窗口核对，并保留受控派发期间的有界轮询兜底；切换任务或产物版本会隐藏失效预览。通知只触发只读刷新，不执行任务操作。

自动团队流程完成后，最终审查报告只有在完整角色链、唯一会话摘要、已确认退出、登记产物和当前真实文件哈希均匹配时才生成 `team-evidence-v1` 独立证据；旧双角色记录继续使用 `evidence-gate-v1`。最终审查启动时绑定计划、前序事件、产物清单、授权版本、外部回执、查询/排障证据与回复摘要，无诊断旧任务继续兼容 v1，诊断文档只接受 v2 摘要；审查期间输入、授权、证据或真实产物变化会写入 `Unknown` 待核实结果，不生成证据。存在查询证据或排障报告时，最终审查只接收后端核验后的最新报告完整替代内容、必要历史摘要与查询事实，不接收绝对路径、敏感信息、来源原文或 SQL/结果原文；未完成查询、未核实来源、未决事项或同组成功冲突即使 CLI 返回通过也会被后端强制记为可重试 `blocked`，补证生成新报告后可回复重试。任务卡将「确认完成并释放」与「人工结束并释放」分开：确认完成仅适用于 `waitingInput` 且通过对应证据、进程全部退出、无有效未决外部回执，并同时校验账本与文档 revision；人工结束只释放占用，不代表步骤或任务通过，且同样要求进程确认退出和没有有效未决外部回执。决定在账本锁内通过文档锁追加并刷盘后才提交账本释放；文档成功而账本失败时保留占用并明确提示实际文档版本与重试方式，旧参数或刷新后的新文档 revision 重试会复用同一决定，不重复追加或耗尽上限。普通记录与人工完成保持 512 KiB 上限，旧满文档仍可读取；只有位于日志末尾、对应上一条 revision 新增人工结束的扩展记录可放宽至 512 KiB 加 16 KiB，其他扩展记录会被拒绝。决定最多 32 条，人工完成最多写到 31 条，第 32 条留给人工结束。紧凑绑定避免重复产物元数据挤占上限，决定字段不参与既有证据摘要，记录决定不会使通过证据失效。界面在同一 revision 下证据或进程状态变化时会取消旧确认，并保留后端拒绝原因与重新核对入口。

受控外部操作在确认后按 `runtime → 账本 → 文档` 顺序重新核对任务归属、代次、账本与文档 revision、授权对象、动作、有效期、产物绑定和幂等键，只有先在锁内登记待核实执行意图才会调用外部系统，网络与确认对话框不持有账本锁。存在派发或执行记录的任务不能通过取消预留或未派发恢复释放；有效未决外部回执阻断取消、预留恢复释放、确认完成、人工结束、看板交接与团队派发，登记核实结论后按既有阶段门禁解锁；文档缺失的确实未执行预留仍可取消。手工登记外部回执同样在锁内校验文档版本，通知在全部锁释放后按真实变更发送。

人工核实在原外部回执下逐条登记明确结论、核实依据和后端时间；存在人工核实记录后，该回执不再算有效未决，但原 `status`、`awaiting_result`、详情、对象、授权、幂等键与 `verified_execution` 都保持不变。人工核实不代表系统验证执行通过、任务验收通过或任务完成，也不重放原 `UNKNOWN` 请求；同一幂等键即使已人工核实，仍只返回当前状态或拒绝重复登记。只有当前后端未在途等待结果，或旧后端进程已证明退出时，才能登记；runtime 忙、原 owner 存活或身份不明、版本变化和回执身份不符均拒绝且无写入。快照逐回执派发资格与阻断原因，前端据此显示操作，后端在确认前只读预检并在最终写入时按同一锁序重新校验。

看板任务详情为 Teambition 来源任务提供「进入工作台排障计划」入口：仅 `Todo`、无执行占用或任务/worktree 写者租约、无当前任务未释放并行组且前置任务已终审时可进入，已绑定来源计划的任务显示绑定态并禁止重复进入。其他项目的工作流占用不再通过全局布尔值阻断其他任务的来源入口。来源任务满槽或共享 FIFO 队列已有等待项时，工作台明确阻断来源预留，不通过普通队列保留来源身份；容量与统一 FIFO 由共享主账本裁决，看板快照只暴露当前任务的 `parallelGroups`，不再定义全局 `workflowAdmission`。计划表单把来源标题与原文只读展示，并锁定来源项目；目标预填标题且可修改，负责人默认 `主 Agent`，已有交付目录默认 `.` 且可调整，工作范围初始为空并需用户填写，用户还须显式勾选确认，任一字段修改会重置确认；取消只丢弃来源草稿而不影响普通草稿。预留在运行时锁内按预期账本版本做 CAS，后端只读核验看板版本、项目归属、来源身份、任务状态、执行占用、任务与全部 worktree 写者租约及依赖终审；失败不会写入账本。来源计划使用固定 `teambition-plan:` 哈希任务 ID，普通占用、排队、补计划和看板交接会拒绝来源专用标识或已绑定来源的计划，避免重复看板项；首次文档通过同目录临时文件完整写入、刷盘后不覆盖安装，遗留临时文件不阻断，已有或损坏正式文档不会被覆盖。文档落盘失败保留可取消占用，取消后需重新从看板进入。来源身份随任务文档只读保存并保持旧文档哈希兼容，任务卡与历史详情只读展示来源资料，明确其不自动成为执行指令、外部授权或写回依据。

任务工作台提供 GitHub Issue 只读接入：用户可输入规范 `owner/repo#number` 或精确的 `https://github.com/<owner>/<repo>/issues/<number>` URL，只读预览单个 `github.com` Issue；填写本地计划并显式勾选确认后，导入为本地排障计划与来源绑定。重新预览或任一计划字段变化会重置确认，确认时后端重新读取并核对内容摘要，内容变化则阻断导入并要求重新预览。Issue 只是不可信只读来源，不作为执行指令或外部授权；该入口不评论、不关闭 Issue、不修改标签或 assignee、不创建 PR、不检出代码，也不向 GitHub 写回。

Windows NSIS 安装态数据任务验收已覆盖 Teambition 来源导入、选择本地项目与来源任务、显式确认预留、一次 MaxCompute 只读查询与续查、六份本地建模草稿的完整路径。来源通过临时 `PATH` 中的合成 `teambition-cli.exe` 提供，原生 UIA 核对来源身份与原文不进入本地范围，并确认人工勾选前不会写入预留；查询使用隔离的本地网关。该验收不访问真实 Teambition、账号、凭据或业务数据。

Windows NSIS 安装态自动团队验收还会在隔离回环模型下分别启动官方 Claude Code 2.1.358 与 Codex 0.180.0 会话。任务先生成包含待核实事项的排障报告，回环 CLI 在最终审查时故意误报 `pass`，后端仍按诊断材料门禁记录为可重试 `blocked`；经正常入口生成待核实为空的新报告并提交回复后，只重试 `team-reviewer`，通过后任务继续保持 `waitingInput` 占用。人工确认完成后，任务历史显示人工确认完成、人工已确认本地验收和证据已核验，并保留当时绑定的证据与完整产物前缀摘要。最终 head `002afa0a214058feefccd4a3d4e834b91030ce3c` 的 Project quality `52795011976` 与仅 Windows 的完整 Build packages `52795071996` 均通过，并已随 [PR #246](https://github.com/SophiaData/AgentTerm/pull/246) 合入 `main`（`4e05ab7cbfcf5cff54850605b5bcef8e357c2131`）。该验收只使用合成 Teambition 来源、回环模型、隔离本地网关和临时目录，不访问真实账号、凭据或业务数据，也不包含 macOS 真机验收。

Windows 安装态还覆盖主任务容量边界 `0`、`65` 和低于 active 数拒绝，容量 2 跨重启持久化，两个不同项目任务同时占槽，同一安装实例内两个 CLI 会话并行派发，双 planner barrier 同时到达，两个任务分别推进到 `waitingInput`，来源任务人工完成和第二项目任务人工结束，释放后 FIFO 不自动提升，用户显式晋升恰好一项并最终清空队列。验收通过真实安装包入口和本地回环模型完成，不放宽断言或增加测试后门。

## 安装

系统要求：

- Windows 10/11 x64，已安装 WebView2；
- 需要使用的 CLI 已安装、按原生方式配置可用，沿用已有登录或服务配置：Claude Code、Codex 或 Agy；
- 从 Release 的 **Assets** 下载文件名以 `windows-x64-setup.exe` 结尾的安装包。

Windows x64（Node.js 22+）也可以通过 npm 安装桌面版：

```bash
npm install -g agentterm@next
agentterm
```

npm 包内置桌面程序、daemon 和移动页面资源。当前发布版本可在 [npm](https://www.npmjs.com/package/agentterm) 查看。

macOS 预览包要求 Apple Silicon；当前测试版不提供 Intel Mac 包。
当前发布页的可下载安装资产为 Windows x64。macOS arm64 已在 GitHub Actions 隔离 runner 通过未签名预览包与产品验收，
真实 Apple Silicon 真机、签名、公证和正式安装/升级仍未验收。

![AgentTerm 项目文件浏览](docs/images/agentterm-files.png)

AgentTerm 不读取或复制 CLI 账号凭据。Claude Code、Codex、Agy
继续使用本机各自的原生配置、登录状态和权限策略，定时任务也不会替 Agent
自动批准权限。

Playbook 只保存本地指令文本模板和有界参数，不执行模板表达式或 shell 命令，
不提供凭据字段，并拒绝名称、说明、模板、参数显示名、参数说明和值中的明显凭据样式；
这不保证识别所有凭据，也不会自动授予工具、数据、网络或审批权限。

## 受控 CLI

`agentterm` 通过当前用户受保护的 daemon endpoint 和 Bearer token 连接本机
`agenttermd`。它只提供 capability 声明的看板和工作流操作；工作流变更必须绑定
`project`、`task`、`worktree`、`session` 与预期 `revision`。CLI 不执行任意 shell，
也不会在输出或错误中打印 token。

```bash
agentterm status
agentterm capabilities
agentterm board snapshot
agentterm workflow snapshot \
  --project <project-id> --task <task-id> \
  --worktree <worktree-id> --session <session-id>
```

`workflow upsert` 接收受校验的 JSON 图定义；`workflow advance` 只允许沿已保存、
已授权且满足人工放行条件的边推进。过期 revision、跨项目绑定和未声明 capability
都会以非零状态退出，并返回可读错误。

## 常用工作路径

1. 添加本地项目后，在工作区打开 Claude Code、Codex 或 Agy 会话。会话、项目和文件预览在同一窗口管理，应用沿用各 CLI 已有的本机登录或自有服务配置。
2. 通过任务面板导入或创建任务，先查看来源身份、项目绑定、计划和当前运行证据。需要继续暂停或中断的运行时，只有在 Worktree 版本、分支和租约核对通过后才显示恢复入口。计划完整且已关联同项目运行中的 Claude Code 或 Codex 会话时，任务卡可按当前 CLI 自动拆解、逐步执行并最终审查；每个角色使用全新会话，等待补充时由人工回复，界面会显示所选 CLI，回报不代表审批通过或任务完成。
3. 只读数据任务会保留原作业号、查询摘要和文件产物。待核实结果可以按原作业号续查，建模任务生成设计、字段清单、调度和 DDL/DML 草稿，生产写入仍需人工在目标系统中完成。当前任务卡可以把已登记且文件核验通过的查询证据生成统一排障 Markdown 报告；报告固定标记待复核，人工判断、限制、待核实事项与查询事实分开呈现，不会完成任务、解锁占用或回写外部系统。
4. 看板中的分配、依赖、审批、移动回执、Git 变更和知识候选都按任务版本保存。受管代码交付要求复核结果完整，超限、读取中断或结构化事件损坏会进入返工。高风险操作需要人工确认，任务完成后才释放占用。

在工作区新建 Claude Code 或 Codex 会话时，可在「本次会话模型（可选）」填写该 CLI 支持的模型别名、完整模型 ID 或自有代理模型 ID；留空或点击「使用 CLI 默认」保持原一键启动和 CLI 默认配置。该值只作为本次新建会话的独立 `--model` 参数传递，不写入全局 CLI 配置、不请求在线模型列表，也不保存到会话历史，切换项目或重开会话不会沿用。历史接续、更新恢复、Agy/DSH 及其他不支持的工具继续走原有路径；后端在项目登记校验后、会话预占和权限颁发前再次校验，拒绝非空覆盖、选项样式、空白/控制字符、超长值和 Windows cmd 元字符，界面会即时提示并阻止对应启动。

当前已开放的桌面受控只读查询使用 MaxCompute。Hologres 是可选的数据源通道，
其通道级只读硬门尚未满足，因此继续关闭，不构成 AgentTerm 核心交付或开发开工阻塞；
现有 SQL 文本检查不足以代替数据库权限边界。

原生只读查询的创建与续查会在任务文档中登记来源；旧版或手工登记的同名查询 JSON 仍可按原作业号显式核实，但来源和续查结果保持未核实，不会追认为原生查询。旧证据经正常受控续查只追加 `readonlyQueryRefreshChecks` 关系，不补认原生来源；续查即使取得 `SUCCESS` 终态，仍要求之后同范围同 SQL 的原生成功及新报告覆盖，手工伪造同作业成功不会进入该关系。排障报告由后端按规范文件名、内容摘要、登记哈希和严格字段核验后从同一查询键的 `RUNNING → SUCCESS` 合并结果派生并保留全部查证线索，只读报告接口供后续独立 reviewer 核验；生成失败不会写入或覆盖报告文件。最终审查按实际登记顺序核对每个范围与 SQL 的当前有效原生成功结果，原生未决作业只接受同一来源链路的明确终态，确认失败的作业再由后续同范围同 SQL 原生成功补证；旧版、手工或无作业号回执给出可操作补证路径。审查材料沿用 32 KiB 上限，脱敏替换或材料收缩发生实际截断时强制阻塞，无法收缩时返回明确错误；派发预检失败不会先切到审查阶段。路径脱敏覆盖中文连续句、英文、UNC 和带空格路径。任务一旦登记排障报告、原生查询或规范查询证据，任务卡会隐藏旧式“开始受控执行”，后端预检和激活也会拒绝该入口并引导选择“自动拆解并派发”；旧双角色证据和已有旧团队 `pass` 也不能用于这种任务确认完成，人工结束保持可用。最终审查阻塞时，任务卡同时提供补证指引、排障报告入口和回复重试入口。

Windows NSIS 安装态排障报告验收已通过 `windows-data-workbench` 并在 [PR #242](https://github.com/SophiaData/AgentTerm/pull/242) 合入 `main`（`0f729d8dbfdb5b5904756e3560858ade9bb18434`）：在 Teambition 来源任务保留 `RUNNING` / `SUCCESS` 两份原生查询证据后，通过任务卡正常入口选择两份证据、填写合成人工结论/限制/待核实事项并生成报告，从实际产物入口预览；退出后核对统一查询分组、原生创建与续查父子关联、真实 SHA、固定待复核、同一任务未自动释放、来源原文未混入报告且没有重复提交或重复报告文件。验收只使用隔离本地网关与合成数据。

## 本地开发

需要 Node.js 22.22.2+、pnpm、Rust 1.90+、Python 3，以及对应平台的 Tauri
系统依赖。

```bash
pnpm install
pnpm dev:app
```

应用交付候选需通过质量门（阶段性保存规则见开发手册）：

```bash
pnpm check
```

完整测试和打包优先由 GitHub Actions 执行；Windows 与 macOS 质量门、桌面打包和安装态
验收使用独立 job，macOS GitHub Actions 验收已恢复。项目结构、存储边界和原生验收
记录按问题从 [项目索引](PROJECT_INDEX.md) 定位。上述命令是使用说明，
不构成执行授权，也不表示本轮已运行。

Windows 安装态验收在隔离的 GitHub Windows 运行器上运行真实 Claude Code 与 Codex，
为它们创建独立临时配置并连接运行器内的回环模型，不需要用户登录或提供凭据；具体记录见
[测试记录](docs/testing.md)。真实业务数据、实际移动设备、签名、公证和 macOS 真机仍待验收。

长时请求恢复检查让真实 Codex CLI 在本地回环请求保持模型连接活跃至少 60 秒；保持期间
持续核对 `recovery-disconnected` 与 `recovery-long-timeout` 均未出现，不只检查 CLI 进程
仍存活。随后只强制终止安装版桌面及其旧 CLI 后重启，核对结果保持「结果待核实」、确认前
没有自动启动或自动重发，并在用户显式点击「确认接续」后使用原 `cliSessionId` 续接和继续
输入；新输入必须发生在实际提交后，且第二次仅含旧请求内容会被判定为自动重发。该检查使用
隔离配置与本地回环，不需要真实登录、真实账号或凭据，也不代表真实在线模型或账号验收。
Windows 安装态 Claude 会话隔离检查在最后一轮提交后等待隔离 transcript 元数据实际增长并稳定
约 750 ms 再关窗，只读取长度与时间元数据，不读取或输出正文与路径。

## 文档入口

- 接手项目先确认适用的 [工程规则](AGENTS.md)；已有有效规则不重复读取。
- 需要定位状态、结构、操作、决策或风险时使用 [项目索引](PROJECT_INDEX.md)，再读相关章节。索引是条件路由，不是必读清单。
- 只有需要追溯时进入 [历史索引](docs/context/history/README.md)，按对象或日期搜索；不默认加载全部日志和测试记录。

## 许可证

AgentTerm 使用 [MIT License](LICENSE)。
