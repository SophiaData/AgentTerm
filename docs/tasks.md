# AgentTerm 当前状态

> 本文件承担项目级 NOW 职责：产品目标、进展、阻塞和集成下一步在此定点更新；单个开发任务的断点以其 handoff 为准。
> 更新于 2026-12-22。`main` 基线 `038a1e0`（[PR #172](https://github.com/SophiaData/AgentTerm/pull/172) 合并 PR-1《底线止血》，交接见 [PR-1 交接](handoffs/task-40.md)；此前 PR #168–#171 完成 v2.5 收尾与模板文档规范，见 [Part 13 交接](handoffs/task-39.md)）。进行中：PR-2《壳子大减法 + 视觉清仓 + 交互精致化》[Draft PR #173](https://github.com/SophiaData/AgentTerm/pull/173)，改动与证据见 [PR-2 交接](handoffs/task-41.md)。过程记录写入 [任务日志](task-log/2026-12.md)，代码与验收证据写入 [测试记录](testing.md)。
> 下方产品状态以本页当前证据为准；历史和单个开发任务断点按项目索引、交接记录与测试记录追溯，不把旧快照当作新验收。

## 当前文档任务入口（2026-12-04）

- `docs/parallel-checkpoints` 的基础文档与按需上下文规则见 [任务交接记录](handoffs/parallel-checkpoints.md)；本轮文档整理不改变当前产品验收状态。
- 开发并行与集成方式见 [workflow](workflow.md#会话内串行会话间并行集成串行2026-12-04)。

## 当前状态

| 领域                  | 状态         | 可观察结果                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| --------------------- | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Windows x64 桌面版    | 可用测试版   | 覆盖安装、多 CLI 会话、文件浏览、更新检查、定时任务管理                                                                                                                                                                                                                                                                                                                                                                                           |
| macOS arm64           | 构建预览     | CI 可构建；签名、公证和真机交互未完成                                                                                                                                                                                                                                                                                                                                                                                                             |
| CLI 会话              | 已支持       | Claude Code、Codex、Agy 独立 PTY；WebView 重载后恢复标签并管理存活进程                                                                                                                                                                                                                                                                                                                                                                            |
| 项目文件              | 已支持       | 按需目录树、只读文本预览、刷新、系统资源管理器                                                                                                                                                                                                                                                                                                                                                                                                    |
| 定时任务              | 已支持       | Agent 会话内创建；查看/暂停/立即运行/停止/删除；兼容 rc.7/rc.8 记录                                                                                                                                                                                                                                                                                                                                                                               |
| 主任务账本            | 已支持       | 单占用、待核实恢复、人工完成后释放                                                                                                                                                                                                                                                                                                                                                                                                                |
| 第一版 Agent 工作区   | 待验收       | 源码版 Tauri 已完成 1100×720 首屏和真实 Claude 会话启停主路径；最小窗口、真实输入/审批与任务端到端验收仍未完成                                                                                                                                                                                                                                                                                                                                    |
| 自更新                | 已支持       | 按当前版本自动选择通道、GitHub SHA-256 校验、退出后再安装                                                                                                                                                                                                                                                                                                                                                                                         |
| 公共仓库门面          | 已支持       | MIT 许可、下载入口、截图、贡献和安全说明                                                                                                                                                                                                                                                                                                                                                                                                          |
| 安全边界修复          | 质量门通过   | 会话项目登记授权与 Agy MCP 原子写入已修改，Windows/macOS CI 已验证                                                                                                                                                                                                                                                                                                                                                                                |
| Phase 3b Daemon 看板  | 已合入       | 看板 SQLite 持有权与 Board RPC 已迁入 `agenttermd`；Tauri 保留登记项目与路径安全边界并经 loopback RPC 调用                                                                                                                                                                                                                                                                                                                                        |
| U1 看板前端对齐       | 已合入       | 紧凑卡片、右侧详情抽屉、Worktree 并行总览、统一事件/批注时间线与 IME 防误触已完成                                                                                                                                                                                                                                                                                                                                                                 |
| U2 WS 看板事件        | 已合入       | Tauri Rust 订阅 daemon `/ws` 并转发 revision/resync；看板无轮询，按单调 revision 静默恢复权威快照                                                                                                                                                                                                                                                                                                                                                 |
| U3 Diff 交付联动      | 已合入       | 看板抽屉与时间线可携 Worktree/批注行号进入既有 Diff、批注、Commit、Push 与 Draft PR 面板，返回保留任务上下文                                                                                                                                                                                                                                                                                                                                      |
| Phase 4a 工作流控制面 | 已合入       | SQLite 持久化工作流图、受控 RPC/CAS/人工门禁与本地配对 daemon CLI 已合入；前端画布留作 Phase 4b                                                                                                                                                                                                                                                                                                                                                   |
| Phase 4b 工作流图界面 | 已合入       | Tauri 工作流桥、单 WS 双通道通知、抽屉内轻量图视图、标准三层模板与受控推进已接线                                                                                                                                                                                                                                                                                                                                                                  |
| v2.0 设计系统与壳层   | 已合入       | 五区桌面壳层、5 套主题、3 档响应式、Workflow 与 Bot Comms 入口通过 PR #142 合入                                                                                                                                                                                                                                                                                                                                                                   |
| v2.0 自动流转与租约   | 已合入       | 增量 SQLite Schema、单写者、epoch 租约、有界 `review_loop`、Bot Comms 与前端联动已通过 PR #143 合入                                                                                                                                                                                                                                                                                                                                               |
| v2.0 Inbox 与审批门禁 | 已合入       | PR #144 交付 Inbox、Approval Drawer、高危动作审批、幂等插话与 Threads 3-Scope Diff 行锚点                                                                                                                                                                                                                                                                                                                                                         |
| v2.5 模块拆分         | 已合入       | PR #153–#163 覆盖工作流运行时、仓储与任务接力、ACP、任务命令和桌面壳层等模块                                                                                                                                                                                                                                                                                                                                                                      |
| v2.5 第六批           | 已合入       | PR #164（`3e90093`）按场景组织工作流测试并加固 Autopilot 与 Worktree 临时目录夹具                                                                                                                                                                                                                                                                                                                                                                 |
| v2.5 第七批           | 已合入       | PR #165（`f938d0e`）审计 105 处生产路径，处理 27 处高危和 13 处中危，余 4 处中危待办、61 处低危保留                                                                                                                                                                                                                                                                                                                                               |
| v2.5 第八批           | 已合入       | PR #166（`dfbae35`）收口剩余中危、保留 team 恢复主错误并加固版本探针回归                                                                                                                                                                                                                                                                                                                                                                          |
| v2.5 第九批           | 已合入       | PR #167（`53c82a7`）清偿 TD-4 会话停止/退出与绑定竞态、TD-5 面板冗余拷贝并加固测试夹具守卫                                                                                                                                                                                                                                                                                                                                                        |
| v2.5 第十批           | 已合入       | PR #168（`d06b4bb`）根治 `task_commands` 测试夹具锁碰撞，补齐 ACP `stop_reason` 失败回滚与 ACP 分支回归                                                                                                                                                                                                                                                                                                                                           |
| v2.5 收尾准备         | 已合入       | PR #169（`6a59c34`）补强测试清理守卫（含毒锁恢复）、`create_dir` 独占夹具与 `!marked` 断言，沉淀真机 Profiler 采样与桌面验收清单                                                                                                                                                                                                                                                                                                                  |
| PR-1 底线止血         | 已合入       | [PR #172](https://github.com/SophiaData/AgentTerm/pull/172)（merge `038a1e0`）：后端 14 个命令异步化，PTY/ACP 合帧节流，终端 rAF 写入 + 四个 xterm addon，Issue #126 附件路径粘贴；复审 5 高 / 8 中 / 6 低已修复，CI 四项全绿后合入 main                                                                                                                                                                                                          |
| PR-2 壳子大减法       | Draft 待复核 | [PR #173](https://github.com/SophiaData/AgentTerm/pull/173)：会话顶栏收为 36px 单行（纵向 chrome 106px），960px 断点统一，底栏去重，侧栏/抽屉可拖宽，ACP 渲染热点（叶组件计时、per-entry 实测虚拟滚动、按语言代码高亮、协议日志调试开关），交互精致化与单测；三路复审 4 高 / 7 中 / 7 低已修（macOS `no-drag` 与红绿灯安全区、首帧生效的实测虚拟滚动、隐藏态节流、`!fileProject` 禁用态恢复、字号与废弃 CSS 清理），CI 四项全绿，等待独立线上复核 |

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

## 唯一下一项

**PR-2《壳子大减法 + 视觉清仓 + 交互精致化》的独立线上复核（[Draft PR #173](https://github.com/SophiaData/AgentTerm/pull/173)）。**

PR-2 已按总指令完成源码与文档改动，并补齐三路复审提出的 4 高 / 7 中 / 7 低修复；改动清单、复审修复、验证证据与未验证边界见 [PR-2 交接](handoffs/task-41.md)。四项 CI 全绿后停在 Draft 等待独立线上复核；复核合并前不开展后续批次。真实桌面渲染采样与真机交互未验证，不宣告项目完成。

## 历史入口

旧的验收、安装和版本过程已移至 [历史段归档](context/history/task-status-before-context-20261204.md)。需要追溯时先用 [历史索引](context/history/README.md) 限定主题；这些记录不作为当前状态。
