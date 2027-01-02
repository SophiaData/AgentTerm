# 架构与技术约束

> 维护人：技术合伙人。本文承载架构约束、结构映射和既有技术决策；按相关主题读取。下方技术栈表保留 2026-11-17 的选型记录，不代表当前版本核验；当前版本与配置入口见「版本配置与运行位置」。

## 技术栈

| 层       | 选型                                                            | 一句话理由                                                        |
| -------- | --------------------------------------------------------------- | ----------------------------------------------------------------- |
| 桌面外壳 | Tauri 2（Rust 2.12.6 / CLI 2.12.5 / API 2.12.5，需 Rust ≥1.90） | 使用系统 WebView，安装包较轻，支持 macOS 菜单栏与 Windows 托盘    |
| 终端后端 | Rust + portable-pty 0.9.0                                       | 跨平台管理真实 PTY，支持交互输入、输出、缩放和退出                |
| 前端     | React 19.3.1 + TypeScript 6.0.3 + Vite 8.3.8                    | 类型明确、生态成熟，适合项目列表与多标签界面                      |
| 终端显示 | @xterm/xterm 6.0.0 + @xterm/addon-fit 0.11.0                    | 成熟呈现 ANSI 输出并适配窗口尺寸                                  |
| 数据     | `agentterm-core` SQLite WAL repository                          | Phase 3 统一任务、Worktree、Attempt、事件和批注；旧 JSON 只读归档 |
| 控制面   | `agentterm-core` + 同步 `agenttermd`                            | 桌面、TUI、移动视图共享有界 RPC/审批/Host 协议，禁止 Tokio/Axum   |
| 测试     | Vitest 5.1.0 + Rust `cargo test` + Python `unittest`            | 分别覆盖前端、终端后端和模板治理契约                              |
| 质量     | ESLint 10 + Prettier 3.10.1 + `cargo fmt` + `cargo clippy`      | 统一静态检查，减少跨语言回归                                      |
| 构建发布 | GitHub Actions + `tauri-apps/tauri-action@v1`                   | 手动触发/打标签后构建 macOS arm64 与 Windows x64 安装包           |

## 硬约束（动架构、加依赖前逐条核对）

AgentTerm 负责本机命令行工具、项目、会话和进程管理。DSH 的需求拆分、接口约定、
多 Agent 协调与业务验收属于独立项目，不作为 AgentTerm 的功能或运行依赖。
此前加入的协调入口、Node 任务服务及专用 Rust 执行桥已从源码撤下；
DSH 作为普通工具的 ACP 会话接入，以及既有终端、任务记录和进程管理继续保留。

- 依赖白名单制：新依赖必须登记用途与理由；无理由不引入。
- 渲染进程禁止直接访问 Node.js、文件系统或任意进程；所有桌面能力通过受校验的 Tauri 命令暴露。
- AI 工具只能从已登记工具及其可执行文件路径启动；首版不接受前端传入任意 shell 命令。
- 项目路径必须是存在的目录；移除项目只改 AgentTerm 数据，不删除或修改项目文件。
- 一个会话只绑定一个 PTY；切换标签页不得重复启动进程，关闭运行中会话必须经确认。
- 终端输出通过事件发送；禁止无界缓存、无界循环和无界自动重试，退出后必须释放读取线程与句柄。
- 不在日志、事件、测试快照或提交中记录密钥、口令、令牌及完整敏感环境。
- 本地设置写入应用数据目录；项目记录采用下述受锁保护的追加快照，不依赖重命名。损坏时保留原文件并显示可理解的错误。
- 质量门必须包含格式、lint、类型检查、前端测试、Rust 测试和模板契约测试；不得以静态检查冒充运行测试。
- 发布保持手动；CI 可构建安装包，但不能因普通推送自动创建正式 Release。
- 首版只支持 macOS Apple Silicon（`aarch64-apple-darwin`）和 Windows x64；本地开发不要求完整 Xcode。

## Agent 原生定时任务

- 定时任务由当前 Agent 在对话中发起，不在前端做自然语言规则解析。每个交互会话启动时获得随机会话令牌，并通过会话级 MCP 配置连接本进程内的 `agentterm_scheduler`。
- Claude Code 与 Codex 通过各自启动参数注入 MCP。Agy 不识别 `--settings.mcpServers`，因此 AgentTerm 仅在 Agy 会话运行期间向 Agy 标准 `~/.gemini/config/mcp_config.json` 合并 `agentterm_scheduler` 条目，多个 Agy 会话共享该静态条目并通过各自环境变量中的 `AGENTTERM_SCHEDULE_TOKEN` 隔离身份；调度配置锁内按活跃 Agy 会话状态串行维护，仅当最后一个 Agy 会话退出时移除该条目并保留其他 MCP。
- MCP HTTP 服务只监听 `127.0.0.1` 的随机端口；项目、CLI 与来源会话由后端按令牌绑定，Agent 只能提交任务名称、完整执行指令或精确 Playbook 绑定、排期、可选模型与超时。
- 本地 Playbook 保存为独立 `agentterm-playbooks.json` 追加快照日志，每个逻辑 Playbook 由服务端生成 ID，版本号与 revision 单调递增；编辑只追加新版本，既有版本内容永不修改。每个版本只允许最多 8 个有界文本参数与 `{{name}}` 字面量占位符，名称、说明、模板、参数显示名、参数说明和值均拒绝控制字符、隐藏/双向控制字符及常见明显凭据样式（不声称识别全部凭据）。
- Playbook 展开集中由 Rust 后端执行：先校验精确版本、revision、参数数量/名称/类型/长度，再单遍替换字面量，不重新解析参数中的占位符，不执行表达式、脚本或 shell。前端只展示后端预览和操作反馈。
- 定时任务草稿可携带 Playbook ID、版本、revision 与参数；后端重新展开并保存绑定快照、参数摘要、模板摘要、展开指令摘要以及现有 `prompt` 字段。运行开始时复制同一快照到 `ScheduledRun.playbook`，确保任务详情和运行历史能证明实际使用的来源；新 Playbook 版本不会改写已有任务或在途运行。可选绑定字段使用默认/省略序列化，旧任务、旧运行与旧摘要校验保持兼容。
- 自动化空间提供 Playbook 保存、版本选择、参数填写、后端展开预览和从当前精确版本创建定时任务的入口；Agent 的 `schedule_task` 也可提交精确 Playbook 绑定并省略自由文本 prompt。Playbook 不携带工具权限，不改变 CLI 参数、审批状态或外部系统授权；Autopilot 规则不接受 Playbook 绑定。
- AgentTerm 的 `Scheduler` 是唯一持久化与执行源。Claude Code、Codex、Agy 不各建一套独立定时器；到点后仍由 AgentTerm 启动对应 CLI。
- 会话关闭时撤销令牌。任务管理面板只读取 `Scheduler` 并调用暂停、立即运行、删除等管理命令，不解析自然语言；Playbook 入口可创建绑定精确版本的通用定时任务，创建事件会通知已打开的面板刷新。
- 实现使用标准库回环 TCP 与现有 `serde_json`，没有新增网络依赖或云服务。
  URL 不含令牌，请求使用 `Authorization: Bearer`，令牌只通过会话子进程环境变量
  传递；服务端使用 OS CSPRNG、请求截止时间、并发上限与失败限流。该接口不扩大
  项目文件权限，也不跳过各 Agent 自身的权限策略。

## 依赖登记

| 依赖                                                      | 用途                                 | 引入理由                                                                             | 引入于（功能#） |
| --------------------------------------------------------- | ------------------------------------ | ------------------------------------------------------------------------------------ | --------------- |
| `tauri` / `@tauri-apps/cli` 2.12.5                        | 桌面窗口、托盘、打包                 | 跨平台且无需捆绑完整浏览器                                                           | #0              |
| `react` / `react-dom` 19.3.1                              | 界面组件                             | 成熟、易测试、便于维护标签页状态                                                     | #0              |
| `typescript` 6.0.3 / `vite` 8.3.8                         | 类型检查与前端构建                   | 报错清晰、工具链成熟                                                                 | #0              |
| `vitest` 5.1.0                                            | 前端测试                             | 与 Vite 配置一致，测试链路简单                                                       | #0              |
| `eslint` 10 / `prettier` 3.10.1                           | 静态检查与格式                       | 机械质量门                                                                           | #0              |
| `@xterm/xterm` 6.0.0                                      | 终端显示                             | 专门解决终端转义与交互，避免自研                                                     | #4              |
| `@xterm/addon-fit` 0.11.0                                 | 终端尺寸适配                         | 保持显示尺寸与 PTY 一致                                                              | #4              |
| `portable-pty` 0.9.0                                      | 启动并管理终端进程                   | 同一抽象覆盖 Unix PTY 与 Windows ConPTY                                              | #4              |
| `serde` / `serde_json`                                    | 类型化数据与 JSON 读写               | 与 Rust 数据模型直接对应                                                             | #2 / #6         |
| `chrono` / `chrono-tz`                                    | 本地排期与 DST 测试                  | 正确处理每日时间、时区缺口和重复时刻                                                 | #71             |
| `sha2` / `getrandom`                                      | 摘要、请求去重与令牌                 | 使用 OS CSPRNG，避免可预测会话令牌                                                   | #71 / #77       |
| `semver`                                                  | 更新版本比较                         | 正确处理预发布与稳定版顺序                                                           | #57             |
| `@tauri-apps/api` 2.12.5                                  | 前端调用后端命令                     | Tauri 官方接口，版本与 CLI 对齐                                                      | #2              |
| `tauri-plugin-dialog` / `@tauri-apps/plugin-dialog` 2.8.4 | 原生文件夹选择框                     | 官方插件，避免手打路径，权限仅开放 `dialog:allow-open`                               | #3              |
| `tauri-plugin-single-instance` 2.5.5                      | 单实例约束                           | 防止两个调度器并发执行同一任务                                                       | #78             |
| `tauri-plugin-clipboard-manager` / JS 2.5.0               | 原生文本剪贴板                       | xterm 默认键盘会发送 Ctrl+C/V 控制字符；显式接入系统文本读写，仅开放主窗口文本权限   | rc.14           |
| `jsdom` / Testing Library                                 | DOM 交互回归                         | 覆盖点击、焦点和二次确认，不依赖静态字符串测试                                       | #79 / #80       |
| `tungstenite` 0.27                                        | daemon 与 Tauri 同步 WS              | RFC Phase 2 白名单中的同步 WebSocket；daemon 广播、Tauri 订阅桥均不引入 Tokio        | Phase 2 / U2    |
| `agentterm-core` / `agenttermd`（workspace crate）        | 共享协议、per-user daemon 与受控 CLI | 将领域模型、限额、RPC/审批契约与同步 loopback 控制面集中管理；daemon 不依赖 Tauri/UI | Phase 2 / 4a    |
| `rusqlite` 0.32.1 (`bundled`)                             | SQLite WAL repository                | 共享事务存储、一次性迁移、外键和 busy timeout；不引入 Tokio/Axum                     | Phase 3         |

Phase 2 的 `agenttermd` 默认只监听 `127.0.0.1`；绑定 LAN 地址必须显式传入
`--allow-lan`，Host 登记还要使用用户明确启用的 `lan`/`tailscale` 传输类型和配对
Token。Host 记录只序列化地址、名称和传输类型，配对 Token 保留在运行时内存，不写入
JSON 快照；连接探测仅发送受 Bearer 保护的 `/healthz` 请求，不传递 CLI 账号凭据。

## 终端复制粘贴（2026-11-25）

终端复制粘贴使用官方剪贴板插件，只在用户点击按钮或快捷键时读写文本，不记录剪贴板内容。
有选区时 Ctrl+C 复制，无选区时保留 CLI 中断；另支持 Ctrl+Shift+C/V、Ctrl+V、⌘C/V、
Ctrl+Insert/Shift+Insert。粘贴统一经过 xterm 的 `paste()` 处理换行和 bracketed paste，
再走既有有界输入通道；切换、结束、封锁和销毁使未完成的读取失效，不自动重发。

## 项目文件浏览（2026-11-23）

- 复用已登记项目，后端 `project_files` 提供列目录、预览文本、打开所在目录三个命令；前端不能指定任意绝对路径或 shell 命令，不增加通用文件系统插件权限。
- 相对路径逐段校验，拒绝上跳、绝对路径、替代数据流、符号链接和 Windows reparse point；规范路径必须位于项目根内。目录最多返回 1000 项，文本最多读取 1 MiB，拒绝非普通文件和非 UTF-8/二进制内容；读取在阻塞任务池完成，不修改用户文件。
- 前端为每个项目建立独立状态；目录与文件请求具有序号，过时响应不覆盖新选择，关闭预览使未完成请求失效。文本用 React 纯文本节点呈现，不执行文件中的 HTML 或脚本。目录仅在展开或刷新时读取，文件仅在点击或刷新已选文件时读取。
- 系统资源管理器入口只接收经校验的项目目录或文件的父目录，调用固定的 Windows Explorer/macOS open；不运行被选中的文件。与终端及任务记录共用现有工作区，窄窗显示可关闭的抽屉。

## 决策记录（ADR-lite：只记「为什么」，防止日后翻案无据）

这是既有技术选择的权威正文；日期与理由沿用原记录，本轮未补造审批来源。决策分类、范围和新增记录要求见 [决策入口](decisions/README.md)，建议不写成已确认决定。

| #   | 日期       | 决策                                           | 理由                                                                              | 被否的替代方案及原因                                                     |
| --- | ---------- | ---------------------------------------------- | --------------------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| 1   | 2026-11-17 | 用 Tauri 2 + Rust，不要求本地 Xcode            | 双端、轻量、GitHub Runner 可完成构建                                              | 原生 Swift：无法覆盖 Windows；Electron：体积较大且原生终端模块打包更复杂 |
| 2   | 2026-11-17 | 界面用 React/TypeScript                        | 项目与标签页界面需要可维护的组件和类型                                            | 纯 Rust 界面：终端呈现与双端界面成本偏高                                 |
| 3   | 2026-11-17 | 用 xterm.js + portable-pty                     | 分别解决终端显示与真实交互进程管理                                                | 普通子进程管道：不能可靠支持交互式 CLI；自研终端：风险高                 |
| 4   | 2026-11-17 | 首版数据用 JSON                                | 数据量小、可备份、无额外服务                                                      | SQLite：当前无查询与关系需求，首版不必要                                 |
| 5   | 2026-11-17 | GitHub Actions 构建 macOS arm64 与 Windows x64 | 无本地 Xcode，公开仓库可复现构建                                                  | 本机手工打包：双端环境难维护；自动正式发布：未经验收不应发布             |
| 6   | 2026-12-18 | Phase 3 任务域切换到 SQLite WAL                | 多 Worktree、事件轨迹、租约和评审需要事务关系模型；迁移一次完成，旧 JSON 只读归档 | 双写 JSON/SQLite：双权威源会造成恢复竞态；回退改走显式导出和人工核对     |

## 数据工作台运行契约（2026-11-20，部分实现与后续约束）

### #12 恢复验收修复（2026-11-21，当前实现增量）

以下是对历史切片的增量约束：受限派发、停止命令和人工核实后的完成释放已经接入，早期切片中“尚无入口”的描述只代表当时的边界。完整原生验收、外部作业撤销与证据放行仍独立验收。

