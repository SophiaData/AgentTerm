# 主任务账本多槽与容量核心（任务 78）

- 状态：[PR #261](https://github.com/SophiaData/AgentTerm/pull/261) 已创建、未合并、未发布；核心 API、持久化格式、兼容迁移、回归与文档已完成，精确代码 head 的 Project quality 与 Windows Build packages 均已通过；不开放桌面或 daemon 配置入口。
- 负责人：执行代理负责隔离 worktree 实现、测试源码、文档、提交、推送与验证证据回填；主会话负责规划、只读审查与合并决策。
- 分支与基线：`feat/task78-ledger-multislot-20261231`，基于 `origin/main` `a7530c2498d6340511549f2b380f3b5c66d3a7f7`。
- 工作树：`E:\AgentTerm-task78-ledger-multislot-20261231`，不修改其他 checkout 或已弃用 `E:\AgentTerm\source`。
- 修改前备份：`backups/task78-ledger-multislot-20261231/`，不提交。
- 验证方式：本机不运行测试、构建、安装、lint、格式或检查（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。

## 本片范围

1. 将全局主任务账本从单 `active` 改为有界多 active 核心状态；默认 `max_active_main_tasks = 1`，允许持久化配置为 `1..=64`。
2. 容量调整与所有账本操作共用既有跨进程 guard/data 文件锁；容量调整使用账本 revision CAS 原子生效，新容量低于当前 active 数时拒绝，不改写原文件。
3. 领取、阶段更新、恢复、完成/取消/人工结束释放与 FIFO 队列提升都在同一跨进程锁内按精确 `task_id`、`project_id`、`owner_id`、每槽 `generation` 和账本 revision 匹配；旧票据、错误项目、过期代次或过期 revision 不得影响其他 active。
4. FIFO 队列只能显式提升，有空槽且当前 active 数低于容量时每次只提升一项；队列非空时普通领取不得绕过 FIFO。
5. 完成、取消和人工结束只释放精确槽；其他 active、队列和容量保持原状。释放后不自动提升队列。
6. 账本允许同一项目同时存在多个任务，不新增每项目配额；同一项目多任务是否可执行仍由既有 Worktree/写者租约和上层准入约束决定。
7. 新建账本使用 v3 格式并默认容量 1；兼容读取现有 v1/v2 账本且读取不写文件，首次真实写入时在锁内安全迁移到 v3，旧数据容量按 1 解释。
8. 未知版本、损坏记录、校验和错误、非法容量、容量小于 active 数、重复任务/槽身份和非法状态转换继续 fail-closed，不静默重置或截断修复。
9. 保留 journal 中断恢复、接近 8 MiB 时的归档压缩、`sync_all` 与写入前锁校验，并覆盖 v3 多槽状态在压缩和崩溃边界中的恢复。
10. 现有核心调用方在默认容量 1 下保持原有单 active 行为；新增核心 API 与回归证明 N>1 可用。

## 非范围

- 不实现桌面、WebView 或 daemon UI 的容量配置入口，不开放 `N>1` 产品文案或用户操作。
- 不新增每项目任务配额，不替代 Worktree 写者租约、工作流准入或外部执行权限。
- 不自动提升队列、不新增自动派发、不修改任务完成/恢复/人工决定门禁。
- 不重跑或修改任务 77 的 Windows 安装态 Codex 验收探针。

## 已实现行为

1. `crates/agentterm-core/src/task_ledger/mod.rs` 将 `LedgerState` 改为有界 `active: Vec<ActiveTaskSlot>`，新增 `ActiveTaskSlot`、`DEFAULT_MAX_ACTIVE_MAIN_TASKS = 1`、`MAX_ACTIVE_MAIN_TASKS = 64`、`full_snapshot`、`max_active_main_tasks`、`set_max_active_main_tasks` 和精确槽查询/操作接口。默认单槽调用方保持兼容；多 active 时旧 `snapshot()` 返回 `MultipleActiveTasks`，避免把多槽状态误报为单槽。
2. 容量调整、领取、队列变更、阶段更新、恢复、取消、完成/人工结束释放和队列提升共用固定 guard 文件锁及数据文件锁；容量调整按账本 revision CAS，校验 `1..=64` 且不得低于当前 active 数，同值返回不追加记录。容量变化不得同时改动 active、队列或 generation。
3. 每个 active 槽保存独立 generation。阶段更新、恢复、取消、完成/人工结束释放以及只读 active 查询均提供精确 `project_id`/`task_id`/`owner_id`/generation/revision 路径；错误项目、旧 owner、旧 generation、旧 revision 和其他槽变化均使当前票据失败，不误伤目标之外的槽。
4. FIFO 队列只在 `active.len() < max_active_main_tasks` 时由 `promote_next` 每次显式提升一项；队列非空时普通 `claim` 返回 `QueuePending`。取消、完成、人工结束与恢复释放只删除精确槽，不自动提升，其他 active 槽、队列和容量保持不变；同一项目允许同时存在多个核心 active 槽。
5. v3 记录持久化 revision、generation、容量、active 槽数组与队列；保留 v1/v2 解码。普通读取不改写账本，首次真实写入在 guard/data 锁内归档迁移为 v3，空 legacy/v2 账本迁移时不写入 revision 0 的非法记录。未知版本、损坏、非法容量、容量小于 active、重复任务或槽 generation、非法状态转换和部分追加继续失败关闭，不修复原件。
6. 写路径继续支持接近 8 MiB 时的归档压缩；多槽压缩、journal 中断恢复与故障注入保留全部 active、队列和容量。恢复 `with_locked_without_compaction`：`with_queue_front` 回调可创建任务文档但不改变账本，且不触发迁移或压缩；`promote_next` 保持先完成文档校验、再追加账本状态并通知的顺序，不在 v3 接近上限时提前压缩。
7. `crates/agentterm-core/src/task_ledger/codec.rs` 的状态校验覆盖容量范围、active 数不超过容量、槽 generation 非零/唯一/不高于账本 generation、任务与项目身份、队列与 active 去重；状态转换只允许容量单独变化、增加一个 Reserved 槽、删除一个可释放槽、单槽合法阶段/恢复更新或只修改队列。

## 回归源码范围

- 容量默认值、持久化、revision CAS、0/65 非法输入、容量低于 active 拒绝、同值无写入、同项目多任务与多 active 旧快照失败关闭。
- 精确票据隔离；错误项目/owner/generation/revision 不写文件；精确完成释放、取消释放与 `with_owned_active_task_exact`；释放单个槽后其他槽、队列和容量保持不变。
- 容量 2 下 FIFO 队列非空禁止普通领取、每次晋升一项、满槽拒绝、释放后继续晋升下一项与 generation 递增。
- 真实子进程并发领取容量 3 不突破上限；PID 复用继续阻断恢复，精确恢复只改目标槽；默认单槽进程并发回归保留。
- v1/v2 只读兼容且读取字节不变、首次真实写入迁移 v3；非法 v3 容量/槽身份与多槽部分追加失败关闭且原件不变。
- 单槽与多槽 8 MiB 归档压缩、重启读取、中断压缩恢复和精确释放追加故障注入。

## 首轮真实 CI 与探针适配

- 精确代码 head `a9812b7e378b674ab50a0ff9221b6fbe17c1cde4` 的 [Project quality run `52950659277`](https://github.com/SophiaData/AgentTerm/actions/runs/52950659277) 通过：`changes`、`frontend`、`rust-windows` 成功，`quality (macos-latest)` 按暂停策略跳过。
- 同 head 的仅 Windows [Build packages run `52951971252`](https://github.com/SophiaData/AgentTerm/actions/runs/52951971252) 中，`desktop (windows-latest)` 与 `windows-codex-reference` 成功，`tui`、`publish-prerelease`、`publish-npm` 跳过；`windows-data-workbench`（job `163951184148`）失败。
- 失败原因是既有 Windows 安装态探针仍按 v2 的 8 列格式读取账本 `fields[2]` 作为 phase；v3 第 3 列已是 generation，实际值为 `2`，被误报为未停留在 `waitingInput`。`scripts/check-native-codex.py` 的 `check_task_documents` 与失败诊断同样依赖旧 8 列格式。
- 本次仅适配探针账本解析：`scripts/check-native-file-reference.ps1` 按 v3 的 7 列记录读取 `active=fields[4]`，在默认容量 1 下强制恰好一个 active 槽并校验 `phase=waitingInput`；`scripts/check-native-codex.py` 兼容 v3 7 列（`revision=fields[1]`、`active=fields[4]`、唯一 active 槽的 phase 与 hex task_id）和旧 v2 8 列，未知版本、空槽、多 active、非法阶段或坏格式均失败关闭。业务断言与任务 77 只读发现逻辑未改。
- 精确代码 head `f434bd7ef786d95f82e516dc26dad365051599a1` 的 [Project quality run `52954909234`](https://github.com/SophiaData/AgentTerm/actions/runs/52954909234) 通过：`changes`、`frontend`、`rust-windows` 成功，`quality (macos-latest)` 按暂停策略跳过。
- 同 head 的仅 Windows [Build packages run `52956297515`](https://github.com/SophiaData/AgentTerm/actions/runs/52956297515) 完整通过：`desktop (windows-latest)`（job `163958026190`）、`windows-codex-reference`（job `163962558748`）与 `windows-data-workbench`（job `163965019755`）成功；`tui`（job `163958028477`）、`publish-prerelease`（job `163966505299`）与 `publish-npm`（job `163966504615`）按参数跳过。此前失败的安装态 native project-file reference 探针已通过，未放宽业务断言或状态门禁。

## 验收

- 核心 API 可读取当前容量、在 CAS 下调整容量，并在真实多槽状态下完成领取、阶段更新、恢复、精确释放、队列提升与重开读取。
- 默认容量 1 下，现有单槽领取、排队、恢复、释放、journal 压缩与校验和测试语义保持不变。
- 多槽测试覆盖：同项目多任务、容量 1..64 边界、低于 active 数拒绝、容量 CAS、每槽 generation、错误项目/owner/旧 revision/旧 generation 不误伤其他槽、FIFO 每次只提升一项、满槽拒绝。
- 跨进程并发测试证明多进程不会突破容量上限，且只产生合法不同 generation 的 active 槽。
- PID 复用仍保守阻断恢复；恢复或释放只作用于精确槽，其他槽保持不变。
- v1/v2 账本只读兼容，读取不迁移；首次真实写入后变为 v3，保留 active、queue 与默认容量 1；未知/损坏/非法容量不修复原件。
- 多槽 journal 压缩、重启恢复、部分追加损坏与故障注入路径保持失败关闭且不丢其他 active。
- 文档只描述已实现的核心能力和默认 1 产品边界，不把 N>1 写成已开放用户能力。

## 待核实项

- 精确代码 head `f434bd7ef786d95f82e516dc26dad365051599a1` 的 Project quality 与完整 Windows Build packages 已通过；文档回填提交后的最终 PR head 与对应验证记录以 [PR #261](https://github.com/SophiaData/AgentTerm/pull/261) 描述为准。
- 桌面/daemon 容量配置入口、`N>1` 用户文案、Worktree/写者租约联动与真实产品多任务验收留给后续任务。
- 手动终端不受账本控制，本任务不宣称所有应用外 CLI 已进入多槽调度。
- macOS arm64 验证保持暂停；本任务不新增 macOS 专属实现。
