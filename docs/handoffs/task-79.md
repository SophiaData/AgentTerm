# Task 79：跨项目多槽主任务产品化交接

- 负责人：高廷凯 / daemon76_scheduler_flash
- 工作树：任务 79 独立 worktree（文档不记录本机绝对路径）
- 分支：`feat/task79-multislot-product-20261231`
- 基线：`origin/main` `49efac801726f67c68db26b49bb440938051eaa1`（PR #261 合并提交）
- 主线质量门禁：Project quality run `52960253204` 已通过（`changes`、`frontend`、`rust-windows` 成功，macOS skipped）
- 约束：不合并、不发布、不 force push；本机不执行测试、构建、安装、lint、格式或打包，完整验证只走独立 PR 的 GitHub Actions；不新建子代理；不修改其他 checkout 或已弃用的旧源码目录。
- 证据权威：本文件是任务 79 精确实现修复清单、精确代码 SHA/run ID、Windows 矩阵证据、文档 head 边界和本机误操作披露的唯一仓库权威；其它文档只保留职责内摘要并链接本文件。

## 目标

把已合入的多槽核心完成到“主任务容量 1..=64 完整可用”，覆盖容量设置、跨项目并行、主任务准入、运行态、释放、队列、workflow/automation、Teambition 预留、旧式派发和团队接力。所有主任务路径必须共享同一个跨进程账本上限，不能再依赖单 active 的 `snapshot()`、`while_unoccupied()`、全局单个 `DispatchRuntime.active` 或独立 workflow 布尔 / `max_workers`。

## 范围

### 1. 共享主任务账本

`crates/agentterm-core/src/task_ledger/mod.rs`

- v3 容量、revision / generation、多槽和 FIFO 继续作为唯一主账本来源。
- 所有长期存活的操作使用当前 revision，并精确匹配 task / project / owner / generation；其他槽发生变化导致旧 revision stale 时，重新读取当前 revision 后精确重试。
- 收口仍允许 `None` project ID 的精确接口，避免多个项目错配槽位。
- 清理只适用于单 active 的 `snapshot()` 和 active 或 queue 非空即拒绝的 `while_unoccupied()` 调用，不能把它们继续留在主任务准入路径。

### 2. Daemon 容量 RPC 与 workflow 准入

`crates/agenttermd/src/rpc/workflow.rs`、`board.rs`、`mod.rs`

- 本机 daemon RPC 提供容量读取和 CAS 调整，返回容量、revision、active 数与队列数；输入只接受 `1..=64` 和已知 revision。
- 本地桌面 Tauri command 只转发这些 RPC，不接受任意账本路径或 owner；远程 / 移动白名单保持不扩大。
- workflow dispatch、promote、parallel dispatch 不再调用 `while_unoccupied()`。
- `max_workers` 与运行态容量统一从主账本读取，删除独立默认值作为主任务准入依据。
- regular workflow run 占用一个主任务槽；既有的 parallel workflow group 继续把两项分工作为一个主任务槽。
- pause、resume、fail、abandon、finalize 以及 workflow results / parallel group 收尾路径逐条确认只释放目标票据，不能影响其他槽。

### 3. 桌面工作台状态与命令

`src-tauri/src/task_commands/state.rs`、`commands.rs`、`queue.rs`、`model.rs`

- `WorkbenchView` 返回完整 active 槽摘要、容量、revision、队列数，以及明确选中的任务详情；不能继续用单个 `active` / `document` / `recovery` / `dispatch_active` 表示全部状态。
- 每个 mutation 携带精确 task / project / owner / generation / revision，不按“当前唯一 active”推断目标。
- 队列晋升保持 FIFO，容量增加或槽位释放后不自动提升；只允许用户每次显式提升一项。
- 工作台提供不依赖项目或会话的容量入口；提交成功后重新读取后端，不做乐观更新。冲突、容量低于 active 数或账本不可用时保留原显示并展示后端原因。
- Teambition 预留和 source plan 检查保留来源任务与写者租约冲突检查，去掉“存在任一 workflow 即全局阻断”的单槽假设，由共享账本裁决容量与队列。