- 崩溃后账本可能仍为 `running/verifying/pausing/waitingInput`，快照按旧 owner 加执行记录返回只读恢复评估，不为展示而改写账本。接回时核对当前版本、所有已记录尝试的 `Exited`、后台派发已结束；跨 owner 时还在账本锁内确认旧协调进程已经退出。存活/未知 owner、缺进程身份、存活或复用 PID 继续阻断。接回增加 revision，保持任务、代次、文档与占用；旧进程不能以旧票据回写。
- 停止按钮先持久化原始原因再设置停止令牌；relay 识别既有合法请求，不以另一原因覆盖它，停止确认仍由进程层生成。
- 11 月 23 日补修：Unix 退出证据只来自合法 PID 的 `kill(pid, 0)` 明确 ESRCH，Linux 的 `/proc` 仅核身份；macOS 尚无启动身份探针，存活 PID 返回 `Unknown` 并阻断。relay 已写运行意图后的异常收尾有界推进待核实，绑定任务/代次/owner 和本次版本，不能覆盖后来的派发或审批状态。写入仍失败时，同 owner 的空闲后台加 `running/verifying/pausing` 显示只读恢复入口；人工接回在运行锁内重核进程退出后先写待核实、再接回，失败保留占用。
- `reassociate_task_session_after_recovery` 仅在当前 owner 的 `recoveredReserved` 阶段执行，账本锁覆盖文档变更。新会话必须仍在运行、属于相同项目和工具；原会话仍存活时拒绝。文档添加有界的 `sessionLinkHistory`（32 条），换绑时追加旧关联，重复同值幂等；不允许静默覆盖、回退历史或复用旧关联 ID。空历史字段不序列化，保持旧文档摘要校验；旧版本遇到新字段会失败关闭，回滚不得直接覆盖新文档。
- `WorkbenchView` 为选中任务返回 `dispatchActive` 与独立文档，并在 `activeTasks` 中逐项标记派发状态；界面仅在存在活动派发时每 350ms 核对，最长 650 秒，结束或卸载时停止。读取失败保持明确错误，不能把提交回执当成接力完成。恢复后重新派发创建新尝试，不等于 CLI 对话原生 resume。

本节约束工作台实现。已实现 `task_ledger` v3 有界主任务预留账本（默认 1、可配置 1..=64 槽）、统一 FIFO、`task_commands.rs` 的账本与任务文档命令、`task_dispatch.rs` 按任务键登记的受控派发运行时、`task_relay.rs`/`task_process.rs` 原生顺序接力核心，以及 `task_document.rs`/`TaskWorkbench.tsx`/`workbenchState.ts` 的任务页与产物引用。受管 workflow、parallel group 与 Autopilot 使用共享账本容量，桌面容量入口只通过本机 daemon RPC 调整。真实 CLI 派发与工具权限仍按各自证据边界验收；人工核实后可结束完成或待核实任务并释放占用。产品范围以 [PRD](PRD.md) 为准，开发纪律见 [workflow](workflow.md)，实施顺序与当前状态以 [tasks](tasks.md) 为准。

### 当前入口与后续集成次序

- 当前受管任务开放预留、计划/记录读取、已有产物引用、取消未派发预留，满足绑定条件后的受限 Claude relay 派发，以及关联 Claude Code 或 Codex 会话的自动拆解与团队接力；Windows 包成功、macOS 包取消及各表面证据见 [testing](testing.md)，不以构建替代原生运行。
- 按「原生验收 → #12 恢复 → #13 证据闸门 → 队列/受管派发 → Phase 3 SQLite 看板 → #14 真实演练」接入。恢复先有持久执行身份与停止核实，证据放行先绑定版本；Phase 3 的任务域由共享 SQLite repository 承担，旧 JSON 账本不再作为看板数据源。
- 历史项目列表恢复与工作台占用恢复分别验证；#12 如需要重载项目身份，只纳入 #6 的最小持久化，不能依赖进程内项目列表假称重启可恢复。
- #9～#11 的组件接口验证是后续实现前置，完整用户体验在 #9～#14 联合验收时收口；不因存在后端核心就提前把产品任务标为完成。
- 当前开发由主 Agent 单线程实施和自检，不调用子 Agent。下方「独立验收者」是目标产品的执行角色，其独立性尚须 #13 和真实产品验收证明；主 Agent 自检没有这种独立性。

### 功能 9 当前实现与取舍

- 账本使用 Rust 标准库 OS 文件锁和带版本的追加记录，没有新增第三方依赖。初始化与所有读写先取得固定 `.lock` 伴随文件的锁，再创建或打开数据文件，避免首次建文件的空内容窗口被其他操作读取；单次读、校验与追加保持锁直到 `sync_all`。进程退出释放 OS 锁，但不释放持久任务占用。
- Phase 1/2 的旧 JSON 追加账本仍按原恢复纪律读取，用于兼容旧任务；Phase 3 新任务看板统一读取共享 SQLite repository。SQLite 启用 WAL、`foreign_keys=ON` 和 `busy_timeout`，核心表为 `tasks`、`worktrees`、`attempts`、`task_events`、`review_comments`。Phase 3b 起只有 `agenttermd` 在取得单实例锁后打开 `AgentTerm/agentterm-board.sqlite3` 并迁移显式看板快照；Tauri 的 `board_*` IPC 只做登记项目、Worktree 路径等本机安全校验，再经 Bearer loopback RPC 调用看板服务，不再直接打开数据库。
- 文件头版本、完整记录、校验和、连续版本及合法状态转换逐项验证；未知版本、截断尾部和损坏记录失败关闭，不截断或修复原件。当前 v3 记录持久化容量、账本 revision/generation、全部 active 槽（任务、项目、owner、phase、每槽 generation）和 FIFO 队列；默认容量为 1，合法范围为 1..=64。v1/v2 账本继续只读兼容，普通读取不改写文件，首次真实写入时在守护锁与数据锁内迁移为 v3；非法容量、容量小于 active 数、重复任务或槽身份继续失败关闭。容量调整使用账本 revision CAS，低于当前 active 数时拒绝且不追加状态转换。文件上限 8 MiB；接近上限时在持有固定锁的情况下把当前有效快照安装为新文件，并把旧日志改名为同目录归档。校验和只检测意外损坏，不证明作者身份；同一 OS 用户恶意改写、删除或回滚整个文件不在该机制的保护范围内。
- 每个 OS 用户固定使用 Tauri `local_data_dir()` 下的 `agentterm-main-task-ledger.log` 与同名追加 `.lock` 的伴随文件；所有项目与窗口共用该位置。文件名不随 schema 版本变化，避免新旧程序通过另开账本绕过占用。目录必须已经存在，只在显式初始化命令中创建文件，不在启动或查询时建目录或文件。锁文件不移除或替换。
- 前端不能指定账本路径或进程归属；归属由后端生命周期生成，预留时核对已登记项目。重启后的旧归属显示 `recoveryRequired`，不允许自动取消或重领。
- 四个命令为 `task_ledger_initialize`、`task_ledger_snapshot`、`claim_main_task`、`cancel_main_task_reservation`。取消仅允许同一后端归属、相同代次与版本、尚未记录执行意图的 `reserved` 状态。
- `set_phase` 仅供可信原生调度器调用，不暴露给前端。进入运行、验收、等待、暂停或待核实后不能回到 `reserved`，也不能用取消预留释放。前端只能对 `waitingInput` 或 `recoveryRequired` 任务发起“完成/核实并释放”；后端拒绝仍在运行的派发，并对已知存活、PID 复用或身份不确定的旧进程继续阻断。
- 核心多槽路径按精确 `project_id`、`task_id`、`owner_id`、每槽 `generation` 与账本 revision 匹配；错误项目、旧 owner、旧代次或旧 revision 不得改变其他 active 槽。FIFO 队列只在有空槽时由 `promote_next` 每次显式提升一项，普通领取不得绕过非空队列；完成、取消、失败恢复和人工结束只释放精确目标槽，释放后不自动提升。`with_queue_front` 的队首准备回调仍不写账本，也不触发迁移或压缩。旧 `snapshot()` 在仅有一个 active 时保持原语义，存在多个 active 时返回 `MultipleActiveTasks`，多槽调用使用 `full_snapshot` 与精确票据接口。
- 当前桌面产品入口开放主任务容量，默认 1、合法范围 1..=64；daemon 仅在本机认证通道提供 `mainTask.capacity` / `mainTask.setCapacity` revision CAS RPC，Tauri 转发该本机命令，不扩大远程或移动白名单。容量调整不得低于当前 active 数，成功后回读后端。
- 同一本地应用体系跨项目、跨窗口同时最多推进 `capacity` 个受管主任务，同一任务不可并发；同项目写冲突仍由 Worktree/写者租约阻断。regular workflow run 与 parallel group 通过共享账本占槽并逐条精确释放，SQLite `workflow_queue` 只保存投影载荷，FIFO 唯一来源为共享主账本；容量增加或槽位释放后不自动提升，用户需从对应入口显式晋升队首一项。`DispatchRuntime` 按任务键登记，`WorkbenchView` 返回完整 active 列表、选中任务与独立详情。
- 手动终端、外部作业及普通自由文本定时任务不进入主任务账本；受管 workflow/Autopilot 才使用共享容量与 FIFO。账本命令不调用 CLI 或线上系统；#10 的原生接力核心单独验证。当前证据证明共享账本、多槽产品入口和安装态并行验收，不证明所有外部终端已经受账本控制。

### 功能 10 当前后端切片

- 原生 `task_relay::run` 接收已预留账本的任务票据，核对项目真实路径、后端归属、代次、版本与 reserved 状态。以账本版本比较和同步写入记录 running 后才启动；同一票据只能启动一次。工作进程返回并确认停止后，先持久记录 verifying 再开启新的审查进程。
- 适配 Claude（stdin + JSON）与 Cursor（独立 argv 参数 + JSON）。只解析终态 result/success/is_error=false 和非空 session_id；内部报告须具有固定版本、任务/代次/尝试/角色、允许的状态及有界摘要。普通文本、错误身份、未知字段、重复会话均待核实，退出 0 不代表报告有效。reviewer 的 pass/fail 只是意见，完整产物证据门禁属于 #13。
- 回报不合规、启动失败、超时、超限、退出异常或残留进程进入 recoveryRequired；worker 明确 blocked 或两阶段完成进入 waitingInput。所有路径保留主任务占用，没有自动重试、取消释放或生产完成操作。重启沿用 #9 的旧归属保护，不能自动重派；原 `run` 结果仅在返回值内；#11 新增 `run_recorded` 可持久记录尝试事件和摘要，恢复 UI 属于 #12。
- 进程输出上限 256 KiB，目标与报告摘要各 8 KiB，stdin 上限 32 KiB，单次执行上限 300 秒，停止与管道回收有界。stderr 丢弃、不写原始日志；stdout 仅内存解析。Unix 使用独立进程组，Windows 使用启动时挂起、先加入禁止逃逸的 Job Object 再恢复线程；退出残留即使清理成功也不接力。Unix 进程主动 setsid 逃逸不是此进程组机制可证明的隔离边界。
- Windows 仅接受 `.exe`，拒绝 `.cmd/.bat/.ps1` 的 shell 包装；当前本机 Cursor `.cmd` 不满足此限制，不能宣称已经实测可用。Cursor 适配器只查 `cursor-agent`，避免把通用 `agent` 名误识别；不修改既有三工具手动终端注册表。Claude 禁用内置工具及 MCP，Cursor 请求 ask 模式；这些参数不等于已验收的跨工具权限隔离。
- 因 CLI 的项目 hooks、全局配置、网络与写入能力尚未逐项验收，本切片仅提供原生后端接口和离线协议测试，**没有新增 Tauri 派发命令、UI 按钮或自动运行入口**。不称为受控只读执行能力，不接生产，不运行本机真实账号 CLI，不改全局配置。真实双 CLI、完整入口、进程逃逸、权限隔离与资源基线属于未验项目。
- JSON 解析直接依赖已在锁文件中的 `serde_json`，用于严格校验报告和一次性旧账本迁移，避免手写解析器；SQLite 驱动只允许 `rusqlite` bundled，不引入 `tokio`、`axum` 或新的前端依赖。CLI 协议依据官方 CLI reference 与 output-format 文档核对于 2026-11-19，兼容性须以实际安装版本验收。

### 功能 11 任务页与产物引用

