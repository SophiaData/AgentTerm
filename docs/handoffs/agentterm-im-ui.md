# AgentTerm Multica/TaroBird IM 工作台返工

- 任务：将第一版 Agent 工作区从工程控制台风返工为 IM 工作台
- 分支：`feat/agentterm-im-ui`
- 基线：`c6487c8`
- 主代理 worktree：本目录
- Gemini 前端子代理：仅在本 worktree 执行白名单前端实现；未提交、未推送
- 旧控制台 worktree：`feat/agentterm-ui-multica-orca`，未提交内容未触碰

## 本轮实现

- 默认两栏：左侧项目/Agent 会话联系人列表，中间会话主舞台。
- 右侧任务/文件/定时 Inspector 默认收起，按需打开；任务/文件/定时互斥。
- 窄屏 Inspector 从顶栏下方展开，带遮罩和 Escape 关闭；左/右抽屉互斥。
- 启动空态改为 IM 欢迎卡、Agent 选择卡和项目入口，移除 `>_` / `AGENT WORKSPACE` 主视觉。
- ACP 消息、工具调用、思考、权限确认和 Composer 使用更轻的 IM 卡片/气泡视觉；底层数据流、审批、停止、IME、滚动和复制逻辑未改。
- 非 ACP 工具继续使用真实 `TerminalView`；`SessionWorkspace` 保持全部会话挂载，仅 `hidden` 切换。
- Inspector 使用统一 segmented header；任务状态机、错误降级、恢复和队列逻辑保持原语义。
- 5 套主题补齐 `--color-surface-sunken`，新增暖灰/中性 IM 表面、圆角、低对比分隔线和 Composer 样式。

## 已验证

- `pnpm install --offline`：成功，仅在本 worktree 链接依赖。
- `pnpm typecheck`：通过。
- `pnpm lint`：通过。
- `pnpm format:check`：通过。
- 全量前端 Vitest：27 个测试文件、270 条通过。
- `pnpm build`：通过，Vite 59 modules 构建成功。
- `pnpm check`：14/14 配置检查通过；Rust/TUI/模板契约均通过。
- 布局测试已同步到默认 Inspector 收起和 IM 会话列表语义；ACP/终端/任务状态测试保持通过。

## 刻意未验

- 未运行真实 Tauri GUI 截图验收。
- 未完成 `1100×720` / `720×520` 前台窗口视觉核对。
- 未完成真实 Claude Code 输入/审批/结束和 DSH ACP 实机验收。
- 未创建提交、未推送、未合并、未安装。

## 剩余风险

- `src/styles.css` 仍保留历史样式段，IM 覆盖层已生效但后续可再做无行为的样式清理；本轮不扩大范围。
- 真实 CLI 输入回显/拼接异常仍需桌面复验；若确认属于 Rust/ConPTY/PTY，另开后端任务，不在本 UI 返工中修改。

## Multica 看板候选（2026-12-08，当前工作树）

当前默认首页为浅色任务看板，模块导航、项目树和任务卡片对应真实工作区功能。新建会话入口保留 IM 欢迎页。本次验证以此节为准。

- Windows 前台调试窗口的程序路径已核对到本工作树。实测客户区 1100×720 与 720×520，宽屏读取到一项受阻任务，窄屏定时面板与遮罩位于顶栏下方。
- 真实窗口已走通两条路径：从项目树打开任务详情再关闭；新建 Claude Code 会话、返回看板、再切回同一会话标签。
- 新增窄屏 DOM 回归覆盖左右抽屉双向互斥及各自的 Escape 关闭。类型检查、串行 Vitest（27 个文件、272 条测试）通过。此前同一应用代码通过 ESLint 和 Vite 构建。
- 用户视觉验收、窄屏左右抽屉互斥的实机确认、真实 CLI 输入回显、ACP 审批及任务执行到交付仍待验证。后续复现须避开用户桌面的鼠标、键盘和前台焦点。本地改动未提交、推送、合并或安装。
- 最后一次抽屉样式修正后，样式解析核对了 720px 宽时左右抽屉及遮罩的 48px 顶部偏移，以及 1100px 宽时右抽屉及遮罩的 56px 顶部偏移。Vite 构建和 17 条界面交互测试通过，最终样式仍待真实窗口点击复验。
- Windows 原生库串行测试通过 278 项，失败 0 项，忽略 4 项。ACP 握手与权限应答用例向协议状态机喂入测试消息；子进程退出与停止用例启动本地测试程序。任务接力覆盖执行受阻、审核失败保留占用等分支。独立 ConPTY 行读取探针收到完整分段输入和普通退格编辑后的中英文；Ctrl+退格的结果仅限该探针。以上未验证真实 Agent 审批、Claude Code 的输入显示或实际任务交付。

