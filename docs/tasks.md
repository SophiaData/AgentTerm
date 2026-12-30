# AgentTerm 当前状态

> 本文件承担项目级 NOW 职责：产品目标、进展、阻塞和集成下一步在此定点更新；单个开发任务的断点以其 handoff 为准。
> 更新于 2026-12-30。任务 1–48 已按独立 PR 推进；PR #221、#222、#224、#225、#226、#227、#228、#229 已分别合入任务 40、41、43、44、45、46、47、48。每项能力在独立 PR 的 GitHub Actions 通过后合入，再启动下一项。任务 49 因 Hologres 数据库级只读硬门未通过保持阻塞；任务 50 已由 [PR #233](https://github.com/SophiaData/AgentTerm/pull/233) 合入 `main`（`83c5247f136eacadcc06c30bb075e909fe0fd439`），最终源码提交 `d8920a81d4abb6233d8ab16a027b14cb404daee3` 的 [Project quality 52650855394](https://github.com/SophiaData/AgentTerm/actions/runs/52650855394) 与主线 [Project quality 52651843734](https://github.com/SophiaData/AgentTerm/actions/runs/52651843734) 通过。任务 51 已进入实现与文档阶段，独立 PR 与 GitHub Actions 尚未完成，当前状态为进行中。
> 下方产品状态以本页当前证据为准；历史和单个开发任务断点按项目索引、交接记录与测试记录追溯，不把旧快照当作新验收。

## 当前文档任务入口（2026-12-04）