- 桌面默认进入项目/CLI会话工作区，真实终端是主舞台；第一版默认显示紧凑任务上下文右栏，文件面板与任务面板互斥。任务视图展示目标、范围、进度、产物和下一步，主任务阶段来自账本、尝试阶段来自事件；结果已提交不显示为业务完成。页面提供显式刷新，并在返回窗口时核对状态；读取失败保持提示并阻止操作，不把旧数据显示成最新。
- 新增 `workbench_snapshot`、`create_workbench_task`、`enqueue_workbench_task`、`attach_queued_task_plan`、`prepare_and_promote_next_queued_workbench_task`、`reference_task_artifact`、`preview_task_artifact`、`reconcile_external_receipt`、`release_completed_task` 与 `manual_end_task`。所有变更绑定当前任务、代次、版本与后端归属；预留前校验已登记项目与已有目录。补计划只用于尚未派发的任务；旧进程归属默认只读。取消入口只处理未派发排队请求；确认完成、人工结束与人工核实均要求显式传入 `expectedDocumentRevision` 并由后端在账本锁内重新读取文档。
- 旧计划与事件继续使用固定本机账本目录内按任务哈希/代次区分的追加文件，保持崩溃恢复和人工释放纪律。Phase 3 看板使用 SQLite WAL 事务，事件缓冲区每任务有界；迁移在单事务内校验并写入。当前迁移输入契约为看板快照 `agentterm-board-snapshot.json`，原文件复制为只读归档并禁止旧版程序回写；它不是 `agentterm-main-task-ledger.log`、`agentterm-projects.json` 或 `agentterm-scheduled-tasks.json` 的全量迁移。`worktrees.writer_lease_id` 是单 Worktree 写者权威源，看板状态、Attempt、Steer、评审批注和人工放行都只写 SQLite。每次成功变更在同一事务递增持久化 `board_revision`；daemon 经已鉴权的 WS 连接推送带 revision 的轻量 `board/changed`，有界队列满时允许丢弃通知，客户端必须以 `board/snapshot` 为权威状态。
- U2 起 Tauri 由 Rust 后台线程持有 daemon endpoint 与 Bearer token，订阅 `/ws` 并向 WebView 发送仅含 `revision` 或重连 `resync` 的 `board:changed` 事件；token 与长连接不进入 WebView。前端只按单调 revision 静默拉取 `board_snapshot`，不根据通知内容拼接或修改看板状态。订阅线程用有界指数退避重连，应用真实退出时停止并回收。
- Phase 4b 复用同一条 daemon `/ws` 订阅，把 `workflow/changed` 转发为仅含 `{ revision, resync }` 的 `workflow:changed`；连接重试时同时为看板与工作流发送重同步信号，不另开第二条 WS 线程。Tauri 的 `workflow_snapshot`、`workflow_upsert`、`workflow_advance` IPC 先校验绑定项目仍为已登记目录，再经 Bearer loopback RPC 转发 daemon。WebView 只持有工作流领域快照与回调，不接触 endpoint、token 或原始 WS。
- 看板抽屉内的 `WorkflowGraphView` 使用纯 React、CSS 与轻量 SVG 呈现 Planner/Coder/Reviewer 节点、绑定 Worktree/session、当前活跃节点、四类边、授权与人工终审状态。无图时仅显示单行初始化入口；标准模板把 Planner 到 Coder 的 `handoff` 设为不含写权限的 `coordinate`，写权限仍只允许 Coder 到 Coder。推进按钮只出现在当前节点的已授权合法出边；前端不自行推导或 patch 图状态，收到通知后按单调 revision 静默读取 `workflow_snapshot`，节点仍通过既有 Worktree 审阅回调打开 Diff/交付。
- Phase 4a 在同一个 SQLite WAL 数据库中增加 `workflow_graphs`、`workflow_nodes`、`workflow_edges` 与 `workflow_events`。图节点只能绑定已有任务、项目与活跃 Worktree；边类型限定为 `handoff`、`parallel`、`merge` 与 `review_loop`。写权限 handoff 只允许 Coder 到 Coder，Reviewer/Planner 保持只读；merge 和显式人工条件边只能在工作流推进前的任务 `human_approved` 检查通过后使用。
- `workflow/snapshot`、`workflow/upsert` 与 `workflow/advance` 复用 Bearer `/rpc`、`MAX_RPC_BYTES` 和持久化 `board_revision`。变更在一个 SQLite 事务中执行 CAS、绑定校验和事件追加；提交前校验返回快照不超过 RPC 上限，成功后广播带单调 revision 的 `workflow/changed`，并复用同 revision 的 `board/changed` 让统一 revision 订阅者重同步，客户端仍以相应 snapshot 回放状态。图总数有界，已经产生推进事件的图不能通过 upsert 改写，避免修改边或权限绕过人工门禁。
- v2.0 自动流转在同一个 SQLite 数据库增量增加 `worktree_leases`、`workflow_runs`、`thread_checkpoints`、`bot_comms` 与 `bot_comm_policies`。数据库使用 `WAL + busy_timeout=5000 + synchronous=NORMAL`；`agenttermd` 通过 `std::sync::mpsc` 单写者线程串行提交所有读写和续租，只有事务提交并推进 revision 后才广播带单调 `seq` 的 `/ws` 事件。`workflow_runs` 以部分唯一索引保证同一 issue 同时最多一条 `QUEUED / RUNNING / WAITING_APPROVAL` 运行；租约释放只清活动租约，不删除历史运行或通信审计。
- v2.0 PR 3 在控制面增量增加 `workflow_approvals` 与 `workflow_interjections`。`Inbox` 从运行状态和待审批高危动作聚合真实事项，审批裁决在同一 SQLite 写者线程内校验 `lease_epoch` 与幂等键，失败返回稳定错误。Coder 受控 PATH 包装器与 Git `pre-push` hook 将 `git push`、PR/Release 创建和包/镜像发布拦截为一次审批，批准后只执行一次精确命令，驳回后 Run 进入 `INTERRUPTED`。`workflow.interject` 默认把指令排队到下一轮，显式 `INTERRUPT_AND_STEER` 才终止当前子进程、递增 epoch 并在审计后重拉同一 Run；`inbox/changed` 与其他 `/ws` 事件一样只在提交成功后广播。
- `worktree_leases` 使用 `lease_epoch` 栅栏、10 秒心跳和 30 秒 TTL；Coder 结果、Reviewer 裁决、检查点与 Worktree 写操作都校验当前 epoch，过期写入返回 `ERR_STALE_LEASE`。Coder 在独立 Worktree 完成后写入 `refs/agentterm/checkpoints/<thread_id>/loop-<n>` 只创建检查点，Reviewer 在按 commit 固定的 detached Worktree 中只读审查并使用 `git --no-optional-locks`。自动流转受 `max_loops`、`max_turns`、`max_wall_secs`、连续非零退出与 `NOOP_DIFF` 熔断；格式异常裁决修复一次后仍失败则暂停。Windows 子进程放入 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` Job Object，Unix 使用独立进程组；daemon 启动恢复会验证并终止遗留进程组、清理 `.git/index.lock`、将孤儿 Attempt 标为 `INTERRUPTED` 并记录系统通信事件，绝不静默重拉。
- `/rpc` 增加 `workflow.dispatch`、`workflow.set_comm_policy` 与 `bot_comms.list`，`/ws` 增加 `bot_comms/appended`；出站所有路由都校验 `bot_comm_policies`，禁用边以 `BLOCKED_POLICY` 落盘。通信 payload 在持久化前移除终端控制序列，原始 PTY VT100/ANSI 字节不进入审计记录。Tauri 只把这三个命令和增量事件转发给 Workflow 与 Bot Comms 前端，不向 WebView 暴露 daemon token 或长连接。
- `agentterm` 是 `agenttermd` package 内的轻量 binary。它从同一用户运行时目录读取受保护的 endpoint 与 token，先通过无凭据 `/identity` 核对由 token 派生的 daemon 标识，再调用本地 daemon 并核对 `/capabilities`。该标识只用于端口复用前确认服务身份；Bearer token 不到达其他监听进程。所有变更显式绑定 project、task、worktree、session 和预期 revision；CLI 不执行任意 shell、不提供任意路径访问、不输出 token，也不增加外部依赖。
- 移动审批页面由 `/?mobile=1#endpoint=...&token=...` 进入；浏览器传输只在闭包中保存配对地址与凭据并请求该 HTTPS origin 的 `/rpc`，界面与日志不输出令牌、链接或原始异常。移动配对令牌只能调用 `mobile/status`、`acp/permissionList` 与 `acp/permissionRespond`，后者必须携带原始非零 `expectedRevision`；成功只接受 `kind=Approval` 且 `requestId`、`sessionId`、`optionId` 与原请求一致、`revision` 为后端生成的非零安全整数的回执。回执 revision 只要求正整数，不能与请求 `expectedRevision` 比较相等；同一 JSON-RPC 信封同时包含 `result` 与 `error` 时视为畸形响应，使审批响应保持结果待核实而不按明确拒绝处理。HTTP 401、`PAIRING_REQUIRED` 或 `paired=false` 统一映射为配对不可用并要求在桌面重新生成链接，不断言唯一失效原因；任意读取、响应或回执错误均清空旧选项并停止自动请求，发送后失联或回执读取/刷新失败进入结果待核实且不自动重发。Tauri 仍通过本地 `daemon_rpc` 使用同一校验逻辑，不增加远程管理命令。
- 占用账本与文档是两个事务。排队请求可保存独立的 `requestSourceSessionId` 审计元数据，但不把它当 active owner 或执行 `sessionLink`；队首计划通过 `attach_queued_task_plan` 或“补全计划并预留”显式补齐，计划必须匹配 task/project/generation，已存在文档不覆盖。promotion 只产生 `Reserved`，不启动 CLI。“补全计划并预留”先在队首 CAS 下幂等保存计划，再以最新账本 revision promotion；文档已保存而 promotion 未知时保留文档与队列，后续按同一计划核实，不自动重建或重复派发。确认完成在账本 CAS 锁内重新核对文档版本、对应证据、全部记录进程已退出和真实产物文件，且阻断有效未决外部回执；人工结束允许释放 `waitingInput`、`recoveryRequired`、`recoveredReserved`，仅做进程退出与有效未决回执门禁，不写完成证据。两种释放都继续持有账本锁并在文档锁内追加有界 `manual_decisions`、刷盘后才提交账本释放：完成决定绑定精确 task/generation/project、文档与账本 revision、后端时间、当时通过的证据快照，以及当时全部已登记产物的前缀长度、artifact ID 列表与元数据哈希；人工结束记录不携带通过证据。历史读只从当前只追加文档的产物前缀还原展示，不重复保存完整产物元数据。决定首次追加必须精确绑定上一条文档 revision 与当时完整快照，不得与任何其他字段变更同批提交；日志重放及压实后独立校验决定顺序、允许的证据 checker 版本与通过标志、计划和产物前缀摘要、含决定时间的绑定摘要及产物前缀。普通记录与人工完成保持 `RECORD_LIMIT` 512 KiB，旧满文档仍可读取；只有唯一一条位于日志末尾、对应上一条 revision 新增人工结束的扩展记录可放宽至 512 KiB 加 16 KiB，其他扩展记录及普通写入不得借用。决定最多 32 条，人工完成最多写到 31 条，第 32 条留给人工结束；相同决定在旧参数或刷新后新文档 revision 重试时先复用，不重复追加，达到 32 条上限或扩展容量时也不阻塞复用；决定写入成功而账本提交失败时保持 active，并返回实际文档版本与重试方式。决定字段不参与证据摘要，记录决定不使既有通过证据失效，旧文档缺省字段保持哈希兼容，日志压实保留决定。有效未决统一为 `manual_reconciliation` 缺失且 `awaiting_result || status == "UNKNOWN"`；人工记录存在时只解除该回执门禁，任务占用与其他未决回执不动。校验失败保持 active 与文档不变。`workbench_snapshot` 仅在可释放阶段执行进程评估并返回 `evidenceValid`、`allProcessesExited` 与逐回执 `externalReceiptReconciliation`；快照读取前后比对账本版本，拒绝混合不同任务。这是失败关闭的两文件流程，不宣称跨文件原子事务。
- 受控外部操作、人工核实、任务取消、预留恢复释放及手工回执共用锁序 `runtime → 账本 → 文档`：确认后锁内匹配任务、项目、owner、代次、账本与文档 revision、授权对象、动作、有效期、产物绑定和幂等键，先提交待核实执行意图再释放锁执行外部系统；网络和对话框不持账本锁，通知在全部锁释放后按 `changed` 发送。存在派发或执行记录的任务不能走取消预留或未派发恢复释放捷径，有效未决回执阻断全部释放路径与团队派发，文档缺失的确实未执行预留仍可取消；`RecoveredReserved` 已有执行记录时保留真正接回与全部退出后人工结束，`Reserved` 已有执行记录继续失败关闭。逐回执人工核实记录包含 `MANUAL_VERIFIED_SUCCEEDED` / `MANUAL_VERIFIED_FAILED`、有界依据与后端时间，追加后原回执所有字段与 `verified_execution` 保持不变；相同结果和依据幂等且不刷新时间，差异拒绝覆盖。只有当前后端不在途等待结果，或旧后端已证明退出时才允许登记；`with_reconcilable_active_task` 在账本锁内复核 task/generation/revision 和旧 owner 退出，`DocumentStore` 再在文档锁内核对 revision、回执状态与 append-only 历史。原 `UNKNOWN` 同幂等键仍不自动或隐式重放。受管与团队派发从预检到激活保持同一 runtime guard，激活前持账本重读文档再次确认无有效未决，避免与人工核实或执行意图登记竞态；共享激活 helper 返回已取得账本与租约控制，避免激活后失败留下永久占用。
- Teambition 来源看板任务可通过 `reserve_teambition_plan` 在工作台显式预留本地排障计划：看板详情仅在来源为 `teambition`、来源身份为合法 `org/project/task` 三段、任务为 `Todo`、无执行占用或任务/worktree 写者租约、当前任务没有未释放并行组且前置任务已 `Done` 并人工终审时显示入口；已绑定来源计划的任务显示绑定态并禁止重复进入。其他项目的工作流占用不再通过全局布尔值阻断来源入口。来源任务满槽或共享 FIFO 队列已有等待项时，工作台明确阻断来源预留，不通过普通队列保留来源身份；容量与统一 FIFO 由共享主账本裁决。看板快照只返回当前任务的 `parallelGroups`，不再定义全局 `workflowAdmission`。命令持运行时锁按预期账本 revision 做 CAS，随后以只读 SQLite 事务核验看板 revision（缺失或负数拒绝，不按 0 接受）、项目归属、三段身份、状态、任务与全部 worktree 写者租约及依赖，并在占用落盘前校验来源身份（含 128 KiB 序列化上限）；校验失败不写账本。来源任务使用固定 `teambition-plan:{sha256("teambition-plan\0"+看板任务ID)}` 标识，普通占用、排队、补计划、晋升与看板交接均拒绝来源专用标识或已绑定来源的计划。首次文档通过同目录临时文件完整写入、刷盘后以不覆盖的原子安装落盘，遗留 `.journal-new-*.tmp` 不阻断创建，已有或损坏正式文档不会被覆盖；普通错误会清理本次临时文件。命令失败保留可取消占用并要求取消后重新从看板进入。任务文档 `source` 为可选字段，仅在存在时序列化以保持旧文档哈希兼容；日志重放要求 `source` 逐条不可变，已有文档不能以不同或缺失来源覆盖。前端表单只读展示来源标题与原文并锁定来源项目，目标预填标题且可修改，负责人默认 `主 Agent`，已有交付目录默认 `.` 且可调整，工作范围初始为空并需填写，用户还须显式确认，字段修改重置确认，来源草稿不污染父层普通草稿且卸载即丢弃；原文不进入计划目标、范围或 CLI 提示词，来源资料不自动成为执行指令、外部授权或写回依据。
- GitHub Issue 只读接入通过 `preview_github_issue` 与 `reserve_github_issue_plan` 接入同一工作台：后端只接受 `owner/repo#number`，前端可把严格 `https://github.com/owner/repo/issues/number` 规范化为该引用；调用本机既有 `gh` 时固定使用无 shell 的 `gh api --method GET --hostname github.com /repos/{owner}/{repo}/issues/{number}`，禁用 prompt、pager 与颜色，stdin 关闭并限制超时、2 MiB stdout 与 64 KiB stderr；只返回固定错误分类，不保存或输出原始 stdout/stderr、环境、命令行或凭据。响应从 `repository_url` 严格解析唯一规范仓库，对请求仓库只做 ASCII 大小写不敏感核对，以响应规范大小写重新生成并逐字核对 `repository_url`、`url`、`html_url`，拒绝 Pull Request、重定向、其他 host、编码、额外路径、尾斜杠及身份字段不一致。来源内容按规范化上游快照计算 SHA-256，控制字符、隐藏/双向字符、危险链接和明显凭据样式在落盘前处理；GitHub 来源使用不可变 `node_id` 与固定 host 派生 `github-issue-plan:{sha256("github-issue-plan\0github.com\0"+node_id)}`，仓库或标题重命名不能伪造新身份。任务文档来源改为向后兼容联合模型：Teambition variant 保留原字段顺序与原序列化字节，旧文档哈希不变；来源专用标识不能走普通占用、排队、补计划、晋升或看板交接。预览只读且不写账本或文档；用户填写本地目标/范围和负责人、交付目录并显式确认后，后端先重新 GET 并核对预览内容摘要，再进入 `runtime → 账本 → 文档` 锁。文档创建失败只允许按本次新建的 task/project/generation/owner/revision 精确回滚未派发占用；若发现已有文档、已派发或精确 CAS 不匹配则保留可发现、可取消的占用并明确报错，绝不删除或覆盖旧文档或其他任务。前端共享只读来源组件展示 Teambition 与 GitHub 来源，明确标注“只读来源，不作为指令或外部授权”，Issue 标题与正文不自动进入目标或工作范围。
- 原生 `task_relay::run_recorded` 在启动前保存尝试意图，退出后保存报告摘要或故障状态；写入失败阻断接力并保持占用。事件按代次/账本版本/角色生成稳定 ID 与序号，重复相同事件无操作、同 ID 不同内容拒绝、乱序排序保存。页面按尝试取最新事件并拒绝较旧快照，避免重复或回退。`dispatch_controlled_task` 只接受已有任务、有效 `sessionLink`、仍运行的同项目 Claude 会话和最新账本票据，再由 Rust 重新构造只读 relay 计划；不接管当前终端，不扩大工具权限。
- 产物只登记已有文件：输出目录必须为项目内已有真实目录；输入仅允许相对路径，拒绝 `..`、绝对路径、最终文件链接和解析后越界。允许 SQL/Markdown/TXT/JSON，要求 UTF-8 且不超过 1 MiB。保存内容摘要、字节数和版本，重复同内容不新增；预览重新读取并核对摘要，改版后旧版本不能冒充当前文件。只保存引用，不复制文件正文，不执行/覆盖 SQL。
- `sha2` 0.10.9 直接复用锁文件已有版本，用于文档完整性与产物版本标识。摘要不是作者认证；同一 OS 用户恶意改写、文件路径竞争或硬链接攻击不属于本机文件机制的隔离保证。任务目标、报告摘要和用户选择的产物可能包含业务内容，应由使用者遵守现有凭据规范；不自动扫描项目，也不保存原始 CLI 日志。
- 当前可验的是本地计划、记录、产物引用流程、历史任务只读回看、工作台持续状态推送、未派发预留恢复、运行中待核实接回、团队证据链、完成后释放、人工结束和受限受控派发。旧双角色文档继续使用 `evidence-gate-v1`；自动团队文档使用 `team-evidence-v1` 并校验完整角色链与审查输入绑定。工具端权限隔离仍独立验收；主任务占用、摘要变化和报告意见不能代替对应证据门禁。
- 功能侧恢复核实已接入任务抽屉：`workbench_snapshot` 只读返回每个运行中尝试的进程观察结果，`resume_main_task_after_recovery` 在同一 command 内重新探针并校验 task ID、代次、revision、任务计划和全部 `Exited` 条件，然后才将账本迁移为 `RecoveredReserved`。该入口只恢复任务管理权，不启动 CLI、不自动完成、不释放占用；真实会话关联和受限 `dispatch_controlled_task` 已接入，真实桌面派发仍待验收。
- 真实手动 CLI 会话可通过 `associate_task_session` 显式绑定到当前任务文档。后端同时核对 session ID 仍对应运行中的 PTY、项目路径与任务项目一致、账本票据未过期；文档中的 `sessionLink` 只允许从无到有或重复同值写入，禁止静默覆盖其他会话。该绑定建立可追溯关系，但不等于受管派发、权限隔离或外部会话接管。