### 4. 受控派发运行态

`src-tauri/src/task_dispatch.rs`

- `DispatchRuntime` 从全局单个 active 改为按任务键登记运行控制，允许不同任务并行，阻止同一任务并发生成第二个派发。
- 取消、释放、恢复、外部回执、人工核实、查询证据、排障报告、Teambition 预留、受控停止、团队派发和 handoff 均按目标任务匹配运行态，不再因其他任务正在运行而拒绝。
- 停止操作支持停止指定任务与停止全部任务；每个停止只影响匹配的任务 / generation。

### 5. Task relay / 团队接力

`src-tauri/src/task_relay/{runner,recovery,team,model}.rs`

- `Ticket` 增加 `project_id`，与 task / owner / generation / revision 一起提供完整槽位身份。
- runner、recovery、team 改用精确 active / phase / recovery 快照或精确操作，移除多 active 下必然失败的 `ledger.snapshot()`。
- 阶段更新、失败恢复、team 下一步和恢复接回只作用于目标票据；旧票据或 PID 复用继续失败关闭。

### 6. Workflow / automation

`crates/agentterm-core/src/automation_store/workflow_runs.rs`、`repository/source.rs`、`repository/snapshot.rs`

- `dispatch_workflow_with_limit`、`promote_workflow`、`dispatch_parallel_workflow`、`resume_workflow` 通过共享主账本申请 / 释放容量，不再依赖旧的全局 workflow 布尔或独立 `max_workers` 准入。
- workflow 准入检查不再表达“存在任一 workflow 就全局占用”。
- 桌面主任务 FIFO 与 workflow SQLite 队列的跨路径 FIFO 必须统一，不能让两套互不可见的队列在槽位释放后互相插队。
- `scheduled_tasks/autopilot_dispatch.rs` 通过 `WORKFLOW_DISPATCH` 继承 workflow 路径修复；受管 workflow / Autopilot 走主账本，普通自由文本定时任务与手动终端按非主任务边界处理，不能静默遗漏。

### 7. 前台工作台

`src/workbenchState.ts`、`TaskWorkbench.tsx`、`TaskCard.tsx`、`QueueList.tsx` 及测试

- 展示完整 active 列表，支持明确选中任务，并为选中任务展示独立文档、恢复和派发状态。
- 保留任务历史与队列区域。
- 显示容量、active 数、队列数和 revision；容量输入限制为 `1..=64`，不依赖项目或会话。
- 提交容量后从后端回读；失败时保留原值并显示后端原因。
- 不自动提升队列，不自动派发；所有会改变状态的提交都以服务端回读结果为准。

### 8. Windows 安装态验证

`scripts/check-native-file-reference.ps1`、`scripts/check-native-codex.py`、`.github/workflows/packages.yml`

- 探针不再硬编码 v3 容量必须为 1或恰好一个 active slot，改为解析并校验多槽。
- 真实安装态 harness 覆盖：无项目 / 会话依赖地把容量设为 2、读回容量 / revision / active / 队列、拒绝 0 与 65、拒绝低于 active 数、重启后容量仍为 2。
- 在可行范围内用两个项目验证并行运行、不同任务互不阻塞，以及容量增加或槽位释放后不自动提升。
- 验证必须走产品入口和安装态，不能只测纯函数。

## 全局准入与运行态盘点