## 单机 Bot 接力视图（2026-12-10）

默认工作区已切换为 Bot 工作流视图。视图读取现有任务账本与文档事件，显示 Worker → Reviewer → 任务结果；节点点击进入任务控制台，沿用现有关联 CLI、受控接力、停止、恢复与人工完成流程。队列显示账本中的排队项。

当前后端固定为本机单主任务顺序接力：同一已关联 Claude Code CLI 引擎启动两个独立只读调用，Reviewer 读取 Worker 报告；不支持 Bot 人设/引擎分别配置、图编辑、多 Worker 并行、跨主机授权或持久 Watch。没有执行本机真实 Agent 工作流；本轮通过 ESLint、TypeScript、Vite build 和串行 Vitest（27 个文件、273 条测试）。现有运行状态、CLI 输入/审批与任务交付仍需端到端验收。

- 2026-12-11 真实验收：隔离 Tauri WebView2 未创建主窗口，GUI 建单/关联/点击路径未验收；未操作用户桌面。直接真实 Claude 单次探针曾返回不符合 Report JSON 的结果。随后临时账本调用现有 run_recorded 成功完成 Worker→Reviewer：4 个 Running/Reported 事件、两个报告均解析成功、终态 WaitingInput。临时测试代码已移除；task_relay 测试 24/24 通过。
- 2026-12-11 工作流闭环切片：任务文档新增受校验的 WorkflowSpec（节点、CLI、连线、串行模式），支持保存/回读；DAG 拒绝重复节点、非法边和环。受控 relay 按拓扑顺序执行有图任务，把上游报告摘要放入下游提示，并为每节点记录 Running/Reported 或 Unknown；失败进入 RecoveryRequired，旧无图任务仍走兼容 Worker → Reviewer。前端画布支持新增/选中/删除自定义 Bot、编辑名称/角色/CLI、建立连线和保存工作流。Rust library 281 passed、前端 274 passed，Lint、TypeScript、Vite build 通过。

## 会话交接（2026-12-11）

工作树 `E:\AgentTerm\worktrees\agentterm-im-ui`，分支 `feat/agentterm-im-ui`，基线 `c6487c8`。全部改动未暂存、未提交、未推送、未安装。禁止触碰 `E:\AgentTerm\source` 与 `agentterm-ui-multica-orca` 工作树。

### 本轮完成的实现

后端（`src-tauri/src/`）：

- `task_document.rs`：`Document` 新增可选 `workflow` 字段（`WorkflowSpec`：nodes/edges/mode）。`validate_workflow` 限制 2–32 节点、≤128 连线，校验 ID 唯一、边不悬空、无自环、无环。`DocumentStore::workflow()` / `set_workflow()` 支持幂等保存并清除 evidence。
- `task_document.rs::validate_event`：有图时按 `revision*256 + index*2 + end` 生成事件序号，`step_id` 匹配节点 ID；无图时保持旧的 `revision*2 + end` 且仅允许 `worker`/`reviewer`，旧文档可继续读取。
- `task_commands.rs`：新增命令 `set_workbench_workflow(taskId, generation, expectedRevision, workflow)`，复用 `current_store` 的归属与版本校验。
- `lib.rs`：注册 `task_commands::set_workbench_workflow`。
- `task_relay.rs`：`run_recorded_with_control_with_binaries` 在文档含 `workflow` 时改走 `run_recorded_workflow`——按拓扑顺序执行节点，把上游报告 summary 注入下游提示的 `response_contract` 之前；每节点写 Running/Reported 事件，失败或会话复用写 Unknown 并进入 `RecoveryRequired`，`blocked` 中断下游；旧无图任务不受影响。

