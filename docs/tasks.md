# AgentTerm 当前状态

> 本文件承担项目级 NOW 职责：产品目标、进展、阻塞和集成下一步在此定点更新；单个开发任务的断点以其 handoff 为准。
> 更新于 2026-12-28。#178、#179 和 #180 已合入 main。完整集成候选见 [PR #177](https://github.com/SophiaData/AgentTerm/pull/177)。下文按独立任务核对主线和候选验收证据。
> 下方产品状态以本页当前证据为准；历史和单个开发任务断点按项目索引、交接记录与测试记录追溯，不把旧快照当作新验收。

## 当前文档任务入口（2026-12-04）

- `docs/parallel-checkpoints` 的基础文档与按需上下文规则见 [任务交接记录](handoffs/parallel-checkpoints.md)；本轮文档整理不改变当前产品验收状态。
- 开发并行与集成方式见 [workflow](workflow.md#会话内串行会话间并行集成串行2026-12-04)。

## 当前状态

项目文件和任务卡已加入图片、Markdown 和 PDF 预览。Windows 便携版 `286551e` 从启动页打开项目文件面板，回读 Markdown 正文、PDF 第 1→2→1 页和关闭后的文件列表。构建产物的 Chromium 回归核对页面像素与 worker 退出。macOS 同版通过原生窗口与双 CLI 启停，包内 WKWebView 分页的作业证据见[本轮交接](handoffs/complete-agentterm-20261225.md#12-28--代码与产物预览)。

候选 `c25d865` 的质量门 run `52167722580` 四项通过，双平台打包 run `52168454779` 的 Windows NSIS/npm、macOS ARM64 DMG 和两端 TUI 产物通过。同一候选完成真实 Claude Coder → Codex Reviewer 接力、脚本验收、`git-checkpoint-v1` 独立复核和人工终审。运行 `run-37babf2a61473501-1a2b948362f` 最终 `DONE`，任务 `accept-task-c25d865-001` 为 `Done` 且 `humanApproved=true`。

同候选的 Windows 桌面已通过真实 Claude 目录信任拒绝和退出码回读。后续 Windows 候选使用独立 Codex 配置与本地 Responses 夹具，验证了真实终端输入、输出、关闭应用后原生续接以及换包续接。`dcd82b8` 的 Windows/macOS GitHub Actions 已通过真实 Codex 同轮追加和重启恢复，以及真实 Claude 受管进程原会话续接。`a6601da` 的双平台打包进一步取得 Windows/macOS 进程树资源、正常退出、sidecar 清理和真实 Claude/Codex PTY 启停证据。桌面面板追加、已登录模型交互、真实手机跨设备审批和签名/公证仍待验收，证据见[本轮交接](handoffs/complete-agentterm-20261225.md)。

`72b3652` 已通过 Windows、前端质量门、Windows 桌面打包及两端 TUI 打包。Windows 原生任务卡通过具体对象授权、候选送审、回执核对和重复提交检查。验收使用现有 agent-memory 审核脚本及临时收件箱。macOS 全量质量门与 DMG 以[本轮交接](handoffs/complete-agentterm-20261225.md)的作业链接为准。

| 领域                  | 状态       | 可观察结果                                                                                                                                                                                                                               |
| --------------------- | ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Windows x64 桌面版    | 可用测试版 | 覆盖安装、多 CLI 会话、文件浏览、更新检查、定时任务管理                                                                                                                                                                                  |
| macOS arm64           | 可用测试版 | DMG、包内 daemon、WKWebView PDF、进程树资源、正常退出和真实 Claude/Codex PTY 已通过 CI；签名、公证和真机交互未完成                                                                                                                       |
| CLI 会话              | 已支持     | Claude Code、Codex、Agy 独立 PTY；WebView 重载后恢复标签并管理存活进程                                                                                                                                                                   |
| 项目文件              | 已支持     | 按需目录树、只读文本预览、刷新、系统资源管理器                                                                                                                                                                                           |
| 定时任务              | 已支持     | Agent 会话内创建；查看/暂停/立即运行/停止/删除；兼容 rc.7/rc.8 记录                                                                                                                                                                      |
| 主任务账本            | 已支持     | 单占用、待核实恢复、人工完成后释放                                                                                                                                                                                                       |
| 第一版 Agent 工作区   | 待验收     | 源码版 Tauri 已完成 1100×720 首屏和真实 Claude 会话启停主路径；最小窗口、真实输入/审批与任务端到端验收仍未完成                                                                                                                           |
| 自更新                | 已支持     | 按当前版本自动选择通道、GitHub SHA-256 校验、退出后再安装                                                                                                                                                                                |
| 公共仓库门面          | 已支持     | MIT 许可、下载入口、截图、贡献和安全说明                                                                                                                                                                                                 |
| 安全边界修复          | 质量门通过 | 会话项目登记授权与 Agy MCP 原子写入已修改，Windows/macOS CI 已验证                                                                                                                                                                       |
| Phase 3b Daemon 看板  | 已合入     | 看板 SQLite 持有权与 Board RPC 已迁入 `agenttermd`；Tauri 保留登记项目与路径安全边界并经 loopback RPC 调用                                                                                                                               |
| U1 看板前端对齐       | 已合入     | 紧凑卡片、右侧详情抽屉、Worktree 并行总览、统一事件/批注时间线与 IME 防误触已完成                                                                                                                                                        |
| U2 WS 看板事件        | 已合入     | Tauri Rust 订阅 daemon `/ws` 并转发 revision/resync；看板无轮询，按单调 revision 静默恢复权威快照                                                                                                                                        |
| U3 Diff 交付联动      | 已合入     | 看板抽屉与时间线可携 Worktree/批注行号进入既有 Diff、批注、Commit、Push 与 Draft PR 面板，返回保留任务上下文                                                                                                                             |
| Phase 4a 工作流控制面 | 已合入     | SQLite 持久化工作流图、受控 RPC/CAS/人工门禁与本地配对 daemon CLI 已合入；前端画布留作 Phase 4b                                                                                                                                          |
| Phase 4b 工作流图界面 | 已合入     | Tauri 工作流桥、单 WS 双通道通知、抽屉内轻量图视图、标准三层模板与受控推进已接线                                                                                                                                                         |
| v2.0 设计系统与壳层   | 已合入     | 五区桌面壳层、5 套主题、3 档响应式、Workflow 与 Bot Comms 入口通过 PR #142 合入                                                                                                                                                          |
| v2.0 自动流转与租约   | 已合入     | 增量 SQLite Schema、单写者、epoch 租约、有界 `review_loop`、Bot Comms 与前端联动已通过 PR #143 合入                                                                                                                                      |
| v2.0 Inbox 与审批门禁 | 已合入     | PR #144 交付 Inbox、Approval Drawer、高危动作审批、幂等插话与 Threads 3-Scope Diff 行锚点                                                                                                                                                |
| v2.5 模块拆分         | 已合入     | PR #153–#163 覆盖工作流运行时、仓储与任务接力、ACP、任务命令和桌面壳层等模块                                                                                                                                                             |
| v2.5 第六批           | 已合入     | PR #164（`3e90093`）按场景组织工作流测试并加固 Autopilot 与 Worktree 临时目录夹具                                                                                                                                                        |
| v2.5 第七批           | 已合入     | PR #165（`f938d0e`）审计 105 处生产路径，处理 27 处高危和 13 处中危，余 4 处中危待办、61 处低危保留                                                                                                                                      |
| v2.5 第八批           | 已合入     | PR #166（`dfbae35`）收口剩余中危、保留 team 恢复主错误并加固版本探针回归                                                                                                                                                                 |
| v2.5 第九批           | 已合入     | PR #167（`53c82a7`）清偿 TD-4 会话停止/退出与绑定竞态、TD-5 面板冗余拷贝并加固测试夹具守卫                                                                                                                                               |
| v2.5 第十批           | 已合入     | PR #168（`d06b4bb`）根治 `task_commands` 测试夹具锁碰撞，补齐 ACP `stop_reason` 失败回滚与 ACP 分支回归                                                                                                                                  |
| v2.5 收尾准备         | 已合入     | PR #169（`6a59c34`）补强测试清理守卫（含毒锁恢复）、`create_dir` 独占夹具与 `!marked` 断言，沉淀真机 Profiler 采样与桌面验收清单                                                                                                         |
| PR-1 底线止血         | 已合入     | [PR #172](https://github.com/SophiaData/AgentTerm/pull/172)（merge `038a1e0`）：后端 14 个命令异步化，PTY/ACP 合帧节流，终端 rAF 写入 + 四个 xterm addon，Issue #126 附件路径粘贴；复审 5 高 / 8 中 / 6 低已修复，CI 四项全绿后合入 main |
| PR-2 壳子大减法       | 已合入     | [PR #173](https://github.com/SophiaData/AgentTerm/pull/173) 覆盖紧凑会话顶栏、可调侧栏与抽屉、ACP 长会话阅读和协议日志、命令面板及一键启动。                                                                                             |

产品工作使用 `P-xx`，基础设施切片使用 `I-xx`，避免一个编号对应两项能力。

## 编号对照

| 编号 | 唯一含义                | 状态                               |
| ---- | ----------------------- | ---------------------------------- |
| P-05 | 多会话标签页与状态      | 已交付，待用户实机确认             |
| P-09 | 界面设计规范            | 已交付                             |
| P-10 | 按规范重做工作区界面    | 已交付                             |
| I-09 | 单主任务占用账本        | 已实现                             |
| I-10 | Claude 原生顺序接力核心 | 已实现；受控入口仍按 tool 能力启用 |

## 已知边界

- rc.14 已修复三项输入异常与复制粘贴，三端完整质量门、双端构建、测试版发布和 Windows 覆盖安装已完成。
  已进入系统调用的写入无法撤回，超时后封锁会话输入，需检查输出后结束会话再重开。
- 当前只接受本应用创建的本地 PTY，不接管外部终端中的既有会话。
- 定时任务在 Windows 只直接启动 `.exe`，拒绝批处理和 PowerShell 包装。
- 首次安装和安装包更新仍可能触发系统安全提示；代码签名与公证未完成，
  这是 `0.2.0` 正式发布前的阻断项（见 [发布说明](release-signing.md)）。
- rc.7 及更早（无待确认字段）与 rc.8（带待确认字段）的定时任务记录可直接读取；
  旧版本创建的错误任务不会自动改写，需要在新面板中删除后重建。

## 已合入的工作流与看板能力

Phase 3 已合入 `main`：任务域使用 SQLite WAL；看板展示 Todo / In Progress / In Review / Blocked / Done、Worktree、写者租约、Attempt、事件和批注。Reviewer 只能写结构化批注和评审结果，Coder 的 Steer 必须持有同一 Worktree 的写者租约；达到 `maxReviewRounds` 自动进入 Blocked，只有人工终审进入 Done。当前迁移输入是显式看板快照，不等同于主线账本、项目和定时任务 JSON 的全量迁移。

Phase 3b 已把 SQLite 持有权、迁移与 Board RPC 收口到 `agenttermd`：daemon 在取得单实例锁后打开数据库，Bearer `/rpc` 与 `/ws` 负责看板方法和 `board/changed` 通知；Tauri 只保留项目与路径安全边界并转发 RPC。`SOUL.md` / `MEMORY.md` 已接入 `task_relay` Prompt 构造入口。

U2 已由 PR #136 合入 `main`：Tauri Rust 线程订阅 daemon `/ws` 并向 WebView 转发 revision/resync；前端移除 1 秒轮询，按单调 revision 静默拉取 `board_snapshot`，拉取期间的新 revision 自动补拉。

U3 已由 PR #137 合入 `main`：从看板抽屉可直接打开活跃 Worktree 的既有 Diff/交付面板，从结构化批注定位文件和行，返回看板时恢复选中的任务抽屉。

Phase 4a 已由 PR #138 合入 `main`：SQLite WAL 持久化 `session` / `bot` 工作流图、四类受限边与方向权限，daemon 提供统一 revision CAS、稳定错误和人工放行门禁，`agentterm` CLI 只连接本地配对 daemon。

Phase 4b 已合入 `main`：在既有看板抽屉中增加纯 React/SVG 工作流图，展示 Planner/Coder/Reviewer、绑定 Worktree/session、四类受控边与事件回放；节点可直达既有 Diff/交付审阅。Tauri 工作流 IPC 校验项目登记后转发 daemon，并复用既有单条 WS 订阅向 WebView 转发 `workflow:changed` 与重连 `resync`，token 和长连接仍只由 Rust 持有。此切片不包含拖拽白板、Phase 2b、公网 Relay 或移动端真机联调。

PR #142、#143 和 [#144](https://github.com/SophiaData/AgentTerm/pull/144) 已合入 `main`，分别覆盖五区桌面壳层、增量租约与自动流转、Inbox 和审批插话。审批和插话仍经单写者提交，提交后才广播事件。

## 集成与验收进度

项目文件面板已接入当前聚焦 Agent 的输入区。ACP 填入 `@相对路径`，普通终端填入经路径转义的绝对路径，均需用户手动发送，且请求绑定会话 ID。提交 `e3a354c` 的四项质量门 [52238494570](https://github.com/SophiaData/AgentTerm/actions/runs/52238494570) 已通过。Windows 打包 [52240745347](https://github.com/SophiaData/AgentTerm/actions/runs/52240745347) 通过项目文件引用、真实 Claude 收件和退出清理。

双平台资源与退出证据已经取得。Windows 桌面进程树两次采样为 83.4 MiB/0.281 CPU 秒和 338.9 MiB/1.078 CPU 秒，正常退出后无残留。macOS 桌面进程树两次采样为 97,344 KiB/1.2% CPU 和 97,168 KiB/1.3% CPU，正常退出后 bundled daemon 无残留。真实 macOS Claude/Codex PTY 分别在 1010/448 ms 启动并停止。

并行分工桌面入口和双项放行已接入，待云端回归。Windows 原生项目文件引用和真实 Claude 收件已取得 CI 证据，macOS 原生面板、真实已登录模型交互、跨设备审批、并行子执行汇总和签名/公证仍待验收。当前签名检查仍为 `NotSigned`，仓库没有配置发布签名项或环境。证据见[完整目标交接](handoffs/complete-agentterm-20261225.md)、[签名条件](release-signing.md)。

## 历史入口

旧的验收、安装和版本过程已移至 [历史段归档](context/history/task-status-before-context-20261204.md)。需要追溯时先用 [历史索引](context/history/README.md) 限定主题；这些记录不作为当前状态。

## 总目标拆分（2026-12-28）

完整目标以 [PRD](PRD.md) 为准。每项能力单独建立任务分支、PR 和 GitHub Actions 验收，按依赖顺序串行推进。[PR #177](https://github.com/SophiaData/AgentTerm/pull/177) 负责候选集成。各项合入后复核剩余差异和双平台证据。

1. **Teambition 只读任务导入、来源身份与幂等绑定**。基线为 `main`，分支为 `codex/task-intake-20261228`，对应 [PR #178](https://github.com/SophiaData/AgentTerm/pull/178)。完成条件是来源身份、描述和项目绑定可回读，重复导入保持同一任务，旧数据兼容，四项质量门通过。已通过 GitHub Actions 并合入 main。
2. **跨窗口及 daemon 的单主任务全局准入**。基线为 d527660，分支为 `codex/task-admission-20261228`，对应 [PR #179](https://github.com/SophiaData/AgentTerm/pull/179)。完成条件是桌面 claim、daemon 派发和队列提升共享同一容量锁，竞争回归通过。已通过 GitHub Actions 并合入 main。
3. **SHA 绑定、独立复核与人工交付**。对应 [PR #180](https://github.com/SophiaData/AgentTerm/pull/180)。完成条件是交付只接受已复核的确定 SHA，人工放行后释放租约，旧 SHA 和脏树被拒绝。[四项验收通过](https://github.com/SophiaData/AgentTerm/actions/runs/52287632634)，已合入 main（87176b6）。
4. **项目脚本验收**。基线为任务 3 head。完成条件是用户确认的命令数组持久化，退出码和 SHA 证据进入交付门禁。状态为待开始。
5. **受管 Codex/Claude 角色绑定与接力**。基线为任务 4 head。完成条件是角色选择持久化，真实双 CLI 顺序接力和失败恢复有 CI 证据。状态为待开始。
6. **持久任务队列**。基线为任务 5 head。完成条件是 FIFO、取消、重启恢复和单主任务容量有回归证据。状态为待开始。
7. **只读数据任务与建模本地草稿**。基线为任务 6 head。完成条件是只读 data-mcp 证据、字段映射、设计/DDL/DML 草稿和一致性门禁可复核。状态为待开始。
8. **CLI 接管、真实交互与恢复**。基线为任务 7 head。完成条件是已登录 CLI 的输入、审批、续接、崩溃/重启和未知结果不重放有双平台证据。状态为待开始。
9. **文件与图片/PDF/Markdown 产物预览**。基线为任务 8 head。完成条件是只读预览、分页、引用和关闭清理在双平台通过。状态为待开始。
10. **看板优先级、负责人和任务依赖**。基线为任务 9 head。完成条件是迁移、编辑、循环/跨项目拒绝和前置完成门禁通过。状态为待开始。
11. **移动审批、远程运行和外部授权回执**。基线为任务 10 head。完成条件是可信 TLS、配对撤销、授权回执幂等和运行状态核实有证据。状态为待开始。
12. **Windows/macOS 原生验收、签名/公证和并行组交付**。基线为任务 11 head。完成条件是双端资源/退出、真实双 CLI 并行汇总、签名和公证达到 PRD 发布条件。状态为待开始。