- **核心账本 `task_ledger`**：任务前在 `snapshot()` 多 active 时返回 `MultipleActiveTasks`，`while_unoccupied()` 要求 active 与队列全空；现已改为当前 revision 加精确 task / project / owner / generation 操作。
- **桌面工作台 `task_commands`**：任务前只暴露单个 active/document/recovery，多 active 会丢失状态；现返回完整 active 列表、明确选中项、容量与队列摘要，所有 mutation 使用精确票据。
- **受控派发 `task_dispatch`**：任务前为全局单个 active，任一运行态会阻断其他任务；现已按任务键登记，不同任务可在容量内并行、同一任务互斥，并按目标精确停止。
- **Relay / 团队接力**：任务前 `Ticket` 缺少 `project_id` 且多处调用 `snapshot()`；现使用带项目身份的精确票据与快照，旧票据继续失败关闭。
- **Queue / Teambition**：任务前主任务与 workflow 两个队列互不可见，并依赖全局占用布尔值阻断来源；现统一共享账本准入与 FIFO，保留来源状态、执行占用、写者租约、依赖终审和当前任务并行组检查。
- **Workflow / automation**：任务前使用独立计数、`max_workers` 和互斥空账本假设；现 regular run 与 parallel group 各通过共享账本占槽，SQLite 队列只保存投影载荷。
- **Daemon RPC / board**：任务前 `BoardService.max_concurrent_workers` 与单独运行上限并存；现主账本容量为唯一来源，新增本机容量读取与 CAS RPC，不扩大远程或移动白名单。
- **旧式派发 / handoff**：任务前全局 `runtime.is_some()` 会阻断无关任务；现按目标任务匹配，允许容量内并行。
- **前台**：任务前只有单 active、单文档与无容量入口；现提供多 active 选择、独立详情、容量设置、两步队首晋升与权威回读。
- **安装态探针**：任务前硬编码容量 1 和唯一 active；现解析多槽并覆盖容量边界、重启持久化、双项目并行和显式队列晋升。

## 设计边界与裁决

1. 主账本是唯一容量、FIFO 和 active 槽来源；daemon SQLite workflow 不再拥有独立主任务上限。
2. 本地 daemon RPC 提供容量读取和 CAS 调整；Tauri command 只转发，不接受任意路径或 owner；远程 / 移动不暴露。
3. `WorkbenchView` 返回完整 active 槽摘要、容量 / 队列数以及明确选中的任务详情；所有 mutation 使用精确 task / project / owner / generation / revision。
4. `DispatchRuntime` 按任务键登记运行控制，允许多个不同任务运行；释放、停止、恢复只匹配目标票据。
5. Workflow regular run 和 parallel group 通过共享账本占槽，释放点必须逐条枚举并验证；不能再用 `while_unoccupied()` 或仅检查 SQLite 计数。
6. 队列非空不能绕过 FIFO；容量增加或释放槽不自动提升，只允许用户每次显式提升一项。
7. 同项目真实写冲突继续由 Worktree / 写者租约阻止；主账本容量只控制不同任务的全局槽位。
8. 手动终端、外部作业和普通自由文本定时任务不进入主任务账本；受管 workflow / Autopilot 走共享账本。
9. 容量提交只接受 1..=64 和已知 revision，成功后回读后端，不做乐观更新；冲突、低于 active 数或账本不可用时保留原显示并展示后端原因。

## 已闭合的高优先风险

1. **跨路径 FIFO 未闭合**：桌面主任务 FIFO 在主账本中，workflow 仍有 `workflow_queue` SQLite 队列表。仅把容量计数相加不能避免两套队列互相绕过。实现必须统一队列来源或让主账本持有 workflow 队列，不能静默声称兼容。
2. **释放点容易误伤**：workflow 的 pause / resume / fail / abandon / finalize、parallel group 收尾、cancel / release 和恢复路径可能在旧 generation 上迟到完成。所有释放必须用精确票据；迟到调用失败关闭。
3. **revision stale 与会话并发**：其他槽变化会令旧 revision stale。长生命周期任务需要重新读取当前 revision 后精确重试，不能回退到 `snapshot()`。
4. **旧数据兼容**：旧 Ticket、队列项和 workflow run 可能没有 `project_id`。没有合法项目身份的旧票据不能猜项目，应以失败关闭或迁移审计处理，并保留可读诊断。
5. **Windows 真实安装态覆盖不足**：现有探针只适配单槽。必须通过实际安装包入口验证多槽和重启持久化；纯函数单测不能替代安装态结果。