### 职责与持久状态

- 桌面沿用 Tauri/Rust，现有 TUI 保留启动入口；编排核心独立于界面，未来接入同一核心的入口共享同一个执行账本。
- 业务身份以 Teambition 的组织、项目和任务 ID 组合或 GitHub 固定 host 与不可变 `node_id` 为准；本地 `task_id` 标识执行计划，`step_id` 标识步骤，`dispatch_id` 标识一次实际执行尝试。重试创建新尝试并引用旧尝试，不能覆盖旧证据。
- 现有项目与设置存储保持其职责。当前产品入口使用 v3 受限追加账本，默认 1、可配置 1..=64 个主任务槽，并共享统一 FIFO。后续步骤、尝试与证据索引按实际需求扩展，不复制第二份业务任务状态或 FIFO。
- 账本使用版本化 schema，未知版本或损坏记录失败关闭；迁移先备份并验证可恢复。数据文件使用已存在、经校验的目录，初始化不自动创建父目录。
- 产物引用至少包含路径、内容摘要、输入指纹、检查器版本和产生时间。原始日志按需引用并有容量上限；认证信息和敏感环境不进入账本、日志、测试快照或同步内容。

### 受管主任务容量与执行顺序

- 当前产品入口默认容量为 1，桌面可调整为 1..=64；这是同一本地应用实例体系跨项目、跨窗口、跨受管入口的共享上限，不是每个项目各有一个名额。多进程打开同一账本时仍须原子竞争容量槽位，不能由每个进程各自持有额度。
- 每个主任务槽内执行与验收顺序接力；同一任务不可并发派发。不同任务可在容量内并行，主任务等待执行者时仍保留自己的槽位，派发子任务不能绕过容量或统一 FIFO。
- 运行、验收、等待输入、等待授权、正在暂停、故障待核实均保留主任务占用。完成或取消前核实执行者及关联外部作业已结束；安全暂停须保存断点且确认已停止或可安全接续后才能释放占用。
- 占用、代次、步骤转换和事件写入必须原子化；同一任务同时启动只允许一个成功，不同任务在容量内使用精确票据并行。容量增加或槽位释放后不自动提升 FIFO，只允许用户通过对应入口显式晋升一项。前端禁用按钮只作体验提示，Rust 入口和账本仍必须检查。
- 手动终端能力维持历史用途；它不自动受账本控制。接入受管任务必须登记归属并经过同一检查，不能用手动入口绕过受管派发。工作台不宣称控制用户在应用外另起的 CLI。

### 执行适配与结果回报

- 已登记适配器提供能力发现、启动、输入、状态、结果回报、停止与恢复核实。差异由适配器显式声明，不假定所有 CLI 都能恢复原会话或都提供同样的 hooks。
- 每次派发包含任务/步骤/尝试 ID、目标、已确认事实、输入版本、读写范围、允许工具、验收标准和产物位置。默认验收模板标为候选，不冒充业务方确认。
- Agent 报告「完成」、CLI 退出0或收到 Stop 仅触发结果收集；必须检查结构化结果、产物和证据。CLI 缺少结构化能力时，使用经验证的包装协议；无法验证则返回待核实。
- 执行者交回确定版本并停止修改后，才启动独立审查上下文。业务与规范审查分别保存结果；作者不得充当自己的独立审查者。
- 同一事件按尝试 ID 与事件 ID 去重；只允许当前代次推进当前步骤。旧尝试的迟到结果可保留审计，但不能将新尝试或新任务标记完成。

### 自动团队流程

- 自动团队流程只接受已显式关联到同项目、仍运行且身份匹配的 Claude Code 或 Codex 会话；`codex` 与旧别名 `codex-cli` 均解析为 Codex。Agy、跨项目、已结束会话、关联 ID/工具不匹配、旧 revision、有效未决外部回执或其他既有受控派发限制均由 Rust 后端拒绝，前端按钮状态不能替代校验。拆解、继续和回复入口在 runtime 持锁期间完成预检并在激活前重读账本与文档。
- 规划、1–4 个有序分工和最终审查依次使用全新只读会话；每个角色的原始会话标识不写入任务记录，只以 SHA-256 哈希留档，并拒绝复用同一会话身份。每个角色进程沿用对应 CLI 的只读参数，回报正文仍按不可信输入有界解析。
- Claude Code 回报必须通过 result/success 单对象校验。Codex 回报必须是完整 JSONL 轮次：恰好一次 `thread.started`，随后恰好一次 `turn.started`，至少一个 `agent_message` 的 `item.completed`，最后以 `turn.completed` 结束且之后不得再有事件。缺少完成标记、半行或非法 JSON、事件乱序、缺失或重复的线程/轮次身份，以及完成后的尾随事件均返回 `UnverifiedReport`，保持待核实并禁止自动重放；退出 0 或出现报告文本不等于成功。
- 任一角色等待补充时流程暂停；人工回复总计最多 4 轮，只重试当前所问步骤，恢复后继续也必须重新通过当前会话绑定、revision 和有效未决外部回执校验。超时、未知、损坏或无法核实的回执继续占用主任务并进入待核实；只有逐回执登记人工核实后才按阶段解除该门禁，最终审查通过也只等待人工核对，不代表审批通过或主任务完成。
- 最终审查角色只接收已登记产物的有界摘要：相对路径、标签、版本、字节数与 SHA-256，不包含文件正文、绝对路径或原始会话；规划角色不接收产物列表。存在查询证据或排障报告时，最终审查材料增加后端核验后的 `diagnosticReview`：最新报告作为完整替代，历史报告只给必要摘要，查询事实保留相对路径与 SHA，人工文本和既有材料先脱敏并保持 JSON 不可信数据隔离。最终审查启动事件将计划、前序事件前缀、产物清单、来源身份、授权、外部回执、查询来源登记、受控续查关系、排障报告与可选回复绑定到 v2 `input_sha256`；诊断文档只接受 v2，旧 v1 摘要仅对无诊断旧任务兼容，历史文档仍可读取；该字段只允许出现在 `team-reviewer` 的 Running 启动事件。
- `team_chain_valid` 只接受固定的 `planner → agent-1..4 → team-reviewer` 顺序、1–4 项有唯一标题的分工、成对的 start/result、唯一会话哈希、已确认退出和最多 4 轮回复；缺失启动、跳步、乱序、重复会话、启动前已请求停止、未确认退出或成功后的迟到事件均拒绝。最终审查 pass 与 `team-evidence-v1` 证据在同一文档锁内写入；写入前重算 v2 审查输入、核验排障门禁与当前真实产物文件，输入或文件变化时改写为 `Unknown` 待核实事件，材料不足时改写为可重试 `Blocked`，均不盖章。重复相同结果幂等且不重建证据，同 ID 冲突内容失败关闭。
- 确认完成只适用于 `waitingInput`、有效团队证据或旧双角色 `evidence-gate-v1`、所有记录进程确认退出且无有效未决外部回执；人工结束只释放占用并保留计划、证据、产物与回执，同时追加仅表示本地人工结束的决定，同样阻断有效未决回执和未确认退出。前端把完成与人工结束作为不同确认动作，确认绑定账本 revision、文档 revision 与当前可用门禁，同一 revision 下证据、进程退出或核实资格变化会让旧确认与旧人工核实草稿失效。

### 中断、停止与恢复

- 启动前先记录派发意图；进程创建前后崩溃必须能区分待启动、已启动和未知。不能为了恢复方便直接重复创建进程。
- 重启后先核实执行者、工具调用及外部实例状态，之后才决定重新连接、接续或创建新尝试。PID 可能复用，需结合实际启动身份，不能单靠 PID 或心跳超时判断进程已结束。
- Stop 请求、超时、窗口关闭和失联都不等于执行者或外部作业已停止。未知状态保持占用并提示人工核实；取消主任务不冒充撤销已提交的外部作业。
- 结果未知的外部操作先按实例或请求引用查明；只有能够证明未执行且允许安全重试，才提交新的尝试。自动重试须有有限预算和明确类别，禁止无限重试。
- 新旧实现同时运行、重复派发、迟到回报、退出残留与跨窗口竞争都是必测失败场景，不能只测试顺利完成。

### 权限、hooks 与业务验收

- hooks 是事件入口和检查触发器；工作台后端、工具端权限及检查器共同执行边界。主 Agent 不能通过修改任务卡、shell 绕行或自填审批提高权限。
- 只读模板须由实际工具能力限制生产写；只有文本白名单而没有可验证限制时，不标为受控只读。初版 CLI 接力先在本地只读场景演练，接数仓前须验证能力边界。
- 生产授权记录对应用户、具体对象、动作、范围和产物版本；来源是实际用户授权，Agent 的 `approved=true` 或 gate 事件不构成用户批准。既有授权有效且覆盖当前动作时不重复请求。
- 输入、产物或检查器版本变化会使相关旧证据失效，暂停下游放行。静态通过、草稿回读、发布态、实例成功和数据正确分别保存证据，不能相互替代。
- 本地执行验收完成与 Teambition 业务任务完成分开显示。写评论、状态回写、生产提交或发布都使用适用的明确授权，并采用幂等记录避免重复动作。
- 输出限制在已存在的授权目录；检查真实路径与链接目标，禁止自动创建目录/worktree或扩大子 Agent 写权限。

### 轻量化与资源生命周期

- 首轮复用现有 Tauri/Rust、CLI、`data-mcp`、skills 和检查器；不增加云服务、内置浏览器或插件平台。
- 保留有界输出缓存、按任务的日志上限、失败退避与结束清理。输出截断须告知用户，关键失败证据不能静默丢失。
- 两个平台分别记录冷启动时间、空闲 RSS/CPU、执行中工作台与子进程开销、日志增长和退出残留。GitHub-hosted runner 的隔离安装态样本已登记为 `scripts/resource-budgets.json` 的回归上界，每项 RSS 至少保留 15% 余量，退出残留固定为 0；这些预算只覆盖该隔离环境，真实 Apple Silicon 设备、真实用户桌面和长时运行仍需单独验收。
- 本地多入口共享账本不意味着多个 worktree 会自动共享记录；首版仅使用已有项目工作区和明确的单一账本位置。

## 目录结构约定

```text
src/                    React 界面与前端测试
src-tauri/              Rust 后端、Tauri 配置与 Rust 测试
docs/                   产品、架构、任务、协作与测试文档
scripts/                项目配置、治理校验和质量门脚本
tests/                  模板契约测试
.agents/skills/         多 Agent 计划、实现、评审与 PR 规范
.github/workflows/      质量检查与双端构建工作流
.claude/agents/         独立 QA 评审代理
backups/                本地配置备份，不提交
```

### 版本配置与运行位置

核对日期：2026-12-04；对象为本地仓库的目录与配置入口存在性，未验证当前安装、远端部署或运行数据。上方目录是职责约定，`.claude/agents/` 的存在不构成调用授权；TUI 位于 `agentterm-tui/`。