前端（`src/`）：

- `workbenchState.ts`：新增 `WorkflowNode` / `WorkflowEdge` / `WorkflowSpec` 类型，`TaskDocument.workflow` 可选。
- `TaskWorkbench.tsx`：画布支持新增、选中、删除自定义 Bot；选中节点编辑名称/角色/CLI；建立有向连线；`保存工作流` 调用 `set_workbench_workflow`；读取到 `document.workflow` 时回填画布。
- `styles.css`：新增 `.bot-workflow-actions`、`.bot-canvas*`、`.bot-node-editor` 及窄屏规则。
- `App.dom.test.tsx`：覆盖画布增删节点、连线、属性编辑、保存入口，以及真实 Worker/Reviewer 节点进入任务控制台。

### 已验证（同一工作树状态）

- `cargo test --manifest-path src-tauri/Cargo.toml --lib --offline -- --test-threads=1`：281 passed，0 failed，4 ignored。含新增 `recorded_workflow_runs_topology_and_passes_upstream_report`（原生 fixture 走两节点图，断言事件顺序为 worker/worker/reviewer/reviewer，终态 `WaitingInput`）、`workflow_survives_reopen_and_rejects_cycles`、`workflow_rejects_cycles_and_accepts_dag`。
- `pnpm lint`、`pnpm typecheck`、`pnpm exec vitest run --maxWorkers=1`（27 文件 274 条）、`pnpm build`、`git diff --check` 全部通过。

### 未验证 / 已知缺口

- 真实 Tauri GUI 未验收：隔离实例 WebView2 初始化失败（`0xC0000139`，无主窗口），所以建单、关联会话、点击节点、从界面触发执行均未走通。
- 自定义工作流只在原生 fixture 桩程序上跑通，没有用真实 Claude/Cursor CLI 跑过自定义图；真实 CLI 的旧两节点接力曾单独跑通。
- 有图执行路径不写 evidence gate（`record_evidence` 仅在旧两节点路径触发），因此不能视作通过验收。
- 未实现：并行/汇聚语义（当前串行按拓扑逐个执行）、拖拽布局、持久 Watch、跨主机。
- 前端保存后依赖 `workbench_snapshot` 回读；未做乐观更新失败回滚的 UI 提示验证。

### 建议下一步