以上风险已在本分支闭合：workflow 队列与桌面 FIFO 均以主任务账本 v3 为唯一来源，release 使用精确票据，长生命周期调用改用当前 revision，`DispatchRuntime` 按任务键登记，Windows 探针已通过真实安装态入口覆盖双项目占槽、显式队列晋升、重启容量持久化、双会话并行派发与团队 barrier。

## 核查结论

- daemon 容量 RPC 使用与既有本机桌面相同的认证与请求通道，仅提供读取与 revision CAS 调整；结果回到既有 `MainTaskCapacity` 结构，不新增远程或移动白名单。
- `DispatchRuntime` 的 `ActiveDispatch` 已全部携带 `task_id`、`project_id` 和 `generation`，按任务键登记；同一任务重复派发拒绝，不同项目任务可并行。
- 生产主任务准入路径中不再使用账本 `snapshot()` 或 `while_unoccupied()`；`task_relay`、workflow、桌面工作台和容量入口均读取或精确操作当前 revision。
- 工作流队列投影、普通桌面队列项与来源任务共用主账本队列；普通队列入口按 `trim` 后拒绝 `workflow:` 和工作流入口身份，工作流队首只能经工作流入口显式晋升。
- Teambition 来源预留后端不再按全局 `queue_pending`、`parallel_occupied` 或 `managed_occupied` 拒绝；`BoardSnapshot`、Rust/TS 类型和前端已删除 `workflowAdmission` 旧协议字段，避免两套准入口径并存。
- Windows 安装态探针在同一已安装 app 内启动两个项目的 CLI 会话和任务，通过真实 loopback 团队 fixture 的双 planner barrier 证明两个 `dispatch_active` 同时存在、账本两个槽同时运行、两路文档独立推进；释放后 FIFO 不自动提升，用户显式补全并晋升恰好一项。
- 项目/来源写冲突继续由 Worktree 写者租约和来源任务占用检查阻断；容量只裁决跨任务主槽，不替代同项目写冲突检查。
- 排队来源会话是可选字段；显式提供时必须存在并属于目标项目，前端只在与目标项目精确匹配时传入当前会话，后端继续拒绝不存在或跨项目的来源会话。

## 验收

- 容量可在无项目 / 会话依赖的工作台入口设置并回读；`0`、`65`、未知 revision 和低于 active 数均被拒绝并展示后端原因。
- 容量 2 时，两个不同项目任务可同时运行；第三个不同任务按 FIFO 排队，不自动提升；容量增加或槽位释放后仍需用户显式提升一项。
- 同一任务不能并发；取消 / 停止 / 恢复 / 回执 / Teambition 预留 / 团队接力只影响目标票据，其他槽继续运行。
- 主任务、workflow、parallel group、Autopilot 受管路径共享同一容量和统一 FIFO；不存在独立 `max_workers` 或任一 workflow 即全局阻断。
- 安装态重启后容量保持；探针解析多槽并完成真实 UI / daemon / 持久化验收。
- 独立 PR 的 GitHub Actions `Project quality` 与仅 Windows `Build packages` 必须在精确 head 上通过；不通过时读取精确 job 日志修复，不放宽断言。

## 最终实现与验证状态