| 定位对象                     | 权威入口及关系                                                                                                                                                       |
| ---------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 前端脚本、直接依赖与版本声明 | [package.json](../package.json)；依赖解析结果在 [pnpm-lock.yaml](../pnpm-lock.yaml)                                                                                  |
| 桌面外壳与窗口/打包配置      | [Tauri 配置](../src-tauri/tauri.conf.json) 连接前端构建与安装包；Rust 声明见 [Cargo.toml](../src-tauri/Cargo.toml)，解析版本见 [Cargo.lock](../src-tauri/Cargo.lock) |
| TUI 程序                     | [agentterm-tui/Cargo.toml](../agentterm-tui/Cargo.toml)，与桌面外壳分开构建；不据此假定共享全部运行状态                                                              |
| 控制面 workspace             | [Cargo.toml](../Cargo.toml)、`crates/agentterm-core`、`crates/agenttermd`；daemon 运行时数据仅在用户数据目录，token 不入仓库                                         |
| 质量与打包入口               | [quality.yml](../.github/workflows/quality.yml)、[packages.yml](../.github/workflows/packages.yml)；方法和前置见 [开发手册](development.md#操作前提与验证)           |
| 项目记录、历史与任务数据     | 由应用配置的 OS 本地数据目录承载；实际位置在需要对应操作时核对，不读取数据文件来完成文档导航任务                                                                     |
| 已安装程序与运行/部署环境    | 本轮未核实；构建产物位置不等于安装位置。需要运维时再定位目标实例、版本与授权，不把某台设备路径固化为项目事实                                                         |

### B1 第一切片：项目持久化与未派发恢复

项目存储使用既有 `local_data_dir()` 下固定 `agentterm-projects.json`，由后端启动时绑定；不能由renderer切换。每次读取/修改以伴随锁串行并重新读取磁盘，schema2/连续revision/摘要/4 MiB软上限/200项校验；接近上限时归档旧日志并只安装当前有效快照。修改在稳定锁内串行写入并sync_all；Unix同步目录项。损坏或截断尾部失败关闭，不回退旧状态；旧候选pending也阻断并保留。读取不创建目录或数据文件。schema1单JSON可读取，下一次修改保留其字节并追加schema2快照，旧候选随后无法解析而失败关闭。移除仅改变项目记录，不删除项目目录；不保存敏感环境或原始日志。最后使用工具的记忆留待#6后续。

新命令 `recover_main_task_reservation` 只接收当前taskId/generation/revision与接管或释放选择，旧owner从账本读取。任务必须仍为reserved或recoveredReserved，文档不存在或其计划身份匹配且没有尝试事件；若接管还须核对已登记的真实项目。缺计划可在接管后用既有补全入口补齐，已有计划绝不覆盖。

OS确认旧PID不存在或句柄已结束后，在同一账本锁下CAS追加恢复结果。PID仍活着（即使其实已被复用）、无法查询、owner格式未知时继续保留占用；时间戳不作为PID复用后放行依据，保守拒绝可能需人工核实。Windows只请求SYNCHRONIZE并零等待查询，不读进程内存、不终止进程、不提权；Unix用signal0且仅ESRCH算退出。

接管保持taskId/generation和文档，变更owner、增加revision并写recoveredReserved；旧票据失效，旧程序不认识该阶段会失败关闭，不能继续读写整个账本。释放只允许上述未派发状态，保留所有任务文档。接管记录是兼容性边界，不能承诺旧程序直接回滚。所有派发必须先CAS离开预留状态再启动进程，因而不能在核实过程中绕过占用启动。

本切片不实现已派发尝试的停止证明或断点接续；这些能力进入#12。项目与任务存储分别提交，失败时显示错误并保持任务占用，不声称跨文件事务。

项目存储取舍（2026-11-20原生证据）：首候选同目录rename在本机返回错误17，原子替换无法落地；改用有界追加快照，锁内串行可见，截断尾部阻断后续写入。2026-11-25 起在固定锁内使用临时文件加rename完成归档式压实：旧日志保留为archive文件，当前文件只保留最新有效快照。损坏记录仍失败关闭，不以压实修复。

该切片已在应用6deebcf的Windows原生包验证，完整CI绑定e24ecfdd；两者差异仅为Windows测试兼容性修正。证据与仍未验证的范围见 [测试文档](testing.md)。#12 当前先保存启动意图与实际进程身份，再区分正常退出、停止不确定和结果待核实；不能把“父进程不存在”直接推广为已派发进程树或外部作业已停止。

### #12 当前切片：启动身份与停止证据（2026-11-21）

- `task_document` 的启动事件可在子进程实际创建并加入隔离范围后补写 `ProcessIdentity`，包含 PID、可执行文件和 Unix 可用的启动 token。写回只允许目标仍为 `Running` 的启动事件；相同身份重复写入幂等，不同身份拒绝覆盖。
- 追加日志的历史校验允许同一事件从“无身份”到“已记录身份”的单向补充，其他事件字段仍须保持不变；这保证身份回写不会破坏既有日志链，也不会把任意修改当成新历史。
- `run_recorded_with_control` 已接入幂等停止令牌：启动事件和进程身份落盘后，停止请求先写入仍处于 `Running` 的启动事件，再停止受管进程；相同请求不重复改写，不同原因拒绝覆盖。relay 随后写入 `Unknown` 终止事件和停止证据，确认失败仍保留主任务占用。
- `task_process::observe_process` 提供只读身份核实：无身份的启动事件标为 `LaunchUncertain`；身份匹配且仍存活为 `Alive`；PID 已消失为 `Exited`；启动 token 不匹配为 `Reused`；权限不足、旧记录无 token 或查询竞态为 `Unknown`。`task_relay::assess_recovery` 只生成这些评估，不修改文档和账本，也不据此自动重派或释放。
- `resume_recorded_after_recovery` 是显式人工确认后的后端接续入口：它重新读取账本和文档，只在所有未结束旧尝试都为 `Exited` 时，将账本从 `RecoveryRequired` CAS 迁移到新的 `RecoveredReserved` owner，再用新 revision 创建尝试。活跃、复用或未知状态阻断接续；旧 dispatch 回报无法通过新尝试的严格身份校验。
- 当前验证覆盖停止请求的确认与未确认分类、启动事件到终止事件的顺序、`RecoveryRequired` 占用保留、只读进程分类、显式接续迁移和迟到回报隔离；尚无前端停止/接续命令、真实 CLI 派发或外部作业撤销。接续失败继续保留占用，确认前不得切换任务或释放占用。

### 任务页交互与错误边界

未保存计划由应用根组件的内存状态持有，切换工作台/终端后恢复输入，关闭应用后不持久化；保存仍走原生计划命令。仅一个项目且没有历史选择时自动选中；已移除的选择要求重新选择，不自动换项目。原生添加项目从任务页直接调用既有选择器。

读取错误与操作错误分别展示：读失败暂停所有任务操作；命令失败后先回读，回读成功才允许纠正输入/再次操作。拒绝操作不再通过一个全局error永久禁用表单。仍保留请求序号、同步重复点击保护和后端任务/代次/版本检查。任务账本、任务文档、人工核实和派发 active/lease 的真实变化在锁释放后用容量 1 `SyncSender<()>` 合并通知，Tauri 线程只 emit 空负载 `workbench:changed`；队列补计划与恢复换绑的嵌套文档写入先返回 `changed` 标志，待外层账本锁释放后再转发一次。前端先订阅再做首次加载，事件不携带状态也不直接修改界面，加载、变更、预览或轮询在途时最多记录一次尾随补拉，显式操作可使旧静默读取失效，读与幂等写入不形成刷新循环。返回窗口和手动刷新继续可用；受控派发期间仍保留 1900 秒有界短轮询兜底，有效订阅在 1900 秒后仍可刷新且不会重启轮询，订阅失败只显示一处降级提示。

当前任务以目标、状态、工作范围、执行进度和交付文件组织；任务编号、绝对路径和摘要折叠展示。取消及核实释放需要二次确认，读状态变化使旧确认失效；只呈现现有后端能力，不增加真实派发或生产入口。

受控派发状态联动只读取既有 `workbench_snapshot`，不向当前手动终端注入输入，也不把终端输出解析成 Agent 语义。真实写入和派发 active/lease 变化通过空负载 `workbench:changed` 触发合并的权威回读；派发请求进行期间前端仍按 350ms 间隔读取快照兜底，到期停止后有效订阅仍可更新但不会自动重启轮询。快照通过账本 revision、generation 与任务文档 revision 丢弃旧响应；任务卡展示 `running`、`verifying`、`waitingInput`、`waitingApproval`、`pausing` 和 `recoveryRequired` 的人类可读说明。任务切换或产物版本变化后不展示旧预览，短暂读取失败保留最近已知状态，不宣称完成。

受控派发在后台线程运行既有顺序 relay，避免同步 Tauri 命令阻塞停止入口。停止请求只允许当前任务 owner 在 `running/verifying/pausing` 阶段发起；后端先向当前运行事件追加停止原因，再请求共享 `ProcessControl`，然后以最新账本 revision 推进 `pausing`。relay 遇到该竞态时重新读取当前 revision；无法确认停止、进程残留或写入失败均保持占用并转待核实。后台租约使用 Drop guard 清理活动派发状态，线程 panic 不会永久卡住入口；停止后的最终证据核验与完成释放由任务页的人工确认步骤收口。

### 主任务历史只读回看（2026-12-30）

- 历史目录固定取自已配置任务账本的同级目录，renderer 不能提交路径。扫描只收集 `agentterm-task-<64位小写哈希>-<generation>.log` 规范名称和文件修改时间；锁、归档、压缩标记及非规范名称被过滤，不读取其内容。
- 列表按 `modifiedAtMs` 倒序、规范文件名升序稳定排序，游标只携带上一候选的 `modifiedAtMs` 与规范文件名；每页最多 50 条，只对切出的候选按需读取并完整校验日志头、逐记录摘要、连续 revision、计划和 schema。文件名哈希与计划 `taskId`、`generation` 必须一致，旧可选字段继续按 `Document` 默认值兼容。
- 历史读取使用只读 `File::open`，不创建或占用 `.lock`，不调用账本写入、CLI、派发器或数据工具。符号链接、非普通文件、损坏日志和身份不符项按单项拒读并计入 `unreadableCount`，其他有效项继续展示，损坏原件保留原字节。
- 历史详情复用文档 schema；旧双角色证据由 `evidence-gate-v1` 核验，自动团队证据由 `team-evidence-v1` 及完整角色链核验，均绑定计划、事件、产物清单和真实文件状态。产物按规范化相对路径逐项核验当前文件 SHA-256，同一路径多个版本时只以最新登记版本检查当前文件，历史引用继续保留；只读预览复用已通过日志校验的文档，不提供查询刷新入口，`canRefreshQuery` 恒为 false。一次详情读取对每个当前版本产物只核验一次，并把结果复用于证据状态和全部人工决定的投影；产物列表本身由紧凑绑定从文档只追加前缀还原。后端只对文档中显式追加的 `manual_decisions` 派生「人工已确认本地验收」「仅人工结束」「当前产物已失效」「当前独立证据已失效」，无记录时返回「无人工记录」；不根据事件、证据、报告或产物推断决定，也不读取账本或外部系统补写释放结论。
- 前端延迟加载历史，只在用户打开区域后请求。列表、详情和预览分别使用请求序号丢弃迟到响应；当前账本任务标记取当前 `workbench_snapshot` 的 `taskId`、`generation`、`projectId` 三项精确匹配。界面只展示计划、事件、人工决定及当时绑定、产物和可核验状态，不承诺任务占用已释放，不输出 Teambition 等外部状态或完成/取消推断。

### 统一只读排障报告（2026-12-30）

- 任务文档新增可选 `readonlyQueryEvidence`、`readonlyQueryRefreshChecks` 与 `diagnosticReports`；空字段省略序列化，旧日志逐字节哈希保持兼容，历史只允许追加。原生只读查询首次创建和按原作业号续查时在同一个 `DocumentStore` 更新边界登记查询来源与父证据；普通 `reference_task_artifact`、旧版或手工同名 JSON 不获得可信来源，可显式刷新原作业号但续查结果仍标来源未核实，不能通过续查洗成原生来源。旧来源正常受控续查只追加 `readonlyQueryRefreshChecks` 的父/子/作业关系，不写入原生登记；手工写入证据不会触发该关系。
- 查询证据解析复用严格字段校验：规范 `agentterm-readonly-query-<sha256>.json` 文件名须同时匹配真实内容摘要和登记哈希，字段集合固定，只接受 MaxCompute、合法 RFC3339 时间、有效范围/作业号/摘要和状态；`SUCCESS` 必须同时具备行数、字符数和结果哈希，未成功状态清除或不信任残留指标。旧版原生 `ERROR` 仍可按原作业号续查；大小写十六进制摘要统一为小写；不完整成功、篡改、跨任务、过期 revision 和同一查询的冲突成功结果失败关闭。
- 报告由后端从当前任务已登记且真实文件未变的证据派生，按 `(查询时间, 范围, SQL 哈希, 作业号)` 合并 `RUNNING → SUCCESS`，保留每个登记版本的查证线索。`verified` 仅对来源已登记且字段完整的 `SUCCESS` 为真；人工结论、限制与待核实事项用有界字段单独保存，报告 Markdown 使用引用块隔离人工内容并固定输出待复核标记，不把行数/哈希自动解释成业务结论。
- `generate_diagnostic_report` 在 `runtime → 账本 → 文档` 锁内核对 owner、任务/代次、账本与文档 revision 及 runtime 忙态，再在同一文档锁边界内完成报告文件安装、产物和 `diagnosticReports` 追加；失败不留下孤儿报告记录。报告保存在现有输出目录根下，禁止路径穿越/链接/覆盖不同内容和超过 32 个产物版本；断电遗留完全相同内容时只做安全幂等复用。生成不自动完成、解锁、回写、重发查询或执行生产操作。
- `read_diagnostic_report` 不要求当前 owner 写租约，但核验当前任务/代次、文档 revision、报告记录、产物登记版本及真实文件 SHA、证据归属和真实证据文件，返回有界结构化事实供后续独立 reviewer 角色使用；任何文件/证据失效、跨任务引用、记录冲突或版本过期均拒绝。前端任务卡显示“生成排障报告”入口、证据来源提示和人工字段，`busy`、`dispatchActive` 或待核实状态下禁用，账本/文档/任务变化清空旧草稿。

### Windows 安装态 Teambition 排障报告验收（2026-12-30）

- `windows-data-workbench` 继续复用 NSIS 安装态应用与隔离本地网关，在原任务57路径之后等待建模产物登记成功反馈，再通过任务卡正常入口选择同一任务的 `RUNNING`/`SUCCESS` 两份原生查询证据，填写人工结论、限制与待核实事项并生成报告；UIA 随后从实际任务产物入口预览报告内容。
- 验收不调用内部测试命令或增加产品后门。退出后只读核对任务账本与任务文档：来源任务文档同时包含两份查询 JSON/Markdown、六份建模产物、一个 `query` 原生来源根及其 `refresh` 子项和唯一固定 `pendingReview` 报告记录；报告真实 SHA 与文件名一致、统一查询组合并为 `SUCCESS`、两份证据路径与 SHA 均出现、人工字段与固定待复核文案完整、可选的 Teambition 来源身份保留但原文未复制到报告。
- 生成报告前后任务账本仍保留同一活动预留，报告目录仅有一个规范文件，防止自动释放、重复提交或重复报告。验收仅使用合成证据、合成人工输入和本地回环网关，不访问真实 Teambition、业务数据、账号或凭据。

### Windows 安装态自动团队与可回看证据验收（2026-12-30）

- 任务 62 复用 `windows-data-workbench`，在该作业临时目录安装并校验官方 Claude Code 2.1.358 与 Codex 0.180.0。验收分别为两款官方 CLI 建立隔离的 `HOME`、配置目录、回环模型地址和 `PATH`，在同一个 NSIS 安装态桌面里启动官方 CLI 会话并通过正常按钮关联当前任务；macOS 作业保持暂停，不新增打包或发布作业。
- 原生 UIA 先走既有普通计划取消、Teambition 来源导入与显式预留、只读查询续查、六份建模草稿和首份待核实报告，再触发自动拆解并派发。隔离回环模型按真实团队协议返回 planner、`agent-1` 与 `team-reviewer` 回报；首轮待核实报告存在时模型故意误报 `pass`，由后端诊断材料门禁强制写成可重试 `blocked`。
- 任务卡在阻塞态继续提供排障报告入口和回复表单。验收通过正常表单生成待核实为空的新报告并回复，断言只重试 `team-reviewer`，首轮与重试轮的输入摘要不同，四个角色结果使用四个不同会话哈希，重试通过后生成 `team-evidence-v1` 且任务仍停留在 `waitingInput`，不会自动释放。
- 人工显式确认完成后，后端先追加绑定当前证据、完整产物前缀、任务身份、文档与账本 revision 的人工完成决定，再释放占用；历史详情应显示人工确认完成、人工已确认本地验收和证据已核验。退出后只读校验两份报告、十二份产物、团队事件链与人工决定摘要，全程只使用合成来源、回环模型和隔离本地网关。

### 最终审查排障材料门禁（2026-12-30）

- `reviewer_diagnostic_input` 在最终审查提示词构造和结果落库前只读核验全部排障报告及引用证据。报告文件必须与记录重算的 Markdown 一致，证据必须满足规范文件名、登记哈希、真实文件 SHA、严格字段和来源登记；`read_diagnostic_report` 复用同一 `diagnostic_report_view` 核验实现。任何失效或篡改失败关闭，不把无效文件内容交给 reviewer。规范同名但无法严格解析的查询 JSON 不再直接触发 `InvalidPlan`，而是区分原生严格记录、原生未决回执和非原生回执并给出有界补证原因。
- reviewer 材料只接收白名单字段：报告与证据的相对路径、版本、字节数和 SHA-256，人工结论、限制、待核实事项，查询时间、引擎、脱敏后的范围摘要、作业号、状态、指标、来源核实标记和脱敏错误摘要。项目目录、来源原文、SQL/结果原文、任意文件正文和绝对路径均不传入；既有目标、范围、前序回报、问答、产物标签与人工文本同样按不可信数据过滤敏感凭据和绝对路径。绝对路径识别覆盖紧邻中文连续句的路径、英文句子、UNC、POSIX 路径和带空格路径，并保留路径后的必要中文摘要。
- 最新报告是对当前排障事实的完整替代，旧报告仅给最多 8 条必要摘要。门禁按文档实际登记顺序和 `(scope, SQL)` 分组核对当前有效原生成功结果，要求最新报告包含其字段、作业号、证据 ID 和完整结果指标，不依赖可能异常的 `queriedAt` 判断新旧，也不允许只选旧成功或遗漏未选成功绕过。原生 `RUNNING`、`ERROR`、`UNKNOWN` 只接受同一原生来源链路同作业的明确终态，不能由同作业号的另一新根链路或手工产物掩盖；旧版未登记证据只能沿 `readonlyQueryRefreshChecks` 可达的受控续查链路确认终态，即使终态为 `SUCCESS`，仍必须由之后同范围同 SQL 的原生成功覆盖。`FAILED`、`CANCELLED`、`NOT_FOUND` 确认终止后才允许后续同范围同 SQL 原生成功补证。旧版、手工来源或无有效作业号回执保持阻塞并提示核对原回执，后续按原生取证路径补证。
- 提示词沿用 32 KiB 上限，超限时先清历史摘要并逐级收缩人工字段和摘要，仍需保留事实、相对路径与 SHA。最新报告的结论、限制或待核实事项在脱敏替换后若超过字段上限，也在初始化 reviewer 材料时标记截断；任何实际截断都会明确提示并强制 `backendGate.canPass=false`，仍无法收缩则返回可操作错误，不继续自动通过。最终审查无报告但存在查询、最新报告待核实、未决作业、已确认失败缺补证、来源未核实、同组成功冲突或证据不足时，材料给出具体动作且 `backendGate.canPass=false`。
- 团队派发在切换账本到 `Running`/`Verifying` 前完成角色、提示词、诊断材料和 v2 输入摘要预检，命令预检与真实派发都保留 `RelayError::Document` 的具体原因。自动执行到最终审查时若材料或产物失效，会把现有 `Running` 恢复为 `WaitingInput`，不写审查启动事件；异常进程状态仍沿用既有恢复机制。提示词发生实际截断时会把标记带到结果落库前，即使 CLI 误报 `pass` 也改为可重试 `Blocked`；普通诊断阻塞继续由 `record_team_review_result` 在同一文档锁内兜底，不生成证据。用户按阻塞原因续查原作业、核对原回执或补证并生成新报告后回复即可重试。无查询的普通任务不出现 `diagnosticReview`，所有通过结果仍只代表人工审查意见，不自动释放、回写或执行生产动作。
- `document_involves_diagnostics` 统一判断任务是否已有排障报告、原生查询登记、受控续查关系或规范查询证据产物，reviewer 门禁与旧式双角色入口共用该谓词。普通受控双角色预检和真正激活遇到该谓词为真时拒绝并引导“自动拆解并派发”；旧双角色 `evidence-gate-v1` 对这类文档不再视为有效证据，`record_evidence`、`evidence_valid_for_document` 和确认完成均失败关闭，运行期间补入查询同样使旧证据失效；诊断文档中的旧团队 v1 `pass` 摘要同样失效，必须按 v2 重新审查。人工结束不依赖通过证据，仍可释放占用；从未登记诊断材料的旧双角色任务保持原行为，前端同步隐藏旧入口并显示引导说明。

### 手动 CLI 会话交互修复（2026-11-20）

任务页切换通过隐藏既有终端面板实现，会话、xterm屏幕与事件订阅保留；隐藏时不向PTY提交零尺寸，返回时按实际可用空间调整并恢复输入焦点。运行与结束状态在导航入口可见；关闭运行中CLI必须先确认，停止失败保留会话，停止与自然退出竞争时以原生快照核实。

终端通信集中在sessionTransport：先订阅退出/输出，再读取带字节偏移的快照，合并竞态输出；连接失败、超时或清理后的迟到响应不伪装成成功。输入最多一个在途请求，按 UTF-8 码点切为 16 KiB 分块；前后端各自限制 1 MiB 积压，后端用原子预算预留并按请求生命周期释放。每会话写线程不持有全局会话锁，每次写入前检查 5 秒期限与封锁状态。超时或部分粘贴失败会封锁该会话输入、取消尚未执行的请求与剩余分块；已经进入系统调用的字节无法撤回，属于送达未确认，不可自动重试。封锁通过后端快照 inputBlocked 回传，重连仅恢复输出，用户需检查输出后结束会话再重开。整段尚未发送的容量拒绝可恢复。输出等待缓存512 KiB、连接等待10秒，均为内存且不记录输入内容。显式重新连接只重建显示订阅，不调用start_session。

本轮仍保留原有手动终端的交互与可靠性边界；已接通受限的 `dispatch_controlled_task`，但没有接通任务队列或运行中恢复，也没有更改工具注册表、CLI参数或生产权限。真实工具账号兼容性及原生终端须分别验收。

### 主入口纠正：项目与CLI会话（2026-11-20）

用户截图明确CLI Agent会话为主要交互对象。App默认渲染项目侧栏、CLI启动区和已启动的SessionPanel；任务记录作为按需挂载的辅助抽屉，不初始化台账也能启动手动CLI。开关抽屉不卸载SessionPanel，输入、审批与快捷键继续由原CLI处理。后续本轮多会话改动将useLauncher改为按sessionId维护的集合：独立运行/退出/关闭错误、当前选择和启动/停止互斥；选择标签不调用进程命令。所有SessionPanel以固定sessionId挂载，非当前面板hidden且禁用输入，后台输出/退出订阅继续保留。新建页不卸载现有终端。自然退出保留输出；用户关闭后forget_session仅在没有活进程时释放该ID的后端回放，其他会话不受影响。持久会话resume和外部运行进程连接仍待实现；分屏本轮改动如下。

状态只显示已有进程运行/退出证据；待审批、后台作业、Agent完成等语义后续由具体CLI受验证协议提供，不用任意日志关键词冒充。当前运行中的同项目手动CLI可以通过任务抽屉显式关联，未关联时仍明确提示；这不等于受管派发或自动状态联动。打包流程中desktop与TUI是独立job，可在质量门通过后并行运行；平台矩阵可只选择Windows用于逐轮验收。

### 双终端分屏与焦点（2026-11-20）

会话集合与布局分开：paneIds最多两个已有sessionId，activeId只标识当前输入面板；showLauncher暂时隐藏布局但保留paneIds。select已可见会话只切焦点，选择隐藏会话只替换当前格；从新建页启动时替换右侧。split优先同项目的另一会话，不发起CLI；single只隐藏另一侧；关闭后从当前布局移除该ID，其他会话和输出不变。

SessionWorkspace始终在同一父节点按sessionId挂载全部SessionPanel，分屏、单屏和新建页只改变grid位置与hidden，避免重建xterm。TerminalView的visible负责输入可用性和尺寸同步，focused/focusRequest只控制显式切换时的输入焦点；点击面板按钮更新当前面板但不把键盘焦点抢回终端。两个可见终端各自观察尺寸，隐藏终端不提交零尺寸，后台退出保持最后屏幕。

分隔线采用Pointer Capture，指针up/cancel释放；容器小于720px改上下排列，比例30～70%，键盘Home/End/方向键和双击/Enter可调整或复位。布局在本次窗口内保留，不写全局配置；不宣称应用重启恢复或后台服务存活。原生测试不得全局注入键盘，不以CI或模拟IPC替代真实CLI审批验收。

### 手动会话历史与再次打开（2026-11-21）

手动终端会话的启动与结束（自然退出、显式停止、应用退出清理）由 `session_history.rs` 写入 OS `local_data_dir()` 下的 `agentterm-session-history.json`，采用伴随 `.lock` 文件锁、短竞争重试与 SHA-256 校验追加事件（schema=2、4 MiB 软上限、最近 200 条读取窗口）；接近上限时归档旧日志并安装最近 200 条有效记录的快照。损坏、缺锁或截断尾部仍失败关闭且保留原文件。历史记录仅存会话 ID、工具 ID/名称、规范项目路径、起止时间戳、退出原因、可选输出字节数，以及 Windows 直接 PTY 的根进程 PID、启动 token 与 Job 隔离证明，不存屏幕内容、环境变量或凭据。

历史写入失败只打印标准错误而不中断或丢失正在运行的 CLI；前端 `useSessionHistory` 经 `session_history` 命令在新建页显示最近 20 条未存活会话，可展开更多；读取失败保持可见并提供重新读取入口，工具缺失或未安装时禁用“再次打开”并说明原因。点击“再次打开”会按原项目与原工具调用 `start_session` 启动全新终端进程；明确标注不恢复原进程内存、滚动缓存或 CLI 内部上下文。

Windows 手动 PTY 启动通过仓库内最小修补的 `portable-pty` 路径创建挂起根进程，在 `AssignProcessToJobObject`、`IsProcessInJob` 与 Job 活动进程计数均证实后恢复主线程；Job 仅设置 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`，不开放 breakaway，因此 `cmd.exe`/`.cmd` 在根进程恢复前派生出的后代继承同一 Job。会话移除或桌面进程退出时关闭最后一个 Job 句柄，由内核终止同 Job 的全部后代，不只依赖根 PID 存活检查。Job 创建、绑定、核验或恢复任一步失败时不写 `process_tree_isolated`，并回退普通启动供重启后拒绝异常续接。

`session_history` 为每条历史记录返回后端计算的 `recoveryAllowed` 与 `recoveryReason`。正常结束记录沿用明确 `cliSessionId` 续接；异常未结束记录必须同时满足合法 CLI 会话 ID、无同工具同 CLI 的活跃会话、Windows Kill-on-Close Job 隔离证明、旧根进程 PID/启动 token 可核实为 `Exited` 或 `Reused`，才允许用户点击「确认接续」。只有点击异常记录时前端才把源历史记录 ID 传给 `start_session`；`reserve_start` 在同一次预留内读取最新匹配历史，只要存在同工具、同项目、同 CLI 会话的未结束记录，就必须与该来源 ID 完全一致，拒绝旧记录、旧快照、空 ID 和已结束记录的误确认。正常结束历史与更新自动恢复不传该 ID，并在历史读取或门禁失败时继续阻断。更新恢复快照会过滤未结束记录及被同一对话较新异常覆盖的项。启动入口复用该次预留已经解析的来源 ID，不再次读取历史查找不同记录；启动失败保留原「结果待核实」记录，只有显式续接成功启动新 PTY 后才把原记录写为「已确认接续，原结果待核实」，这不代表任务成功。强制终止后不自动续接或自动重发原请求。该机制独立于 `task_ledger` 与 `task_document`，不占用主任务容量槽，也不接管外部终端。

### 新建会话的本次模型选择（2026-12-30）

`WorkspaceStartView` 为新建手动 Claude Code / Codex 会话提供可选的「本次会话模型」输入与「使用 CLI 默认」清空入口；值只保存在启动页组件内，切换项目或重新进入新建页即清空，不写全局 CLI 配置、不请求在线模型列表，也不进入 `SessionInfo`、历史记录或其他会话状态。留空/空白值与默认一键启动相同，`start_session` 新增可选 `modelOverride`，仅在该次新建调用中传递。

`start_session` 在 `with_registered_project` 项目登记校验通过后、`reserve_start` 与 `schedule_mcp.issue_session` 之前校验非空覆盖：仅允许 `claude`/`codex` 新建会话，历史接续、`agy`/`dsh` 及其他工具直接拒绝；模型 ID 最多 128 字符，拒绝以 `-`/`/` 开头、空白或控制字符及 Windows cmd 元字符（含引号、重定向、管道、转义、变量展开、分隔符与通配符等）。校验通过后作为独立 argv `--model <value>` 插入现有参数组：Claude 新建为 `--session-id <uuid> --permission-mode manual --model <value>`，Codex 新建为 `--sandbox workspace-write --ask-for-approval on-request --model <value>`，随后再附加 MCP bridge 参数；历史接续不接受模型覆盖并保持原参数。后端验证在颁发 MCP 会话权限前完成，不拼接命令行、不增加其他开关；启动失败沿用现有错误提示。

### Windows Codex 启动与终端乱码修复（2026-11-21）

- `tools.rs` 在 Windows 上跳过无扩展名 POSIX shell 包装（例如 npm `codex`）及 `.ps1`，优先解析 `.exe`/`.com`，其次 `.cmd`/`.bat`；对 `.cmd`/`.bat` 的版本检测通过 `cmd.exe /D /C` 并加 `CREATE_NO_WINDOW` 执行。
- `sessions.rs` 抽取 `build_pty_command` 与 `strip_windows_verbatim`：通过 PTY 启动 `.cmd`/`.bat` 包装时经 `cmd.exe /D /C` 调度；去除 `\\?\` 前缀并注入 `PYTHONUTF8=1`、`PYTHONIOENCODING=utf-8` 及 `LANG`/`LC_ALL=C.UTF-8`；Windows 宿主控制台设为 UTF-8（CP 65001），并在根进程恢复前挂载 Kill-on-Close Job（仓库内 `vendor/portable-pty` 最小补丁）清理派生子进程树；`trim_buffer_front` 回放裁剪时按行与 ANSI CSI/OSC 边界跳过残缺转义序列。
- `TerminalView.tsx` 补全 Windows CJK 等宽字体栈（`Cascadia Mono`/`Consolas`/`Microsoft YaHei`/`Noto Sans SC`）与 `windowsPty` ConPTY 属性；`offsetStitch.ts` 在 UTF-8 字节偏移拼接跨越中间字节时跳过残余 continuation bytes，防止出现 `\uFFFD`。真实桌面启动 Codex 与物理键盘交互待打新包后实测验证。

### 手动会话草稿交接（2026-12-30）

- 该能力只在桌面前端编排现有手动会话，不新增后端 RPC、文件写入、CLI 启动、权限提升或 Worktree 写者租约变化。来源与目标使用规范化后的 `projectPath` 判定同一项目或工作树；Windows 路径按大小写不敏感处理，POSIX 路径保持大小写敏感。
- 来源与目标都必须正在运行、状态非未知且 `connectionPhase === "ready"`，双方不能正在关闭且不能是同一会话。目标还必须满足 `isAcpTool`，以便只使用 ACP 会话现有的受控草稿状态；当前支持 ACP 对话输入区、以及 ACP 原始协议视图的可编辑输入区。
- `ManualHandoffDialog` 要求用户显式选择目标并填写说明，按 UTF-8 计算最终预览不超过 32 KiB。确认时再次校验会话集合、工作区、运行/就绪/关闭状态和当前空间；随后切换焦点并生成带 `validate` 与 `complete` 的一次性请求，目标组件只在可见、聚焦、运行且 ACP 就绪时追加文字，调用 `complete(true)`。
- `appendDraftText` 保留目标已有内容，只用空行分隔后追加；输入区不调用 `onSendPrompt`、`acp_send_prompt` 或 `worktree_handoff`。目标退出、状态变化、关闭确认、离开会话空间、目标未取得焦点或校验失败时调用 `complete(false)`，不写入草稿并显示提示；已完成或已失败的请求不会重复回执。
- 预览只包含来源/目标名称、工具名、用户填写的说明和人工核对提示，不读取本地绝对路径、终端输出、凭据或原生上下文，也不声明来源任务完成、CLI 原生上下文续接或权限继承。界面明确提示由用户切至目标后人工核对发送。

### Daemon 后台直接 PTY（2026-12-30，任务 70；当前默认开启）

- `agenttermd` 提供内存态 `BackgroundPtyService`，由 daemon 独占 PTY master、子进程、Windows Job 或 Unix 进程组。`AGENTTERM_BACKGROUND_PTY` 未设置、为空、`1` 或 `true` 时，`/healthz`、`/capabilities` 和 RPC `capabilities` 默认发布 `pty/direct`、`pty/scheduleToken` 及 `pty/start`、`pty/list`、`pty/snapshot`、`pty/attach`、`pty/input`、`pty/resize`、`pty/stop`；显式 `0`/`false` 时保持旧基础能力集合，非法值在 daemon 启动时失败。参数使用 camelCase 并拒绝未知字段。
- 访问控制沿用现有本机回环管理员 Bearer token。移动配对只允许既有状态与审批方法，远程配对只允许 `remote/status` 和 `remote/start`，因此 `pty/*` 不对移动端、远程端或外部终端开放。服务只列出自己创建的会话，不读取或采用 `session/register` 的外部进程元数据。
- 最多保留 16 个内存会话。容量已满时，初始检查只确认是否存在可淘汰的 `Exited` 会话，不修改会话表。受管进程与 reader/writer 准备成功后，`pty/start` 才在最终插入的同一会话表锁内按 `created_at_ms` 与 `session_id` 稳定淘汰最早的 `Exited` 会话，再执行重复 ID 插入校验。启动失败保留原会话，`Running` 与 `StopFailed` 不淘汰，没有可淘汰会话时返回 `LIMIT_EXCEEDED`。被淘汰会话从内存表移除，其旧快照返回 `NOT_FOUND`。每会话最多保存最近 128 KiB 输出，响应通过 base64 承载任意字节，`offset` 累计全部输出字节，裁剪窗口只移动 `replayStartOffset`。`pty/snapshot` 返回完整当前窗口，`pty/attach` 支持 `afterOffset`：落在窗口内返回其后字节，早于窗口时返回当前窗口并标记 `resetRequired`，超过当前偏移返回 `OFFSET_OUT_OF_RANGE`。
- 输入按会话只允许一个在途请求，单请求上限 16 KiB，按 4 KiB 分块写入，队列预留上限 1 MiB，总时限 5 秒。超时、写入未完成、刷新失败或通道断开后永久封锁该会话输入，后续请求返回 `INPUT_BLOCKED`/`INPUT_TIMEOUT`；不会把已发生或未确认的字节当作可安全重试。
- 显式停止先封锁写入，并确认根进程和全部受管子进程退出：Windows 查询 Job 活动进程计数，Unix 检查进程组是否仍存活，确认时限 10 秒。成功记录 `exited` 与停止原因；无法确认时返回 `STOP_UNCONFIRMED`，保留 `stopFailed` 会话与错误，禁止重复停止、输入和缩放，仍可读快照。自然退出只有在根进程与受管子进程均退出后才转为 `exited`。
- 会话、输出和进程控制均不写入控制面持久状态。daemon 重启后旧 `session/list` 对历史 `Running` 元数据的既有兼容行为不变，但 `pty/list` 只来自新内存服务，因此不会把旧元数据恢复成存活 PTY。该服务不实现 ACP 状态语义或自动审批、不接管外部终端，也不代表 Phase 2b 的跨端无损接管已完成；桌面默认路由、重附着与安全退出以下文为准。

### Daemon 后台直接 PTY 契约扩展（2026-12-30，任务 71；当前随默认服务发布）

- 默认启用的后台 PTY 服务在基础方法外发布 `pty/blockInput`、`pty/forget`、`pty/subscribe` 和 `pty/unsubscribe`；显式 `AGENTTERM_BACKGROUND_PTY=0`/`false` 时与基础 `pty/*` 一同不发布。`pty/output` 与 `pty/exit` 是 WebSocket 事件方法，不进入能力列表。所有方法继续使用本机回环管理员 Bearer token；`pty/subscribe`/`pty/unsubscribe` 仅接受 WebSocket，HTTP 调用返回 `INVALID_REQUEST`，移动和远程白名单不新增任何 `pty/*` 方法。
- `pty/start` 增加可选 `sessionId`，沿用 ASCII 字母数字、`-`、`_` 且不超过 80 字节的校验；省略时仍生成 `pty-*`。显式 ID 重复返回 `SESSION_EXISTS`，检查发生在容量淘汰和受管进程启动前，最终插入时再次核对。`pty/start` 另接受可选 `scheduleToken`，仅允许严格 64 位十六进制，缺省保持兼容，非法值返回 `INVALID_PARAMS`；daemon 只接受这一固定字段，不接收任意环境变量映射，会清除继承的 `AGENTTERM_SCHEDULE_TOKEN` 并仅在该字段存在时注入子进程同名环境变量，令牌不进入响应。watcher 创建失败发生在淘汰旧会话之前，启动失败不会丢失既有 `Exited` 会话。`pty/blockInput` 设置会话写入端的持久封锁位，跨客户端和 WebSocket 断开保持有效，重复调用幂等。`pty/forget` 仅移除 `Exited` 会话，`Running` 返回 `SESSION_RUNNING`，`StopFailed` 返回 `STOP_UNCONFIRMED`；移除后释放容量并让旧快照返回 `NOT_FOUND`。
- `pty/subscribe` 仅接受运行中会话，`afterOffset` 沿用 128 KiB 有界回放选择规则，响应返回 `subscriptionId`、当前会话快照、回放字节、`requestedOffset`、`outputStartOffset`、`outputEndOffset` 与 `resetRequired`。后续 `pty/output` 将原始输出按最多 8 KiB 分块并 base64 编码，携带连续 `startOffset`/`endOffset`；字节流保留任意原始字节，多字节 UTF-8 可以跨事件拆分。每会话最多 8 个订阅，每连接最多 16 个订阅；每订阅只维护一个有界原始字节缓冲，最多 256 KiB，连续小分块先合并，消费时再切成最多 32 个事件，退出快照作为独立尾项保留至所有输出排空。
- 输出发布只做非阻塞入队；队列满或订阅偏移不连续时设置显式溢出标志并移除该订阅，不阻塞 PTY reader，也不静默跳过字节。输出入队和溢出都会唤醒连接级 Condvar；活跃订阅期间 WebSocket 以非阻塞读取并在输出到达时立即排空，空闲时按 50 ms 上限等待入站消息，避免热轮询。连接循环检测到溢出后以 WebSocket `1013`、原因 `PTY stream queue full` 关闭连接。`pty/unsubscribe` 只能取消当前连接自己的订阅，连接 Drop 时取消其持有的全部订阅。
- 自然退出和已确认停止先把状态转为 `Exited`，在释放会话前于同一状态锁临界区向全部订阅投递一次 `pty/exit` 最终快照，保证退出事件位于已产生的全部 `pty/output` 之后。容量淘汰、`forget` 和 daemon shutdown 清理对应订阅。Scheduler、ACP、外部终端和远程/移动权限边界保持不变；桌面默认 PTY 路径与开关现态见任务 75 小节。

### 桌面 daemon PTY 适配层（2026-12-30，任务 73；当前默认启用）

- `src-tauri/src/sessions/daemon_adapter.rs` 增加独立的 daemon PTY 会话表和订阅线程，不把 daemon 会话放进 `SessionManager.sessions`。`SessionManager::stop_all`、托盘退出与桌面路由已由任务 75 接入 daemon 会话；Scheduler 与 ACP 审批边界保持不变。`AGENTTERM_DESKTOP_DAEMON_PTY` 未设置、为空、`1` 或 `true` 时默认启用，只对 `claude`、`codex`、`agy` 这类非 ACP 直接手动工具生效；`dsh`、未知工具以及显式 `0`/`false` 继续走原路径。
- `start_session` 在 daemon 分支中先确认 `/healthz` 发布 `pty/direct` 并取得 daemonId；携带调度绑定的新建会话还必须在 `pty/start` 前确认 `pty/scheduleToken`，缺失时在进程启动前失败并撤销绑定，无令牌的旧式启动仍只要求 `pty/direct`。随后调用 `pty/start` 并通过 `pty/subscribe` 以 `afterOffset=0` 建立 WebSocket 订阅；新建、订阅与快速退出都要求同一 daemonId。任务 76 起，该分支在调用 daemon 前签发 `ScheduleMcp` 会话能力并复用 `SessionBridge::command_args`：Claude/Codex 参数只引用 `AGENTTERM_SCHEDULE_TOKEN`，Agy 沿用共享配置与按会话引用计数；令牌只通过固定 `scheduleToken` 字段随启动请求发送。桌面以一个私有 `DaemonScheduleBinding` 同时保存令牌与 `Arc<ScheduleSessionGuard>`，`scheduleTaskAvailable` 从同一绑定是否存在推导；未成功交付时绑定由 `Drop` 撤销，成功后只把同一守卫移交给 `DaemonSession`。订阅返回 `SESSION_EXITED` 时，适配层读取最终 `pty/snapshot`，在复核当前 daemonId 后逐字段比对 `sessionId`、PID、createdAtMs 与刚启动响应一致，全部通过才以最终原始偏移收敛为退出；任一错配都走清理，不安装会话，也不写历史和 `Exited` checkpoint。能力确认、订阅或初始回放校验失败都会直接返回错误，不切换回本地启动。启动响应中的 `sessionId` 与请求不一致时必须清理 daemon 实际返回的会话；其他初始化失败先调用 `pty/blockInput`，再调用 `pty/stop`，停止成功后不保留适配层记录，停止未确认时保留 `LocalStatus::Failed` 会话记录并在 `SessionInfo.daemonFailureReason` 中标明清理未确认和快照不可信。失败记录仍由 `list_sessions` 返回，`stop_session`/`forget_session` 可直接操作，`session_snapshot` 明确拒绝。成功启动且已签发能力的 live 会话为 `SessionInfo.scheduleTaskAvailable=Some(true)`；未签发、失败、停止未确认、`StopFailed`、`Unknown`、`Exited` 和重附着为 `Some(false)`，本地和 ACP 会话继续省略该可选字段。
- 桌面适配层维护每个会话的 `SessionInfo`、WebSocket 订阅线程和本地增量输出缓冲。`pty/output` 的 `outputBase64` 先校验 `sessionId`、`subscriptionId` 与连续原始字节偏移，再经 `Utf8Stream` 增量解码后写入本地 UTF-8 字节偏移；转发的事件仍是 `session-output-{id}` 的 `{ data, endOffset }`，`session_snapshot` 返回同一本地 UTF-8 偏移和可回放文本，并调用 `pty/snapshot` 核对运行与输入封锁状态，从而保证快照与实时事件可被前端 `advance` 无缝拼接。
- `list_sessions` 在适配层有会话时合并 `pty/list` 的实时状态和本地 `SessionInfo`；`write_session_input` 按 UTF-8 字符边界切分为不超过 16 KiB 的顺序 `pty/input` 请求，`resize_session`、`stop_session`、`block_session_input`、`forget_session` 直接映射到对应 `pty/*` 方法，`rename_session` 只更新适配层元数据。每个签发能力的 daemon 会话持有幂等调度撤销守卫；`stop_session`、`stop_all`、自然退出、daemon 报告退出、流失败、`forget` 和启动清理都在适配层撤销令牌并清除可用标记，不能等待后端停止确认后才撤销。
- 订阅初始 `resetRequired`、输出偏移不连续、base64/字段畸形或 WebSocket `1013`（`PTY stream queue full`）都属于显式失败：适配层置为失败态、尽力调用 `pty/blockInput`、发送带明确原因的 `session-exit-{id}`，并让后续快照返回错误；不会自动重置、重新订阅或跳过字节。正常 `pty/exit` 先排空增量解码尾部并发送剩余输出，再只发送一次退出事件；会话结束后保留到 `forget_session`，与本地已结束会话语义一致。
- 本适配层只管理当前桌面进程内由它启动并记录的 daemon 会话；桌面进程重启后的 daemon 会话发现、重新附着与无损接管不在任务 73 范围内，留给下一独立 PR。现有文档中的 `pty/list` 合并只用于当前进程内适配层的实时核对，不代表已实现跨桌面重启 reattach。

### 桌面 daemon 会话重附着（2026-12-30，任务 74；当前默认启用）

- 新增 `src-tauri/src/sessions/daemon_checkpoint.rs`，在 `local_data_dir()` 或隔离 daemon 数据目录下保存 `agentterm-daemon-sessions.json`。schema 1 文件包含 revision、会话列表与 SHA-256，逐项字段白名单只允许会话 ID、daemonId、标题、工具 ID/名称、项目路径、Worktree ID、CLI 会话 ID、daemon PID、创建时间、原始输出偏移、生命周期起止/状态和固定分类白名单错误摘要；不写入任意后端错误原文、终端输出、输入、argv、环境、模型覆盖、MCP/Scheduler 令牌或 Cookie。读取拒绝未知字段、重复 ID、无效路径、校验失败、超过 4 MiB 或 128 条、缺锁、非普通文件、符号链接及非空孤立锁；写入使用伴随 `.lock`、revision CAS、临时文件刷盘和原子替换，首次写入采用原子无覆盖安装，失败时不覆盖原文件。空 store 上 `remove` 不创建文件；首次写入失败或崩溃留下的空伴随锁且无数据文件可按未初始化状态恢复，snapshot、重新配置和后续首次写入不被永久卡死。
- 重附着默认启用。`AGENTTERM_DESKTOP_DAEMON_PTY` 未设置、为空、`1` 或 `true` 时，Tauri 在历史、项目、Worktree 和 checkpoint 配置完成后配置 daemon 事件/历史通道，并在互斥状态机中只执行一次重附着；显式 `0`/`false` 时不配置 checkpoint、不注册 daemon 事件通道，也不联系 daemon 或改动已有 checkpoint 文件。`WorktreeManager::reattach_path` 先逐段验证已登记项目所属的 Worktree 数据目录自身及现有祖先不是符号链接/Windows 重解析点，再统一使用 canonical base 读取元数据目录和普通文件，元数据根、目录、文件及 Worktree 路径均按同一规则校验，同时核对非归档状态、`git worktree list` 归属和当前分支一致，不创建、不启动 Worktree。项目未登记、路径变化或验证失败时保留可发现的 `Unknown` 会话，不自动创建或迁移旧会话。
- `DaemonPtySessions::reattach` 先确认 `pty/direct` 并取得当前 daemonId，再读取 `pty/list`；能力缺失时不再发 `pty/list`。checkpoint 只允许 `claude`、`codex`、`agy` 工具白名单，`dsh` 或未知工具即使出现在被篡改的 checkpoint 中也先落为 `Unknown` 且不订阅。之后按 daemonId、daemon 会话 ID、PID、createdAtMs 和 checkpoint 偏移核对，daemon 重启导致 daemonId 变化时，即使 PID/createdAtMs 相同也不接管；WebSocket `hello` 返回的 daemonId 也必须与能力查询一致。运行会话以 `afterOffset=daemon.replayStartOffset` 调用 `pty/subscribe`，并核对订阅身份、`requestedOffset`、窗口起止和 base64 长度；初始回放只写入本地显示缓冲，不重复发送输出事件。窗口起点落在 UTF-8 continuation byte 时跳过无法独立解码的前导字节，末尾不完整字符与后续事件连续解码；旧 `output_offset` 落后于回放窗口、`resetRequired` 或窗口裁剪时标记 `replayGap=true` 并给出非连续 epoch/前缀丢失提示。新终端只接收当前有界尾部窗口，原始 daemon 偏移与本地 UTF-8 显示偏移分开维护，后续输出继续按 `startOffset`/`endOffset` 严格连续拼接。
- 生命周期按四类收敛：`Running` 安装新订阅线程并继续输入/输出/缩放/停止。`pty/stop` RPC 成功后，适配层只封锁输入并保留 `Running` 以继续接收已排队的尾部输出，通过条件变量和 2 秒上限等待订阅线程读完 `pty/output`、应用最终 `pty/exit`、执行 `decoder.finish()` 并结束；随后才同步写入 `Exited` checkpoint。订阅线程先报错、异常退出或等待超时会返回错误且不伪造 `Exited`。daemon 报告 `Exited` 时先读取 `pty/snapshot`，校验会话身份、PID/createdAtMs、最终偏移、`replayStartOffset`、`replayBytes` 与 base64 长度一致后才写 `Exited`，并把最终原始偏移写入 checkpoint 与历史结束事件，快照不可用或不一致时落为 `Unknown`；`StopFailed` 保留输入封锁、本地已有画面和待核实提示，不伪造退出；daemon 缺失、daemonId/PID/createdAtMs 错配、偏移超限或订阅窗口畸形归入 `Unknown`，输入封锁且不声明仍在运行或已经退出。输出期间 checkpoint 通过原子 dirty generation 与 running 位只启动一个 writer，每 250 ms 合并落盘；退出、确认停止和 `forget` 前同步写入，spawn 失败回滚 running 位并同步兜底。`forget` 先停止并 join 观察线程，再从会话表移除并删除 checkpoint，避免迟到线程回写。`SessionHistory` 在新 daemon 会话线程启动前写 Start，在自然退出、确认停止或重附着发现退出时补 End，daemon 结束原因只保留固定文本或纯数字 `exit code: N`；`list_history` 将仍存活的 daemon 会话 ID 纳入 live 集合。
- 前端 `SessionInfo`/快照携带可选 `reattached`、`replayGap`、`reattachNotice`，会话栏显示“已重附着”“尾部回放缺口”“后台状态待核实”，终端顶部对进入尾部画面显示状态提示，对回放缺口或未知状态显示告警。旧本地 PTY 与 ACP 会话不迁移，Scheduler 和 ACP 审批语义不变；托盘退出与 `stop_all` 的 daemon 会话安全收敛见任务 75 小节。

### 默认后台 PTY 与安全退出（2026-12-31，任务 75）

- `agenttermd` 的 `BackgroundPtyService` 默认发布。`AGENTTERM_BACKGROUND_PTY` 未设置、为空、`1` 或 `true` 时提供 `pty/direct` 与 `pty/*`；显式 `0`/`false` 时保持旧控制面能力集合，非法值仍使 daemon 启动失败。桌面 `AGENTTERM_DESKTOP_DAEMON_PTY` 采用同一解析语义，默认只把 `claude`、`codex`、`agy` 非 ACP 直接手动会话路由到 daemon，DSH ACP 与未知工具保持原路径；显式 `0`/`false` 时回退本地 PTY。默认路径下 Tauri 启动配置 daemon checkpoint 和事件通道，并在历史、项目、Worktree 配置完成后执行一次互斥重附着；显式关闭时不触碰原 checkpoint，也不联系 daemon。
- `DaemonPtySessions::tracked_ids` 暴露适配层当前跟踪的全部会话，包含失败和待核实记录。`SessionManager::stop_all` 在停止本地 PTY 与 ACP 会话后逐一调用 daemon 的退出停止逻辑；只有已确认停止的新增结果才写入 `"应用退出"` 历史，只有本地状态已确认 `Exited` 的 daemon 会话可作为幂等 no-op。非 `Exited` 会话在停止前必须核对当前 `/healthz` daemonId 与 checkpoint 一致，`daemonId` 变化、能力不可用、`NOT_FOUND`、`SESSION_EXITED`、`StopFailed`、`Unknown`、订阅线程失败或等待超时都进入 `failures`，不把“当前 daemon 找不到”或“已被淘汰”当作原受管进程树已退出。
- 关闭窗口只隐藏界面，后台 daemon 会话、ACP 会话与 Scheduler 继续运行。托盘菜单使用“关闭窗口（会话继续运行）”；“结束全部会话并退出”进入 Tauri 退出路径。`stop_desktop_work` 只有在 `SessionManager::stop_all` 成功后才停止受控任务、关闭 Scheduler 并停止 ticker；随后主退出流程才清理 MCP/订阅并调用 `daemon_client::stop`。`ExitRequested` 中任一步失败都调用 `prevent_exit`、显示主窗口并报告错误；macOS 等直接交付最终 `Exit` 且无法阻止时，仍不标记 `shutdown_complete`、不停止 daemon sidecar，保留后台会话与后续人工核实。
- Windows 恢复路径匹配：daemon 返回的 `SessionInfo.projectPath` 可能保留 `\\?\` 前缀，而 daemon 历史使用去 verbatim 的项目根路径。`cli_history::normalize_comparable_path` 与 `sessions::equivalent_project_path` 统一规范化后，`UpdateManager::enrich_recovery_from_records` 的历史匹配和活跃历史覆盖过滤、`SessionManager::reserve_start` 的续接匹配都使用等价路径比较，防止无谓清空 `cliSessionId` 或误拒同一项目的续接。回归覆盖 `resume_matches_equivalent_windows_project_paths`、`enrich_recovery_matches_daemon_history_with_equivalent_project_paths` 及被较新异常覆盖会话的等价路径判断。
- Windows 安装态 Codex 0.180 验收夹具 `ResponsesFixture::is_codex_thread_title_request` 只识别官方异步标题请求：`client_metadata["x-codex-turn-metadata"]` 解析后 `thread_source=thread_title`，无工具，`text.format` 为严格 `json_schema`（名称 `codex_output_schema`，标题字段 `type=string`、`minLength=1`、`maxLength=36`、禁止额外字段），且消息均为 user 并包含标题生成提示。命中的请求返回最小 `{"title":"AgentTerm Codex fixture"}` SSE；引用断言未放宽，其他额外 `/v1/responses` 仍进入 `codex-unexpected` 失败路径。
- Windows legacy crash/retry 探针 `check_desktop_codex_recovery()` 仅在自身启动的隔离子进程 env 中显式设置 `AGENTTERM_DESKTOP_DAEMON_PTY=0`；这是该探针唯一的 daemon opt-out，其他探针不继承此设置。默认 daemon 保留后台会话是任务 75 的设计，因此旧探针不再用默认 daemon 冒充本地 PTY 崩溃恢复；它仍严格验证 opt-out 路径的旧 Codex 退出、连接断开、显式确认和原上下文只恢复一次断言。
- 任务 75 当时仍不向 daemon 会话签发或注入 `schedule_task` MCP 参数、令牌或 Agy 配置；该限制由任务 76 在当前桌面进程生命周期内解除。Scheduler 数据模型、ACP 审批语义、远程/移动白名单以及旧本地 PTY/ACP 会话不迁移边界保持不变。

### daemon 会话定时任务能力（2026-12-31，任务 76）

- `start_session` 的 daemon 路径对 `claude`、`codex`、`agy` 在调用 daemon 前签发既有 `ScheduleMcp` 会话能力并复用 `SessionBridge::command_args`。Claude/Codex 的 argv 只包含 `${AGENTTERM_SCHEDULE_TOKEN}` 环境变量引用和本机 MCP endpoint，不写令牌值；Agy 沿用同一共享配置与会话表引用计数，多个 Agy 会话同时存在时保留配置，仅最后一路撤销时移除。
- `pty/start` 接受向后兼容的可选 `scheduleToken`，仅允许严格 64 位 ASCII 十六进制，缺失为 `None`，非法值返回 `INVALID_PARAMS`。daemon 拒绝任意环境变量映射，先移除继承的 `AGENTTERM_SCHEDULE_TOKEN`，再只在该字段存在时把它设置到子进程同名环境变量；启动响应和 `SessionInfo` 均不包含令牌。
- 每个签发能力的 daemon 会话持有 `ScheduleSessionGuard`：启动成功时由会话持有，启动任何失败、能力确认失败、订阅/回放失败、确认或未确认清理时立即撤销；显式 `stop`/`stop_all` 在发 RPC 前撤销，即使后端不确认也不让旧进程继续使用令牌；自然退出、daemon 报告 `Exited`、流失败、`StopFailed`/`Unknown`、`forget` 及订阅线程结束也会撤销。守卫用原子状态保证重复撤销幂等，避免同一 Agy 会话误减共享引用。
- `SessionInfo.scheduleTaskAvailable` 只在当前桌面进程内成功签发且仍存活的 daemon 会话为 `true`；未签发、启动失败、停止未确认、`StopFailed`、`Unknown`、`Exited` 与重附着均为 `false`。停止未确认而保留的会话继续可列表、后续停止和移除，并保留既有 `daemonFailureReason` 提示。
- 调度令牌不写入 checkpoint，也不跨桌面重启迁移或重建。重附着会话固定 `scheduleTaskAvailable=false`，界面提示需新建会话；本地 PTY/ACP、Scheduler 派发、远程/移动白名单和 ACP 审批语义保持不变。

### 外部会话只读发现（2026-12-31，任务 77）

- Tauri 只读命令 `list_external_sessions` 仅观察当前本机进程快照，不读取 CLI 历史或 rollout 元数据，不启动 shell、PowerShell、`wmic`、`tasklist`、`ps`、`lsof` 或任何外部命令，也不提供 attach、输入、resume、停止、终止、配置写入或会话注册能力。Windows 使用 ToolHelp 进程快照（含 `szExeFile`）、进程创建时间、只读 PEB 与 `CommandLineToArgvW`，`Toolhelp32ReadProcessMemory` 仅用于读取 PEB/UNICODE_STRING；Linux 直接读取 `/proc`；macOS 使用 `proc_listallpids`、`proc_pidinfo`、`proc_pidpath` 与 `sysctl(KERN_PROCARGS2)` 直接读取进程、启动时间、cwd、可执行文件和命令行，不启动外部命令；其它未实现平台明确返回 `platformUnsupported`，不伪造结果。
- `ExternalSessionDiscovery` 返回是否可用、固定不可用原因、时间、平台、`sessions` 与 `excludedManaged`。每项外部会话包含 PID、工具、可执行文件名、cwd、父 PID/启动时间/关系验证、终端窗口或会话、启动时间、命令行显式给出的 session 标识与 `source=externalAlive`；不可读字段为空并附固定原因。完整命令行、环境变量、输出、凭据和令牌不序列化、不写日志。
- 受管排除以 `SessionManager` 当前持有的真实根身份为准：本地 PTY 与 ACP 使用根 PID + 启动时记录的操作系统启动时间，daemon 使用 checkpoint PID + 不晚于 daemon 会话创建时间的当前操作系统启动时间。只有根 PID 与启动时间均存在且完全一致才排除；任一缺失或已知不一致都不隐藏该根。后代遍历只从已验证根开始，每级父/子启动时间都必须存在且子不早于父，否则该节点及其后续分支不标记为受管；通过的根在 `excludedManaged` 中标记 `localPty`、`acp` 或 `daemon`。
- 父进程关系必须由同一快照中的父 PID 与双方启动时间共同验证；父进程缺失、启动时间缺失或父晚于子时标记未验证。终端窗口/pane/会话当前没有稳定跨进程只读映射，统一返回 `terminalNotReliablyDiscoverable`，不根据父进程名或标题猜测。
- CLI 会话标识只从显式命令行参数取得：Claude 的 `--resume` / `-r` / `--session-id` 与 Codex 的 `resume <id>`，且必须为合法 UUID；`--last`、无显式 ID、非法值、冲突值均失败关闭。当前不读取 CLI rollout 元数据，因此不产生 `rolloutId` 或 `cliMetadataUnique`，也不能以最近 rollout、启动时间接近、历史记录或全局最新文件推断当前关联；既有历史只留在 `session_history`，`SessionSource::HistoryRecord` 不会被当作活会话输出。
- 每次刷新重新枚举快照，排序按启动时间、PID、工具和可执行文件名稳定进行，已退出 PID 不缓存；整体发现失败或受管身份无法取得时返回 `available=false` 与固定原因，不降级为不完整的外部列表。桌面侧栏「外部会话」和命令面板在任意项目/会话状态下提供只读展示与刷新，不出现接管、输入、resume 或停止控件。

### ACP 审批策略影子模式基础（2026-12-30，任务 72）

- `AcpPolicyStore` 使用本地追加日志保存默认关闭的影子策略，固定 schema 1、乐观并发 revision、逐条记录 SHA-256 校验、文件锁、1 MiB 上限和带归档的压实恢复。损坏、摘要不符、未知字段、符号链接或非普通文件、过期 revision 均失败关闭，已有文件不被覆盖。存储只保存策略和管理审计，不写 CLI 配置，也不持久化用户已经作出的审批选择。
- 策略输入只接受只读工具、一次允许和项目内单文件范围。项目输入先解析为 canonical 路径并去除 Windows verbatim 前缀后保存，等价路径别名归一到同一稳定值。精确目标文件按相对路径逐段检查并拒绝符号链接或 Windows 重解析点/junction，普通真实文件必须位于项目目录内。策略内容与审计记录使用稳定 camelCase JSON 契约，并在写盘前计算指纹。
- `session/request_permission` 的观察对象只包含项目路径、CLI 会话、单调递增的权限代次、请求 ID、`tool_call_id` 和结构化选项类型。标题、描述、选项文案、终端输出、工具调用的展示字段和格式化 `rawInput` 不进入策略评估。队列中的请求会在接受时获得唯一代次，响应提升与清空队列都不会复用该代次。
- 当前 ACP 请求没有经过验证的结构化 tool kind 或目标范围，`AcpPermissionObservation::from_request` 将两项保持为 `None`。缺少选项标识、标识无效或重复、存在长期或不支持选项、没有唯一单次允许选项、缺少可信范围、没有策略或多策略歧义都返回失败关闭。真实请求因此不会产生可自动执行的匹配。
- `AcpPolicyStore::record_shadow` 只返回审计，类型与实现均不持有 `AcpWriter`，`auto_response_sent` 永远为 `false`。ACP reader 在写回人工响应之外调用只读观察钩子，存储失败只记录日志，人工审批继续可用。即使测试注入完整结构化事实，匹配也只得到 `wouldAllowOnceShadowOnly` 影子结论。
- 桌面端只读展示默认关闭、缺少可信范围、策略数量、revision、对应影子审计与 `autoResponseSent=false`。Tauri 仅注册本机策略快照、开关、增加和移除命令，不加入 daemon、移动端或远程白名单，界面不增加策略开关或自动响应按钮。