1. 提交 `ef4f4b7` 的 Windows 日志在关掉再打开后留下「正在留意这项任务」。同一轮也留下「已接回任务 · 未开始执行」和「修订后的目标只留在这项任务」，证据仍是 null。执行记录只有摘要、启动进程和停止记录，没有工具步骤、耗时或费用字段；夹具输出里也没有这些内容，不能补造。真实 Claude 跑自定义图仍未验证。节点仍是一次一个。重新打开后，下一项必须仍显示「下一项只登记不执行」和「排队中」，不能变成已经开始；Windows 还没有这条日志。
2. 审查节点返回 fail 时，有图路径记为「验收未通过，已退回」，不执行后续节点，不写通过的证据闸门。这项由本机测试覆盖，Windows 界面这次没有再跑退回。任务卡片可以打开一条已保存的节点记录再返回同一任务，并按文字搜索；没有工具级步骤、耗时或费用时界面直接说明，不补造。
3. 用真实 Claude CLI 跑一次自定义图，核对事件与结果回写。夹具跑完不能代替这一步。
4. 重新打开后的画布可以补一条留言。保存时先读当前任务版本，不沿用控制台打开期间停住的旧版本。这条留言不写证据闸门。Windows 检查 [49118133313](https://github.com/SophiaData/AgentTerm/actions/runs/49118133313) 里「记到这项任务」点到了，但窗口焦点引起的读取把保存吃掉了，留言没有写入。画布上的保存不再因为正在读取而直接返回。49120359618 的 Windows 日志里，留言框已经提交，保存返回「任务归属待核实，当前仅可查看」：进程号只标记上一次后端，不是用户凭证。上一个进程已经退出，且任务不在执行、暂停或待恢复时，可以补留言、回复、停止留意，或手动跑一次仍关闭的自动化。执行中、待恢复、派发还在，或上一个进程还活着，仍然只能查看。回复框保持在留言下面，不需要再点一次才出现。这四步 Windows 还没有 kept。重新打开后的画布会显示调度记录里已经有的那一次运行，包括次数、状态、退出码和输出，并写明定时仍是关闭的。没有运行记录时直接说明。这不会启动新的一次，也不会写成模型成功。49121821874 里画布留言和停止留意已经 kept。回复已经写进文件，但脚本在提交后读到空框，所以 value=false。下一次先确认框里有字再提交。手动再跑一次时，界面把上一次成功记录当成了这一次；上一次运行的起止标记相距 25049 毫秒，20 秒内文件里的次数没有增加。下一次只认更新的运行记录，并继续等到这一次写进调度文件。重新打开并确认仍在留意之后，可以在画布上停止留意。停止不启动执行，也不写证据闸门。原先「正在留意这项任务」的检查仍然必须先通过。画布上的已保存顺序可以按已有文字筛选。完整的记录的开始和记录的结果必须先出现，筛选后少了「旁路 Bot」或仍看见「汇总 Bot」则失败。重新打开后可以在画布上再手动跑一次已暂停的自动化。定时必须仍是关闭的，证据闸门不能因此出现，夹具输出不是模型成功。打开已保存记录时同时显示已记下的启动进程和停止记录；没有这些字段就直接说明没有记下，不补造。打开记录后可以把已保存的结果原文记进留言，不写证据闸门，也不补造工具步骤。已有留言可以在画布上回复，保存同样先读当前版本，不写证据闸门。Windows 还没有「记上这条回复」的日志。重新打开的画布按已保存的上游编号列出执行顺序，并写出记录的开始和记录的结果。没有这些行时下一次 Windows 驱动失败。节点仍是一次一个。重新打开后可以在画布上取消仍在排队的下一项：先读当前版本，只去掉这项排队，不删除任务文档，也不启动执行。Windows 还没有「确认取消这项排队」的日志。重新打开的画布可以查看已保存的交付文件内容。查看先读当前版本，不写证据闸门，也不启动执行。Windows 还没有「在画布查看」的日志。再评估并行执行与拖拽布局。单机对照里，工具级步骤、耗时和费用仍没有后端记录。审查退回后可以把任务接回未开始，但不会自动再派发。交付文件版本来自项目里已有文本的哈希。关闭的自动化可以手动跑一次，定时不会到点再跑。同一窗口刷新后留意还在。修订计划之后再关掉打开，Windows 日志已经再次显示「正在留意这项任务」。留意不会自己执行。主任务处于执行中时，到点的定时任务记为「未启动」且不启动进程。账本路径还没配置时定时照常到点。账本状态对象不在，或账本读不出来时，不启动进程，也不把这一次记成「未启动」。这由库测试覆盖，Windows 这次没有碰上执行中的重叠。这还不是跨机器小队。

## 隔离启动调查（2026-12-11，云端 Linux）

### 当天怎么编译、怎么启动

仓库、脚本和 CI 都没有 2026-12-11 隔离副本的工具链、exe 路径或 `WebView2Loader.dll` 拷贝记录。能对上的材料是：

- [testing.md](../testing.md) 只写「隔离 Tauri 副本已成功编译」，没有命令。
- 2026-12-05 曾成功打开的源码窗口是 `src-tauri/target/debug/agentterm.exe`，identifier 临时改成 `com.sophiadata.agentterm.dev`。这个 identifier 不在 `src-tauri/tauri.conf.json`，全库也没有第二处。
- `.github/workflows/quality.yml` 的 Windows job 用 `windows-latest` 和 rust 1.90.0，没有指定 `x86_64-pc-windows-gnu`。它跑 `pnpm check`，不启动窗口，原先也不读取 exe 清单。
- `.github/workflows/packages.yml` 的 Windows 包产物是 `src-tauri/target/release/agentterm.exe`，没有拷贝 `WebView2Loader.dll`。MSVC 下 `webview2-com-sys` 0.39.1 静态链接 `WebView2LoaderStatic`。

`0xC0000139` 是加载器状态 `STATUS_ENTRYPOINT_NOT_FOUND`。本仓库和 [testing.md](../testing.md) 2026-11-24 记录把它对应到缺少 Common Controls v6 清单、`TaskDialogIndirect` 解析失败。wry `0.57.2` 不识别这个码。用户数据目录冲突的 WebView2 返回码是 `HRESULT 0x8007139F`。

修复前的 `build.rs` 对所有 Windows 目标调用 `new_without_app_manifest()`，却只在 `CARGO_CFG_TARGET_ENV=msvc` 时用 `/MANIFEST:EMBED` 把清单加回去。`windows-gnu` 主程序因此没有 v6 清单，加载即 `0xC0000139`。非 MSVC 还动态链接 `WebView2Loader.dll`，隔离拷贝漏带该 DLL 时同样是这个退出码。当天现场用的是不是 GNU，仓库里没有证据。MSVC 主程序这条路径在 rc.5/rc.6 打开过窗口。

### 这次改了什么

`windows_manifest_plan` 规定：只有 MSVC 才去掉资源清单并改用链接器嵌入；其他 Windows 目标保留 tauri-build 的默认清单。清单文件缺失时 MSVC 构建直接失败。Windows CI 在 `pnpm check` 之后执行 `scripts/inspect-windows-manifest.ps1`：编译 `agentterm.exe`，用 `mt.exe` 确认清单含 Common Controls 6.0.0.0，并用 `dumpbin /DEPENDENTS` 确认没有导入 `WebView2Loader.dll`。该脚本不启动程序。

有图执行仍不写 evidence gate。没有真实 GUI，也没有真实 CLI 图。

## 当前断点（2026-12-13）

分支 `cursor/isolated-startup-cause-e4af`，基准 `feat/agentterm-im-ui`。未合并、未发布、未安装。本机没有 `claude` 可执行文件，自定义图还没有用真实 Claude CLI 跑过。节点仍是一次一个；非 serial/manual 的已保存图不启动进程。

- `12333bd` 的检查 [49124981990](https://github.com/SophiaData/AgentTerm/actions/runs/49124981990)：macOS 通过。Windows 窗口驱动失败。界面已经写出「已记录耗时 18 毫秒。」，检查只读了最后一个任务文件，对不上这个数。`run-record` 与 `board-open` 因此没过。没有工具步骤或费用。
- `3a33b01` 的检查 [49125814688](https://github.com/SophiaData/AgentTerm/actions/runs/49125814688) 已通过。macOS job `151117197071` 在 15:10:53Z 通过。Windows job `151117196755` 在 15:15:51Z 通过，窗口驱动 15:12:37Z 到 15:15:45Z。库测试 `ok. 305 passed; 0 failed`。`GUI_STEP name=run-record result=opened`，原文含「已记录耗时 19 毫秒」和「这次启动的是检查夹具，不是模型成功。」`durations=19`。`GUI_STEP name=board-open result=kept detail=已记录耗时与文件一致，没有工具步骤或费用`。`GUI_STEP name=board-result-note result=kept detail=已保存结果 旁路 Bot： evidence=null`。验收行 `model-success=false`。耗时来自已保存的起止标记，没有补造工具步骤或费用。
- `6fcec5b` 选中画布节点时保留已保存的执行者。`be0263b` 让没有上游的节点按保存顺序一个接一个跑。本机测试通过。这两项还没经过 Windows 窗口。夹具回显不是模型成功。

### 本环境

`uname -srm` 为 `Linux 6.12.115+ x86_64`。没有 `wine`，也没有 `msedgewebview2`。本地用 `rustc +1.90.0` 跑了 Rust library 测试。没有启动 Windows 或 Linux 的 Tauri 窗口。