- 共享核心：`task_ledger` v3 为唯一容量、FIFO 和 active 来源；daemon 新增 `mainTask.capacity` / `mainTask.setCapacity` 本机 RPC；workflow regular run 与 parallel group 经主账本占槽和精确释放，SQLite 队列只保存投影载荷。
- 桌面：`WorkbenchView` 返回完整 active 列表、容量、队列数、选中任务和详情；容量表单接受 `1..=64`、支持 `noValidate` 0/65 禁入、失败回读；不同项目可同时 active，选中任务文档与派发状态互不串扰。
- 前端队列与来源：队列项携带真实 `projectId`；“补全计划并预留”先进入队首表单，用户显式提交后才调用 `prepare_and_promote_next_queued_workbench_task`；工作流投影和来源任务不能走普通晋升；Teambition 来源在满槽或队列非空时明确阻止，不使用普通 `queued-*` 保留来源身份；后端保留来源状态、执行占用、写者租约和依赖终审检查；当前任务自身 parallel group 仍阻断来源计划，其他项目的 workflow 占槽不再误阻断。
- 多槽并发修复：团队内部 phase 使用 `advance_phase_exact(project_id, task_id, generation, expected_phase, next_phase)` 精确 CAS，其他槽变化不会误伤或阻断目标槽；dispatch 按选中 task / project / generation 的精确槽激活，不再依赖其他槽推进后的全局 revision；账本 phase 与共享快照对 `LockUnavailable` 做有界重试；工作台选中任务仅对同一 task / project / owner / generation 的普通 phase 变化做有界重试，任务身份或 generation 变化立即拒绝。
- UI 摘要与真实点击：主任务容量摘要的 `aria-label` 包含完整 active 占用、容量、队列数与 revision。Windows 安装态探针通过真实前景、非离屏坐标点击验证 FIFO 取消确认（`确认取消排队`）、`关联当前会话`、精确 launcher（`Claude Code 打开原生 CLI` / `Codex 打开原生 CLI`）与派发按钮，并保留 `Wait-SessionTabs 2` 硬断言。探针读取 ledger 时仅对文件锁 `IOException` 做 20×50ms 有界重试。
- Windows 安装态矩阵：`windows-data-workbench` 使用 `cli: [claude, codex]`、`max-parallel: 1`、`fail-fast: false`。每个 CLI 使用独立 fresh GitHub hosted runner，安装两份官方 CLI 后由 `AGENTTERM_DESKTOP_DATA_CLI` 只验证对应矩阵项，保留双项目并发、两独立 session、10 秒静置、现有超时和全部业务断言。
- Windows 安装态覆盖：`scripts/check-native-file-reference.ps1` 作为已安装 app 产品入口，验证容量 0/65、低于 active 数、2 项目同时占槽、两个 FIFO 项、容量调整不自动提升、两个独立会话并行派发且同时显示“派发中”、双 planner 在 loopback fixture barrier 同时到达后分别推进、来源任务人工完成、第二项目任务人工结束、槽位释放不自动提升、显式晋升恰好一项、重启后容量保持 2。`scripts/check-native-codex.py` 逐任务校验团队调用、账本阶段、文档事件和人工决定绑定。
- 静态复读（不作为运行验证证据）：`ActiveDispatch` 全部构造带 `project_id`；生产主任务路径无账本 `snapshot()` / `while_unoccupied()`；`QueueItemView` 与 TS 队列 fixture 带 `projectId`；`QueueList` 下拉对 `project`/`project-two` 使用精确匹配；Python/PowerShell 探针分支与断言已复读。
- 精确代码 head 验证：`7a008b3a24f9a5b7007d28dc11a270650e15840c` 的 [Project quality run `53134544234`](https://github.com/SophiaData/AgentTerm/actions/runs/53134544234) 通过（`changes`、`frontend`、`rust-windows` 成功，`quality (macos-latest)` 跳过）。同 head 的仅 Windows [Build packages run `53135675041`](https://github.com/SophiaData/AgentTerm/actions/runs/53135675041) 通过，`desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench (claude)`、`windows-data-workbench (codex)` 全部成功，`tui`、`publish-prerelease`、`publish-npm` 与 macOS 作业跳过。未发布 npm 或 Release，PR #262 已合入 `main`（合并提交 `84b6868fc526c9dff21ac0cd4d42c755d9eaedd8`）。
- 文档 head 边界：每次文档回填都会产生新的 PR head，并由后续 CI 再次验证；本文件不预写尚未产生的文档 head 结果。
- 本机限制与误操作披露：本机未运行 `cargo`、npm、测试、构建、安装、lint、格式、打包或其它检查。执行过程中曾两次误运行只读 `git diff --check`，两次均无输出，且均不作为验证证据。