- `docs/parallel-checkpoints` 的基础文档与按需上下文规则见 [任务交接记录](handoffs/parallel-checkpoints.md)；本轮文档整理不改变当前产品验收状态。
- 开发并行与集成方式见 [workflow](workflow.md#会话内串行会话间并行集成串行2026-12-04)。

## 当前状态

| 领域                  | 状态       | 可观察结果                                                                                                                                                                                                                               |
| --------------------- | ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Windows x64 桌面版    | 可用测试版 | 覆盖安装、多 CLI 会话、文件浏览、更新检查、定时任务管理、NSIS 安装态、数据工作台和资源采样                                                                                                                                               |
| macOS arm64           | 构建预览   | 测试按当前安排暂停；签名、公证和真机交互未完成                                                                                                                                                                                           |
| CLI 会话              | 已支持     | Claude Code、Codex、Agy 独立 PTY；WebView 重载后恢复标签并管理存活进程                                                                                                                                                                   |
| 项目文件              | 已支持     | 按需目录树、只读文本预览、刷新、系统资源管理器                                                                                                                                                                                           |
| 定时任务              | 已支持     | Agent 会话内创建；查看/暂停/立即运行/停止/删除；兼容 rc.7/rc.8 记录                                                                                                                                                                      |
| 主任务账本            | 已支持     | 单占用、待核实恢复、人工完成后释放                                                                                                                                                                                                       |
| 第一版 Agent 工作区   | 待验收     | Windows 安装版已覆盖最小窗口、Claude CLI 回环审批与双会话恢复，以及 Codex 安装态输入、原生审批与重启续接；真实在线模型/账号证据与业务任务端到端验收待补                                                                                  |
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

## 当前状态与下一项

Windows 安装版已有最小窗口、Claude 批准写入、双会话隔离、退出后续接和资源采样的回环证据。
任务 38 的拒绝写入和继续输入回环验收已通过并合入 main（`e851624`）。任务 39 已在 Windows Build packages 52532171004 通过并合入 main（`0ee154b`）。
任务 40 的真实 Codex CLI 桌面退出重启后明确 `cliSessionId` 原生续接和第三轮输入验收已在 Windows Build packages 52544228834 通过，[PR #221](https://github.com/SophiaData/AgentTerm/pull/221) 已合入 main（`9caef89`）。
任务 41 的真实 Codex CLI 原生审批批准、Esc 取消（Abort）和同会话继续输入 GitHub Actions 回环验收已完成，PR #222 已合入 main（`1374e426dc9e1022a0b233a4382cf7fe376e2310`）；主线 Project quality 52564820619 与 Windows Build packages 52562447057 通过，macOS 测试保持暂停。
任务 42 的真实在线模型/账号证据边界：真实 CLI 与本地回环已由任务 41 覆盖，真实在线模型及真实账号行为尚未验证，不得把回环 fixture 写成真实在线通过；按 PRD 以真实 CLI、本机已有配置可用和阶段用户验收为准，不要求用户先重新登录或明确签字才能继续开发。任务 43 的外部 Codex 会话只读核对已由 [PR #224](https://github.com/SophiaData/AgentTerm/pull/224) 合入 main（`c810b6b`），PR 质量门 [52573367040](https://github.com/SophiaData/AgentTerm/actions/runs/52573367040) 与主线 [Project quality 52575153008](https://github.com/SophiaData/AgentTerm/actions/runs/52575153008) 已通过；任务 44 的 ACP 受监督审批已由 [PR #225](https://github.com/SophiaData/AgentTerm/pull/225) 合入 main（`9ecc0a6`），PR 质量门 [52581602144](https://github.com/SophiaData/AgentTerm/actions/runs/52581602144) 与主线 [Project quality 52582859566](https://github.com/SophiaData/AgentTerm/actions/runs/52582859566) 均已通过。任务 45 已由 [PR #226](https://github.com/SophiaData/AgentTerm/pull/226) 合入 main（`2d9ebfa`），[Windows Build packages 52604370817](https://github.com/SophiaData/AgentTerm/actions/runs/52604370817) 与主线 [Project quality 52606947929](https://github.com/SophiaData/AgentTerm/actions/runs/52606947929) 均通过。任务 46 已由 [PR #227](https://github.com/SophiaData/AgentTerm/pull/227) 合入 main（`2992fbb1de09af96204ad912565a5ab6c9206bf2`）：功能验证提交 `5108621512e4cb5f53438465c6c0270c8e1d808a` 通过 [Project quality 52611101577](https://github.com/SophiaData/AgentTerm/actions/runs/52611101577)，文档同步后的 head `b478b0b112fa504b1be4699324635f2d1b16cd25` 通过 [Project quality 52612239422](https://github.com/SophiaData/AgentTerm/actions/runs/52612239422)，主线 [Project quality 52615129988](https://github.com/SophiaData/AgentTerm/actions/runs/52615129988) 通过；macOS 保持暂停。任务 47 已由 [PR #228](https://github.com/SophiaData/AgentTerm/pull/228) 合入 main（`d76050da10a5e2a08961621bde27347dda8ebbdf`），PR 质量门 [52625527606](https://github.com/SophiaData/AgentTerm/actions/runs/52625527606) 与 Windows [Build packages 52626775106](https://github.com/SophiaData/AgentTerm/actions/runs/52626775106) 通过，主线 [Project quality 52629459721](https://github.com/SophiaData/AgentTerm/actions/runs/52629459721) 通过；主线 [Build packages 52630697110](https://github.com/SophiaData/AgentTerm/actions/runs/52630697110) 验收通过但发布步骤返回 ENEEDAUTH，registry 的 `agentterm@next` 仍为 rc.21，macOS 保持暂停。任务 48 已由 [PR #229](https://github.com/SophiaData/AgentTerm/pull/229) 合入 main（`4313cf0842da637d09651b4d4fe64954ae928559`），PR [Project quality 52637256400](https://github.com/SophiaData/AgentTerm/actions/runs/52637256400) 与主线 [Project quality 52638496144](https://github.com/SophiaData/AgentTerm/actions/runs/52638496144) 通过；当前在独立分支修复在途提交锁、共享持久化预算和可核实状态门禁，见[任务 48 交接](handoffs/task-48.md)。

后续阶段仍需按 PRD 完成真实 CLI 会话切换、长时运行和恢复，真实业务数据查询（Hologres 只读后端边界待补）与外部
业务回执，实际移动设备，macOS arm64 真机，Windows/macOS 签名与 macOS 公证，以及
正式安装验收。真实在线模型/账号结果如取得则补脱敏证据，不作为继续开发前提；
macOS 测试保持暂停。

## 历史入口

旧的验收、安装和版本过程已移至 [历史段归档](context/history/task-status-before-context-20261204.md)。需要追溯时先用 [历史索引](context/history/README.md) 限定主题；这些记录不作为当前状态。

## 总目标拆分（2026-12-28）

完整目标以 [PRD](PRD.md) 为准。每项能力单独建立任务分支、PR 和 GitHub Actions 验收，按依赖顺序串行推进。PR #177 作为历史候选收口，保留已合入 main 的拆分成果，并补齐遗漏的既有改动。

1. **Teambition 只读任务导入、来源身份与幂等绑定**。基线为 `main`，分支为 `codex/task-intake-20261228`，对应 [PR #178](https://github.com/SophiaData/AgentTerm/pull/178)。完成条件是来源身份、描述和项目绑定可回读，重复导入保持同一任务，旧数据兼容。四项质量门通过，已合入 main（d527660）。
2. **跨窗口及 daemon 的单主任务全局准入**。桌面 claim、daemon 派发和队列提升共享同一容量锁，竞争回归通过。对应 [PR #179](https://github.com/SophiaData/AgentTerm/pull/179)，[四项质量门通过](https://github.com/SophiaData/AgentTerm/actions/runs/52270666725)，已合入 main（507576a）。
3. **SHA 绑定、独立复核与人工交付**。交付绑定已复核 SHA，人工放行后释放租约，回归覆盖旧 SHA 和脏树。对应 [PR #180](https://github.com/SophiaData/AgentTerm/pull/180)，四项检查通过，已合入 main（87176b6）。
4. **项目脚本验收**。命令数组持久化，退出码和 SHA 作为交付证据。对应 [PR #181](https://github.com/SophiaData/AgentTerm/pull/181)，Windows 和前端通过，已合入 main（65b3e35）。macOS 测试暂停，待补验。
5. **受管 Codex/Claude 角色绑定与接力**。对应 [PR #182](https://github.com/SophiaData/AgentTerm/pull/182)，已合入 main（938117b）。[Windows Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52312804059) 验证真实 CLI 连接隔离回环模型、Claude 文件写入、脚本/SHA 证据、Codex 复核与人工交付。真实模型会话和 macOS 待验。
6. **持久任务队列**。对应 [PR #183](https://github.com/SophiaData/AgentTerm/pull/183)，已合入 main（970c61a）。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52314940876) 验证 FIFO、取消、重开数据库、拒绝过期操作和单主任务容量。
7. **只读数据任务与建模本地草稿**。对应 [PR #184](https://github.com/SophiaData/AgentTerm/pull/184)，已合入 main（61f6f91）。[Windows Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52317335560) 验证只读校验、响应解析、字段映射和词根回执门禁。Hologres 查询须确认后端只读约束，线上业务证据待实际验收。
8. **CLI 接管、真实交互与恢复**。对应 [PR #185](https://github.com/SophiaData/AgentTerm/pull/185)，已合入 main（0610efa）。[Windows Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52318601886) 验证 Codex 原生追加指令与重启续接、Claude PTY 续接。已登录 CLI 的输入、审批及 macOS 验收待补。
9. **文件与图片/PDF/Markdown 产物预览**。对应 [PR #186](https://github.com/SophiaData/AgentTerm/pull/186)，已合入 main（06c1a3a）。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52319974141) 验证 Windows 回归、打包前端 PDF 分页和 worker 清理。macOS 及原生安装验证待补。
10. **看板优先级、负责人和任务依赖**。对应 [PR #187](https://github.com/SophiaData/AgentTerm/pull/187)，已合入 main（78a7c84）。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52323872377) 验证迁移、编辑、循环及跨项目拒绝，以及入队和派发的前置门禁。
11. **移动审批、远程运行和外部授权回执**。对应 [PR #188](https://github.com/SophiaData/AgentTerm/pull/188)，已合入 main（3fc59cf）。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52326183948) 验证双进程 HTTPS、移动审批回执、一次性启动、撤销及断连核实。实际移动设备、外部业务回执及 macOS 待验。
12. **Windows/macOS 原生验收、签名/公证和并行组交付**。对应 [PR #189](https://github.com/SophiaData/AgentTerm/pull/189) 和 [PR #190](https://github.com/SophiaData/AgentTerm/pull/190)，均已合入。Windows 通过真实 CLI 回环并行、双 SHA 放行、NSIS 原生启动与清理、Claude 文件引用及随包移动 HTTPS 验收。macOS 暂缓，已登录模型和签名公证待验。[CLI 检查](https://github.com/SophiaData/AgentTerm/actions/runs/52331933745) · [Windows 打包](https://github.com/SophiaData/AgentTerm/actions/runs/52331950512)
13. **存量迁移、切换与回滚方案**。对应 [PR #191](https://github.com/SophiaData/AgentTerm/pull/191)，已合入 main（fa82869）。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52334444582) 验证回填日期、前端表单和产物关联。
14. **具体对象授权与回执**。对应 [PR #192](https://github.com/SophiaData/AgentTerm/pull/192)，已合入 main（be010c3）。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52336225152) 验证对象、产物和人工回执幂等。
15. **受控 Teambition 需求登记与状态回写**。对应 [PR #193](https://github.com/SophiaData/AgentTerm/pull/193)，已合入 main（5fa35c8）。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52338838071) 验证回执、状态回查及拒绝重放。真实外部写入按具体任务授权验收。
16. **知识候选送审**。对应 [PR #194](https://github.com/SophiaData/AgentTerm/pull/194)，已合入 main（0a77878）。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52341110645) 验证版本绑定、收件箱回执和重放保护。真实库送审与 macOS 待验。
17. **历史候选收口**。对应 [PR #177](https://github.com/SophiaData/AgentTerm/pull/177)，已合入 main（3ba4922）。[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52346712837) 的前端与 Windows 检查通过，补回独立审查路径、计划交接、旧审批证据及恢复处理。
18. **Git 事件自动化**。绑定具体看板任务，启用时记录仓库 HEAD，后续观察变化持久化一次调度身份，并按原 issue 核实未知派发。已合入 [PR #195](https://github.com/SophiaData/AgentTerm/pull/195)（5f3f66d），[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52351532186) 前端与 Windows 通过。
19. **运行态资源采样**。按已登记进程身份核对桌面、daemon、会话和 Worker 的驻留内存与 CPU 时间差值，面板关闭后停止采样。已合入 [PR #196](https://github.com/SophiaData/AgentTerm/pull/196)（e6e4e4d），[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52356356349) 的 Windows 真实进程与前端回归通过。
20. **受管 CLI 用量统计**。从 Codex 与 Claude 的结构化结束回执汇总已报告 Token、缓存读取及缺失回执。[PR #197](https://github.com/SophiaData/AgentTerm/pull/197) 已合入 main（34dc005），[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52361745352) 通过。
21. **暂停运行安全恢复**。`workflow.resume` 核对 Worktree 分支、HEAD 和干净状态，原子换发租约并记录回执。[PR #198](https://github.com/SophiaData/AgentTerm/pull/198) 已合入 main（640e6e3），[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52369726550) 通过。
22. **真实只读网关回执与词根验收**。[PR #199](https://github.com/SophiaData/AgentTerm/pull/199) 已合入 main（8c0071e），[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52372478531) 通过。本机网关返回了无表 MaxCompute 查询的完整结果摘要和两个引擎的逐列词根回执，详见[数据任务交接](handoffs/task-readonly-data-20261228.md)。任务卡原生交互与真实业务数据场景仍待验。
23. **Windows NSIS 安装态验收**。[PR #200](https://github.com/SophiaData/AgentTerm/pull/200) 已合入 main（b428af9）。[Windows 打包验收](https://github.com/SophiaData/AgentTerm/actions/runs/52376359673) 通过，覆盖已安装程序、资源、窗口、文件引用与退出清理。
24. **Windows 安装态 Claude 审批**。[PR #201](https://github.com/SophiaData/AgentTerm/pull/201) 已合入 main（d6254de）。[Windows 安装态验收](https://github.com/SophiaData/AgentTerm/actions/runs/52379143274) 核对同窗口审批前后的项目文件和真实 CLI 回环工具回执。
25. **Windows 安装态双会话隔离**。[PR #202](https://github.com/SophiaData/AgentTerm/pull/202) 已合入 main（c7a4201）。[Windows 安装态验收](https://github.com/SophiaData/AgentTerm/actions/runs/52386436384) 覆盖切换、不同会话的项目文件输入与关闭后的继续交互。
26. **Windows 退出后的 Claude 会话续接**。[PR #203](https://github.com/SophiaData/AgentTerm/pull/203) 已合入 main（04c1cae）。[Windows 安装态验收](https://github.com/SophiaData/AgentTerm/actions/runs/52391081079) 核对重启后恢复的原文件引用和关闭前最后一轮输入。
27. **只读查询结果续查**。[PR #204](https://github.com/SophiaData/AgentTerm/pull/204) 已合入 main（27d9b21），[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52394593166) 通过。待核实 JSON 证据可按原作业号刷新并登记交付版本。
28. **Windows 安装态数据任务**。[PR #205](https://github.com/SophiaData/AgentTerm/pull/205) 已合入 main（06f89db）。[Windows 安装态验收](https://github.com/SophiaData/AgentTerm/actions/runs/52416809331) 从任务卡提交一次查询并刷新同一作业，保存运行中及完成回执。
29. **Windows 安装态建模草稿**。[PR #206](https://github.com/SophiaData/AgentTerm/pull/206) 已合入 main（856f4da）。[Windows 安装态验收](https://github.com/SophiaData/AgentTerm/actions/runs/52422516639) 核对六份合成建模产物以及完整 DDL 词根回执。
30. **受管运行恢复界面**。[PR #207](https://github.com/SophiaData/AgentTerm/pull/207) 已合入 main（696a37d），[Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52424095429) 通过。暂停或中断运行仍有租约时禁用恢复，版本拒绝在原运行行内显示。
31. **Windows 安装态运行中资源采样**。对应 [PR #208](https://github.com/SophiaData/AgentTerm/pull/208)，已合入 main（20e7e5e）。[Project quality](https://github.com/SophiaData/AgentTerm/actions/runs/52425947061) 与 [Build packages](https://github.com/SophiaData/AgentTerm/actions/runs/52425946146) 通过，覆盖桌面、WebView2、Claude CLI、daemon 的空闲与请求中资源采样、日志增长、Windows NSIS、npm 包和 data workbench 安装态。macOS 仍暂停。详见[交接记录](handoffs/task-windows-active-resources-20261229.md)。
32. **Windows 安装态最小窗口验收**。PR #210 已合入主线，PR #211 的 Build packages run 52443281721 通过桌面启动、双会话文件引用、最小窗口、移动 HTTPS、npm 包和 data workbench 安装态验收。
33. **Windows x64 npm 发包**。PR #211–#213 已合入主线，Build packages 已通过 Windows 与 data workbench 验收。发布步骤返回 ENEEDAUTH，仍需 npm 维护者核实可信发布授权，agentterm@0.2.0-rc.22 尚未进入 registry。
34. **受管 CLI 诊断日志上限**。PR #214 已合入主线（4f2e2be），Coder 与 Reviewer 的 stderr 由 daemon 有界排空，诊断文件限制在 DIAGNOSTIC_LIMIT 并保留尾部，quality run 52454132917 全绿。
35. **Reviewer 输出日志上限**。PR #215 已合入主线（88a69b6），非结构化 Reviewer stdout 文件由 daemon 有界排空，限制在 REVIEW_OUTPUT_LIMIT 并保留尾部，quality run 52456390160 全绿。
36. **复核输出完整性**。非结构化复核结果从当前进程管道完整读取，在内存中限制为 64 KiB。超限、读取失败或结果未收齐时沿既有无效复核流程返工和暂停。PR #217 已合入 main（3db15e8），[Windows Actions](https://github.com/SophiaData/AgentTerm/actions/runs/52467444994) 验证双 Worktree 和两份 SHA 人工放行。见[交接记录](handoffs/task-review-integrity-20261229.md)。
37. **结构化复核事件完整性**。Codex/Claude Reviewer 输出出现损坏事件或异常终止时，裁决失效并进入返工。[PR #218](https://github.com/SophiaData/AgentTerm/pull/218) 已合入 main（307673a），[主线验证](https://github.com/SophiaData/AgentTerm/actions/runs/52504203360) 的前端和 Windows 通过。
38. **Windows 安装版拒绝写入**。同一 Claude 会话批准一次写入后，用 Esc 拒绝另一次写入，核对独立工具 ID、用户拒绝回执、文件与继续输入。[PR #219](https://github.com/SophiaData/AgentTerm/pull/219) 已合入 main（`e851624`）。[Windows Build packages 52508507085](https://github.com/SophiaData/AgentTerm/actions/runs/52508507085) 在 `f6daf9f` 上验证安装态批准、拒绝、继续输入、双会话隔离、重启续接及相邻 Windows 回环范围；PR 质量门 [52510487350](https://github.com/SophiaData/AgentTerm/actions/runs/52510487350) 与主线 [52511813924](https://github.com/SophiaData/AgentTerm/actions/runs/52511813924) 的 Windows/前端通过，macOS 按安排暂停。见[验收交接](handoffs/task-desktop-denial-20261229.md)。
39. **Windows 安装版 Codex 桌面输入**。在真实 Codex 0.180.0 PTY 中从临时项目连续引用两份文件，核对 Enter 前未提交、Enter 后正确路径以及同一会话保留首轮输入和首轮助手回复后接收第二轮。诊断运行 52529644437 已证明隔离 `home/AppData/Local/Temp` 是根因；正式 Windows Build packages 52532171004 已通过。
40. **Windows 安装版 Codex 重启续接**。在真实 Codex 0.180.0 两轮文件引用后正常退出桌面，核对恢复快照使用明确 `cliSessionId`，重启后以 `resume <id>` 原生续接且未使用 `--last`，再发送第三轮文件引用验证完整上下文。Windows Build packages 52544228834 已通过 `desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench`；[PR #221](https://github.com/SophiaData/AgentTerm/pull/221) 已合入 main（`9caef8986540bbbaaff6d3a3a2198bffa3b7c86f`）。见[验收交接](handoffs/task-desktop-codex-resume-20261229.md)。
41. **Windows 安装版 Codex 原生审批**。真实 Codex 0.180.0 通过原生 `exec_command` 审批提示完成一次批准、一次 Esc 取消（Abort）和继续输入，核对独立工具 ID、批准回执、`aborted by user` 输出、项目文件与会话上下文。[PR #222](https://github.com/SophiaData/AgentTerm/pull/222) 已合入 main（`1374e426dc9e1022a0b233a4382cf7fe376e2310`），主线 [Project quality 52564820619](https://github.com/SophiaData/AgentTerm/actions/runs/52564820619) 的 `changes`、`frontend`、`rust-windows` 成功，macOS 按安排保持暂停；[Windows Build packages 52562447057](https://github.com/SophiaData/AgentTerm/actions/runs/52562447057) 的 `desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench` 均成功。见[验收交接](handoffs/task-desktop-codex-approval-20261229.md)。
42. **真实 Codex 在线模型与账号证据边界**。真实 CLI 的审批、Abort 与继续输入已由任务 41 的本地回环覆盖；真实在线模型/账号行为尚未验证，不得把回环 fixture 写成真实在线通过。按 PRD 以真实 CLI、本机已有配置可用和阶段用户验收为准，不要求用户先重新登录或明确签字才能继续开发。见[验收交接](handoffs/task-desktop-codex-real-approval.md)。
43. **外部 Codex 会话只读核对**。向已加载真实 Codex app-server 的活跃轮次追加指令后，保留原项目、会话和轮次的只读核对入口，显示原轮次运行中、已完成、失败、中断或结果待核实；查询不重发、不读原文或日志、不审批、不抢占、不启动新会话或任务，原轮次完成不代表追加指令已执行或任务已交付。[PR #224](https://github.com/SophiaData/AgentTerm/pull/224) 已合入 main（`c810b6b`），PR 质量门 [52573367040](https://github.com/SophiaData/AgentTerm/actions/runs/52573367040) 与主线 [Project quality 52575153008](https://github.com/SophiaData/AgentTerm/actions/runs/52575153008) 通过。见[任务 43 交接](handoffs/task-43.md)。
44. **ACP 受监督审批**。`Alt+Y` 仅在唯一、显式且有效的 `allow_once` 时发送批准，否则保留待批请求；`Alt+N` 仅在唯一、显式且有效的 `reject_once` 时拒绝，否则发送取消。Rust 后端按会话、当前待批请求、选项 ID 与显式 `kind` 再校验，拒绝显式 `sessionId` 与已绑定 CLI 会话不符的报文；每个请求使用 AgentTerm 独立稳定的不透明 ID，原始 JSON-RPC ID 仅留在 Rust 写回及重复检查，旧回执不能命中复用原始 ID 的新请求。daemon 按会话与快照版本替换旧 pending、忽略低版本旧同步/清理且不跨会话绑定同请求 ID，轮询忽略过期回执后继续运行；按钮按结构化 `kind` 显示单次/持续动作语义，避免名称误导。长期授权需明确标注「范围由 CLI 管理」并在 Rust 原生确认框再次核对项目、会话、当前操作、`tool_call_id` 与待批请求代次后由人工确认；移动端仅同步有效一次性选项并保留取消。本切片不宣称全功能自动批准已完成。见[任务 44 交接](handoffs/task-44.md)。
45. **Windows 安装版 Claude 待批期间跨会话输入隔离**。第一会话第二次 Write 待批时，经真实 UI 新建并提交第二会话独立文件引用，核对只有第二会话收到自己的 Enter、上下文和工具回执，第一会话未批准或拒绝且没有写入或提前回执；再明确切回第一会话核对选中与焦点后按 Esc 拒绝原工具 ID，保留批准与拒绝回执并继续输入，同时保留既有第二会话收到后的 A→B→A 切换、关闭第二会话与桌面重启续接证据。[PR #226](https://github.com/SophiaData/AgentTerm/pull/226) 已合入 main（`2d9ebfa`），[Windows Build packages 52604370817](https://github.com/SophiaData/AgentTerm/actions/runs/52604370817) 与主线 [Project quality 52606947929](https://github.com/SophiaData/AgentTerm/actions/runs/52606947929) 通过，见[任务 45 交接](handoffs/task-45.md)。
46. **外部 Codex 活跃轮次显式中断**。只对已登记项目内已加载的非临时活跃会话显示入口，原生确认框显示项目、会话与轮次；Rust 在确认前后再次核对当前精确轮次后调用 `turn/interrupt`。取消不发送，失联或发送后异常保留原轮次只读核对且不自动重试，成功回执仍需核对实际停止状态，项目切换后丢弃迟到响应。[PR #227](https://github.com/SophiaData/AgentTerm/pull/227) 的功能验证提交 `5108621512e4cb5f53438465c6c0270c8e1d808a` 的 [Project quality `52611101577`](https://github.com/SophiaData/AgentTerm/actions/runs/52611101577) 与文档同步后的 head `b478b0b112fa504b1be4699324635f2d1b16cd25` 的 [Project quality `52612239422`](https://github.com/SophiaData/AgentTerm/actions/runs/52612239422) 均通过；PR 已合入 main（`2992fbb1de09af96204ad912565a5ab6c9206bf2`），主线 [Project quality `52615129988`](https://github.com/SophiaData/AgentTerm/actions/runs/52615129988) 通过，macOS 保持暂停，见[任务 46 交接](handoffs/task-46.md)。
47. **Windows 安装版长时活跃任务待核实与显式续接**。Windows PTY 先挂起创建 CLI 根进程，在 `AssignProcessToJobObject` 并核对 Job 归属与活动进程计数后再恢复线程，使 `cmd.exe`/`.cmd` 的后代在 CLI 开始前即纳入禁止逃逸的 Kill-on-Close Job；任一步失败回退普通启动且不写入隔离证明。后端持久化根进程 PID、启动 token 与隔离证明；异常未结束记录显示「结果待核实」，只有明确 CLI ID、无同工具同 CLI 活跃会话、旧根进程已退出或 PID 已复用且具备隔离证明时才允许接续。前端仅在 `recoveryAllowed === true` 时启用「确认接续」，并且只有异常记录显式绑定源历史记录 ID；正常历史接续与更新自动恢复不传该 ID。后端在同一次预留内读取最新匹配历史，有未结束记录时必须与该来源 ID 完全一致，拒绝旧记录、旧快照、空 ID 和误确认；更新恢复快照过滤未结束或被同对话较新异常覆盖的项。新 PTY 启动只表示用户已确认发起，原结果仍待核实，异常记录写为「已确认接续，原结果待核实」；启动失败保留原记录且不自动重试。Windows 回归让真实 `.cmd` 根进程直接等待写入自身 PID 并睡眠的 PowerShell 后代，并发排空并响应终端查询，显式终止根 `cmd.exe` 后确认后代仍存活且在 Job 内，再关闭 Job 核对后代退出，并覆盖 BrokenPipe 结束读取、原子 PID 发布和根消失但无隔离证明时拒绝恢复；安装态 Claude 探针等待最后一轮隔离 transcript 元数据实际增长并稳定约 750 ms，安装态真实 Codex 0.180.0 回环探针保持模型连接活跃至少 60 秒，期间及结束点均确认未出现 `recovery-disconnected`/`recovery-long-timeout`，重启后确认前核对无自动启动或重发，明确 `resume <id>` 后新输入只在提交标记后产生且保留上下文；完整验证走 GitHub Actions，不使用真实登录、账号或凭据。主代理从 GitHub 回读的合入证据显示 PR 质量门 [52625527606](https://github.com/SophiaData/AgentTerm/actions/runs/52625527606) 与 Windows [Build packages 52626775106](https://github.com/SophiaData/AgentTerm/actions/runs/52626775106) 通过，[PR #228](https://github.com/SophiaData/AgentTerm/pull/228) 已合入 main（`d76050da10a5e2a08961621bde27347dda8ebbdf`），主线 [Project quality 52629459721](https://github.com/SophiaData/AgentTerm/actions/runs/52629459721) 通过；主线 [Build packages 52630697110](https://github.com/SophiaData/AgentTerm/actions/runs/52630697110) 验收通过但发布步骤返回 ENEEDAUTH，registry 的 `agentterm@next` 仍为 rc.21，macOS 保持暂停。
48. **外部 Codex 待核对目标恢复**。工作台按项目只持久化最多 20 条待核对目标的最小元数据，只保存动作、会话 ID、轮次 ID 和在途锁；重启或重新进入项目后恢复列表并阻止未知结果重复提交，由用户逐项手动只读核对。提交前优先落在途锁，已有 20 条在途锁时第 21 条在调用 CLI 前阻断；旧格式恢复时记录与在途锁共享 20 条持久化预算，未能保留的窗口项明确标为未持久化。只有后端明确返回 `running`、`completed`、`failed` 或 `interrupted` 且 ID 匹配时才解除恢复锁，`unverified`、未知或缺失状态继续保留。取消只回滚本次候选，移除记录不解除当前窗口在途锁且迟到回执不会重建目标；当前窗口最多核对 40 条并在成功或待核实回执后收敛为前 20 条持久化项与最近 20 条窗口项。损坏或不可读的本地存储只切到内存模式，不覆盖原内容。[PR #229](https://github.com/SophiaData/AgentTerm/pull/229) 已合入 main（`4313cf0842da637d09651b4d4fe64954ae928559`），PR [Project quality 52637256400](https://github.com/SophiaData/AgentTerm/actions/runs/52637256400) 与主线 [Project quality 52638496144](https://github.com/SophiaData/AgentTerm/actions/runs/52638496144) 通过；独立复审为 `APPROVE`，macOS 保持暂停。见[任务 48 交接](handoffs/task-48.md)。
49. **Hologres 真实业务只读查询与证据回执（硬门阻塞）**。拟在任务卡选择 `maxcompute` 或 `hologres`，保存所选引擎、作业号、状态、行数、字符数与结果 SHA-256，并让运行中或超时作业刷新同一作业不重复提交。核查本地 `data-mcp` `master`（`d4ce98f3c01f20fd194f3bf9365cfbdae260599b`）后，Hologres 查询服务仍以 `autocommit=True` 直接执行 SQL，未配置数据库级只读事务，也没有可验证只读账号边界；SQL 词法策略也明确注明不能代替数据库授权。按[架构硬门](architecture.md#权限hooks-与业务验收)，AgentTerm 保持拒绝 Hologres，未增加引擎选择、证据接受或假网关验收。需先在独立 `data-mcp` 任务中补充并验证数据库级只读能力，再恢复本切片；见[任务 49 交接](handoffs/task-49.md)。
50. **自动团队流程支持 Codex 会话**。任务关联的运行中同项目 Claude Code 或 Codex 会话均可自动拆解、提交补充回复和在恢复后继续；Agy、会话不匹配、跨项目、旧 revision 及其他受控派发限制继续拒绝。后端按验证后的 CLI 选择团队接力，Codex 报告复用完整 JSONL 事件校验，缺少完成标记、半行或非法 JSON、事件乱序及完成后的尾随事件进入未核实；每个角色仍使用全新只读会话，原始会话 ID 只以哈希留档。前端按所选 CLI 显示费用提示，阻塞条件保持 fail-closed。[PR #233](https://github.com/SophiaData/AgentTerm/pull/233) 已合入 `main`（`83c5247f136eacadcc06c30bb075e909fe0fd439`）；最终源码提交 `d8920a81d4abb6233d8ab16a027b14cb404daee3` 的 [Project quality 52650855394](https://github.com/SophiaData/AgentTerm/actions/runs/52650855394) 与主线 [Project quality 52651843734](https://github.com/SophiaData/AgentTerm/actions/runs/52651843734) 通过，macOS 保持暂停；见[任务 50 交接](handoffs/task-50.md)。
51. **主任务历史列表与只读回看（进行中）**。工作台从固定账本目录的任务文档日志派生历史列表，当前占用仍由主任务账本决定；支持同 `taskId` 不同 `generation`、按修改时间倒序与规范文件名稳定游标分页、历史详情、计划/事件/产物/证据状态、只读产物预览和当前账本精确匹配标记。历史扫描只读取规范文件名与元数据，按页按需校验；锁与归档不进入历史，符号链接、坏日志和身份摘要不符项单独拒读并计入不可读数量，原件保留。历史读取不写账本、不启动 CLI、不调用数据工具；界面不输出完成或取消结论。独立 PR 与 GitHub Actions 尚未完成，当前保持进行中；见[任务 51 交接](handoffs/task-51.md)。
