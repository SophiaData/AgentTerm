# Testing policy

## 2027-01-02 · GitHub Issue 只读接入与来源绑定（任务 85）

- Rust 进程回归通过同测试二进制 `#[ignore]` helper 作为注入的 `gh`，使用真实无 shell 可执行入口在 Windows/macOS 验证固定 `api --method GET --hostname github.com` 参数、请求仓库大小写规范化后的规范响应、超时、2 MiB stdout 溢出、认证、限流、网络、不存在、畸形响应和 Pull Request 拒绝；helper 对方法、host、URL、路径、额外参数或任意参数偏差立即失败，不依赖用户真实 `gh`，也不使用 `.py` 或 `.cmd` 包装器。
- Rust 来源与命令回归覆盖：严格引用解析拒绝 URL、query、fragment、userinfo、路径注入、前导零与越界编号；响应从 `repository_url` 解析响应规范大小写，对请求仓库仅做 ASCII 大小写不敏感核对，再核对规范 `url`/`html_url`；标题/正文/标签/人员处理控制字符、隐藏与双向字符、危险链接和明显凭据样式；内容摘要随标题或仓库变化而变化，固定 `host + node_id` 任务 ID 保持不变；旧 Teambition 来源夹具加载后重新序列化字段顺序与字节完全一致、来源哈希不变。
- Rust 账本回归覆盖预览不写账本或文档、确认前重新 GET 并因摘要变化在进入锁前拒绝、陈旧 revision、同 Issue 已占用、GitHub 来源专用 ID 不得走普通占用或队列、文档落盘失败精确回滚本次未派发占用、回滚失败保留可发现且可取消的占用，以及已有旧文档不会被覆盖或删除。
- 前端回归覆盖严格 GitHub URL/引用规范化与危险格式拒绝、只读预览不污染普通草稿、来源正文不自动进入目标/范围、字段修改重置显式确认、确认只传 reference、expected digest、expected ledger revision 与 PlanInput、内容变化错误可读、已绑定态阻断重复导入，以及任务卡与历史详情的共享只读来源展示和不自动生成外部链接。
- 本机按约定仅做源码阅读、编辑与 diff 审阅，未运行测试、构建、lint、格式、类型检查、打包或 `git diff --check`。完整验证只认精确 head 的 GitHub Actions；GitHub Issue 夹具与进程测试不访问真实 GitHub 账号、仓库、凭据或网络。

## 2027-01-02 · 安装态资源基线与成本可见验收（任务 84，PR #268）

- `scripts/resource_baseline.py` 以有界进程表和隔离目录扫描采样冷启动、空闲与执行阶段的工作台、daemon、Agent 及总计 RSS/累计 CPU、存储峰值/增长和退出残留。缺根、缺 daemon、父链断裂、启动时间倒置、PID/启动身份复用、指标不可读、命令或存储越界、退出残留均失败关闭；空闲未启动 Agent 明确记为 `unavailable/not_started`。
- `scripts/resource_baseline.py self-test` 纳入 `Project quality`，覆盖缺根、缺父链、身份错配、子早于父启动、命令输出超限、存储越界、退出残留失败、PID 复用及零样本不冒充成功；Rust `resource_usage` 同步补充异常启动时间与缺根/缺子进程回归。
- 观察样本：Windows `Build packages` run `53214712134`（commit `5c282aed087a10e3cc880e9d3908f9a25d4d32fd`，artifact `agentterm-resource-baseline-windows-latest`）冷启动 733 ms、空闲工作台/daemon RSS 364,728,320 / 15,740,928 B、执行工作台/daemon/Agent/总计 RSS 461,918,208 / 24,961,024 / 210,710,528 / 697,589,760 B，退出残留 0（12 身份，PID 复用 0）。macOS `Build packages` run `53218654816`（commit `7edbb12dfea4bb2c13f3d702fb1b5c5db242b3c3`，artifact `agentterm-resource-baseline-macos-15`）冷启动 1,548 ms、空闲工作台/daemon RSS 79,495,168 / 5,128,192 B、执行工作台/daemon/Agent/总计 RSS 79,446,016 / 5,472,256 / 201,195,520 / 280,985,600 B，真实 PTY 输出 2,797 B、退出码 0、退出残留 0（4 身份，PID 复用 0）。两份 artifact 不含原始输出正文、环境、路径或凭据。
- `scripts/resource-budgets.json` 已由观察样本冻结为 `calibrated` 上界：冷启动 +1 秒；每项 RSS 取 `max(向上取整 16 MiB, ceil(observed×1.15) 再向上对齐 16 MiB)`，确保至少 15% 余量；存储按小/大 profile 留到 4/32 MiB，日志/transcript 留 2 MiB；空闲 CPU 允许 0.25 CPU-s，执行中各组分别允许 0.5 CPU-s，不把 0 样本当固定上限；退出残留保持 0。计算方式与精确 run/commit 绑定记录在该文件 `derivation`。
- 观察 run 使用 `observe` 预算，只用于样本校准。预算冻结后，本次回填前的精确代码 head `7b0299c8ce75a8818d3b6401a30a34566aa82180` 已依次通过 `Project quality`、仅 Windows `Build packages` 与仅 macOS `Build packages`；两平台资源 artifact 均评估为 `pass/calibrated`、20 checks/0 failed、退出残留 0，且未命中原始 PTY、环境、路径或凭据。具体 run、artifact 与证据边界见[任务 84 交接](handoffs/task-84.md)；最终 PR head 的精确门禁以 [PR #268 当前 checks](https://github.com/SophiaData/AgentTerm/pull/268/checks) 为准。
- Windows PTY Job 回归夹具已去掉 PowerShell 冷启动链，改由当前测试二进制的 `#[ignore]` helper 原子写 PID 后休眠；原 Job 归属、root 退出后存活、Job 关闭后死亡断言和 20 秒阈值保持不变，未改生产 Job 逻辑。详见[任务 84 交接](handoffs/task-84.md)。
- 证据边界：仅覆盖 GitHub-hosted 隔离 runner 上的安装包、隔离目录、本地回环 fixture 与真实官方 Claude Code CLI。真实 Apple Silicon 设备、Windows 真实用户桌面、长时运行、正式签名/公证/升级、真实在线模型账号和生产数据仍需单独验收。

## 2027-01-01 · macOS arm64 GitHub Actions 产品验收恢复（任务 82，PR #266）

- 质量门修复覆盖 macOS Clippy `needless_return`、Unix 测试临时目录系统别名规范化、Windows `git worktree` 不接受 verbatim 临时路径前缀，以及 `daemon_adapter` 测试夹具使用宿主机平台绝对路径。生产路径不得经过符号链接或 Windows 重解析点的校验和既有负向测试均未放宽。
- `background_pty.rs` 的 Unix 进程组探测将 macOS 仅剩未回收僵尸进程时的 `EPERM` 视为进程组仍存在，继续等待 `ESRCH` 或 10 秒确认超时。初次 `SIGKILL` 失败、未知错误和超时仍失败关闭，`STOP_UNCONFIRMED` 的会话保留与禁止重复停止/输入/缩放语义未变。
- `scripts/check-mobile-https.py` 改用显式 OpenSSL 配置文件生成临时 CA，确保 macOS LibreSSL 也写入 `basicConstraints=critical,CA:TRUE`、`keyUsage=critical,keyCertSign,cRLSign` 与 `subjectKeyIdentifier=hash`。服务器证书继续携带 `DNS:localhost` SAN 与 CA 主体键标识，Python 继续使用 `ssl.create_default_context(cafile=...)` 严格校验证书链和主机名，未使用 `CERT_NONE` 或关闭主机名校验。
- 精确代码 head `56939529bfa92cd0ce7f8719e62baf105848558b` 的 [Project quality run `53166986196`](https://github.com/SophiaData/AgentTerm/actions/runs/53166986196) 全绿：`changes`、`frontend`、`rust-windows` 与 `quality (macos-latest)`（job `164640194541`）全部成功，macOS job 实际执行。
- macOS job 的 Rust 回归中 `agentterm` lib 为 `634 passed; 0 failed; 8 ignored`，`daemon_process_e2e` 为 `17 passed; 0 failed`，`background_pty_owns_tree_replay_input_stop_confirmation_and_restart_liveness` 明确通过。真实 Claude CLI steering/session resume 与移动 HTTPS 控制面验收通过，日志输出 `HTTPS: two isolated daemons, one admitted worker, reconnect verified, replay denied` 与 `Mobile HTTPS: verified TLS, bundled page, scoped approval, receipt and revocation`。
- 同 head 的仅 macOS [Build packages run `53168771521`](https://github.com/SophiaData/AgentTerm/actions/runs/53168771521) 全绿，上传 `darwin-aarch64-dmg`（7,673,976 字节）与 `agentterm-macos-arm64`（294,064 字节）产物。`desktop (macos-latest)`（job `164645817167`）覆盖 arm64 daemon、桌面安装包、内置 daemon、文件预览与真实 macOS CLI PTY 清理，日志确认 `WKWebView: rendered both bundled PDF pages and released the worker`、`Desktop started its bundled daemon` 与 `No surviving bundled daemon after native desktop exit`。`tui (macos-latest)`（job `164645817613`）成功。
- 打包 run 中 Windows、`windows-codex-reference`、`windows-data-workbench`、`publish-npm` 与 `publish-prerelease` 均按参数跳过，没有发布或生成正式 Release。仓库变量 `PAUSE_MACOS_QUALITY=false` 由主审另行恢复，不属于代码提交。
- [PR #266](https://github.com/SophiaData/AgentTerm/pull/266) 已合入 `main`（merge `8f02e5d8ce43e3990723a857000063d6827d7a1d`，最终 head `8be844c7bf11bac4921bb1bbc2ced33fe33bb520`），未发布。
- 本机未运行测试、构建、lint、格式、类型检查、安装或打包（包括 `git diff --check`）。已验证范围是 GitHub Actions 隔离 macOS arm64 runner 上的未签名预览包构建与产品验收，真实 Apple Silicon 用户设备、Developer ID 签名、公证、正式安装/升级和真实移动设备仍未验收。完整证据见[任务 82 交接](handoffs/task-82.md)。

## 2026-12-31 · 跨项目多槽主任务产品化（任务 79，PR #262）

- 主任务账本 v3 继续作为唯一容量、FIFO 与 active 来源；回归覆盖本机容量读取/CAS 调整、容量 0/65/低于 active 数拒绝、跨项目多 active、同一任务并发派发拒绝、精确停止/恢复/释放，以及容量增加或槽位释放后 FIFO 不自动提升。
- 受管 workflow regular run 与 parallel group 通过共享账本占槽并逐条精确释放，SQLite `workflow_queue` 只保存投影载荷；普通队列入口拒绝 `workflow:` 与 `teambition-plan:` 身份，工作流队首只能经工作流入口显式晋升。`DispatchRuntime` 按任务键登记，`ActiveDispatch` 与 relay/team 票据携带项目身份。
- `WorkbenchView` 返回完整 active 列表、容量、队列数、选中任务与独立详情；前端容量输入接受 1..=64，使用 `noValidate` 让 0/65 进入应用校验，提交后权威回读并在失败时保留原值。多 active 切换、满槽入队、队首两步补全晋升、来源满槽阻断和当前任务自身并行组阻断均有回归。
- Teambition 来源预留已移除 `source.rs` 中按全局 `queue_pending`、`parallel_occupied`、`managed_occupied` 拒绝的旧逻辑，保留 `Todo`、来源身份、`active_attempt_id`、任务与 worktree 写者租约及依赖终审检查。`BoardSnapshot`、Rust/TS 类型与前端详情不再提供或消费全局 `workflowAdmission`；其他项目的工作流占槽不阻断来源入口，容量与统一 FIFO 由共享主账本裁定。当前任务未释放并行组仍阻断同任务来源计划。
- 多槽并发与 UIA 回归覆盖：团队内部 phase、dispatch 选中槽、账本锁冲突重试、工作台选中任务 phase 变化与身份变化拒绝、主任务容量摘要 `aria-label`，以及 Windows 安装态 FIFO 确认、关联会话、精确 launcher、派发真实坐标点击和 `Wait-SessionTabs 2` 硬断言。
- Windows 安装态矩阵复用现有 `windows-data-workbench` job，以 `cli: [claude, codex]`、`max-parallel: 1`、`fail-fast: false` 串行运行。每个 CLI 使用独立 fresh GitHub hosted runner，避免同一 runner 复用 WebView 或 CLI 进程状态造成串扰；安装两份官方 CLI 后由 `AGENTTERM_DESKTOP_DATA_CLI` 只验证对应矩阵项，保留双项目并发、两独立 session、10 秒静置、现有超时和全部业务断言。真实安装包入口覆盖容量设置 0/65/低于 active 数拒绝、重启后容量仍为 2、两个不同项目任务同时占槽、同一安装 app 内两个 CLI 会话并行派发且同时显示“派发中”、loopback 团队 fixture 双 planner barrier 同时到达、两路分别推进到 `waitingInput`、来源任务人工确认完成、第二项目任务人工结束、释放两个槽后 FIFO 仍不自动提升、用户显式晋升恰好一项、清空队列并再次核对持久容量。
- 精确实现修复清单、精确代码 SHA、每条 CI run ID、矩阵证据、最终验证结果、文档 head 边界和本机执行披露统一记录在[任务 79 交接](handoffs/task-79.md)，本页不重复。
- 本机按约束不运行验证，完整验收只走 GitHub Actions，macOS 测试保持暂停。

## 2026-12-31 · 主任务账本多槽与容量核心（任务 78，PR #261）

- `capacity_defaults_persists_and_uses_revision_cas` 覆盖默认容量 1、持久化到 64、重开读取、revision CAS、0/65 非法输入、同值无写入及容量低于 active 时拒绝；同时确认同一项目可领取两个 active，多 active 的旧 `snapshot()` 返回 `MultipleActiveTasks`。
- `exact_slot_tickets_isolate_other_active_tasks` 覆盖精确 `active_snapshot_exact`、阶段更新、完成释放与取消释放；错误项目、错误 owner、旧 generation、旧 revision 均不写入账本，其他 active 槽、队列和容量保持不变。
- `multi_slot_queue_promotes_one_item_per_free_slot_without_bypass` 覆盖容量 2 下队列非空时普通领取返回 `QueuePending`、每次 `promote_next` 只提升一个队首、满槽返回 `Occupied`、释放单个槽后可继续提升第二项且 generation 递增。
- `multiple_processes_do_not_exceed_multi_slot_capacity` 通过真实子进程 helper 并发领取容量 3 的账本，确认成功数不超过容量、active 槽身份与 generation 唯一，并由父进程补满后拒绝额外领取；`pid_reuse_blocks_live_slot_and_exact_recovery_only_changes_target` 保留 PID 复用阻断并覆盖精确恢复只改目标槽。
- `legacy_queue_is_readable_and_migrates_on_first_write` 与 `v2_ledger_reads_without_rewrite_and_migrates_on_first_write` 确认 v1/v2 可读、读取字节不变，首次真实写入迁移为 v3 并保留 active、queue 与默认容量 1。
- `invalid_v3_capacity_and_slot_identity_fail_closed_without_rewrite` 覆盖非法容量、容量小于 active 数、重复任务/槽 generation；`partial_append_after_multi_slot_claims_fails_closed` 覆盖多槽部分追加损坏，均保持原件不修复。
- `multi_slot_journal_compaction_preserves_other_slots_and_queue`、`interrupted_compaction_restores_every_active_slot` 与 `exact_release_append_failure_preserves_other_slots` 覆盖多槽 journal 归档压缩、重启恢复和精确释放追加故障注入，确认其他 active 槽、队列、容量和 generation 不丢失。
- 已有默认容量 1 的领取、排队、恢复、释放、损坏和进程并发回归继续保留；新增 `repeated_running_phase_updates_preserve_other_slots_and_queue` 覆盖连续 `Running → Running` 更新与满槽下其他 active 槽、FIFO 队列和容量不变。本机未运行测试、构建、安装、lint、格式或检查（含 `git diff --check`），完整验证只走 GitHub Actions，macOS 保持暂停。
- 首轮精确代码 head `a9812b7e378b674ab50a0ff9221b6fbe17c1cde4` 的 [Project quality run `52950659277`](https://github.com/SophiaData/AgentTerm/actions/runs/52950659277) 已通过（`changes`、`frontend`、`rust-windows` 成功，`quality (macos-latest)` 跳过）。同 head 的仅 Windows [Build packages run `52951971252`](https://github.com/SophiaData/AgentTerm/actions/runs/52951971252) 中，`desktop (windows-latest)` 与 `windows-codex-reference` 成功，`tui` 与发布 job 跳过，但 `windows-data-workbench`（job `163951184148`）失败：既有安装态探针仍按 v2 的 8 列读取 `fields[2]` 为 phase，把 v3 第 3 列 generation `2` 误报成未处于 `waitingInput`。本次只将 `scripts/check-native-file-reference.ps1` 与 `scripts/check-native-codex.py` 的账本解析适配为 v3 7 列（`revision=fields[1]`、`active=fields[4]`、唯一 active 槽 phase 与 hex task_id），保留旧 v2 8 列读取，未知版本、空槽、多 active、非法阶段或坏格式失败关闭，未改业务断言与任务 77 只读发现逻辑。
- 精确代码 head `f434bd7ef786d95f82e516dc26dad365051599a1` 的 [Project quality run `52954909234`](https://github.com/SophiaData/AgentTerm/actions/runs/52954909234) 通过（`changes`、`frontend`、`rust-windows` 成功，`quality (macos-latest)` 跳过）。同 head 的仅 Windows [Build packages run `52956297515`](https://github.com/SophiaData/AgentTerm/actions/runs/52956297515) 完整通过：`desktop (windows-latest)`（job `163958026190`）、`windows-codex-reference`（job `163962558748`）与 `windows-data-workbench`（job `163965019755`）成功；`tui`（job `163958028477`）、`publish-prerelease`（job `163966505299`）与 `publish-npm`（job `163966504615`）按参数跳过。已修复的安装态 native project-file reference 探针通过，未放宽业务断言或状态门禁。

## 2026-12-31 · 外部会话只读发现（任务 77，待 PR 验证）

- 后端分类回归使用可注入进程快照与受管身份，不启动任何 Claude Code / Codex 进程：`excludes_local_acp_and_daemon_trees_including_cli_descendants` 确认本地 PTY、ACP、daemon 根与其 CLI 后代均归为 `agentTermManaged` 并排除；`reused_pid_does_not_hide_a_new_external_process_and_parent_failure_is_explicit`、`missing_managed_start_times_do_not_hide_a_possible_external_pid_reuse` 与 `managed_descendants_require_complete_nonreversed_start_times` 覆盖 PID 复用、根/后代启动时间缺失、后代启动时间倒置时不得误排除或隐藏外部进程；`missing_and_inverted_parent_times_fail_closed` 覆盖父进程缺失、父启动时间缺失和父晚于子的固定原因；`only_explicit_valid_identifiers_are_kept_and_conflicts_fail_closed` 覆盖 Claude/Codex 显式 ID、无显式 ID、冲突 ID 和 `resume --last` 不绑定；`unavailable_fields_use_fixed_reasons_without_guessing_terminal_or_history` 确认 cwd/启动时间/命令行/终端窗口会话均以固定原因不可发现，不把历史记录当存活证据；`stable_sort_and_refresh_drop_exited_processes` 与 `node_wrappers_need_exact_cli_package_evidence` 覆盖确定性排序、刷新不残留已退出 PID 以及只在精确包路径证据下识别 Node 包装；`macos_process_snapshot_is_available_and_keeps_managed_exclusions` 覆盖 macOS 可用快照与受管排除；`unsupported_platform_and_identity_failures_are_whole_snapshot_unavailable` 覆盖未实现平台与受管身份失败时整体失败关闭。
- 受管身份来源回归覆盖 `SessionManager::managed_process_identities` 汇总本地 PTY、ACP 与 daemon 根身份；本地/ACP 使用启动时记录的操作系统启动时间，daemon 使用 checkpoint PID 与不晚于会话创建时间的当前操作系统启动时间，并沿同一快照内父子链覆盖 CLI 后代。发现逻辑不调用外部命令，不读取 CLI 历史或 rollout 元数据，不序列化完整命令行、环境变量、终端输出、Cookie 或令牌。
- 前端回归 `ExternalSessionsDialog.test.tsx` 使用 mock Tauri `invoke`，确认打开即调用 `list_external_sessions`、显示固定不可发现原因、刷新后不残留已退出 PID，并且按钮集合只有“刷新/关闭”，不存在接管、输入、resume、停止或继续操作；`WorkspaceSidebar.test.tsx` 确认已有项目与会话状态下仍能从侧栏打开该只读入口。侧栏入口不受项目或运行会话条件控制，不新增 attach/接管命令。
- 本机未运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。CLI rollout 元数据读取/匹配当前未实现；真实 Windows Terminal、提权进程与线上真实 CLI 账号尚未在本机核实。

## 2027-01-01 · macOS 外部会话只读发现（任务 83，PR #267）

- `src-tauri/src/sessions/external_discovery.rs` 新增 macOS 平台分支，复用现有分类、受管排除与固定不可用原因逻辑，使用 `proc_listallpids`、`proc_pidinfo(PROC_PIDTBSDINFO/PROC_PIDVNODEPATHINFO)`、`proc_pidpath` 与 `sysctl(KERN_PROCARGS2)` 读取本机进程快照，不启动外部命令。
- 新增 `procargs_parser_reads_exact_argument_count`、`procargs_parser_rejects_truncated_or_non_utf8_input`、`procargs_parser_preserves_node_wrapper_evidence`、`vnode_path_conversion_handles_fixed_buffer_layout`、`managed_process_birth_matches_external_snapshot_start_time` 回归，并在 `macos_process_snapshot_is_available_and_keeps_managed_exclusions` 中覆盖 macOS 外部会话分类、显式 ID 和受管进程树排除。
- 本机仅做源码阅读、编辑和 diff 审查，未运行测试、构建、lint、格式或类型检查，未安装或打包；本地审查输出不作为验证证据。完整验证交由独立 PR 的 GitHub Actions。真实 Apple Silicon 设备与外部 CLI 字段可用性尚未核实。
- 精确代码 head `c31c41c689d4f561203546c7ab632c689cf8de7b` 的 [Project quality run `53178657356`](https://github.com/SophiaData/AgentTerm/actions/runs/53178657356) 全绿：`changes`、`frontend`、`rust-windows` 与 `quality (macos-latest)` 全部成功；macOS job 的 `agentterm` lib 为 `640 passed; 0 failed; 8 ignored`，新增启动时间一致性与 macOS 分类/受管排除回归通过，真实 macOS CLI steering/session resume 验收通过。
- 最终文档验证 head `dad922413fd290e7428268c780b9b57b947b04d7` 的 [Project quality run `53180890089`](https://github.com/SophiaData/AgentTerm/actions/runs/53180890089) 全绿，`quality (macos-latest)` 实际执行通过；该 head 相对精确代码 head 仅增加文档。
- 同 head 的仅 macOS [Build packages run `53182374068`](https://github.com/SophiaData/AgentTerm/actions/runs/53182374068) 最终全绿（attempt 2）：`desktop (macos-latest)` 与 `tui (macos-latest)` 均成功，Windows、npm 与发布 job 均 skipped。首次 `desktop (macos-latest)` 未分配到 runner、排队 15 分钟后被取消，同 run attempt 2 重跑成功；未修改代码、超时或断言，也未发布。
- [PR #267](https://github.com/SophiaData/AgentTerm/pull/267) 已合入 `main`（最终 head `f13321b95020f6ec9075f9f58cc2279e30bbebf8`，merge `9dd621bdeaac5de64af536423df16567fd109677`），未发布。

## 2026-12-31 · daemon 会话定时任务能力（任务 76，待 PR 验证）

- 能力协商与绑定回归：`crates/agenttermd/src/rpc/tests.rs` 与真实 daemon 子进程 E2E 同时确认 `AGENTTERM_BACKGROUND_PTY=0` 时不发布 `pty/direct`、`pty/scheduleToken`，默认启用时两者都发布，`/healthz` 与 RPC 能力一致；`daemon_adapter` 的 `schedule_token_capability_missing_revokes_binding_before_start` 确认缺少 `pty/scheduleToken` 时不调用任何 `pty/*`、不创建会话且刚签发令牌立即撤销，`daemon_start_without_schedule_token_does_not_require_schedule_token_capability` 确认旧式无令牌启动不要求新能力。内部调度绑定把 token 与 guard 合并为一个对象，`scheduleTaskAvailable` 从同一绑定推导，失败对象销毁自动撤销，成功后只移交同一守卫。
- daemon 协议回归：`background_pty` 单测覆盖缺省 `scheduleToken` 为 `None`、严格 64 位十六进制合法值与空值/63/65 位/非十六进制/空白非法值，非法错误固定为 `INVALID_PARAMS` 且不回显值；`rpc/background_pty` 确认缺省字段反序列化兼容；`rpc/tests` 与真实 daemon E2E 确认非法令牌及任意 `env` 映射均返回 `INVALID_PARAMS`。真实 helper 子进程以非 ignored 测试入口启动，fixture 仅在 `std::env::args()` 同时包含 `--exact`、`background_pty_schedule_env_fixture`、`--nocapture` 时继续，普通全量测试立即早退；等待超时输出最终快照状态与解码文本以便诊断，验证缺省时不继承真实令牌、合法 `scheduleToken` 只注入 `AGENTTERM_SCHEDULE_TOKEN`，且令牌不出现在 argv、启动响应、列表、快照或解码后的终端输出中。
- 桌面签发与配置回归：`daemon_adapter` 的 `daemon_live_start_reuses_schedule_bridge_args_and_reports_availability` 对 Claude、Codex、Agy 逐一核对启动前 `ScheduleMcp` 签发、`SessionBridge::command_args` 复用、Claude/Codex endpoint 与环境变量引用、Agy 共享配置及令牌不进入 argv；live 会话序列化 `scheduleTaskAvailable=true` 且不含令牌。`session_bridge_uses_http_mcp_for_every_supported_cli` 与 Agy 多会话回归继续核对共享配置和按会话引用计数。
- 生命周期与撤销回归：`schedule_token_capability_missing_revokes_binding_before_start`、`capability_missing_fails_without_starting_or_falling_back`、`initial_reset_required_fails_explicitly_and_stops_started_process`、`unconfirmed_start_cleanup_retains_a_discoverable_untrusted_session`、`fast_exit_before_subscribe_builds_a_finished_snapshot_session`、`stop_waits_for_queued_tail_output_and_exit_before_checkpointing_exited`、`explicit_stop_and_forget_revoke_schedule_for_retained_unconfirmed_sessions`、`exit_event_emits_final_output_then_exit_once` 与 `session_manager_stop_all_rejects_stop_failed_and_unknown_daemon_sessions` 覆盖启动失败、快速退出、确认/未确认清理、显式停止、`stop_all`、自然退出、`forget` 及保留失败态；任一路径都撤销令牌并使会话返回 `scheduleTaskAvailable=false`，停止未确认仍保留既有失败提示和后续停止/移除能力。`daemon_schedule_token_is_never_persisted_in_checkpoint` 确认 checkpoint 不含令牌、字段名或环境变量名；重附着 running/`StopFailed`/`Unknown` 回归明确 `scheduleTaskAvailable=false`。`multiple_agy_sessions_share_mcp_config_until_the_last_one_exits` 通过同一守卫重复撤销，确认共享配置只在最后一路撤销时清理。
- 前端回归：`SessionPanel.test.tsx` 确认重附着 daemon 会话显示“定时任务不可用”，其说明明确桌面重启不会恢复定时任务凭据并提示新建会话；已有“已重附着”“尾部回放缺口”“后台状态待核实”提示保持。
- 本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`）；完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。精确 head 结果待回填。

## 2026-12-31 · 默认后台 PTY 与安全退出（任务 75，待最终验证）

- 开关回归：`daemon_adapter` 与 `background_pty` 单测确认 `AGENTTERM_DESKTOP_DAEMON_PTY`、`AGENTTERM_BACKGROUND_PTY` 在未设置、空值、`1`、`true` 时启用，显式 `0`/`false` 关闭，非法值失败；`route_through_daemon` 仍排除 DSH 与未知工具。真实 daemon 子进程 E2E 以默认环境确认 `/healthz`、`/capabilities` 与 RPC 都发布 `pty/direct` 及 `pty/*`，并以 `AGENTTERM_BACKGROUND_PTY=0` 确认旧能力集合与 `METHOD_NOT_FOUND`。
- 重附着门禁回归：`daemon_reattach_gate_runs_reconciliation_by_default` 确认未设置环境时执行互斥重附着；显式 `0`/`false` 继续保留原 checkpoint、不配置通道且不联系 daemon，非法值失败。
- `SessionManager::stop_all` 回归覆盖本地 PTY、ACP 与 daemon 会话合并停止：`session_manager_stop_all_confirms_daemon_sessions_before_returning` 确认等待 daemon 最终退出事件后才成功；`session_manager_stop_all_only_skips_locally_exited_daemon_sessions` 确认仅本地已确认 `Exited` 可幂等跳过且不发送 `pty/stop`；`session_manager_stop_all_fails_closed_for_not_found_and_changed_daemon_id` 确认 `Running` 遇到 `NOT_FOUND`、`SESSION_EXITED` 或 daemonId 变化都列入失败，不以“已被淘汰”推断进程退出；`session_manager_stop_all_rejects_stop_failed_and_unknown_daemon_sessions` 确认 `StopFailed` 与 `Unknown` 即使收到 `NOT_FOUND` 也不能关闭成功。
- 退出状态机回归：`daemon_sidecar_stops_only_after_all_desktop_work_is_confirmed` 覆盖全部工作确认成功时完成清理、`ExitRequested` 失败时取消退出并显示错误、最终 `Exit` 失败时保留 daemon sidecar；只有 `stop_desktop_work` 成功后才停止受控任务、Scheduler、ticker、MCP 订阅并调用 `daemon_client::stop`。
- 托盘回归：菜单 ID 映射测试覆盖 `show-window`、`close-window`（兼容旧 `hide-window`）与 `quit-app`，文案固定为“显示 AgentTerm”“关闭窗口（会话继续运行）”“结束全部会话并退出”；关闭窗口处理继续只隐藏界面，不调用会话停止或 daemon 停止。
- Windows 原生链路在 `f6477e5` 的 `Build packages` run `52862631949` 连续失败两次。首次是已知的 Claude `did not open active model request`；第二次已通过 Claude、审批、隔离和关闭步骤，随后在重启恢复步骤报 `Expected 1 session tabs in the open session bar, found 0`。根因是 daemon `SessionInfo.projectPath` 在 Windows 保留 `\\?\` verbatim 前缀，而 daemon 历史使用去掉该前缀的项目根；`updates.rs` 的恢复 enrich 按精确字符串匹配失败后清空 `cliSessionId`，导致自动恢复不启动，`sessions/mod.rs::reserve_start` 也存在相同的精确路径比较。本次未改探针掩盖此失败。
- `c90145528012f804e81f9257570a7326f46921fc` 复用 `cli_history::normalize_comparable_path` 并新增 `sessions::equivalent_project_path`，修复恢复记录匹配、活跃历史覆盖判断与 `reserve_start` 历史匹配，新增 Windows verbatim 路径恢复和历史 enrich 回归；其 Project quality run `52865803307` 通过。随后仅 Windows `Build packages` run `52867094296` 中，先前失败的恢复步骤与 `desktop (windows-latest)` 已通过，但 `windows-codex-reference` 在首个 Codex 引用回复成功后，将随后额外 `/v1/responses` 记为 `codex-unexpected` 而失败（`responsesFirst=True, responsesSecond=False`）。
- 已核对 OpenAI Codex `rust-v0.180.0` 官方实现：TUI 会异步生成会话标题，请求带 `client_metadata["x-codex-turn-metadata"]` 中的 `thread_source=thread_title`、无工具、严格 `json_schema`（名称 `codex_output_schema`，`title` 字符串长度 1–36）及包含 `Generate a concise` 与 `User prompt:` 的标题提示词。这是官方自动标题请求，不是默认 daemon 路径回归。
- `988a53c4d82d4b05059561f4e684a2f0cf7a5a0c` 的夹具修复只在请求同时具备完整可信 `thread_title` 元数据、无工具、严格标题 schema 和标题提示词时返回最小 `{"title":"AgentTerm Codex fixture"}` SSE；缺少可信元数据、错误 `thread_source`、带工具、非严格 schema 或普通请求都继续拒绝，引用断言未放宽。新增 `tests/test_native_codex_fixture.py` 覆盖完整请求、省略工具、环境上下文前缀及关键负向漂移，并由 `scripts/run_contract_tests.py` 一并加载；其他额外 `/v1/responses` 仍进入 `codex-unexpected` 失败路径。
- `988a53c4d82d4b05059561f4e684a2f0cf7a5a0c` 的 Windows `Build packages` run `52870785489` 在标题夹具、引用和审批通过后，`windows-codex-reference --desktop-codex-recovery` 确定性失败：探针未显式关闭默认 daemon，仍硬断言强杀桌面后旧 Codex 退出。默认 daemon 保留后台会话是任务 75 设计，旧断言不改。`check_desktop_codex_recovery()` 现仅在自己的子进程 env 增加这一处 `AGENTTERM_DESKTOP_DAEMON_PTY=0`，把 legacy crash/retry 回归明确约束到本地 PTY opt-out 路径，并保留全部旧 Codex 退出、断开、显式确认和上下文断言；其他探针未改。
- `89caf96de91020d4bc76608328f9ad98ba181f9f` 的 Windows `Build packages` run `52872992896` 是已知 Claude timeout，不作为通过证据。本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`）；完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。本次修复提交后的精确 head CI 尚未运行，结果待主审安排并回填。

## 2026-12-30 · 桌面 daemon 会话重附着（任务 74，待 PR 验证）

- `daemon_checkpoint` 单元回归覆盖严格 schema 1 字段白名单、camelCase roundtrip、revision CAS、未知字段/校验损坏/大小超限/revision 0 失败关闭、缺少锁文件、符号链接（Unix）、锁冲突与固定分类错误摘要白名单。`empty_store_remove_creates_no_files_and_reopens_cleanly` 确认空 store 移除不创建数据或锁文件且 snapshot/重配仍可用；`failed_first_replace_and_empty_lock_remain_recoverable` 确认首次写入在创建锁后因 revision 或校验失败退出时只留下可恢复空锁，后续 snapshot、重配和首次写入正常；`orphan_lock_is_rejected_by_remove_and_nonempty_lock_fails_closed` 确认孤立锁在 remove 时报错、非空锁在读取和重配时失败关闭。`lock_conflict_and_fixed_error_summary_whitelist` 同时核对重复收敛幂等、任意后端原文不会写入 checkpoint。损坏文件后的替换尝试不会覆盖原文件，序列化结果不包含输出、输入、argv、环境、模型覆盖、MCP/Scheduler 令牌或 Cookie。
- `daemon_adapter` 单元回归覆盖新建会话将 Worktree launch path 与 checkpoint 项目根分开、running 会话通过相同 checkpoint store 在新适配层实例重附着、`pty/list` 与 `afterOffset=replayStartOffset` 订阅、窗口身份/长度/偏移校验、尾部画面恢复、继续输出和输入偏移连续、checkpoint 偏移更新与 `forget` 删除；`resetRequired` 或 checkpoint 偏移早于裁剪窗口时置 `replayGap` 并提示非连续 epoch/前缀丢失；缺失、PID、createdAtMs、checkpoint 偏移、订阅窗口错配均进入 `Unknown`；已退出会话收敛历史结束、`StopFailed` 保留本地快照/输入封锁且不伪造退出、能力缺失不再调用 `pty/list`；启动失败清理、UTF-8 跨块、溢出/偏移缺口与 `scheduleTaskAvailable` 既有回归保持。
- daemonId 校验覆盖非空、最长 128 字节和 ASCII 字母数字/`-_.` 字符集，`/healthz` 与 WebSocket `hello` 都拒绝非法值。新会话、`subscription_daemon_id_mismatch_cleans_up_the_started_session`、`fast_exit_rechecks_daemon_id_after_snapshot_and_cleans_up` 与重附着都会核对当前 daemon 实例，`daemon_id_validation_rejects_empty_oversized_and_path_like_values` 覆盖客户端校验。快速退出还会核对 snapshot 的 `sessionId`、PID、createdAtMs 与 started/请求一致，`fast_exit_rejects_mismatched_snapshot_identity` 确认任一错配都走清理，不安装会话，也不写历史或 `Exited` checkpoint。
- 输出与生命周期回归覆盖 `coalesces_burst_output_checkpoints_and_flushes_exact_exit_offset`、`reattach_preserves_split_utf8_and_keeps_local_and_raw_offsets_separate`、`reattach_reset_window_skips_leading_continuation_and_tracks_raw_offset`、`reattach_rejects_unsupported_tool_without_subscribing` 与 `reattach_rejects_inconsistent_exited_snapshot_as_unknown`。daemon 只允许 `claude`、`codex`、`agy`，`dsh` 或未知工具即使处于 `Exited` 也落 `Unknown` 且不订阅。`Exited` 先校验最终快照，成功才把最终原始偏移写入 checkpoint 和历史。输出 checkpoint 由单一 writer 每 250 ms 合并，退出、确认停止和 `forget` 同步落盘。初始回放不重复发送输出事件，reset 窗口开头跳过 continuation byte，窗口末尾未完整 UTF-8 与下一输出拼接。
- 停止收敛回归覆盖 `stop_waits_for_queued_tail_output_and_exit_before_checkpointing_exited`：`pty/stop` RPC 返回后继续在队列中投递尾部 `pty/output` 与 `pty/exit`，确认 stop 不提前标 `Exited`，尾部输出进入终端、退出事件在解码器收尾后发送，最终 checkpoint 才写入 `Exited` 与最终原始偏移。`stop_reports_subscription_failure_without_writing_exited_checkpoint` 确认订阅流在 stop 期间失败时返回错误并保持 `StopFailed` checkpoint，不伪造已退出。`StopFailed` RPC 分支继续立即封锁输入。
- `sessions/mod.rs` 回归确认门禁默认启用并执行互斥重附着，显式 `0`/`false` 保留 checkpoint、不配置通道且不联系 daemon。`daemon_reattach_gate_preserves_checkpoint_and_skips_daemon_when_disabled`、`daemon_reattach_gate_runs_reconciliation_by_default` 与 `daemon_history_reason_only_keeps_allowlisted_values` 覆盖默认/显式关闭门禁和历史结束原因白名单。
- `worktree` 回归以真实 Git 项目和 managed Worktree 验证重启后 `reattach_path` 只接受当前项目未归档、路径无链接、Git Worktree 归属和分支一致的元数据；元数据损坏、分支变化和归档均拒绝，且不创建或启动新 Worktree。`reattach_rejects_linked_worktree_base_and_ancestor` 在 Unix 创建目录符号链接、在 Windows 使用 `mklink /J` junction 注入，分别把受管 base 和其父目录替换为链接，确认基于 canonical base 的逐段祖先校验拒绝重附着。
- 真实 daemon 子进程 E2E 新增 `background_pty_new_desktop_websocket_reattaches_tail_and_reports_trimmed_epoch`：启动真实 helper 后关闭第一个 WebSocket，以新连接核对 `pty/list` 的 PID/createdAtMs，使用 `afterOffset=replayStartOffset` 重新订阅并恢复尾部，继续输入回显，产生超过 128 KiB 的突发后再次以旧偏移订阅，确认 `resetRequired=true`、裁剪后的窗口和 `pty/exit`/`pty/forget` 契约，并核对 `Exited` 最终快照字段与最终偏移一致。测试只使用临时目录、合成 helper 和回环端口，不读取真实凭据、模型或生产数据。
- 前端回归确认 `SessionInfo`/快照的 `reattached`、`replayGap`、`reattachNotice` 为可选字段，`SessionPanel` 显示“已重附着”“尾部回放缺口”“后台状态待核实”，`sessionTransport` 在就绪前转发重附着元数据，`TerminalView` 对恢复状态使用 `status`、对回放缺口或未知状态使用 `alert` 且不把未知状态显示为假运行。
- 本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`）；完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。最终精确 head 的 Project quality 与 Windows Build packages 结果待回填。

## 2026-12-30 · Desktop daemon PTY 适配层（任务 73，待主审）

- Rust 适配层回归覆盖：`AGENTTERM_DESKTOP_DAEMON_PTY` 默认启用（未设置、空值、`1`、`true`）且显式 `0`/`false` 回退本地，非法值失败；`dsh` 与未知工具不会路由到 daemon；能力缺失时直接失败且不调用 `pty/start`、不回退本地启动；启动响应 ID 错配时清理实际返回的会话；初始 `resetRequired` 失败时先 `pty/blockInput` 再 `pty/stop`，成功清理不保留记录，停止未确认时保留可被 `list_sessions` 发现的失败记录、明确标记快照不可信且可继续 `stop`/`forget`；`pty/output` 跨越 UTF-8 字节边界时增量解码不出现替换字符，快照与事件偏移可拼接；偏移不连续与 WebSocket `1013` 溢出只触发一次显式退出且不重新订阅；输入按 UTF-8 字符边界切到 16 KiB 内并按顺序发送；`pty/exit` 先发送全部尾部输出再只发送一次退出事件；`scheduleTaskAvailable=false` 与 `daemonFailureReason` 正确序列化。
- daemon 真实子进程契约回归新增于 `crates/agenttermd/tests/daemon_process_e2e.rs`：默认启用路径及显式 `AGENTTERM_BACKGROUND_PTY=1` 均确认 `/healthz` 发布 `pty/direct`，以桌面会话 ID 形状启动真实 helper，订阅 `afterOffset=0`，验证 12000 字节中文负载经真实 PTY 输出后仍是完整 UTF-8、至少包含全部 4000 个中文字符且无替换字符、事件偏移连续、`pty/exit` 位于全部输出之后且与最终偏移一致，并覆盖 `pty/forget`；跨事件多字节拆分由 daemon 流缓冲单测与桌面适配层受控事件回归确定性覆盖，避免依赖 ConPTY 分块或换行重绘方式。该测试只使用临时目录、合成 helper 与回环端口，不读取真实凭据、模型或生产数据。
- 前端最小回归确认 `SessionInfo.scheduleTaskAvailable` 与 `daemonFailureReason` 为可选类型，daemon 会话在会话栏显示“定时任务不可用”，清理未确认时显示“后台状态待核实”，旧本地和 ACP 会话不显示这些标记且响应字段保持不变。
- 本机不运行测试、构建、lint、格式、检查、安装或打包；完整验证只走 GitHub Actions，macOS 按暂停策略跳过。最终精确 head 的 Project quality 结果待回填。

## 2026-12-30 · ACP 审批策略影子模式基础（任务 72，待 PR 验证）

- Rust 影子策略回归覆盖默认关闭、revision 冲突不写入、损坏或篡改日志失败关闭、等价项目路径归一、普通真实文件通过、项目内链接/重解析点拒绝、永久选项、缺失或无效选项标识、缺少可信结构化范围、单次允许歧义、多策略歧义，以及测试注入完整结构化事实时仅产生 `wouldAllowOnceShadowOnly` 审计。
- ACP 契约回归验证 `session/request_permission` 的观察字段只来自结构化请求事实，标题、描述、选项文案、工具调用的 `kind`/`name` 与 `rawInput` 不改变观察范围，被接受的权限请求不产生自动 outgoing 响应；排队请求在清空后再次到达时，权限代次继续递增而不复用。
- 策略存储回归验证每条审计都保持 `autoResponseSent=false`，`record_shadow` 没有写回参数，损坏日志、已存在的空日志、摘要不匹配与 revision 校验均在本地临时文件上失败关闭。前端回归验证权限栏显示默认关闭、缺少可信范围、策略数量、revision、对应影子审计与 `autoResponseSent=false`，并且不会调用 `acp_respond_permission` 或 `acp_respond_permission_action`。
- 本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`）。完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。测试只使用临时文件、合成权限请求和合成前端快照，不读取真实凭据、终端输出或生产数据。

## 2026-12-30 · Daemon 后台 PTY 契约扩展（任务 71，待主审）

- `background_pty` 单元回归覆盖可选客户端 `sessionId` 校验与重复拒绝、重复 ID 不触发淘汰或 spawn、第 17 次启动淘汰最早 `Exited` 会话、watcher/启动失败保留原会话、持久 `blockInput`、`forget` 的运行/失败/退出状态与容量释放。
- 流式回归覆盖 8 个订阅上限、取消订阅、已退出会话拒绝订阅、超过 128 KiB 回放的连续输出、多字节 UTF-8 跨事件拆分、原始字节无丢失无重复、单事件不超过 8 KiB、偏移严格连续；连续 256 KiB 小分块合并为一个有界缓冲后按事件排空，超过字节预算时显式溢出并移除订阅，以及 `pty/exit` 只发送一次且位于全部输出之后。
- RPC 回归确认启用后的能力列表包含新增方法，`pty/subscribe`/`pty/unsubscribe` 经 HTTP 调用返回 `INVALID_REQUEST`；真实 daemon E2E 核对移动配对仍返回 403，远程白名单不包含 `pty/*`。
- WebSocket E2E 覆盖显式 ID 启动、重复与非法 ID、订阅初始回放、连续接收 150000 字节突发并保持超过 128 KiB 的回放窗口、`pty/output` 偏移连续、退出事件顺序、额外订阅取消、重复取消和跨连接取消隔离；`blockInput` 在连接断开后仍阻止另一 HTTP 客户端输入，`forget` 对运行会话拒绝并在停止后成功移除。
- 验证只走 GitHub Actions，macOS 按项目当前安排暂停。本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`）；测试仅使用临时目录、合成 helper 进程和回环端口，不读取真实凭据、线上模型、生产数据或其他工作树。
- 当前状态：独立 PR 待创建，精确 head 的 Project quality 结果待回填。

## 2026-12-30 · Daemon 后台直接 PTY 第一阶段（任务 70，PR #251）

- `background_pty` 单元回归覆盖：128 KiB 回放裁剪仍保持单调字节偏移与 `replayStartOffset`/`replayBytes` 一致；`attach` 在窗口内返回尾部、缺口要求 reset、越界偏移拒绝；单次输入按 4 KiB 分块且总字节一致；输入超时后持续封锁并验证单在途闸门；16 KiB 输入上限；停止失败保留会话并禁止重复停止、输入和缩放。
- 容量回归覆盖会话表已满时，第 17 次启动按 `created_at_ms`/`session_id` 稳定淘汰最早的 `Exited` 会话，旧快照返回 `NOT_FOUND`，`Running` 与 `StopFailed` 均不会被淘汰，二者占满时返回 `LIMIT_EXCEEDED`。程序 spawn 失败时，原可淘汰 `Exited` 会话仍保留并可读取快照。
- RPC 回归确认显式 `AGENTTERM_BACKGROUND_PTY=0` 不发布 `pty/direct` 与 `pty/*`，调用返回 `METHOD_NOT_FOUND`；默认启用路径的能力列表发布完整 `pty/*` 方法，空列表调用成功，未知字段和非法参数由既有关闭式 JSON-RPC 校验拒绝。
- 真实子进程 E2E 先以显式 `AGENTTERM_BACKGROUND_PTY=0` 验证基础 golden 契约，再以默认启用路径确认 `/healthz`/`/capabilities`/RPC 能力一致、无令牌与错误令牌返回 401、移动配对返回 403。随后以 `session/register` 和独立进程核对外部终端会话不会进入 `pty/list`。
- E2E 以测试二进制内的原生 helper 启动根进程与后代，并在测试客户端应答 Windows ConPTY 的 `ESC[6n`/`ESC[c`/`ESC[>c` 终端查询，覆盖真实输入回显、缩放、150000 字节突发后的 128 KiB 有界回放、单调偏移、`pty/attach` 缺口 reset 与精确偏移续读；显式停止后分别确认根进程和后代均退出，重复停止、输入、缩放均被拒绝。
- 重启 E2E 确认 daemon 重启后，既有 `session/list` 仍可见持久化 `Running` 元数据，但 `pty/list` 为空且原 `pty/*` 会话返回 `NOT_FOUND`，不会把旧元数据恢复成存活 PTY。
- 验证只走 GitHub Actions，macOS 按项目当前安排暂停。本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`）。测试只使用临时目录、合成 helper 进程与回环端口，不读取真实 CLI 登录、模型、凭据、生产数据或其他工作树。
- [PR #251](https://github.com/SophiaData/AgentTerm/pull/251) 的基础实现 head `4de44fce6261bba56a1f6d5072945da0a1aa5b7a` 的 [Project quality `52803470430`](https://github.com/SophiaData/AgentTerm/actions/runs/52803470430) 与最终代码 head `949b16ad760fc7a0d48faf1038b0a9acdfd90092` 的 [Project quality `52808072539`](https://github.com/SophiaData/AgentTerm/actions/runs/52808072539) 均已通过：`changes`、`frontend` 与 `rust-windows` 成功，最终代码 head 的 `rust-windows` 用时 8 分 39 秒，包含完整 Rust workspace 检查、真实 CLI 验收、HTTPS pairing/审批/远程工作流及前端构建，`quality (macos-latest)` 按暂停策略跳过。两轮容量淘汰修复、启动失败保留回归和最新 `main` 同步均包含在最终代码 head；文档回填提交后的精确 head 等待新的 PR CI。

## 2026-12-30 · Playbook 版本选择测试时序修复（任务 69，PR #252 已合入）

- `PlaybookWorkspace.dom.test.tsx` 的旧版本编辑回归改为先等待异步加载后的 `版本` select 中 `v1 · r1 · 旧版` option 实际挂载，并确认 select 与 option 均未禁用后再选择；通过 option 元素交互，不使用固定 sleep，也不修改产品状态。
- 该用例继续覆盖编辑旧版本、保留参数说明、以当前 aggregate revision 提交 `playbook_update` 并追加第三版。
- 最终结果：PR #252 最终 head `d72f971c58f713fccac5d46d5c08d9cf45e77d32` 的 [Project quality `52803093440`](https://github.com/SophiaData/AgentTerm/actions/runs/52803093440) 通过（`changes`、`frontend`、`rust-windows` 成功，`quality (macos-latest)` 按暂停策略跳过）；[PR #252](https://github.com/SophiaData/AgentTerm/pull/252) 已合入 `main`（`fb7a58b53c60edaa1dce48a039360828dada736e`）。本机未运行测试、构建、lint、格式、检查、安装或打包，macOS 保持暂停。

## 2026-12-30 · Windows 安装态自动团队与可回看证据验收（任务 62，PR #246 已合入）

- 复用 `windows-data-workbench` 与仅 Windows 的 `Build packages`，在 GitHub hosted Windows runner 临时安装并校验官方 Claude Code 2.1.358 与 Codex 0.180.0；不新增打包作业、不发布 npm、不恢复 macOS。
- 对两款官方 CLI 分别执行安装态 UIA 流程：保留普通计划、Teambition 来源、查询续查、建模、首份含两条待核实事项的排障报告；关联当前会话后触发自动拆解并派发，隔离回环 fixture 按真实 `materials` / `response_contract` 协议回报，在首轮 `backendGate.canPass=false` 时故意返回 `pass`，等待后端强制显示“后端诊断材料门禁未通过”。
- 阻塞态通过任务卡正常入口生成待核实为空的新报告并提交回复，验证只出现 `planner → agent-1 → team-reviewer → team-reviewer` 四次团队 CLI 调用；首轮 `pendingCount=2`、`canPass=false`、`latestReportIndex=0`，重试轮 `pendingCount=0`、`blockerCount=0`、`latestReportIndex=1`、`historyCount=1`、`qaCount=1`、新派发 ID。
- 退出后只读解析任务文档与账本：两份固定 `pendingReview` 报告和十二份产物真实哈希一致，新报告完整替代旧待核实事项；事件链为 planner/agent 回报、首轮 reviewer 被后端写成 `blocked`、只重试 reviewer 后回报 `pass`；四个会话哈希互不相同，两次 reviewer 输入摘要不同，最终证据为 `team-evidence-v1`，流程结束仍为 `waitingInput`。
- 人工确认后核对账本最后一条为 idle 且仅释放一次，人工完成决定绑定精确任务/代次/项目、文档 revision、等待账本 revision、当前证据、完整产物 ID 序列与 `serde_json::to_vec` 等价格式摘要，并重新计算 `decisionId`；历史界面显示人工决定、人工确认完成、人工已确认本地验收与证据已核验。测试仅使用合成数据与本地回环服务，不访问真实账号、凭据、线上模型或业务数据。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；完整验证由独立 PR 的 Project quality 与仅 Windows `Build packages` 完成，macOS 保持暂停。
- Windows 数据工作台的“自动拆解并派发”关键按钮须等待布局稳定后以真实坐标单击一次；实测 UIA `InvokePattern` 可能返回成功却未触发 WebView `onClick`，不可据此判定后端派发结果，也不得在无反馈时补点重放。
- 最终结果：PR #246 最终 head `002afa0a214058feefccd4a3d4e834b91030ce3c` 的 [Project quality `52795011976`](https://github.com/SophiaData/AgentTerm/actions/runs/52795011976) 成功（`changes`、`frontend`、`rust-windows` 成功，`quality (macos-latest)` 按暂停策略跳过）；仅 Windows 的完整 [Build packages `52795071996`](https://github.com/SophiaData/AgentTerm/actions/runs/52795071996) 成功，`desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench` 全部通过，TUI、发布与 macOS 作业按当前配置跳过；[PR #246](https://github.com/SophiaData/AgentTerm/pull/246) 已合入 `main`（`4e05ab7cbfcf5cff54850605b5bcef8e357c2131`）。

## 2026-12-30 · 本地版本化 Playbook 与定时任务来源绑定（任务 67，PR #250 已合入）

- Rust 回归覆盖首版创建、编辑只追加不可变新版本、旧版本逐字段保持不变、过期 revision 拒绝且不写入新版本、非法 ID/精确版本/revision、参数数量/名称/类型/最大长度/缺失与多余参数、模板未闭合/嵌套/未知或未使用引用、展开后总长度、控制字符与隐藏/双向控制字符，以及名称、说明、模板、参数显示名、参数说明和值中的明显凭据样式拒绝。
- 渲染回归确认参数中的 `$(...)`、反引号、`${...}` 和 `{{other}}` 只按传入文本出现，不会二次展开或交给模板/命令解析；后端会重新计算展开结果，伪造或过期预览被拒绝。
- 定时任务与运行回归确认保存精确 Playbook ID、版本、revision、参数、参数摘要、模板摘要、展开指令与摘要；执行结果复制同一来源快照，重载后保持；Playbook 升版不改变既有排期或运行来源；旧任务、旧运行和旧存储摘要继续兼容；损坏 Playbook 日志 fail-closed，且不会阻断旧通用任务读取或运行。
- 权限回归确认 Playbook 不改变 CLI 或工具参数，不自动授予权限或自动批准；通用 Tauri 直建命令仅接受精确 Playbook 绑定并强制 `enabled=false`、`approvalPending=false`、`sourceSessionId=null`，拒绝自由文本；Agent `schedule_task` 仍默认待确认，Autopilot 规则拒绝 Playbook 绑定。
- 前端回归覆盖按需打开 Playbook 工作台、保存模板与参数、编辑旧版本时使用当前 aggregate revision 新建版本并保留参数说明、填写参数并显示后端展开预览、从预览传入默认停用的定时任务字段、启用任务，以及任务详情和运行历史只读显示版本、摘要、参数和实际指令内容。
- PR #250 最终 head `1586f28409d0b9d24150c813fbc30af24e1ded52` 的 [Project quality `52770975512`](https://github.com/SophiaData/AgentTerm/actions/runs/52770975512) 通过：`changes`、`frontend`（格式、ESLint、TypeScript、前端测试、构建与契约检查）和 `rust-windows`（Rust fmt、clippy、测试及既有真实 CLI/HTTPS 验收）成功，macOS `quality (macos-latest)` 按暂停策略跳过；[PR #250](https://github.com/SophiaData/AgentTerm/pull/250) 已合入 `main`（`716e0641cf55f9afefcffff2cb84ffb10193db56`），主线 [Project quality `52772695264`](https://github.com/SophiaData/AgentTerm/actions/runs/52772695264) 通过。本机未运行测试、构建、lint、格式、检查、安装或打包；测试只使用临时存储、合成项目和合成指令，不访问真实凭据、网络、生产数据或其他工作树。

## 2026-12-30 · 手动新建会话的本次模型选择（任务 65，PR #248 已合入）

- `sessionModel` 与 `WorkspaceStartView` 回归覆盖留空/空白使用 CLI 默认、模型别名/完整 ID/自有代理 ID 接受、选项样式与空白/控制字符/Windows cmd 元字符/长度边界拒绝、仅 Claude Code 与 Codex 可指定模型、非法输入禁用对应启动并显示明确错误、点击「使用 CLI 默认」清空、切换项目自动清理，以及不支持工具与历史接续不接收模型。
- `useLauncher` 回归确认 `modelOverride` 只随单次新建 `start_session` 调用传递，默认启动、历史接续与空值路径不携带该字段，也不写入会话状态；App 仅把启动页新建会话的第三参数转发给 launcher。
- Rust 回归覆盖 `normalize_model_override` 与 `build_tool_launch_args`：Claude Code / Codex 新建会话的 `--model` 作为独立 argv 放在既有权限参数之后、MCP bridge 参数之前；默认参数与旧路径不变；历史接续（含合法 CLI 会话 ID）、Agy/DSH 及空白、超长、选项样式、控制字符与 Windows cmd 元字符的拒绝；项目登记校验保留，模型校验先于会话预占和 MCP 权限颁发。
- PR #248 的实现 head `a936f14848e742858a98b82c4d39cca3162d068e` 与文档回填 head `85495b770e0b8ff95a709c400c6883e9c15589d6` 的 Project quality 均通过：`changes`、`frontend` 与 `rust-windows` 成功，`quality (macos-latest)` 按暂停策略跳过（实现 head 运行 `52745064342`，文档回填 head 运行 `52746470157`）；PR #248 已合入 `main`（`cb1ee5d2bfeb340b0e2f440695c49f4440aad904`），主线 [Project quality `52758745392`](https://github.com/SophiaData/AgentTerm/actions/runs/52758745392) 通过。本机未运行测试、构建、lint、格式、检查、安装或打包；macOS 保持暂停。全部测试使用合成项目、模型 ID 与参数，不访问真实 CLI 登录、网络模型列表或业务数据。

## 2026-12-30 · 普通手动会话草稿交接（任务 66，PR #249 已合入）

- 纯函数与对话框回归覆盖：Windows verbatim/大小写规范化与 POSIX 区分、来源/目标等待或关闭状态拒绝、跨项目/工作树与同会话拒绝、目标仅限 ACP、UTF-8 32 KiB 上限、空白说明、已有草稿不覆盖追加，以及预览不含本地绝对路径、终端输出、凭据或原生上下文。
- 对话框回归覆盖：只列同项目或同工作树会话；用户必须显式选择一个就绪 ACP 目标并填写说明；未就绪、退出、非 ACP 目标禁用并显示原因；跨项目目标不出现；实时预览和确认传值；空白说明禁用；目标退出后已选目标与确认立即失效；Escape 取消。
- ACP 输入区回归覆盖：对话 Composer 与 Raw 输入区都保留已有草稿并追加交接文字，一次请求只完成一次；连接中等待就绪，目标不匹配、项目不一致或 `validate()` 失败时以 `false` 完成；不调用 `onSendPrompt`、`acp_send_prompt` 或 `worktree_handoff`。Raw 输入区在 ACP 轮次忙时仍可编辑草稿，但发送保持禁用。
- 会话与集成回归覆盖：`ActiveSession.connectionPhase` 记录 connecting/ready/error/exited；会话面板提供「交接任务」并遵循禁用态；`App` 明确选择同项目 ACP 目标、预览、确认后只切换目标并传递待放入请求，收到 `complete(true)` 后提示已放入；离开会话空间时取消待放入请求；目标退出后对话框立即禁用确认；不调用 `startHandoff`、`acp_send_prompt` 或 `worktree_handoff`。
- PR #249 源码提交 `c9803fa` 的 [Project quality `52746977525`](https://github.com/SophiaData/AgentTerm/actions/runs/52746977525)、文档回填提交 `bcc85e6` 的 [Project quality `52748477107`](https://github.com/SophiaData/AgentTerm/actions/runs/52748477107)、同步 `main` 的合并提交 `db717e6819edce912fab65cd6b418861ac2b5b01` 的 [Project quality `52759413811`](https://github.com/SophiaData/AgentTerm/actions/runs/52759413811) 与最终文档 head `907017b092892db26f0462d8b42640bcb50be61c` 的 [Project quality `52760874693`](https://github.com/SophiaData/AgentTerm/actions/runs/52760874693) 均通过：前端 70 个文件、791 项测试通过，Rust workspace 与既有真实 CLI/HTTPS 验收通过，`quality (macos-latest)` 按暂停策略跳过。[PR #249](https://github.com/SophiaData/AgentTerm/pull/249) 已合入 `main`（`73c39eb8ce7e796d332d04c868502f849670cffd`），主线 [Project quality `52762415400`](https://github.com/SophiaData/AgentTerm/actions/runs/52762415400) 通过。本机未运行测试、构建、lint、格式、检查、安装或打包；测试只使用合成会话与草稿，不读取真实登录、终端输出、凭据、外部系统或其他工作树。

## 2026-12-30 · 移动审批真实浏览器交互验收（任务 64，PR #247 已合入）

- 复用 `scripts/check-mobile-https.py` 的真实临时 TLS daemon、双进程控制器、临时数据目录与随包移动页：默认无 `--browser` 时仍执行原 HTTPS、一次性配对、审批回执与撤销检查，`--bundled` 行为保持；传入 `--browser <playwright-probe-dir>` 后在最后一个撤销步骤之后追加真实浏览器验收。
- 新增 `scripts/check-mobile-browser.mjs`：从 `RUNNER_TEMP` 的独立 Playwright 探测目录加载 `playwright@1.66.1` 无头 Chromium，使用 `390×844` 移动视口、`isMobile` 与 `hasTouch` 打开 `/?mobile=1#endpoint=...&token=...` 的真实打包页面；管理员 RPC 端点与令牌经 stdin 传入，不在命令行、日志或文件中出现。
- DOM 交互覆盖：呈现两条待处理审批；等待完成一次新的 `acp/permissionList` 刷新且无在途 RPC 后再单次触发，允许采用同步双击验证只发一次请求并核对原始 `expectedRevision=4`、请求参数、后端 `Approval` 回执、`acp/drainPermissionResponses` 与列表/状态刷新；拒绝核对请求显式携带 `optionId: null`、后端回执 `optionId: null`、待处理列表清空与状态变为 0。
- 撤销与断连覆盖：桌面 `mobile/pairingRevoke` 后页面提示配对不可用、旧选项与状态消失，2.5 秒内没有自动请求；手动“核对连接”只发 `mobile/status` 并收到 401，后端原审批仍未提交。响应中断用例经 `route.fetch()` 让后端真实处理一次 `acp/permissionRespond` 后再 `route.abort("failed")`，页面显示“审批结果待核实…请勿重复提交”，后端恰好一条原始修订回执，随后 2.5 秒无自动重发，手动核对只刷新状态和列表。
- 安全与隔离：脚本只在内存中记录临时管理员令牌与配对令牌，断言页面文本和 DOM 不含令牌、配对链接或 `Bearer `；JavaScript 与 Python 对子进程失败输出再次脱敏完整配对链接、`token=`、`Bearer` 和临时管理员令牌。测试只使用临时自签证书、合成会话与审批，不读取或放置生产凭据，不操作日常浏览器、真实账号或生产数据。
- CI 入口为 `.github/workflows/quality.yml` 的 `rust-windows` HTTPS 步骤：在 `RUNNER_TEMP` 安装 `playwright@1.66.1` 与 Chromium，Windows Git Bash 用 `cygpath -w` 规范化探测目录后传 `--browser`；`packages.yml` 与 macOS 步骤保持原无浏览器调用。本机未运行测试、构建、lint、格式、检查、安装或打包；[PR #247](https://github.com/SophiaData/AgentTerm/pull/247) 最终 head `994e09529dbb0ce1d66e553626441a0de1debf25` 的检查通过并已合入 `main`（`42055d8d944b79c25e2650c28896700bb9d2cbd0`），主线 [Project quality 52742234548](https://github.com/SophiaData/AgentTerm/actions/runs/52742234548) 通过，macOS 保持暂停。

## 2026-12-30 · 移动审批入口失效处理与防重放（任务 63，PR #245 已合入）

- `MobileApprovalView` 组件回归覆盖允许提交后的列表刷新、连接未知时隐藏旧选项与停止自动刷新、失败后只允许手动核对且不泄露原始错误。
- 新增 `MobileApp` 与浏览器 `createDaemonTransport` 的 jsdom 集成回归，使用模拟 `fetch` 验证地址片段中的 HTTPS origin、`/rpc` 路由、Bearer 与 JSON-RPC 请求、允许/拒绝均携带原始非零 revision、重复点击只提交一次、HTTP 401 与 `paired=false`、未决响应、畸形 `Approval` 回执、同时包含 `result` 与 `error` 的畸形信封、自动轮询停止以及手动重试只刷新而不重发，同时验证 Tauri `daemon_rpc` 正常路径。
- 响应契约直接对照 daemon `acp/permissionRespond`：成功为 `kind=Approval`，值包含匹配的 `requestId`、`sessionId`、`optionId` 与非零 `revision`；同时含 `result` 与 `error` 的信封失败关闭，审批路径保持结果待核实而非明确拒绝。真实后端移动 RPC 回归验证回执字段与请求一致、revision 为正整数且由后端独立生成，不与请求 `expectedRevision` 比较相等。测试仅使用合成地址、Token、页面与回执，不读取真实凭据。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；[PR #245](https://github.com/SophiaData/AgentTerm/pull/245) 最终 head `b750c6e521bfbbc8528c0ab3631f137a1f6e14ee` 的检查通过并已合入 `main`（`18035f29a888211c7aae70f79c392785db7bbe2f`），主线 [Project quality 52736166454](https://github.com/SophiaData/AgentTerm/actions/runs/52736166454) 通过，macOS 保持暂停。

## 2026-12-30 · 人工确认完成与人工结束的可回看证据（任务 61，PR #244 已合入）

- 文档回归覆盖人工完成决定绑定证据与全部产物前缀的紧凑 ID/长度/哈希摘要、历史投影从只追加产物还原、人工结束不绑定通过证据、决定字段不参与旧证据摘要且记录后证据仍有效、旧文档缺省字段兼容、32 条上限与日志压实后继续保留。
- 追加契约回归覆盖首次追加必须精确引用上一条 revision、完成证据必须等于当时完整快照、绑定必须覆盖当时全部产物，以及禁止借同一追加修改证据、产物、只读查询证据、诊断报告或其他字段；压实后的单条文档继续独立校验决定顺序、允许的 checker 版本与通过标志、计划和产物前缀摘要、绑定摘要与产物前缀，篡改、乱序或未通过证据不能通过。
- 容量回归用 32 个长路径产物和接近 512 KiB 的合法旧文档验证普通记录不缩小上限、旧满文档仍可读并可写入一次尾部人工结束扩展记录，扩展上限为额外 16 KiB；非人工结束、非末尾或缺少对应上一条 revision 的扩展记录均拒绝。32 条总量中人工完成最多写到 31 条，第 32 条留给人工结束，达到上限后的旧/新 revision 重试仍复用。
- 工作台后端回归通过受限测试注入真实执行正常 `release_checked` 路径：决定落盘后账本追加失败时保留 active 并返回实际文档版本，旧参数和刷新后新文档 revision 重试均复用同一决定、不重复追加；另覆盖文档锁与账本锁竞争失败无副作用，释放锁后重试成功。成功路径、历史只读前后账本和文档字节不变及 32 条上限复用继续覆盖。
- 历史状态回归覆盖无人工记录、人工已确认本地验收、仅人工结束、当前产物失效和当前独立证据失效，人工结束不显示为通过；一次详情核验结果复用于全部决定，历史读取继续不读写账本、不调用 CLI 或数据工具。
- 前端回归覆盖人工决定分区、当时证据与产物绑定、五类状态标签、人工结束不代表通过、旧记录无决定可读，以及界面不显示占用已释放、已交付或 Teambition 已同步结论；未修改报告 `pendingReview` 或既有占用/验收约束。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；[PR #244](https://github.com/SophiaData/AgentTerm/pull/244) 最终 head `1293221266ea244674a99416f51fa9c5cfb13ef5` 的检查通过并已合入 `main`（`ee1cd9631deee5459b3b9f0b6104e20d958b202c`），主线 [Project quality 52726899811](https://github.com/SophiaData/AgentTerm/actions/runs/52726899811) 通过，macOS 保持暂停。测试使用隔离文档、合成产物和已退出进程身份，不读取真实会话、日志、Cookie、Token 或外部系统。

## 2026-12-30 · Windows 安装态 Teambition 排障报告验收（任务 60，PR #242 已合入）

- 复用现有 `windows-data-workbench` 与任务58已合入实现，不新增打包作业、产品测试后门或真实网络/账号。建模登记成功 UI 反馈出现后才进入报告步骤；多行限制/待核实输入比较兼容 UIA 的 CRLF/LF，并严格保持两行内容与顺序。
- 原生 UIA 从任务卡打开“生成排障报告”，选择同一来源任务保留的 `RUNNING`/`SUCCESS` 两份查询 JSON 证据，填写合成人工结论、限制与待核实事项，提交后等待生成成功反馈，并通过“统一排障报告”实际产物行进入预览，核对人工内容、固定待复核、原生查询创建/续查与来源原文未复制。
- 退出后解析任务账本与文档，断言 `readonlyQueryEvidence` 仅有同作业号的一个 `query` 根与一个 `refresh` 子项且父子正确；`diagnosticReports` 仅一条固定 `pendingReview` 记录，报告路径为真实 SHA 且项目内只有一个报告文件；报告只有一个查询组且为 `SUCCESS`，包含两份证据路径、真实 SHA、人工字段、结构化来源身份和原文未复制标记；生成报告前后账本仍为同一活动预留，未自动释放。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；[PR #242](https://github.com/SophiaData/AgentTerm/pull/242) 最终 head `ff1c35eb30239b199f8eeea6e7f3d5c4f0d0abb2` 的检查与仅 Windows 的 `Build packages` 通过并已合入 `main`（`0f729d8dbfdb5b5904756e3560858ade9bb18434`），主线 [Project quality 52714521427](https://github.com/SophiaData/AgentTerm/actions/runs/52714521427) 通过，macOS 保持暂停。

## 2026-12-30 · 最终审查接入排障诊断材料（任务 59，PR #243 已合入）

- Rust 诊断回归覆盖无报告但存在查询、最新报告待核实或查询未完成、旧版/手工来源、同组成功冲突、按实际登记顺序而非未来 `queriedAt` 判断失败后补证、每个范围/SQL 当前有效原生成功的完整覆盖、原生与未登记未决回执只接受同源同作业终态、旧 `RUNNING/ERROR` 经正常受控续查形成可达终态但仍须后续原生成功和新报告覆盖、手工伪造同作业 `SUCCESS` 仍阻塞、确认失败后同范围同 SQL 原生成功补证、原生旧 `ERROR`、无作业号 `ERROR`、无作业号 `REJECTED`、最新报告完整替代旧报告、报告篡改失败关闭，以及旧未决事项可由新报告解除。
- Rust 团队与文档回归覆盖 reviewer 独享 `diagnosticReview`、字段白名单与中文连续句/英文/UNC/带空格路径和凭据脱敏、相对路径/SHA 保留、无查询普通任务兼容、历史摘要最多 8 条、32 KiB 预算收缩和脱敏后字段超限均强制 `backendGate.canPass=false` 并保留截断标记、无法收缩返回可操作错误、v2 输入摘要绑定授权/查询/受控续查关系/报告、诊断文档仅接受 v2、历史摘要可读而无诊断旧任务继续兼容 v1、审查期间新增授权使旧结果失效；命令预检和真实派发保留具体报告/产物变化原因，自动执行到最终审查时从 `Running` 恢复到 `WaitingInput` 且不写 reviewer 启动事件，CLI 误报 `pass` 时后端强制写 `Blocked` 且不生成证据，补证后回复重试通过，真实执行中的输入/文件变化改为 `Unknown`。
- 前端回归覆盖最终审查阻塞时同时显示补证指引、排障报告入口和回复重试入口，新报告完整替代提示保持可见。测试只使用隔离任务文档、合成查询证据和假 CLI，不访问真实账号、凭据、会话、线上模型或生产系统。
- 旁路回归覆盖统一诊断谓词、旧式受控预检与实际激活拒绝、运行期间补入查询后旧双角色证据失效、已有旧团队 `pass` 加查询后确认完成拒绝而人工结束可用，以及前端隐藏“开始受控执行”、保留“自动拆解并派发”和引导说明。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；[PR #243](https://github.com/SophiaData/AgentTerm/pull/243) 最终 head `88b1fc552360b7ad6c03a85a342d4c6c5e18ad2a` 的检查通过并已合入 `main`（`d9b8b118f90e620ee98e608cd34431afca9ce66a`），主线 [Project quality 52731492225](https://github.com/SophiaData/AgentTerm/actions/runs/52731492225) 通过，macOS 保持暂停。

## 2026-12-30 · 统一只读排障报告（任务 58，PR #241 已合入）

- Rust 文档回归覆盖可选字段旧日志哈希兼容与追加校验、规范查询文件名/内容摘要/登记哈希、固定十字段、不完整成功拒绝、大小写哈希兼容、旧版 `ERROR` 缺错误原因仍可刷新且报告严格解析拒绝、篡改/跨任务/过期版本拒绝、`RUNNING → SUCCESS` 合并与全部查证线索保留、多跳续查同结果幂等且旧 lineage 不变、不同原生根/不同作业号/手工或旧版证据拒绝追认，以及同内容幂等、冲突覆盖拒绝、32 个产物上限和路径/链接防护。
- Rust 命令回归覆盖 runtime 忙态、owner、账本与文档 revision、原生来源登记/旧证据不可追认、普通文档改版后保留已取得作业号且明确禁止重放、报告生成与只读 `read_diagnostic_report`（不要求 owner 写租约但核验任务/代次/文档 revision/记录/真实文件 SHA/证据归属）以及只读报告读取对失效证据失败关闭。
- 前端回归覆盖任务卡“生成排障报告”入口、原生/未核实来源提示、人工结论/限制/待核实输入、提交携带账本与文档 revision、`dispatchActive` 禁用、账本/文档/任务变化清空旧草稿，以及旧版证据刷新仍可用且提示续查结果保持未核实。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR #241 的 GitHub Actions 完成，结果见下，macOS 保持暂停。测试只使用隔离文档与合成证据，不访问真实账号、会话、日志、Cookie、Token、生产查询或写入。
- 最终结果：PR head `beeab5fa493a8212f11bdc3eb9425b24efd5a0aa` 的 Project quality `52706633225` 通过（`changes`、`frontend`、`rust-windows` 成功，macOS 跳过）；仅 Windows、关闭 TUI/npm/prerelease 的 Build packages `52706711656` 通过，`desktop (windows-latest)`、`windows-codex-reference` 与 `windows-data-workbench` 成功；[PR #241](https://github.com/SophiaData/AgentTerm/pull/241) 已合入 `main`（`f17524b04f07704734d4c942c252a8cb6edfc51a`），主线 Project quality `52709368716` 成功，macOS 跳过。沉淀：无。

## 2026-12-30 · Windows 安装态 Teambition 只读数据任务验收（任务 57，PR #240 已合入）

- 复用既有 `windows-data-workbench` 与 NSIS 安装态应用，不新增打包作业；Python fixture 在 `RUNNER_TEMP` 内用 runner 自带 C# 编译器生成原生 `teambition-cli.exe`，仅通过 `PATH` 注入，只接受 `project query` 和 `project task-query` 两个固定读动作，并断言调用次数与完整参数。
- 原生 UIA 先走既有普通计划入口保存后取消，再通过看板导入合成 Teambition 来源任务，选择本地项目和来源任务，核对项目锁定、`org/project/task` 来源身份、原标题与原文、默认负责人和交付目录；修改本地目标与范围后确认原文未进入范围，勾选前断言预留按钮禁用且账本无写入。
- 显式确认并预留后，沿用一次网关提交、12 次轮询保留 `RUNNING` 证据和原作业号续查取得 `SUCCESS`，再生成六份建模草稿。退出后只读解析任务账本与任务文档，断言来源专用任务 ID 推导一致、普通计划文档保留、同一来源任务文档同时登记两份 JSON/Markdown 查询证据和六份建模产物且哈希匹配；不访问真实 Teambition、账号、凭据或业务数据。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR、PR 质量门和仅 Windows 的 `Build packages` 手动派发完成，结果见下，macOS 保持暂停。
- 验证结果：PR head `268f170bd458fc2abfbc0185452c5a526430ac99` 的 Project quality `52698612407` 通过（`changes`、`frontend`、`rust-windows` 成功，macOS 跳过）；仅 Windows 的 Build packages `52698625349` 通过，`windows-data-workbench` 日志确认新增 fixture、UIA 与任务文档断言通过，`tui`、`publish-npm`、`publish-prerelease` 按参数跳过；[PR #240](https://github.com/SophiaData/AgentTerm/pull/240) 已合入 `main`（`7e2c1be1f3de3619640b0896d589daf8efe6e7ed`）。

## 2026-12-30 · Teambition 来源看板任务进入工作台排障计划（任务 56，PR #239 已合入）

- Rust 核心与命令回归覆盖来源身份持久化与重放拒绝、看板 revision/项目/三段身份/非 Todo/已有执行占用/未完成依赖/外来系统/不存在任务拒绝、账本 revision CAS 失败、账本排队阻断、受管工作流占用阻断、通过真实 repository 获取与释放 worktree 写者租约后的阻断与恢复、其他任务并行组占用主任务槽阻断、待处理工作流队列阻断，以及来源文档缺失时必须取消当前预留后重新从看板进入。
- Rust 文档与快照回归覆盖旧日志缺少 `source` 时保持原序列化与哈希校验兼容；带来源文档保存与幂等重读、不同计划/不同来源或缺失来源覆盖拒绝、历史中来源被篡改拒绝；验证首次创建会忽略遗留 `.journal-new-*.tmp`、不留下新的临时别名且不覆盖已存在或损坏的正式日志；验证看板快照从 SQLite 派生排队/受管/并行状态，且旧 JSON 缺少 `workflowAdmission` 时可反序列化为 `None`；同时验证看板专用任务 ID 只有 `teambition-plan:` 加 64 位小写十六进制才被识别，普通占用、排队、补计划、晋升与看板交接拒绝来源专用标识或已绑定来源的计划。
- 前端回归覆盖看板详情入口的启用条件、绑定态与禁用原因，包括 worktree 写者租约、排队/并行/受管工作流占用及工作流状态未知；未知状态先禁用，刷新看板获得派生状态后恢复进入。计划表单覆盖只读来源资料、锁定来源项目、目标预填、负责人默认 `主 Agent`、交付目录默认 `.`、工作范围填写与显式确认，字段修改后确认失效；`reserve_teambition_plan` 调用携带捕获的看板与账本 revision 与裁剪后的输入；来源草稿不调用父层 `onDraftChange`、取消后恢复普通草稿、账本版本变化后阻止提交；任务卡与历史详情的只读来源展示，以及旧文档无 `source` 时正常展示且不出现来源区。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 GitHub Actions 完成，结果见下，macOS 保持暂停。测试使用隔离看板数据库与合成来源身份，不访问真实 Teambition、真实账号、会话、日志、Cookie 或 Token。
- 最终结果：主审通过；PR head `6359aec8544905e8bd24f6dcf6251adc8aac19a8` 的 Project quality `52694678294` 成功（`changes`、`frontend`、`rust-windows` 通过，macOS 跳过），PR #239 已合入 `main`（`1ca84a782436ebeb767443f647b923d428f87258`）；主线 Project quality `52696108129` 的 `changes`、`frontend`、`rust-windows` 通过，macOS 跳过。

## 2026-12-30 · 待核实外部回执人工核实与解锁（任务 55，PR 已合入）

- 文档回归覆盖旧 JSON 省略人工核实字段仍保持哈希，新增记录不改原回执字段或 `verified_execution`，等待结果与 `UNKNOWN` 均可记录人工结论，历史追加、压缩与重读通过，删除或改写人工记录、改动原字段、对 `SUCCEEDED`/`FAILED`/已验证执行伪造人工记录均拒绝；同结果同依据幂等且不刷新时间，不同结论或依据拒绝覆盖。
- Rust 命令与账本回归覆盖当前进程 `UNKNOWN` 成功、当前 `awaiting_result` 拒绝、旧 owner 已退出时 `Reserved`/`RecoveredReserved`/`RecoveryRequired` 的遗留回执可核实、旧 owner 存活或身份非法拒绝、runtime 忙、账本/文档 revision 变化、输入控制字符、回执不存在、取消后无 active task、多回执逐个解决，以及全锁释放后仅真实写入通知。人工核实后任务占用保持，取消、接回、人工结束、交接与派发按原阶段门禁分别解锁；原 `UNKNOWN` 同请求不自动或隐式重放。
- 派发回归覆盖受管与团队入口在有效未决回执下阻断、登记人工核实后解锁，以及从预检到激活保持同一 runtime guard、激活前持账本重读文档再次确认无有效未决。
- 前端回归覆盖逐回执资格原因、人工记录与系统验证执行分离、旧快照缺资格字段仍按有效未决阻断、显式选择结果而不预选成功、任意回执 ID 安全存储、账本/文档版本或资格变化后旧草稿失效，以及调用传递账本/文档 revision、回执 ID、结果和依据。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；验证由独立 PR 的 GitHub Actions 完成，结果见下，macOS 保持暂停。测试使用隔离文档、合成回执和已退出/当前本地进程身份，不访问真实外部系统、真实会话、日志、Cookie 或 Token。
- 最终结果：PR head `809549b374d3f0cb77381c115b63c55a010713ef` 的 PR CI `52685165141` 成功（Rust 461 passed / 7 ignored，前端 67 文件，`taskWorkbench` 70 项、`taskCardModel` 10 项，真实 CLI 与 HTTPS 通过），已合入 `main`（`067a1fbbaf0d37361caaece8e5807ad2a4b3b937`）；主线 CI `52686248874` 的 `changes`、`frontend`、`rust-windows` 通过，macOS 按暂停策略跳过。

## 2026-12-30 · 外部操作与任务释放、取消、恢复竞争修复（PR #237 已合入）

- Rust 账本与工作台入口回归覆盖取消先于外部操作意图、意图先于取消与恢复、外部执行中未决回执阻断恢复、跨重启 `awaiting_result` 与 `UNKNOWN` 回执阻断、重复请求幂等、冲突请求拒绝、过期授权无副作用、账本锁竞争无副作用，以及运行中派发阻断取消、外部操作、恢复、释放和接回。持锁校验失败保持账本 active 与文档字节不变，通知在全部锁释放后按真实变更发送。
- `RecoveredReserved` 二次重启回归覆盖已有执行记录且旧尝试全部退出时仍可真正接回和人工结束，以及未决等待结果或 `UNKNOWN` 回执对两条路径的阻断；`Reserved` 已有执行记录继续失败关闭，文档缺失的确实未执行预留仍可取消。
- 前端回归覆盖取消、未派发恢复释放、已接回任务真正接回与人工结束在 `dispatchActive`、执行事件或未决回执下禁用并显示原因，以及看板交接入口在运行中、已有执行记录或未决外部回执时隐藏；`RecoveredReserved + events` 保留真正接回与全部退出后人工结束路径。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；完整验证仅通过独立 PR 的 GitHub Actions，macOS 保持暂停。该切片使用隔离任务文档和合成外部执行回执，不读取真实会话、日志、Cookie 或 Token，也不执行真实外部写入。
- 最终结果：head `6236a23135f2f2b150a6a071021b3a0926bf0959` 的 [Project quality 52681996831](https://github.com/SophiaData/AgentTerm/actions/runs/52681996831) 通过，[PR #237](https://github.com/SophiaData/AgentTerm/pull/237) 已合入 `main`（`1c023484c6cfc30ea56540ccc6481a5f3a1d04aa`）；主线 [Project quality 52682975830](https://github.com/SophiaData/AgentTerm/actions/runs/52682975830) 的 `changes`、`frontend`、`rust-windows`（含 CLI 与 HTTPS）全部通过，macOS 保持暂停。

## 2026-12-30 · 自动团队审查证据与显式释放闸门（PR #236 已合入）

- Rust 团队与文档回归覆盖完整团队链生成 `team-evidence-v1`、阻塞后补答成功、复用会话拒绝、缺失 start/agent、乱序、重复会话、未确认退出、已请求停止的阻塞旧轮次、成功后的迟到事件、混合旧事件、审查摘要对计划/事件/产物/回复变化敏感、审查期间真实产物修改或追加产物、同路径 v1→v2 可审查并可释放确认、未登记 v3 与其它路径变化拒绝、重复结果幂等、冲突事件失败关闭，以及旧双角色继续使用 `evidence-gate-v1`。
- 工作台后端真实入口回归覆盖团队证据确认完成、旧双角色确认完成、阻塞/失败与 `recoveredReserved` 人工结束、陈旧账本/文档 revision、真实产物变化、进程存活或身份缺失、未决等待结果或 `UNKNOWN` 外部回执；失败路径保持账本 active 和文档字节不变。
- 前端回归覆盖完成与人工结束动作分离、同一 revision 下证据或 `allProcessesExited` 变化取消旧确认且不误触人工结束、UNKNOWN 回执隐藏人工结束并显示重新核对、人工结束传递账本与文档 revision 且保留后端失败原因。正文继续把真实在线模型/账号登录排除在研发门槛之外，真实业务数据、实际设备与 macOS 证据边界保持不变；该切片只使用隔离假 CLI/本地文档，不读取真实会话或凭据。
- 独立复审 `PASS`；head `1492317d24cd6ba88e7ce22b1728c1974bdc16b3` 的 [Project quality 52676865908](https://github.com/SophiaData/AgentTerm/actions/runs/52676865908) 通过（67 前端文件、`taskWorkbench` 63 项、`taskCardModel` 7 项，桌面 Rust 442 passed / 7 ignored，官方 CLI 与 HTTPS 通过），[PR #236](https://github.com/SophiaData/AgentTerm/pull/236) 已合入 `main`（`df556074be58fbe6606f2d883f749e7c9a15e56f`），主线 [Project quality 52678013127](https://github.com/SophiaData/AgentTerm/actions/runs/52678013127) 通过，macOS 保持暂停。本机未运行测试、构建、lint、格式、检查、安装或打包。

## 2026-12-30 · 主任务工作台持续状态推送（PR #235 已合入）

- Rust 回归覆盖账本显式初始化、真实追加和终态释放成功通知，文档创建/更新成功通知；队列补计划与恢复换绑在外层账本锁内只返回 `changed`、不发送工作台通知，锁释放后仅对真实变更转发一次。快照读取、队列读取、幂等重复写入、失败写入、错误租约 drop 和接收端断开均不产生无效通知或阻断持久化。派发运行时覆盖 active 获取、重复获取失败、正确 lease Drop 清理通知以及通知断开时仍完成清理。
- 前端回归覆盖空负载事件合并后只做一次 `workbench_snapshot` 权威刷新、延迟读取期间再次通知的尾随补拉、静默刷新期间显式操作不被丢弃、预览在途通知在收尾补拉且任务或产物版本变化后隐藏失效预览、1900 秒轮询到期后事件仍更新但不重启轮询、推送改变账本或文档 revision 后旧确认失效且任务卡草稿保留，以及订阅失败时只显示一处提示并可读取、手动刷新和返回窗口刷新。
- 独立静态复审 `PASS`；head `e40e963e3b634e02f796502018ad2e869eb5d289` 的 [Project quality 52668933005](https://github.com/SophiaData/AgentTerm/actions/runs/52668933005) 通过（前端 67 文件、`taskWorkbench` 56 项与 memo 5 项，桌面 Rust 421 passed / 7 ignored），[PR #235](https://github.com/SophiaData/AgentTerm/pull/235) 已合入 `main`（`74254b12986cd8254b85939148f987743f38e70e`），主线 [Project quality 52670002304](https://github.com/SophiaData/AgentTerm/actions/runs/52670002304) 的 `changes`、`frontend`、`rust-windows` 通过，macOS 暂停。本机未运行测试、构建、lint、格式、检查、安装或打包；测试不读取真实会话、日志或凭据。

## 2026-12-30 · 主任务历史列表与只读回看（PR #234 已合入）

- Rust 回归覆盖规范文件名与元数据扫描、修改时间/文件名稳定排序、同 `taskId` 不同 `generation`、游标翻页、账本条日志字节不变、混合坏日志/身份文件名不符/符号链接逐项拒读并保留原件、锁与归档过滤，以及旧可选字段兼容。
- Rust 证据与产物回归覆盖既有 `evidence-gate-v1` 检查器、产物摘要核验、预览复用已校验记录且 `canRefreshQuery=false`，并验证历史读取前后主账本字节一致。
- 前端回归覆盖延迟加载、同 ID 不同代列表、分页追加、不可读数量、三项精确匹配的当前账本任务标记、计划/事件/产物/证据展示、只读预览、过期旧详情丢弃，以及旧文档省略可选字段时正常展示。
- 最终源码提交 `86d8de6d2f041d6d93df28f2336ad7cbb3439f47` 的 [Project quality 52660956513](https://github.com/SophiaData/AgentTerm/actions/runs/52660956513) 通过，[PR #234](https://github.com/SophiaData/AgentTerm/pull/234) 已合入 `main`（`ab028e5a794ae0deb4f0f19664688d87039a8c38`）；主线 [Project quality 52662078258](https://github.com/SophiaData/AgentTerm/actions/runs/52662078258) 通过（Rust 411 passed / 7 ignored），macOS 保持暂停。本机未运行测试、构建、lint、格式、检查、安装或打包；该验证不涉及真实登录、账号、Cookie、Token、线上模型、数据工具或生产写入。

## 2026-12-30 · 自动团队流程支持 Codex 会话（PR #233 已合入）

- Rust 命令回归覆盖 `codex` 与旧别名 `codex-cli` 均解析为 `Cli::Codex`；后端仍对关联 ID、项目、tool ID、运行状态、revision、generation、不允许的 Agy 和旧式派发边界做完整拒绝校验。
- Codex 团队协议回归覆盖结构化 JSONL 完整轮次成功，以及半行事件、非法 JSON、事件乱序、完成后的尾随事件或缺少完成标记进入 `UnverifiedReport`；团队接力按所选 CLI 解码回报。
- 隔离假 CLI 团队流程核对 `--sandbox read-only`、`--web-search disabled`、`--no-subagents`、`--json`、标准输入 `-`，按规划者、两个分工和最终审查顺序运行，四个会话哈希互不相同且原始线程 ID 不落盘；最终只进入等待人工处理，不宣称任务完成。
- 前端回归覆盖 Codex 自动拆解、等待补充后提交回复、恢复后继续、所选 CLI 的费用提示，以及 Agy、会话 ID 或工具不匹配、跨项目、旧 revision 等拒绝路径。测试不调用真实 CLI，不读取真实会话或日志，不需要真实登录、账号、Cookie、Token 或线上模型；macOS 保持暂停。
- [PR #233](https://github.com/SophiaData/AgentTerm/pull/233) 已合入 `main`（`83c5247f136eacadcc06c30bb075e909fe0fd439`）；最终源码提交 `d8920a81d4abb6233d8ab16a027b14cb404daee3` 的 [Project quality 52650855394](https://github.com/SophiaData/AgentTerm/actions/runs/52650855394) 与主线 [Project quality 52651843734](https://github.com/SophiaData/AgentTerm/actions/runs/52651843734) 全部启用项成功，macOS 按配置跳过。本机未运行测试、构建、lint、格式、检查、安装或打包。

## 2026-12-30 · 外部 Codex 在途提交容量修复（PR #232 已合入）

- `codexVerifications` 回归覆盖：记录与在途锁共享 20 条持久化预算；新在途锁优先进入持久化集合，正在提交的锁在重新恢复时显示「发送结果待核实」；人工只读核对只有在 ID 匹配且后端明确返回 `running`、`completed`、`failed` 或 `interrupted` 时才解除锁，`unverified`、未知或缺失状态显示待核实并保留持久化锁，明确移除不会调用 CLI。
- 容量与恢复回归覆盖：已有 20 条在途锁时，第 21 条在调用 CLI 前返回容量状态；模拟恢复后仍保持容量阻断且不产生 CLI 调用；旧格式 `records` 与 `pending` 合计超过 20 条时只把 20 条视为逻辑持久化项，并优先保留全部在途锁，其余当前窗口项明确标为未持久化；非法在途元数据不会回显或覆盖原存储，存储损坏或不可用仍降级为内存模式并保留原值。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；[PR #232](https://github.com/SophiaData/AgentTerm/pull/232) 最终 head `be80bcb46547422df517a789c06f47bc4d0bc778` 的检查通过并已合入 `main`（`1825b431aa266ab1476b91c3fb4343f2591eebcc`），主线 [Project quality 52645732048](https://github.com/SophiaData/AgentTerm/actions/runs/52645732048) 通过，macOS 保持暂停。

## 2026-12-30 · Hologres 可选数据源通道只读硬门（未启用）

- 只读核对本地 `data-mcp` `master`（`d4ce98f3c01f20fd194f3bf9365cfbdae260599b`）：`HoloQueryService._execute_sync` 使用 `psycopg.connect(..., autocommit=True)` 并直接 `cursor.stream(sql)`；连接参数没有数据库级只读事务设置，也没有可验证的只读账号边界。共享 SQL 策略注明它是保守词法检查，不能替代数据库授权，引擎仍需严格只读凭据。
- `docs/architecture.md` 要求由实际工具能力限制生产写。当前证据不满足该硬门，因此 AgentTerm 保留 Hologres 拒绝逻辑，未改查询提交、证据解析、引擎校验、续查、隔离假网关或安装态探针。Hologres 只是可选的数据源通道，当前关闭不构成 AgentTerm 核心交付或开发开工阻塞。
- 本轮为源码与文档核对，没有运行本地测试、构建、lint、格式、安装或打包，也没有真实登录、账号、凭据、生产查询或写入；macOS 继续暂停。该资料不产生功能通过结论。

## 2026-12-30 · 外部 Codex 待核对目标恢复（PR #229 已合入）

- `codexVerifications` 与工作台回归覆盖：按项目仅持久化 `action`、`threadId`、`turnId`，校验 UUID、重复项、版本、记录数和损坏内容；本地存储不可用时只在内存运行且不覆盖原内容。恢复后不自动调用 CLI，只有用户点击「只读核对」才调用 `codex_verify_turn`，移除记录只更新列表且不发送指令。
- 并发与恢复回归覆盖：切项目或重挂载后按请求身份阻止重复提交，明确取消只回滚本次候选并保留旧目标，多目标独立核对且同一轮次不同动作共享只读结果；当前窗口超过 20 条时标明未持久化，第 41 条确认前不裁剪旧记录，取消不丢原有 40 条，提交成功后保留前 20 条持久化项与最近 20 条窗口项；移除在途记录不解除提交锁，迟到回执不重建已移除目标。
- 本机未运行测试、构建、lint、格式或打包，验证由本 PR 的 GitHub Actions 完成，结果见下；该回归不读取真实会话、日志或凭据，macOS 保持暂停。
- [PR #229](https://github.com/SophiaData/AgentTerm/pull/229) 已合入 `main`（`4313cf0842da637d09651b4d4fe64954ae928559`）；最终源码提交 `8956985125572a029bbb8245ed552d8f41c1cc2c` 的 [Project quality 52637256400](https://github.com/SophiaData/AgentTerm/actions/runs/52637256400) 与主线 [Project quality 52638496144](https://github.com/SophiaData/AgentTerm/actions/runs/52638496144) 全部启用项通过，独立复审为 `APPROVE`，macOS 保持暂停。

## 2026-12-30 · Windows 安装版长时活跃任务待核实与显式续接（PR #228 已合入）

- `session_history` 后端回归覆盖合法根进程 PID/启动 token/隔离证明跨重开回读、只有 PID 或 token、只有隔离标志、零 PID、非法 token 元数据拒绝写入，以及旧记录不含新字段仍按默认值读取。续接门禁测试覆盖正常结束记录、同工具同 CLI 活跃会话、缺少恢复证据、Windows 下旧进程退出或 PID 复用才允许、旧进程仍存活时阻断；显式确认必须精确匹配最新未结束记录，旧记录、旧快照、空来源和已结束记录误确认均拒绝，失败不改写原记录。
- 前端回归覆盖异常未结束记录在 `recoveryAllowed` 缺失或 `false` 时禁用「确认接续」并显示后端原因，只有显式 `true` 且具备 CLI 会话 ID 才启用；只有点击异常记录才传递源历史记录 ID，正常历史续接和更新自动恢复不传。显式续接启动失败不创建成功标签且可重试，历史重读失败保留原待核实记录，较早的迟到读取结果不能覆盖较新的历史结果；用户切换标签、切走项目或回启动页后，迟到的续接只登记标签，不抢焦点也不写回过期错误。
- Windows PTY 回归覆盖真实 `.cmd` 根进程直接启动写入自身 PID 并睡眠的 PowerShell 后代，PID 先写临时文件再原子移入目标位置；并发排空 PTY 并响应光标/终端查询，将 Windows 关闭管道时的 BrokenPipe 视为 EOF。测试检查后代仍在 Job 内，显式终止根 `cmd.exe` 后核对后代仍存活且仍在 Job 内，再关闭 Job 句柄核对后代退出；超时只输出根是否退出、PID 文件/暂存文件是否存在的安全状态。恢复门禁回归覆盖根 PID 已消失但 `process_tree_isolated=false` 时继续拒绝。该测试不使用模拟的 Job 成员身份。
- 更新恢复快照回归覆盖正常结束记录仍可补齐 `cliSessionId`，未结束记录和被同工具、同项目、同 CLI 会话较新异常覆盖的项会被过滤；过滤后快照为空时返回与落盘一致的 `None`。
- Windows `Build packages` 的 `windows-codex-reference` 作业在现有 Codex 桌面输入和原生审批后运行 `--desktop-codex-recovery`。探针使用真实 Codex 0.180.0、隔离 `CODEX_HOME`/`HOME`/`USERPROFILE`、临时项目和本地 `/v1/responses` 回环；保持请求活跃至少 60 秒，并在保持循环及结束点持续断言 `recovery-disconnected` 与 `recovery-long-timeout` 不存在，确认模型连接未提前断开或超时，不只依赖 `codex.exe` 仍存活。随后只强制终止桌面根进程，核对旧 Codex 退出、连接断开、重启后「结果待核实」和确认前无自动启动或重发；点击「确认接续」后核对明确 `resume <id>` 且无 `--last`，再发送新引用并核对原上下文只出现一次。
- 恢复探针在重启后、确认前核对 `Get-CodexChildCount` 为 0，防止未确认就自动启动 CLI；该检查只读进程树，不终止或复用按需 app-server PID。新引用实际等待 `recovery-after` 回执；fixture 要求 after 请求必须发生在 `codex-recovery-after-submit` 之后，任何第二次仅含 before 的请求即使点过确认也标记 `recovery-auto-retry`。
- Windows 安装态 Claude 会话隔离探针在最后一次 `session-a-after-close` 提交前记录隔离 `CLAUDE_CONFIG_DIR/projects` 下 `.jsonl` 元数据；提交成功后，只有同一文件长度实际增长或新增非空会话文件，且随后约 750 ms 无元数据变化才关窗。目录短时不可读、文件减少或回到基线继续等待，不读取正文、不输出路径；fixture 诊断只输出白名单会话标记的缺失、重复和意外计数，不放松上下文、审批、隔离和重启恢复断言。
- 该探针只使用本地回环和临时数据，不需要用户真实登录、真实账号或凭据，不代表真实在线模型或账号验收。本机未运行测试、构建、lint、格式或打包；[PR #228](https://github.com/SophiaData/AgentTerm/pull/228) 最终 head `72cd0a54a0b3cd75507d2ca3a29b0572cdd13fd0` 已合入 `main`（`d76050da10a5e2a08961621bde27347dda8ebbdf`），主线 [Project quality 52629459721](https://github.com/SophiaData/AgentTerm/actions/runs/52629459721) 通过；旧 run `52620940329` 与 `52621945108` 仅作为失败证据，不代表修复前已通过，macOS 保持暂停。

## 2026-12-30 · 外部 Codex 活跃轮次显式中断（PR #227 已合入，PR 质量门 52611101577 通过）

- 后端 `codex_interrupt_thread` 校验 UUID、已登记项目、已加载非临时会话与当前精确轮次，确认前后重读项目登记，再发送 `turn/interrupt` 和协议规定的 `turnId`。取消不发送；发送后服务端错误、断线、超时或其他不确定回执统一保留“中断结果待核实”语义，不自动重试。
- 前端回归覆盖活跃轮次入口、确认后只调用一次、成功回执仍需手动只读核对、失联后保留原轮次且核对仍显示运行中、明确取消不留核对入口，以及切换项目后丢弃在途迟到响应。非活跃状态不显示中断入口。
- 扩展 `native_turn_steering_and_persisted_resume` 真实 Codex CLI 回环探针：先保持一个活跃模型请求，确认错误 `turnId` 被原生服务拒绝且当前轮次继续运行；再中断精确当前轮次，等待只读核对进入 `interrupted`，并在重启恢复后确认原会话中的中断状态可回读。Fixture 使用隔离配置和本地 `/v1/responses` 回环，不产生真实在线模型或账号验收结论。
- 功能验证提交 `5108621512e4cb5f53438465c6c0270c8e1d808a` 的 [Project quality `52611101577`](https://github.com/SophiaData/AgentTerm/actions/runs/52611101577) 全部启用项通过：`changes`、`frontend`、Windows `rust-windows` 成功，真实 Codex 0.180.0 CLI 回环日志确认 steer、原精确中断进入 `interrupted`、待核实回执后只读核对及重启恢复回读，后续 HTTPS pairing、审批和远程流程也通过；文档同步后的 head `b478b0b112fa504b1be4699324635f2d1b16cd25` 的 [Project quality `52612239422`](https://github.com/SophiaData/AgentTerm/actions/runs/52612239422) 也全部通过。PR #227 已合入 main（`2992fbb1de09af96204ad912565a5ab6c9206bf2`），主线 [Project quality `52615129988`](https://github.com/SophiaData/AgentTerm/actions/runs/52615129988) 通过。macOS 测试保持暂停；本机未运行测试、构建、检查、格式、lint 或打包。本轮无需用户真实登录，回环证据不代表真实在线模型或账号验收。

## 2026-12-30 · Windows 安装版 Claude 待批期间跨会话输入隔离（PR #226 已合入，PR 质量门 52603136250 与主线 Project quality 52606947929 通过）

- 扩展 Windows 安装态真实 Claude CLI 探针：第一会话第二次 Write 待批时，先经真实 UI 新建并启动第二会话，提交独立 `session-b-pending` 文件引用。UIA 在引用前核对唯一选中标签，引用操作聚焦 xterm 后再以唯一可见的 `Terminal input` 编辑框核对 CLI 输入焦点，确认前台窗口后才发送 Enter；回环 fixture 核对第二会话仅携带自己的首轮上下文，没有继承第一会话的文件引用或工具回执；此时第一会话仍无拒绝标记、拒绝文件、继续输入或错误回执。
- 明确切回第一会话核对唯一选中标签后，复用已有真实 CLI 焦点，或点击该会话唯一可见的 `Terminal input` 终端并以当前前台窗口核对焦点，再按 Esc 拒绝原工具 ID，随后发送 `session-a-continued`。fixture 核对继续输入请求同时携带第一次 Write 的成功回执和第二次 Write 的原工具 ID 用户拒绝回执，且第二会话已先收到自己的引用；拒绝文件始终不存在。
- 保留既有第二会话 `session-b` 收到后 A→B→A 路径、第二会话关闭确认、第一会话关闭前最后消息以及桌面重启后 `session-a-resumed` 完整上下文；`DesktopReferenceFixture` 逐步断言安全标记顺序、会话上下文和工具回执隔离，不以单看文件存在或固定延时替代证据。日志只输出固定安全标记。
- `DesktopReferenceFixture` 不把完整 HTTP 请求体相等当成会话身份：无 `Write` 的辅助请求在 `do_POST` 最前分流，按整组已出现标记的 A/B 归属、引用、提交文件和工具回执做安全校验后返回固定无副作用文本，不调用单 marker 解析，允许同一会话多个历史标记被合并或重复但拒绝 A/B 混用、B 携带 A 引用或工具回执、未提交标记、新越序回执和拒绝文件；无阶段写入或工具响应。带 `Write` 的主交互保持严格路径：每个 marker 在独立用户消息中只计一次且同一消息不混合其他 marker，核对阶段前驱、会话上下文、工具回执和所属会话；首次成功后落阶段文件，同会话同上下文同轮再次出现只回放成功文本且不重复发工具或推进。最新用户消息带 marker 时始终走 marker 路径；无当前 marker 时，只有最新用户消息的新增 `tool_result` 才进入 approved/denied 分支。日志只输出固定安全标记、A/B 标记计数和布尔/数字摘要。
- 初始提交 `cd5e9e4` 的常规 [Project quality `52584301749`](https://github.com/SophiaData/AgentTerm/actions/runs/52584301749) 全部启用项通过，主会话复核 PASS；Windows [Build packages `52585696915`](https://github.com/SophiaData/AgentTerm/actions/runs/52585696915) 的 desktop job `162713890025` 已走通首次批准并在 `CLI input did not receive focus` 失败：点击当前已选标签会把焦点留在标签按钮，文件引用前不应提前要求 CLI 焦点。该修复待同 PR 新提交的 GitHub Actions 验证。
- Windows Build packages `52589696316` 的 desktop job `162727691813` 已真实收到 `session-b-pending` 响应，但 fixture 的请求体幂等假设过窄并产生拒绝标记。Windows Build packages `52592750884` 的 desktop job `162738205337` 续证：`session-b-pending` 成功响应后仍出现重复 marker 请求和拒绝；已知同轮可产生多个请求，尚不能证明所有重复 marker 都是同一 HTTP 请求重试。Windows Build packages `52596616594` 的 desktop job `162751530351` 证明 A/B 主交互均成功到 `session-a-switch`，失败点是 `hasWrite=false` 辅助请求把同一会话的多个历史 marker 合并为一条文本却被当成 `marker=invalid`；本轮辅助路径与主路径分流修复待同 PR 新提交验证。
- Windows Build packages `52599349811` 的 `windows-codex-reference` job `162766413721` 已输出真实 Codex 三次文件引用与显式会话续接成功消息，随后在 `scripts/check-native-codex.py` 的临时目录收尾抛 `Windows Codex desktop temp directory was not removed`。根因是 `agenttermd --stop` 仅异步发送停止 RPC，已断开的连接处理线程仍可通过 `storage::save_state()` 重建隔离目录；上一提交 `509967d` 仅以单次 `root.exists()` 结果为结束条件，可能漏掉目录暂时消失后的晚到重建，已被只读 review 阻断。当前补强先等待隔离 `agenttermd.lock` 释放作为 daemon 退出证据，再保留 `WinError 32/33` 重试，并要求目录连续 1 秒不存在，期间重建则重新删除，超时明确报告 daemon 未停止、文件仍锁定或目录未移除。该补强待同 PR 新提交的 Windows Build packages 验证。
- 本机未运行测试、格式、构建或打包；完整验证已由 PR #226 GitHub Actions 给出并合入 main，Windows [Build packages `52604370817`](https://github.com/SophiaData/AgentTerm/actions/runs/52604370817) 与主线 [Project quality `52606947929`](https://github.com/SophiaData/AgentTerm/actions/runs/52606947929) 通过，macOS 测试保持暂停。

## 2026-12-30 · ACP 受监督审批（PR #225 已合入，PR 质量门 52581602144 通过）

- Rust 状态与协议回归覆盖：`allow_always` 排在前的乱序选项、唯一单次允许、唯一单次拒绝、缺失/未知 `kind`、空 ID、重复 `optionId`、多候选、名称与结构化动作相反时的单次选择、快捷拒绝回退取消、显式 `sessionId` 不匹配拒绝、未携字段旧协议兼容、AgentTerm 不透明 UUID 稳定且不复用、原始数值/字符串 ID 原样返回、在途重复原始 ID 拒绝、旧响应排队后同原始 ID 复用时不通过旧回执且新回执成功返回原 ID、请求前台代次递增、写入失败后重试以及移动端一次性选项过滤。
- daemon 控制面回归覆盖：同一会话按较高快照版本同步新审批时替换旧 pending、保留当前与旧回执交由状态机按 UUID 丢弃；低版本旧同步和旧清理不能覆盖新请求或已排队回执；跨会话复用同请求 ID 返回 `CONFLICT`。
- 长期授权回归覆盖：热键入口拒绝 `allow_always` / `reject_always`，直接人工路径也拒绝缺少显式类型的选项；原生确认文案包含项目、会话、CLI 会话、当前操作、选项 ID、真实动作与「范围由 CLI 管理」，覆盖名称与动作相反；缺少 `optionId`、`tool_call_id` 错配、旧弹窗跨待批请求代次或确认期间请求变化均拒绝，确认后再次核对同一请求再提交。
- 前端回归覆盖：乱序选项下 `Alt+Y` 仅发送 `allow_once` 动作；缺失/未知类型、空 ID、重复 ID 或多 `allow_once` 均不发批准并保留待批；`Alt+N` 发送受校验拒绝动作，后端在缺失/未知/重复/歧义时回退取消；单次与长期选项都按 `kind` 显示动作语义并覆盖误导名称；长期选项明确标注「持续允许/持续拒绝（范围由 CLI 管理）」，人工点击走 `acp_respond_permission` 的后端确认路径；异常选项被禁用时仍可取消。
- 本机未运行测试、格式、构建或打包；完整验证已由 PR #225 的 GitHub Actions 给出并合入 main，主线 [Project quality `52582859566`](https://github.com/SophiaData/AgentTerm/actions/runs/52582859566) 通过；macOS 测试保持暂停。该切片只完成受监督审批与一次性快捷路径，不代表全功能自动批准已完成。

## 2026-12-30 · 外部 Codex 会话只读核对（PR #224 已合入，PR 质量门 52573367040 与主线 52575153008 通过）

- 工作台在向已加载真实 app-server 活跃轮次追加指令后保留原项目、会话和轮次的只读核对入口。后端 `codex_verify_turn` 复用 `Client`/`Proxy`、`registered_project_dir`、`thread/read(includeTurns=false)` 与 `thread/turns/list(itemsView=notLoaded)`，严格校验 UUID、已登记绝对项目、非临时线程和指定轮次；每次最多读取最近 20 轮，找不到或状态未知时返回待核实，不暴露正文。
- 前端与 Rust 回归覆盖运行中、已完成、失败、中断、冲突或结果待核实、明确取消、发送或核对失联的可操作说明、项目切换丢弃过期响应，以及查询不重发、不启动新会话或任务、完成不代表指令已执行或任务已交付。
- 扩展 `native_turn_steering_and_persisted_resume` 真实 Codex 0.180.0 探针，在隔离 app-server 中核对运行中/已完成/待核实轮次和错误项目拒绝，并检查重启恢复后的原轮次查询；该探针使用本地回环模型，不等同于真实在线模型/账号验收。
- 本机未运行测试、格式、构建或打包，完整验证交由本 PR 的 GitHub Actions；macOS 测试保持暂停。

## 2026-12-29 · 真实 Codex 在线模型与账号证据边界（未验证，非研发卡点）

- 任务 41 的 [Project quality 52564820619](https://github.com/SophiaData/AgentTerm/actions/runs/52564820619) 和 [Windows Build packages 52562447057](https://github.com/SophiaData/AgentTerm/actions/runs/52562447057) 证明的是隔离环境、真实 Codex 0.180.0 二进制与本地 `/v1/responses` 回环下的批准、Esc Abort 和继续输入，不代表真实在线模型或真实账号验收通过；不得把本地回环 fixture 写成真实在线通过。
- 真实在线模型/账号证据尚未验证。PRD 以真实 CLI、本机已有配置可用和阶段用户验收为准，不将用户重新登录、手动步骤或明确签字设为研发前提或继续开发条件。
- 真实账号证据边界：如后续记录真实在线模型/账号结果，须绑定实际候选 SHA/安装包、脱敏证据与时间，不记录账号、令牌、Cookie、对话正文或原始模型日志；缺少该证据只限制“真实在线模型/账号已验证”的表述，不阻塞后续任务。详细交接见 [任务 42 验收边界](handoffs/task-desktop-codex-real-approval.md)。

## 2026-12-29 · Windows 安装版 Codex 原生审批

- 在 GitHub Actions 的 Windows NSIS 安装版运行 `--desktop-codex-approval`，复用真实 Codex 0.180.0、隔离 `CODEX_HOME`/`HOME`/`USERPROFILE`、临时项目和本地 `/v1/responses` 回环；不修改生产 PTY 逻辑，也不扩展 macOS。
- 回环先返回一个 `exec_command` 工具调用，携带明确的 `sandbox_permissions=require_escalated` 与隔离临时项目内的工作目录；探针在按下 `y` 前确认批准文件尚未出现，按 `y` 后核对工具输出包含固定成功标记、项目文件存在且内容准确。
- 第二轮要求真实 Codex 在收到批准回执后发出另一个独立工具 ID 的 `exec_command`；探针按 Esc 取消/Abort，核对取消命令未创建文件，并确认两次请求使用不同 call ID。
- 第三轮发送继续输入，回环核对批准成功回执、第二个工具的 `aborted by user` 输出、`<turn_aborted>` 上下文标记和会话顺序，同时确认批准文件存在、取消命令文件不存在。失败只输出固定安全标记与布尔诊断，不输出原始请求、屏幕数据或真实会话内容。
- 本轮本机仅阅读源码与差异检查，未运行 Python/PowerShell 语法解析、格式、测试、构建或打包；完整验证交给 GitHub Actions。

## 2026-12-29 · Windows 安装版 Codex 重启续接

- 在 GitHub Actions 的 Windows NSIS 安装版复用 `--desktop-codex`，不修改生产 PTY 逻辑，也不扩展 macOS。探针先完成真实 Codex 0.180.0 的前两轮文件引用，再正常退出桌面。
- 退出后读取隔离数据目录的 `agentterm-update-recovery.json`，要求只有一个 Codex 恢复会话，其 `cliSessionId` 非空并与 `CODEX_HOME/sessions` 中真实持久化的 `session_meta.payload.id` 一致。
- 再次启动安装版，等待自动恢复；核对桌面子进程里的 `codex.exe` 命令行包含 `resume <明确会话 ID>` 且不含 `--last`，随后才允许发送第三份文件引用。
- 本地 `/v1/responses` 回环要求第三轮请求依次携带首轮用户项、首轮助手回复、第二轮用户项、第二轮助手回复和第三轮用户项，且末条用户项精确为第三份文件路径。失败只输出固定安全标记，不输出原始请求、屏幕数据或真实会话内容。
- 正式运行 [Build packages 52544228834](https://github.com/SophiaData/AgentTerm/actions/runs/52544228834) 在 `69ba66c5c17728b9006a6f7848aea5511ab6bf09` 上通过：`desktop (windows-latest)`、`windows-codex-reference`、`windows-data-workbench` 均成功。安装态日志依次出现 `first-reference-received`、`second-reference-received`、`explicit-session-resumed`、`third-reference-received`，并输出 `Windows installed desktop resumed an explicit Codex session and sent a third file reference through the real CLI`。
- 本轮本机仅阅读源码与差异检查，未运行 Python/PowerShell 语法解析、格式、测试、构建或打包；完整验证交给 GitHub Actions。

## 2026-12-29 · Windows 安装版 Codex 桌面输入

- 在 GitHub Actions 的 Windows NSIS 安装版运行 `--desktop-codex`。工作流安装与 `quality.yml` 相同版本的真实 Codex 0.180.0，由安装版 AgentTerm 启动 Codex PTY，只使用 runner 内临时项目。
- 探针从项目文件面板引用 `codex-first.md`，核对 Enter 前没有 Responses 请求，Enter 后真实 CLI 向隔离的本地 `/v1/responses` 回环发送正确路径；完成首轮回复后再引用 `codex-second.md`。用户路径按独立消息去外层空白和引号后精确匹配，首轮助手回复按完整文本匹配；第二轮请求必须分别携带首轮用户项、首轮助手回复和第二轮用户项，且末条用户项就是第二份文件路径。
- 隔离 `CODEX_HOME`、`HOME`、`USERPROFILE` 和 WebView 数据目录，并在临时项目的 `CODEX_HOME/config.toml` 写入项目信任与自定义 provider 配置。探针不保留原始请求或真实会话内容，仅记录固定状态标记和失败点数。
- 根因验证：诊断运行 [52529644437](https://github.com/SophiaData/AgentTerm/actions/runs/52529644437) 在 `7cc8558` 上确认，向隔离 `home` 创建 `AppData/Local/Temp` 后，安装态 Codex 从 `codexProcesses=1` 保持到两轮引用完成，并输出 `Windows installed desktop sent two Codex file references through the real CLI`。原因是 `portable-pty` Windows 环境块由注册表覆盖 `TEMP/TMP`，隔离 `USERPROFILE` 下缺少该标准目录。临时 raw/registry 诊断与手动诊断 workflow 分支已清理，正式检查只保留该单变量修复。
- 本轮未在本机运行语法、格式、测试、构建或打包；验证交给 GitHub Actions。失败时只输出固定状态标记、`codex.exe` 进程数、临时会话文件是否存在、各回环阶段是否收到请求和 PowerShell 退出码，不输出原始日志、屏幕数据或请求正文。
- 正式运行 [52530158255](https://github.com/SophiaData/AgentTerm/actions/runs/52530158255) 在 `d59ff80` 上 Windows desktop 全绿，安装态 Codex 两轮引用成功；随后清理临时目录时因 `agentterm-board.sqlite3` 仍被占用抛 `WinError 32`。现已改为显式清理上下文：退出时再次向隔离数据目录发送 `agenttermd --stop`，仅对 `WinError 32/33` 重试删除，并在结束时确认目录无残留。
- 正式复验 [52532171004](https://github.com/SophiaData/AgentTerm/actions/runs/52532171004) 在 `97afa45` 上全绿：`desktop (windows-latest)` 通过，`windows-codex-reference` 完成真实 Codex 0.180.0 两轮引用并正常清理临时目录，`windows-data-workbench` 通过。
- 首次安装态 [Build packages 52514388257](https://github.com/SophiaData/AgentTerm/actions/runs/52514388257) 中 Claude 检查通过；Codex 在 11:58:57 报 UIA 按钮名为空，未找到 `Codex`，重启路径的 `Close-Desktop` 随后超时，尚未进入 CLI。这与旧运行 52441609310 在同一 runner 再次打开窗口后遇到空 UI Automation 树的情形一致。修正将 Codex 检查拆为独立 `windows-codex-reference` 作业，串行依赖 `desktop`，下载本次 `windows-x64-nsis` 并安装到独立临时目录后运行；`windows-data-workbench`、`publish-npm` 和 `publish-prerelease` 均串行依赖该作业，原有 Claude、移动 HTTPS、发布和 platform 条件保持不变。

## 2026-12-29 · Windows 安装版拒绝写入

- 在 GitHub Actions 的 Windows NSIS 安装版运行 `--desktop-reference`。回环模型只在已收到第一项成功回执的同一会话中发出第二个 Write，并为两项分配不同工具 ID。第二次请求等待 Esc，继续输入必须同时携带第一项成功回执与第二项用户拒绝的 `tool_result`。
- 按 Esc 前、继续输入后和桌面重启后分别检查 `denied.txt` 均不存在，同时核对 `approved.txt` 的内容。检查只使用 runner 内的临时项目。
- [Windows Build packages 52508507085](https://github.com/SophiaData/AgentTerm/actions/runs/52508507085) 在提交 `f6daf9f3f03ffae9200aed04f4e1461a14e61f36` 上通过。Windows 安装态确认 Enter 后文件引用送达、批准第一项 Write、Esc 拒绝第二项 Write 后原会话继续，`session-a-continued`、`session-b`、`session-a-switch`、`session-a-after-close`、`session-a-resumed` 回执齐全，桌面重启后恢复原 Claude 会话。Mobile HTTPS 和完整 DDL 建模词根回环也通过。
- PR #219 已合入 main（`e85162472c1f04158c634f6e70d75574e731faa6`）。PR 质量门 [52510487350](https://github.com/SophiaData/AgentTerm/actions/runs/52510487350) 与主线 [52511813924](https://github.com/SophiaData/AgentTerm/actions/runs/52511813924) 的 `changes`、`frontend`、`rust-windows` 成功，macOS 按用户要求跳过。

## 2026-12-29 · 结构化复核事件完整性

- [PR #218 验证](https://github.com/SophiaData/AgentTerm/actions/runs/52502823677) 的前端、Windows Rust、Codex 和 Claude 两条结构化回归、真实 CLI 回环及 HTTPS 通过。合入 307673a 后的[主线检查](https://github.com/SophiaData/AgentTerm/actions/runs/52504203360)通过相同范围。
- [运行 52467444994](https://github.com/SophiaData/AgentTerm/actions/runs/52467444994) 的 Windows 输出完整性回归和双 Worktree SHA 交付通过，PR #217 已合入主线（3db15e8）。
- [运行 52470306059](https://github.com/SophiaData/AgentTerm/actions/runs/52470306059) 的 macOS 移动 HTTPS 探针报告证书校验失败。macOS 测试现已暂停，[运行 52498671459](https://github.com/SophiaData/AgentTerm/actions/runs/52498671459) 已取消。最终候选的前端和 Windows 结果见 [PR #218 检查](https://github.com/SophiaData/AgentTerm/pull/218/checks)。

## 2026-12-29 · 复核输出完整性

- 进程层回归覆盖恰好达到上限、超限后排空、无效 UTF-8，以及读到完整 JSON 后仍发生读取错误。工作流回归确认超限结果末尾包含 APPROVE 时，任务仍在一次返工后以 INVALID_REVIEW_DECISION 暂停。
- 本机仅做源码与差异检查。Rust 回归和 Windows 受管交付验证由 GitHub Actions 执行。
- [运行 52464845524](https://github.com/SophiaData/AgentTerm/actions/runs/52464845524) 的四项输出回归及单任务交付通过。并行交付出现 Windows 错误 183，新增共享复核目录并发创建回归，并检查同名文件仍会被拒绝。

## 2026-12-29 · 最新主线验收收口

- PR #211 的 Build packages run 52443281721 已通过 Windows 桌面、安装态文件引用、最小窗口、移动 HTTPS、Windows npm 包和 data workbench 验收，随后合入 main。
- PR #214 的 quality run 52454132917 与 PR #215 的 quality run 52456390160 全部通过。macOS job 按仓库 PAUSE_MACOS_QUALITY=true 跳过。
- 主线 npm 发布 run 52450548022 已通过 Windows、data workbench 和 quality 门，但 npm registry 返回 ENEEDAUTH。当前仍需 npm 维护者核实 agentterm 的可信发布授权，next 仍指向 0.2.0-rc.21。

## 2026-12-29 · Reviewer 输出日志上限

- 非结构化 Reviewer stdout 由后台有界排空，文件最多保留 REVIEW_OUTPUT_LIMIT 字节，并写入独立截断标记。本机不运行测试、构建或完整质量检查，验证交给 GitHub Actions。

## 2026-12-29 · 受管 CLI 诊断日志上限

- 修改 Coder 和 Reviewer 的 stderr 管道为有界尾部写入。每个诊断文件最多保留 DIAGNOSTIC_LIMIT 字节，并写入截断标记，避免长时 CLI 输出无限增长磁盘占用。
- 本机不运行测试、构建或完整质量检查。验证交给 GitHub Actions。

## 2026-12-29 · Windows npm 发布入口

- 未在本机运行测试、构建或打包。GitHub Actions 发布 job 会下载同一次 Windows x64 artifact，核对主线 SHA、版本、平台字段和仓库地址，再执行 `npm publish --provenance --tag next`。
- npm trusted publisher 配置待核实，`agentterm@0.2.0-rc.22` 尚未发布。
- 主线发布 run `52445134980` 的 Windows 与 data workbench 验收均通过，发布步骤在全局安装 npm@11.16.0 时因 runner 缺少 `promise-retry` 失败，尚未执行 registry publish。已改用 Node.js 24.24.0 自带 npm 11.21.3。
- 主线发布 run `52448200863` 的 Windows 与 data workbench 验收均通过，npm 11.21.3 将未加 `./` 的 tarball 路径解析为 git 规格并在发布前失败。已改为显式 `./npm-dist/...tgz` 路径。
- [run 52441609310](https://github.com/SophiaData/AgentTerm/actions/runs/52441609310) 的原生文件引用通过。独立最小窗口步骤安装 Claude CLI 后仍遇到空的 UI Automation 树。候选改为等待同一桌面实例的启动器就绪，验证最小客户区及入口后恢复窗口，再继续引用和审批。

## 2026-12-29 · Windows 安装态最小窗口验收

- 从 `main`（`64413c9`）增加 Windows 安装态 `--desktop-min-window` 探针。探针通过 UI Automation 取得已安装窗口，调用 Win32 调整到 720×520，读取实际窗口矩形，并确认 Claude Code 启动入口仍可访问后正常退出。
- 验收接入 `Build packages` 的 Windows desktop job，使用与 NSIS、文件引用和资源采样相同的隔离 runner。
- 该切片只证明窗口最小尺寸和入口可访问性，不代表真实登录账号输入、审批、真实业务数据、移动设备、签名、公证或 macOS 真机验收完成。
- 本轮不在本机运行测试、构建或打包，结果以该分支 GitHub Actions 为准。

## 2026-12-29 · Windows 安装态资源与数据工作台验收

- PR [#208](https://github.com/SophiaData/AgentTerm/pull/208) 已合入 `main`，合并提交为 `20e7e5e`。
- [Project quality run 52425947061](https://github.com/SophiaData/AgentTerm/actions/runs/52425947061) 的 `changes`、`frontend` 和 `rust-windows` 通过，macOS job 按当前安排跳过。
- [Build packages run 52425946146](https://github.com/SophiaData/AgentTerm/actions/runs/52425946146) 通过 Windows 桌面打包、NSIS 安装、桌面启动与清理、native project-file reference、Windows npm 包移动 HTTPS，以及独立的 Windows data workbench 安装态检查。
- 资源探针在隔离安装目录中识别桌面、WebView2、`agenttermd` 和 Claude CLI，分别记录空闲阶段、CLI 回环请求执行阶段和审批写入后的 RSS、累计 CPU 时间及日志/transcript 字节数。
- 本轮完整测试、构建和打包均由 GitHub Actions 执行，未在本机运行测试、构建或打包。macOS 测试保持暂停。
- 该结果是 Windows 安装态和回环 fixture 证据，不代表真实登录账号、真实业务数据、实际移动设备、长时资源预算、签名、公证或 macOS 真机验收已经完成。

## 2026-12-05 · 第一版 Agent 工作区 UI 主线纠偏（Windows/macOS CI通过，桌面待验）

- 按用户反馈暂停后端终局扩展，第一版聚焦本机项目/会话工作区：真实 CLI 会话为中心，默认任务上下文侧栏，项目文件与任务面板互斥；统一项目栏、标签、面板间距和 Slate/单一运行强调色。
- 首屏 UI 收敛切片：宽屏启动台改为顶部对齐、受控 720px 内容宽度并收紧纵向间距；任务右栏保持 420px 与现有 overlay/单列断点，仅压缩标题、说明、卡片和错误提示间距。
- 浏览器缺少 Tauri bridge 时，任务读取错误增加纯展示标记并使用紧凑中性提示；仍保留 `role=alert`、错误详情、重读入口和操作阻断，真实后端错误仍保持普通醒目错误态。未改变 IPC、后端状态机或 CLI 权限。
- 新增 2 条 DOM 回归：bridge 缺失不冒充任务成功，真实后端错误仍可见且可重试；受影响的 `App.dom.test.tsx` 15 条通过。
- 本轮本地 `pnpm check` 14/14 通过：前端 27 文件 270 passed，Rust/TUI/build 通过。共享 Playwright 预览确认 2560×1215 下启动台内容从 y=155 开始、宽度 720px，任务右栏仍为 420px；浏览器仍因缺少 Tauri `invoke` 显示诊断错误，未将其当作桌面验收。
- 提交 `e47b235` 的 GitHub Actions run `47465332576` attempt 2 已通过：Windows 与 macOS 两个 job 均成功；首次 attempt 的 macOS 既有 `AcpComposer` 用例出现一次性失败，重跑后通过。
- 真实 Tauri 源码版通过临时 identifier `com.sophiadata.agentterm.dev` 启动，窗口路径为 `src-tauri/target/debug/agentterm.exe`。1100×720 窗口截图确认项目/会话左栏、中间启动台/CLI 主舞台、默认任务上下文右栏均可见，右栏约 420px，启动台 CTA 和任务刷新/重读入口可达。旧安装版未关闭，源码开发进程已停止。
- 720×520 最小窗口截图受 Windows 窗口层级/屏幕采集干扰，未取得可信画面；未将其记为通过。
- 通过 Windows UI Automation 在源码版窗口完成一条真实主路径：已登记 `AgentTerm` 项目 → 选择 Claude Code → 打开真实 Claude CLI 会话 → 窗口出现会话标签、终端区、运行中状态和任务关联区 → 行内确认结束 → 标签变为“已结束 · 已停止”，测试会话对应 CLI 进程退出。未发送业务提示词，未验真实输入/审批/输出内容；文件面板互斥、最小窗口和完整任务创建仍未验。第一版 UI 尚未完成，不宣称可发布。

## 2026-12-04 · 并行开发与中断保存规则

- 本轮仅修订开发文档；检查结果与后续 CI 见 [任务交接记录](handoffs/parallel-checkpoints.md)。历史代码测试、安装包与实机验收结论不据此升级。
- 前一阶段规则候选提交 `5a3718790e4c0edc480ebf9528dd5d5bf8dd6d68` 的 [GitHub Actions 47285942900](https://github.com/SophiaData/AgentTerm/actions/runs/47285942900) 三个 job 均成功，Linux/macOS/Windows 完整 `pnpm check` 通过；该阶段本地仅做文档格式、结构与 15 项契约检查。后续基础文档和导航有实质变更，必须核对 [PR #127](https://github.com/SophiaData/AgentTerm/pull/127) 当前候选及合并后主线的检查，旧结果不覆盖新变更。
- 阶段性 WIP 提交允许检查未完成或失败，必须如实记录；交付/合并仍以候选提交的完整 `pnpm check` 为准。当前普通任务分支推送不触发质量门，通过草稿 PR 获取 GitHub Actions 验证。
- 主会话顺序自审，无子代理或独立 cc PASS；合并状态以关联 PR 为准，未宣称其他活跃会话已经读取执行。

## 2026-12-04 · 分发工作台持久队列身份 CAS 切片（未执行）

- 队首 promotion 现在必须携带并在同一账本锁内匹配完整队列身份 `(task_id, project_id, request_id, summary)`；旧 revision、队首身份错配和并发竞争不能越过 FIFO，拒绝路径不追加账本记录。

- 修正账本状态机：空闲队列变更不得漂移 `generation`；`RecoveryRequired` 期间允许安全队列变更，避免写入下一次读取即损坏的记录；普通 `claim` 不能越过已有队列，active 任务不能在锁外竞态下重复入队。
- 已补 Rust 回归断言：四字段身份错配保持队列/active/文件字节不变、空闲 generation 漂移 fail-closed、RecoveryRequired 队列变更后账本仍可读、已有队列阻断新 claim、active 重复入队保持账本不变。尚未运行这些用例、`pnpm check` 或 GitHub Actions，不能宣称编译或测试通过。
- 已补 promotion 文档 gate 回归：缺失文档、task_id/generation 错配和 journal 损坏均拒绝 promotion，并断言账本队列/active/revision/原始字节保持不变；匹配文档才允许绑定新 generation。尚未运行这些用例、`pnpm check` 或 GitHub Actions，不能宣称编译或测试通过。
- 已补前端 QueueList 回归：同 `taskId` 不同 `requestId` 的取消状态隔离、取消失败清理、未知状态按钮禁用；React key 和 pending 状态均按请求身份区分。尚未运行组件测试或 `pnpm check`。
- queued 请求现可独立保存 `requestSourceSessionId`：旧 4-token 队列记录读取为来源未知，首次写入迁移到新格式；来源 session 只作审计元数据，不复用 active owner 或执行 `sessionLink`。新增显式 `attach_queued_task_plan` 命令，在队首 revision/FIFO 锁内补建匹配计划；只有补建计划后才允许显式 promotion，仍不会启动 CLI。尚未运行迁移/命令回归。
- 工作台现提供队首“补全计划并预留”显式入口：提交 `PlanInput` 后只执行计划 gate 与 `Reserved` promotion，不启动 CLI；队列释放后的自动 promotion 仍未启用。已有文档不会覆盖，重复相同计划可幂等读取；队首被消费后前端会清理“正在预留”状态；同 ledger revision/generation 下队列身份不一致的迟到快照会被拒绝。
- `release_completed` 现在在账本 CAS 锁内重新读取任务文档，核对计划、证据、产物摘要和进程退出状态，再释放 active；文档/证据在核验后变化时不会释放；新增 callback 失败保持 active 的账本回归。尚未运行释放竞态回归。
- 前端快照接收会拒绝同 ledger revision/generation、同文档 revision 下缺失或身份不同的旧队列数据；旧后端省略 queue 时不会覆盖已读取的新队列。尚未运行组件回归。
- “补全计划并预留”采用两阶段失败关闭：先在队首 CAS 下幂等保存计划，再用最新账本 revision promotion；文档已保存但 promotion 未知时，队列仍保留，重读同一计划即可核实，不自动重建或重复派发。已补前端 IPC 回归断言：传递当前 revision/计划且不调用 `dispatch_controlled_task`；尚未执行该回归。
- 尚未验证来源 session 的真实 Tauri IPC、该入口的真实桌面 IPC、未知结果恢复、真实 CLI 派发/停止/超时/恢复，以及 Windows/macOS 无残留进程验收。

## 2026-12-03 · 会话项目授权与 Agy 配置写入安全修复（GitHub 验证待执行）

- 修复 `start_session` 后端未校验项目登记的问题：启动前重新规范化并核对 `ProjectStore`，授权锁覆盖后续 MCP/PTY 启动副作用，未登记、已移除或路径变化的项目在 MCP token、Agy 配置和 PTY 启动前失败；已授权的 canonical 路径直接传入启动流程，文件浏览复用同一登记路径校验。
- 修复 Agy MCP 配置写入的固定临时文件竞态：拒绝目标及全部祖先路径中的链接与 Windows reparse point，使用随机同目录 `create_new` 临时文件、写入同步；Windows 已存在目标使用 `ReplaceFileW` 尽量保留目标 ACL，首次创建才使用 `MoveFileExW`；保留原配置失败关闭。
- 新增登记路径生命周期、固定 `.agentterm.tmp` 不被覆盖、Unix 符号链接目标拒绝回归。曾误在本地运行 Rust 单测与 Windows 目标编译，但**不作为本轮验收证据**；按用户要求由 GitHub Actions `quality.yml` 的 macOS/Windows 工作流验证，Ubuntu 不纳入本阶段门禁。
- 未执行真实桌面 GUI、安装包、跨进程竞态、Windows junction/reparse 与生产配置验收；CI 通过也不能替代这些验收。

## 2026-12-03 · rc20 会话结束竞态补修与验收准备

- 主代理复核发现真实 P1：显式 stop 与 PTY watcher 没有统一最终化所有权，stop 可能先移除 live session，导致 reader 尾输出、finished 快照和用户停止原因丢失；同时历史 `output_bytes` 取可裁剪 scrollback 长度而非累计字节。
- 修复限定在 `src-tauri/src/sessions.rs` 与 `src-tauri/src/session_history.rs`：stop 先登记显式原因，由 watcher 统一等待读取收尾、封存 finished 快照并只写一次 End；历史字节统一使用 `OutputBuffer.end_offset`；重复 End 先校验载荷再按 first-wins 忽略。
- 新增回归：累计输出超过 scrollback 上限仍保留总字节计数；带有效摘要但非法字段的重复 End fail-closed。定向 Rust 回归通过：sessions 48 passed / 1 ignored，session history 17 passed；新增两条均通过。
- 完整 `pnpm check`：14/14 项通过，Vitest 27 文件 260 passed，Rust `agentterm_lib` 257 passed（4 ignored），TUI 18 passed；本轮尚未重新生成 rc20 安装包，也未完成 Windows/macOS 实机 GUI 验收。
- 已知残余：历史 End 写入失败仍只记录错误并继续，尚无持久 outbox；列为下一轮持久化可靠性债务，不以本轮通过替代。

## 2026-12-03 · Claude 风格 ACP 对话界面改版与 `v0.2.0-rc.20` 发布准备

- 在基于 `origin/main`（`5c40bef`）的 `feat/claude-acp-ui` 分支完成 ACP 对话界面改版（`src/acp/AcpRichText.tsx`、`src/acp/AcpComposer.tsx`、`src/acp/AcpSessionView.tsx`、`src/acp/AcpSessionView.test.tsx`、`src/styles.css`），同步将版本升至 `0.2.0-rc.20` 并更新 `CHANGELOG.md` 与 `docs/tasks.md`。
- 完整保留 `origin/main` 既有代码块原文复制、图片读取隔离、停止确认与折叠预览约束，新增 GFM 表格与列对齐、安全外链（含括号 URL）、复选框、分割线、删除线、斜体、多行引用、工具分类徽标/参数摘要、紧凑状态栏与轮次计时器、输入框自动高度调节及 `Alt+Y`/`Alt+N` 审批快捷键。
- 本地运行 `pnpm format && pnpm check` 全量 14/14 项通过：模板契约 15/15、Prettier/ESLint/TypeScript/发行版版本校验全绿、Vitest 27 文件 260 passed、Rust `agentterm_lib` 255 passed（4 ignored）与 `agentterm-tui` 18 passed、Vite 59 模块与 release TUI 构建通过。未在真实桌面 GUI 直接人工点按，待合并 `main` 后触发 GitHub Actions 双端构建与实机验收。

## 2026-12-02 · 取消 Agy 额度展示功能与 `v0.2.0-rc.19` 发布准备

- 按用户明确指令，在 `fix/remove-agy-quota` 分支通过 `git revert -m 1 36a2bae` 完整回退 PR #120（移除顶栏 `workspace-quota-chip` 展示、`useAgyQuota` 轮询 Hook、`types.ts` 限额格式化函数、Rust 后端 `tools::get_agy_quota` 接口及相关前后端单测，共 8 个文件 `+2 / -706`）。
- 同步将版本升至 `0.2.0-rc.19` 并更新 `CHANGELOG.md`、`docs/tasks.md`；在 `fix/remove-agy-quota`（产品提交 `6fed56e`）上本地运行 `$env:RUST_TEST_THREADS='1'; pnpm check` 全量 14 项通过：模板契约 15/15、Vitest 27 文件 259 passed、Rust `agentterm` 255 passed（4 ignored）与 `agentterm-tui` 18 passed、Prettier/ESLint/TypeScript/Clippy/Build 全绿。待 GitHub 三端 CI 通过后合入 `main`、触发打包并发布 `v0.2.0-rc.19` Pre-release，同时同步移除 `feat/teambition-delivery` 分支的额度展示代码。

## 2026-11-29 · DSH 第三轮 Windows 专项验收与窗口配置补修

- 初始产品28d7a6d通过三端CI46258442546，Windows构建46261177353的两份artifact摘要匹配。
  原生文件选择上传图片，ACP合成接收端SHA256与源文件一致；系统图片剪贴板经Ctrl+V预览/Enter发送到达。
  后续截图发现缩略图为破图，不能以存在Image节点算视觉通过；原生拖放未进入HTML附件处理。
- 最小修复src-tauri/tauri.conf.json：dragDropEnabled=false，依据已安装Tauri schema对Windows HTML拖放的要求；
  CSP保留default-src与style-src，仅新增img-src 'self' data:。产品e344986三端CI46262420244、Windows构建46262418070均通过。
  两份新artifact摘要匹配GitHub，复验使用此提交的便携版，不混用初始包的运行结论。
- 新包图片缩略图截图正常；受控Windows Forms OLE拖入图片并发送，接收端SHA与源文件一致；原生Ctrl+V也送达一张图片。
  拖拽探针初期未启动鼠标按下/受隐藏窗口影响的尝试不计通过；最终实际鼠标按下启动，QueryContinueDrag控制drop，效果Copy且附件收到。
  这验证Windows OLE到WebView/ACP路径，不泛化为资源管理器拖拽源。剪贴板图片会重编码，不要求与源PNG逐字节相同。
- 真实中文输入法组合中Enter仅确认拼音、接收轮数不变，下一次Enter发送；另一轮空格选出“你好”仍不发送，再Enter仅新增一轮。
  只覆盖本机当前输入法，不代表全部输入法。缩略图/拖图和文件结果窗口截图由主代理查看；一次屏幕区域抓图错位已回收，后续用窗口句柄捕获。
- 真实DSH由已安装DeepSeek Harness进程接续新建合成会话；图片回复包含AT 7316/蓝色，但明确是对图片描述的转述，不计原生模型视觉通过。
  @补全选择“设计 文档/接口 约定.md”保留空格/中文；glob/read工具实际读取合成目录文件并返回AT-INPUT-FILE-9824。
  首次提示的@前无空白，未触发补全，由DSH查找文件；随后另用带空白的@触发补全并发送，分别记录，不混称同一次操作。
- 原生延迟读回调/失败发送竞态、长时/重载未在实机再造，沿用组件回归，不能称全部第三轮场景均已原生覆盖。
  非阻塞建议保留：清空/移除时增加abort不立即结束Promise的迟到错误回归，已在PR记录。
- 所有测试标签/CLI退出，测试WebView缓存、执行器及空恢复记录/锁核对路径后移入回收站。日常51d560c恢复PID26648、0标签，EXE摘要不变；
  项目/定时任务摘要不变，历史新增合成会话；主任务账本idle revision16。不读取原剪贴板或真实对话，不改变全局模型配置、不登记外部项目。
- 证据E:/AgentTerm-packages/20261129-e344986/acceptance/acceptance-evidence.json，verify-acceptance.py交叉断言通过。
  最终文档CI与配置增量/证据独立复核以PR #115为准；未合并、发布或覆盖日常安装。

## 2026-11-29 · DSH 第三轮输入与附件

- 新增输入回归修复前13条中9失败4通过；额外会话回执回归复现旧发送失败提示进入新会话。
  修复后18条输入组件、2条旧发送回执和既有28条共48条通过，Vitest单worker且禁文件并行。
- 覆盖延迟读取/失败、清空/移除/卸载、旧成功/错误回调、并发4张限额与选择顺序、类型和6MB限制、
  上传/粘贴/拖入、隐藏后切回保留草稿和图片、失败重试、发送期间继续编辑、成功仅清本次内容。
  组合事件/229键码不发送、不执行补全或向父组件冒泡Esc；普通Enter去重，Shift+Enter与多行文本保留。
- 含中文/空格路径只验证补全后的原文文本传递，不声明结构化文件附件或DSH实际读取成功。
  旧发送成功/失败回执不清新会话草稿、不写新会话错误、不改变新会话上翻位置。
- 移除图片归属保护后，迟到回调回归准确失败；finally逐字节恢复后18条输入回归通过。
  旧图片用例改为等待真实FileReader产生预览，不能把新出现的“读取中”占位当作读取完成。
- 本地定向TypeScript、ESLint、Prettier、diff与项目契约检查；完整三端CI和顺序独立只读复核以本轮PR回执为准。
  证据在backups/dsh-input-attachments-20261129，包括baseline、send-switch-baseline、focused、mutation、restored。
- 本轮没有操作日常应用或真实DSH会话，没有模型调用、剪贴板读取或刷屏测试。真实Windows输入法、
  原生粘贴/拖拽/收图、重载和长时仍未验；未合并、打包、发布或更新安装。现有51d560c日常版保持。

## 2026-11-29 · 前两轮 DSH 改进合并与日常安装

- 用户明确同意执行交付。#113以原head 2b5192e合并为a15e88c；#114改目标为main，核对仍9文件差异后，
  以原head d6ff0ed合并为ac362b2。两次main检查46244745569/46244807309均成功，最终三端全部通过。
- ac362b2的完整Git树与已复核d6ff0ed一致；相对已验收包51d560c仅4份文档不同，产品源码一致。
  安装继续使用构建46242080939的既有NSIS包，没有重复编译、发起模型测试或发布Release。
- 旧版确认0标签/无定时任务/无CLI子进程/账本idle，按PID+启动时间+路径核对后退出。
  旧目录和快捷方式先备份至项目backups/dsh-delivery-20261129；NSIS静默安装退出0，目标E:/AgentTerm/app-51d560c。
- 安装EXE与已验收便携EXE仅3字节安装器标记UNK→NSS不同，其余逐字节一致；旧bad3ef5的EXE与卸载器均保持原摘要。
  桌面与开始菜单快捷方式均指向新目录；从桌面入口正常启动PID55172，单实例/响应正常/0标签、无CLI子进程，账本idle revision16。
- 安装前、安装后及启动后的项目/会话历史/定时任务文件摘要一致。本安装阶段未新增测试会话，
  前次专项验收新增的合成历史仍保留；不把此前测试全过程描述为历史未变。旧版本完整保留可回退。
- 证据E:/AgentTerm-packages/20261129-51d560c/installation/，含安装回执、二进制比对、快捷方式、数据摘要及启动记录。
  本次未重复功能验收，沿用同产品代码的既有实机证据；长时运行、实机重载仍未验。
  安装文档单独提交到codex/dsh-install-record，不混淆产品与文档提交；安装态只读复核以本次交付记录为准。

## 2026-11-29 · DSH 第二轮 Windows 阅读专项验收

- 用户要求验收后，固定产品提交 `51d560c`，三端完整CI `46241425902` 已通过；Windows构建
  `46242080939` 成功，便携EXE和NSIS包已下载，两份artifact SHA-256匹配GitHub，未覆盖安装。
- 真实Windows测试版配合静默合成ACP：工具/思考初始折叠、失败摘要可见；鼠标展开、Enter收起、
  空格展开通过，工具从执行中变为完成后保留展开，手动收起后最终回复不重开。思考手动展开保持，第二轮可继续。
- 应用“复制输入”“复制输出”和代码块复制后，Windows系统剪贴板逐字符匹配合成原文，长度43/26/20，
  包括中文、CRLF、制表符、尾空格及最后换行。仅在测试按钮确实改变剪贴板序号后读取，未读取原有剪贴板。
- 新建真实DSH合成会话并在测试版接回，子进程路径确认为已安装的DeepSeek Harness.exe。
  在原生界面请求只读取合成项目的reading-sample.txt，read工具完成且默认折叠，返回预期代码及AT-READING-REAL-OK。
  实际鼠标/Enter/空格展开收起通过，下一轮返回AT-READING-REAL-NEXT且工具仍展开。关闭后标签0，DSH进程退出。
- 真实DSH额外滚动尝试中，回复在上翻前已结束，未覆盖输出期间，不计通过。另用可控合成ACP在真实Windows
  执行中上翻，工具更新及最终回复后滚动仍为0%，点击回到底部变100%；这项为原生界面加合成输出的证据。
- 三张应用窗口截图已逐张查看，工具摘要、详情、错误和代码显示可读；首次键盘前台校验失败时没有发键，
  后续确认测试窗口在前台才完成鼠标/Enter/空格验收。没有因此修改产品代码。
- 测试结束后所有测试标签和进程退出；恢复记录/锁、合成可执行文件及三组WebView缓存核对路径后已回收。
  原bad3ef5正常环境恢复，单实例、响应正常、0标签，EXE摘要不变；项目与定时任务摘要不变，历史新增合成记录。
  不删除DSH合成会话历史，脚本和验收证据保留。主任务账本仍idle revision16。
- 证据目录 `E:/AgentTerm-packages/20261129-51d560c/acceptance/`；`verify-acceptance.py`交叉断言通过，
  汇总为`acceptance-evidence.json`。专项通过不代表长时运行、实机重载或所有DSH工作流已验；未合并、发布或替换日常安装。
  本轮只补文档，最终文档提交CI与顺序只读证据复核以PR #114为准，不混用包提交身份。

## 2026-11-29 · DSH 第二轮消息阅读

- 最小回归在修正测试定位后、修改产品代码前，11条中9失败2通过；确认工具自动展开、状态变化覆盖选择、
  失败摘要和复制入口缺失、代码复制归一化换行等问题。既有上翻暂停跟随与会话切换隔离保持通过。
- 实施后新增12条、既有消息6条和停止10条，共28条单worker回归通过；覆盖流式未闭合代码块、
  多围栏不串内容、原始CRLF/制表符/尾空格、失败状态failed/error、纯文本渲染与缺少失败详情。
- 将代码块复制临时改回展示文本，两条CRLF复制用例均失败；恢复原字节后12条新回归通过。
  TypeScript、定向ESLint、格式、diff和21文件契约检查通过；configure_project只生成proposal，未apply。
- 共享Chromium加载真实组件/样式，IPC与剪贴板接口均为合成替身。DOM点击验证工具/思考展开选择保留、
  折叠时失败原因可见、传给剪贴板替身的输出原文一致；380px容器内feed宽度/内容宽度均363px，
  新增输出前后scrollTop=80，主动回到底部成功。不是Tauri原生或真实DSH端到端验收。
- 页面visibilityState=hidden，常规点击等待、Enter操作和截图均未取得有效结果；不判为产品失败，也不计通过。
  初次交付时未验证实际键盘/鼠标、截图视觉效果、系统剪贴板、真实DSH桌面或长时间运行；后续专项证据见上节。
  临时测试标签已关闭，原业务标签保留，Vite服务已停止；合成脚本与结果作为证据保留。
- 证据目录：`backups/dsh-tool-reading-20261129/`，包括baseline/focused/mutation/restored和browser-evidence。
  完整GitHub质量门和顺序只读复核以本轮PR为准；基于PR #113，不自动合并、发布或替换安装。

## 2026-11-29 · DSH 停止与状态反馈第一轮

- 修复前 8 条新组件回归 7 失败、1 通过，复现重复取消、没有停止等待/超时提示、旧轮次错误干扰及审批状态不清晰。
  修复后新增 10 条与既有 6 条共 16 条单 worker 回归通过；另补迟到成功和切换到相同轮次 ID 的另一会话场景。
- 按钮、Esc、`/stop` 共享停止意图；补全列表 Esc 仅关闭列表。提交后保持 busy，10 秒无终态则提示尚未确认，
  不自动重发、杀进程或允许发下一轮。旧快照没有轮次身份时拒绝不明确的停止，提示重新接回核对。
- 原生快照增加可缺省的 `activeTurnId`、`cancelRequestedAtMs`；取消命令要求当前轮次 ID，
  在轮次锁内核对身份并将通知入队。只有队列明确拒绝时允许重试，入队成功不代表已写入管道或 DSH 已停止。
  原生取消时间支持 WebView 重载后继续等待；终态/退出清除，旧回执不覆盖新轮次，停止后不再接受审批。
- 新增 Rust 用例覆盖上述队列/轮次保护、快照序列化和审批终态清理；`f401512` 三端完整质量门 `46238159108` 成功，包括 Rust 编译和测试，未在本地全量编译。
- 反向移除前端取消去重保护后，单次取消回归准确报重复请求；恢复原字节后 10 条通过。
  本地 TypeScript、定向 ESLint、格式和契约检查通过。原生 Codex reviewer `01a22635-2374-7541-962a-ce542b7c4450` 对 `f401512` 首次 PASS，已关闭；非 Claude 回执。
  非阻塞建议：增加事件冒泡专门断言，防止取消去重掩盖 stopPropagation 变化，作为后续项记录。
- Windows 包构建 `46238462953` 成功，两个 artifact digest 匹配。真实 Tauri/IPC 搭配静默合成 ACP 程序，
  验证等待审批→允许→执行→正在停止→10 秒后尚未确认，未确认时发送禁用；收到迟到终态后发送恢复，
  同一进程第二轮回复 `AT-DSH-SECOND-OK`，状态文件记录 turns=2、cancels=1，结束会话后标签与合成进程均为 0。
- 第一轮测试程序在 prompt 前退出，不计通过；第二轮显式 UTF-8 后完成验收，但没有证明首次退出的根因。
  实机 Ctrl+R 因前台身份校验失败而未发送，不能声称重载已实测，相关保护仅有组件/Rust快照回归证据。
- 真实 DSH 单独走 ACP 协议：合成提示后只发一次取消，311 ms 返回 `cancelled`，同一会话下一轮返回预期标记并 `end_turn`，
  permissionRequests=0，进程已退出。它验证真实协议行为，与桌面合成程序验证分层记录，不合称真实 DSH 桌面端到端通过。
- 测试前核对日常实例无会话/CLI/定时任务、账本 idle；结束后恢复原 `bad3ef5` 单实例，EXE 摘要未变，
  项目/定时任务摘要不变，历史新增合成记录。恢复文件/锁、编译夹具和 WebView 缓存已回收，脚本与证据保留。
  证据：`E:/AgentTerm-packages/20261129-f401512/acceptance/acceptance-evidence.json`；补充文档 review 与最终 CI 以 PR #113 为准。
- 本轮只涉及 DSH 会话体验，不操作外部项目管理；先前误登记已撤销。日常安装仍为 `bad3ef5`，未自动合并、发布或安装本轮代码。

## 2026-11-29 · DSH 会话改进计划与 Esc 重复停止复现

- 仅阅读 ACP 会话组件、输入组件、类型、对应测试及原生停止/恢复分支，形成
  [DSH 会话改进计划](dsh-session-improvements.md)，未修改产品代码。
- 临时 jsdom 探针以 busy 快照挂载真实 `AcpSessionView`，在真实输入组件触发一次 Escape，
  断言 `acp_cancel_turn` 仅调用一次；结果期望 1、实际 2，单 worker 的 1 条用例按预期失败。
  输入组件与父面板均处理 Esc，普通停止分支没有阻止冒泡。现有测试仅验证发生调用，没有限制次数。
- 本次是组件层注入 IPC 的复现，无真实 DSH、模型或用户会话操作。探针保存至
  `backups/dsh-experience-plan-20261129/escape-probe.test.tsx` 后，源目录临时文件已回收。
  当前缺陷尚未修复，其他规划项为待验证目标，不宣称已复现或已交付。

## 2026-11-29 · 关闭超时新包验收与安装

- 包固定 `bad3ef5abccc81282b7557b6229207201362992f`：三端质量门 `46231801080`、
  Windows 构建 `46232812919` 均通过，两份 artifact SHA-256 与 GitHub digest 一致。
  用户授权后合并 PR #112 为 `bf678304d92f92092606bcc1ebacc50937ab838d`，
  已核对合并提交的产品源码与包提交一致；合并后三端质量门 `46234616570` 全部通过。
- 新包真实 Tauri/ConPTY 正常关闭合成 CLI，通过后标签 0、合成进程 0。
  第一轮 B 没有就绪记录，不计进程树验收；C 已就绪并成功关闭。
  用户指出刷屏后，立即停止输出夹具，后续改为只写本地状态文件；没有模型或网络调用。
- 暂停原生进程 28 秒的受控实验连带阻塞 UI Automation，未取得有效的 10 秒超时观测，
  不计为原生 IPC 故障注入通过，也不判为产品失败；独立辅助程序已恢复进程。
- 使用生产 `createSessionStore`、注入未返回 Promise 和真实计时器：首次 10005 ms、
  重试 10009 ms 返回；界面操作锁释放，可另开会话，等待中的 stop 只发 1 次。
  迟到回执保留两条原 ID，不调用 forget；再次手动关闭只移除目标 ID，另一条 ID 保留。
  独立复核先指出脚本仅计数不足，补齐 ID/命令参数断言并重跑后 PASS。
  这属于状态逻辑层测试，不代表真实 Windows 后台 IPC 永久阻塞的实机提示已验。
- NSIS 静默安装到 `E:/AgentTerm/app-bad3ef5`，退出码 0。安装 EXE 与已验便携 EXE
  仅安装器类型标记 `UNK`→`NSS` 的 3 字节不同，其余逐字节一致。
  桌面与开始菜单快捷方式回读正确，从桌面入口启动：单实例、响应正常、0 标签、无 CLI 子进程，账本 idle。
- 安装前后项目、会话历史、定时任务文件 SHA-256 全部一致；安装前的合成测试已新增历史记录，
  没有逐条核验既有历史，不将测试全过程说成历史未变。旧 `70f05fe` EXE 摘要未变，保留回退。
  合成恢复文件/锁、编译夹具与 WebView 缓存已回收；本机证据归档保留，不含凭据。
- 证据目录：`E:/AgentTerm-packages/20261129-bad3ef5/acceptance` 与 `installation`；
  源码和补充验收均为顺序原生 Codex reviewer，只读复核通过，非 Claude Code 回执。
  本轮没有改产品代码、全局模型/PATH、发布正式 Release 或合并文档 PR #111。

## 2026-11-29 · Windows 停止会话与后代进程实测

- 使用已验 `70f05fe` 的真实桌面、ConPTY 和 Windows 进程，执行本地 C# 合成 CLI；无网络或模型调用。
  `sessions.rs`、`tools.rs` 与关闭超时修复提交 `c9d5470` 完全一致，因此本段验证共用的原生停止实现，
  不代表已实机验证 #112 新增的前端 10 秒等待逻辑。
- B、C 两组均确认父→子→孙的 PID、父子关系、可执行路径和启动时间，且有持续心跳。
  从桌面关闭 B 并确认结束后，三进程均退出（含 UI 自动化开销，观察耗时 2148 ms），标签由 3 减为 2；
  C 三进程仍存活，孙进程心跳继续，未误停另一个会话。
- 让 C 父进程主动正常退出，约 254 ms 观察到父进程退出、约 5291 ms 观察到整组退出。
  子孙仍持有终端输出，清理时间与原实现 5 秒输出排空期限一致；随后关闭已退出标签，无需停止确认。
- A 根进程存在但未写出夹具就绪文件，没有建立可验证的三层树；不计作进程树验收通过。
  它经桌面确认关闭后退出，最终标签 0、合成进程 0，测试桌面只剩 WebView 子进程。
  A 的启动/就绪原因本轮未定位；也没有覆盖 Job Object 关联失败、脱离进程树或 OS 级阻塞。
- 测试前确认日常应用空闲、无定时任务且账本 idle；测试完成后关闭测试桌面，
  合成恢复记录/锁、编译夹具与测试 WebView 缓存移回收站。日常安装版 `E:/AgentTerm/app-70f05fe/agentterm.exe`
  已按普通环境恢复且仅一实例，程序摘要未变，项目和定时任务文件摘要未变，账本仍 idle。
  会话历史因合成测试新增记录；未逐条核验既有历史。测试脚本与合成证据保留。
- 两个就绪样例没有发现原生停止残留，不据此宣称所有进程残留问题已解决。本轮只补验证文档，
  没有改产品代码、合并、发布或替换日常安装程序。#112 仍待合并及对应新版本实机验收。

证据入口：`E:/AgentTerm-packages/20261129-70f05fe/native-stop-20261129/evidence.json`。
时间为取证观察延迟，包含轮询和 UI 自动化开销，不作为严格性能指标。

## 2026-11-29 · 关闭会话等待超时

- 停止、状态核对或输出释放任一 IPC 不返回，原前端会一直保持 `operation` 与 `closingId`，
  同时阻止其他会话的新建和关闭。注入未完成 Promise 后，4 条新回归均失败在等待 10 秒仍未解除关闭状态。
- 一次关闭流程共用 10 秒等待期限；超时保留标签，未确认停止时显示状态未知，释放界面操作锁。
  同一会话/命令尚未完成时，手动重试复用原请求；超时后的迟到成功或失败不继续发命令、不删标签、不修改另一关闭操作。
- 原生停止成功、快照确认停止或退出事件到达后，即使释放输出失败/超时也保持已结束，重试不再发送停止。
  新增 8 条回归覆盖三阶段超时、共享期限、重试复用、迟到回执和确认退出；相关 3 文件 57 项通过，单 worker。
  TypeScript、定向 ESLint 通过。故意取消尚未返回请求的复用时，回归检测到重复调用停止而失败，恢复原字节后通过。
  首次变异仅取消快照超时分支，仍被共享期限挡住，测试未失败，不计作有效变异验证。
- 这是前端等待和状态处理修复，不取消已发出的原生命令，不自动重试，不修改 Rust 进程树终止或系统锁。
  未复现真实 OS 进程卡死，不能宣称原生阻塞/进程残留全部解决；持续未返回的同一命令仍需等待或核实，其他命令也可能受原生锁影响。
- 基于 main `90f74a4`，仅改 `useLauncher` 与对应回归及文档。未改正在运行的安装版 `70f05fe`，没有新模型调用、打包或安装。
  完整三端质量门与顺序独立只读复核以本轮 PR 最终提交为准；本地未完整编译 Rust。

## 2026-11-29 · Windows 原生粘贴、重载与明确对话接续验收

应用构建固定为 `70f05fe8c85c887a7ead5c07ce741d4348461054`，版本仍为 `0.2.0-rc.18`。
本段为后补验收记录，不改变已测应用提交；下方两项修复的“尚未实机验收”是当时状态。

- [三端完整质量门 46212429129](https://github.com/SophiaData/AgentTerm/actions/runs/46212429129) 已通过；
  [Windows 构建 46213481375](https://github.com/SophiaData/AgentTerm/actions/runs/46213481375) 成功，TUI 本轮未构建。
  两份下载归档与 GitHub SHA-256 匹配，便携 EXE 与 NSIS 包保存在 `E:/AgentTerm-packages/20261129-70f05fe`。
- 在真实 Tauri/WebView/ConPTY 和系统剪贴板上验收。合成 CLI 收到正常粘贴；延迟渲染剪贴板返回前，
  焦点移到改名框，返回后焦点仍在改名框、旧文本没有进入 CLI，随后主动新粘贴正常。
  采用 `acceptance/paste-round-3/result.json` 与 `paste-summary.json`；前两次未满足前台/焦点取证条件，不计通过。
- WebView 重载后仍使用同一合成 CLI PID 9196，启动记录仅一条；重载后输入送达，Ctrl+C 正常退出。
  以 `native-reload-final.json` 为最终证据；早期读取过快得到的中间快照不作为失败或通过结论。
- 合成更新恢复记录包含一个明确 ID 和两个未知 ID：仅明确记录启动，未知记录保留且接续按钮禁用，新开按钮可用。
  新开按钮本轮只核对可用状态，没有再次启动；对应行为已有自动化回归。
- 创建两条仅含测试标记的真实 Codex 对话，退出测试桌面后重新启动并恢复两条明确 ID。
  ALPHA/BETA 各绑定一个 `resume <ID>` 进程，均未使用 `--last`；分别在桌面继续提问，各自回复原标记。
  命令身份与终端截图见 `real-resume-result.json`、`real-ALPHA.png`、`real-BETA.png`。
  通过桌面“关闭→确认结束”退出两条真实 CLI，最终标签数 0。
- 核对身份和空闲后关闭测试应用；本轮合成恢复文件、锁、测试 WebView 缓存与编译夹具移回收站。
  旧安装 `E:/AgentTerm/app-e62b99a/agentterm.exe` 已按普通环境恢复，只有一个应用实例；项目和定时任务文件摘要未变。
  会话历史新增本轮合成记录，未重写用户历史。测试脚本、合成结果和截图作为验收证据保留。
- 边界：恢复记录由测试脚本构造，没有执行安装更新流程、覆盖安装或签名验收；未测 macOS 实机、TUI、长时间运行及所有恢复竞态。
  没有替换快捷方式、发布或合并 PR #108/#109/#110。独立只读复核与最终文档检查以 PR #110 记录为准。

本机证据入口：`E:/AgentTerm-packages/20261129-70f05fe/acceptance/acceptance-evidence.json`；
安装包 SHA-256：`b0cc4592eb983684e849231ebfec9aab47843a0c3b7b0f59f4d8b3a82332fbb9`。

## 2026-11-29 · 更新恢复必须绑定明确对话

- 用户确认优先检查会话恢复。本轮定位到更新恢复入口允许缺少 `cliSessionId` 的记录传入 `resume: true`，
  原生 Codex 参数会退回 `resume --last`；同项目多条未知记录可能接续同一个最近对话。
- 修复前新增回归 9 失败、1 通过：4 种缺失值在启动层未拒绝，4 种缺失值仍启用恢复按钮，混合列表批量启动了全部三条记录。
- 修复：单条与批量更新恢复要求非空白对话 ID，缺少时不启动、不消费记录；UI 提示新开终端。
  统一前端启动函数再次检查，拒绝未知身份的 resume；明确 ID、标题、项目目录原样传递，新开终端仍可用。
- 本机 `pnpm exec vitest run src/App.recovery.test.tsx src/App.test.tsx src/terminal/useLauncher.test.ts src/terminal/SessionWorkspace.test.tsx src/updates/updateHelpers.test.ts --maxWorkers=1 --no-file-parallelism`：5 文件、52/52 通过。
  包含 WebView 重载接回的既有 store 回归、已退出会话不复活、缺失 ID、批量跳过、启动失败不消费和新开终端行为。
  TypeScript 和定向 ESLint 已通过；完整 CI、格式与独立只读复核以本轮 PR 最终提交为准。
- 边界：本轮为 jsdom 与注入命令的测试，没有运行真实 CLI、读取真实对话、操作已安装程序或更改用户恢复数据。
  Rust 启动参数函数保留原有调用能力，桌面恢复入口和统一前端启动层不再发出缺少 ID 的 resume 请求。
  不宣称所有恢复故障或重复启动场景都已解决；本轮基于 PR #109 的 `36221ac`，未自动合并、发布或安装。

## 2026-11-29 · 终端失焦后取消延迟粘贴

- 用户选择优先优化终端与会话稳定性，本轮先收敛到同一会话内移开输入焦点的竞态。
- 复现：发起系统剪贴板读取，在读取返回前点击会话名称输入框；原实现仍向终端粘贴并调用 focus。
  两条 jsdom 回归分别覆盖停留在名称框、离开后又回到终端，修复前均失败在旧文本被粘贴的断言。
- `TerminalView` 在终端 host 失去焦点时使当前剪贴板请求失效，复用原有 revision 机制。
  测试确认旧内容不送出、不抢焦点、不重连，之后主动发起的新粘贴正常。
- 本机 `pnpm exec vitest run src/terminal/TerminalView.test.tsx src/terminal/terminalClipboard.test.ts src/terminal/useLauncher.test.ts src/terminal/SessionWorkspace.test.tsx --maxWorkers=1 --no-file-parallelism`：4 文件、61/61 通过。
- 本轮不更改进程停止、会话恢复或调度逻辑；尚未执行真实 WebView/系统剪贴板验收，不声称覆盖所有输入问题。
  完整质量门、类型/静态检查与顺序只读复核以本轮 PR 最新提交证据为准。
- 基于撤回协调功能的 PR #108 提交 `92f5c17`，采用后续分支；不自动合并两项改动，也未替换已安装程序。

## 2026-11-28 · 从 AgentTerm 撤下 DSH 协调功能

本次仅撤下 #105/#106 的协调功能；应用与构建配置恢复到引入前的 `26bb5486` 基线，
保留原有 CLI/DSH ACP 会话、任务记录、定时任务和进程管理。移除专属测试及 companion 构建后，
质量门从 16 项回到原有 14 项，不减少保留功能的测试。

- 备份：`backups/remove-dsh-coordination-20261128`；已逐文件核对摘要，撤下文件移入回收站。
  协调设计稿另有 Git 分支 `codex/dsh-workflow-plan` 和本次备份，不再作为 AgentTerm 交付内容。
- 旧协调服务 PID 51248 的路径/启动时间匹配原记录；接口只有已验收任务、无 worker，账本 idle。
  服务已停止，运行数据库、任务结果及已安装桌面保留。没有用清库处理未知状态。
- 本机 `pnpm exec vitest run src/App.test.tsx src/terminal/useLauncher.test.ts src/terminal/SessionWorkspace.test.tsx --maxWorkers=1 --no-file-parallelism`：3 文件、40/40 通过。
  TypeScript、App ESLint、定向格式、configure_project 只读建议、verify_project（21 文件）及 diff 检查通过。
- 7 个接入/构建文件逐字节等于引入前基线；21 个协调专用文件已移出。ACP、session、TaskWorkbench、账本和进程管理直接依赖未改。
  本次为功能撤回，没有新行为实现或新增镜像测试。完整三端质量门和顺序只读复核以撤回 PR 最新提交结果为准。

下方 DSH 协调、双确认和安装记录均是撤回前版本的历史证据，不代表当前源码仍提供协调功能。
当前安装版 `e62b99a` 仍有旧入口，需另行构建和安装新包才会反映本次撤回。

## 2026-11-28 · e62b99a Windows 安装与启动

- 用户“能安装吗”授权后，核对旧实例身份、全部子进程仅为 WebView、共享账本 idle。
  关闭窗口只隐藏到托盘；再次核对空闲后结束旧进程。旧程序及快捷方式已备份到 `backups/windows-install-20261128`，原程序目录保留。
- 已校验的 NSIS 包使用 `/S /UPDATE /D=E:\AgentTerm\app-e62b99a` 安装，退出码 0；安装登记与程序版本均为 `0.2.0-rc.18`。
  安装后程序 SHA-256 为 `ffb72e705a90696da178b968b910f73ec24800c73f90a86887ca3b05fa601437`。
  与同构建 npm EXE 逐字节比较，仅偏移 10970024–10970026 的 Tauri 包类型标记由 `UNK` 变为 `NSS`；其余字节完全一致。
- 安装器保留旧快捷方式目标，已备份后把桌面和开始菜单两处 AgentTerm 入口更新到新目录，并回读确认。
  新实例 PID 41916、程序路径匹配，窗口可见且正常响应；Windows UI Automation 只定位 `DSH 协调` 按钮，确认可见且可用。
- 安装证据：`E:/AgentTerm-packages/20261128-e62b99a/install-evidence.json`。
  本次只验收安装、启动及入口呈现，没有启动真实代码任务、升级 DSH 服务数据库、发布或把原生对话全流程标为通过。

## 2026-11-28 · e62b99a 本机验证与 Windows 测试包

产物源码固定为 main `e62b99afd612d2102f0c2ad9bc05ce52fc31c9bf`，版本仍为 `0.2.0-rc.18`；
目录名携带提交，不能与较早 rc.18 包混同。本段为后补验证记录，不改变应用构建提交。

- 本机 `pnpm dispatch:test`：24/24 通过；面板和桌面入口两文件 Vitest：12/12 通过，单 worker、无文件并行。
  版本一致性检查通过。完整三端16项检查使用已完成的 [main CI 46144133504](https://github.com/SophiaData/AgentTerm/actions/runs/46144133504)，本地未完整编译 Rust。
- [Windows 构建 46145466765](https://github.com/SophiaData/AgentTerm/actions/runs/46145466765) desktop、TUI 全成功；
  下载 NSIS 安装包、桌面 npm 包与 TUI。npm 内桌面程序提取后核对平台/版本、PE x64；NSIS 为正常 x86 引导程序。
- 三份 GitHub 构建 ZIP 与平台提供的 SHA-256 一致，解压文件与验证后的 ZIP 字节一致。
  配套原生组件来自同一提交的 Windows 质量门 artifact 15263088003（debug 构建），归档摘要也通过核对。
- 独立 DSH 运行目录含服务源码、原生组件、配置示例、启动脚本与说明，无 npm 安装步骤、无账号凭据。
  运行 ZIP 解压内容和五项交付文件 SHA-256 全匹配；TUI 本机 `--version` 返回 `agentterm 0.2.0-rc.18`。
- 从配套运行目录导入服务/worker，实际下载的原生组件监督 Git、合成 Node 执行器和固定外部断言；
  完成双确认→独立 clone→提交→验收→确认释放。任务 `e1e9f5dc-888a-4b20-b6d1-b5b3aed4bc46` 最终 accepted，
  执行器启动一次，结果绑定约定版本，源仓库未改，真实主任务账本回到 idle/revision16。
  此次执行器是合成 Node 夹具，不声称新增真实模型调用。旧任务记录保留，没有迁移既有数据库。
- 本机旧 AgentTerm 实例仍运行，未结束用户会话、未覆盖安装、未启动新桌面或声称 GUI/安装验收通过。
  原生闭环日志和证据在 `E:/AgentTerm-packages/20261128-e62b99a/native-smoke/evidence.json`；
  交付目录 `E:/AgentTerm-packages/20261128-e62b99a/release` 含五项产物、SHA256SUMS.txt 和 release-manifest.json。

本轮仅测试和打包，没有 GitHub Release、安装、远程部署或开机自启。交付清单与独立复核另存同一打包目录。

## 2026-11-28 · 第二阶段第一项：开工约定双确认

基于已合并的 PR #105 / `924d475`，增加方案确认→Claude Code 三份约定→约定确认→派发。
数据库 v1→v3 保留旧任务，新任务强制新协议；旧 worker 不领取新任务。执行仍为单个 Codex 任务，
前后端独立执行、子代理和三轮返工未在本次实现。

- Node 派发回归合计 24 项通过（17 项既有回归迁移至双确认、7 项约定回归），单线程。
  覆盖缺约定/未确认拒绝领取、版本绑定、历史保存、生成中断重启、迟到响应、换版撤销排队、
  已领取锁定、旧数据库兼容、HTTP 回执丢失、watch 恢复以及 Claude 输出结构与禁用工具参数。
- 真实 Git 夹具检查执行提示含完整约定和 hash，交付结果包含对应 revision/hash；失败验收仍拒绝通过。
- 面板 DOM 11/11 通过，新增双确认、版本变化后按钮更新、纯文本展示与排队撤销操作；
  TypeScript、定向 ESLint 通过。移除约定 hash 核对后，对应回归因 Missing expected exception 失败，恢复后通过。
- 本机 Claude Code 原生入口只生成合成约定，未调用它开发项目。首次简单输入通过；完整方案试跑首次
  生成未完成，重试获得 success 但正文非有效 JSON。改用 CLI `--json-schema` / structured_output 后，
  原任务 `462f8015-ff40-47ec-bd03-0d1aa98b342e` 恢复通过，未新建任务绕过失败。
- 真实 DSH 生成拆分方案，真实 Claude 生成三份约定，程序模拟人工确认，仅用于合成验收；
  未确认不能领取、服务重启保留约定、换版撤销 queued、旧确认拒绝均通过。第二版是基于真实输出的
  合成修改，用于确定性版本测试，不冒称第二次真实模型生成。最终 agreement_review，代码执行器启动 0 次。
- 证据在 `E:/AgentTerm-dispatch/agreement-20261128/smoke-evidence.json`、smoke.sqlite；
  失败类别保存在 backups/dsh-agreement-gate-20261128/pre-schema-attempts.json，无模型原始错误或凭据。
- configure_project 只读建议、verify_project（21 文件）与 diff 检查通过；本地未运行完整 Rust 编译。
  最终提交的三端 16 项质量门与独立只读复核结论以本次 PR 为准，不能用前一 PR 的 CI 代替。

约定语义正确性仍须人工检查；本项不自动扫描整个项目或执行模型生成的验收命令。
未迁移正在运行的第一阶段服务，未合并、安装或发布本次改动。

## 2026-11-28 · DSH 派发 AgentTerm 真实面板修复

用户确认方案后，任务 `665b50ea-0b7c-4eb9-a14a-387c3d728117` 从 proposed 进入执行，
基线 `865d909ccad98156e82dc85e2cf8f37bbe3cd038`。真实 Codex 在独立 clone 只修改
`services/dispatch/dashboard.js`、`src/DshDispatchDashboard.test.ts`，提交
`09e45533bcdb5bee0e65c36c3809615c3a0f8b7c`；PR 分支工作树接入为 `7f65835`，
随后仅调整测试断言折行并补交付记录。PR #105 尚未合并。

- 固定外部验收先在基线得到 2 failed / 1 passed，修复后 3/3 passed；覆盖汇总与交付证据共存、
  失败原因保留、无汇总显示、防 HTML 注入与验收结果摘要绑定。该验收脚本不在执行允许修改范围内。
- 仓库面板回归 8/8 passed（单 worker），TypeScript、定向 ESLint 通过；初次格式检查发现一处折行，
  主代理只修该格式。完整质量门以 [PR #105](https://github.com/SophiaData/AgentTerm/pull/105) 最新检查为准。
- 共享浏览器读取真实任务面板：同时存在“DSH 汇总”“原始执行结果”，完整 commit、workspace、
  验收命令与原始结果 JSON 均可读，原始文本与接口 result 一致；没有点击最终验收按钮。
- attemptId `685c6588-b051-4d1f-af8e-5528c46de068`；进程证据中 Codex 只启动一次，交付 clone 干净。
  worker 已停止，任务仍为 awaiting_review，主任务占用保留，等待用户确认。
- DSH 已保存汇总，但把“一条验收命令”误称“一条测试”，也对独立 clone 路径提出不必要疑问；
  程序证据和本节明确 3 个固定用例，人工可同时查看原始结果。本轮不扩展修改协调提示词。
- 运行证据：`E:/AgentTerm-dispatch/agentterm-pilot-20261128/run-evidence.json`；固定检查输出在同目录
  `fixed-check-output.txt`。本次按用户更新后的 D2 顺序进行只读复核，结果随 PR 正文记录。

本轮未改全局模型/权限配置、未发布或安装；成功执行不代替用户最终验收和代码合并授权。

## 2026-11-28 · DSH 本机协调第一阶段

协调者 DSH 使用 DeepSeek，Codex 按用户本轮授权使用账号默认模型；未修改全局模型配置。
Node 定向回归 17/17 通过（单线程）：独立 CLI 环境、持久队列、双连接互斥、一次性许可、回执丢失补传、
执行端重启、结果版本、原生停止门禁接口、ACP 夹具与真实 Git 隔离交付。
真实 Git 用例同时验证失败验收、配置变更拒绝、验收篡改工作区拒绝及源仓库不变。
临时把服务端启动许可改成可重复发放后，对应回归因 `true !== false` 失败；恢复后通过。
前端入口定向 1 passed、TypeScript、ESLint、Rust fmt、模板验证与 diff 检查已通过。
应用初版 `8659ad3` 的 [三端质量门 46106595030](https://github.com/SophiaData/AgentTerm/actions/runs/46106595030)
全部通过 16 项检查；后端 Windows/macOS/Linux 254/256/257 passed、各 4 ignored（既有子进程入口），TUI 18/20/20。
Windows 原生组件 SHA-256 `cc7ead726f67fe2e894bb0dc3861449741b064e380a24e0b5cbf586b34c1337a`。
随后实机发现独立 Codex 未启用 Windows 沙箱后端时降为只读，继承桌面 IPC 又导致 Core 包身份错误；
单次配置 unelevated 并隔离桌面环境后真实写入成功，未修改全局配置、模型或关闭沙箱。
最终补丁三端检查以 [PR #105](https://github.com/SophiaData/AgentTerm/pull/105) 当前提交为准。

Windows 完整合成验收（Node 24.18.0 / Codex CLI 0.172.0 / DSH DeepSeek）：

- 首轮失败被固定断言捕获；DSH 汇报失败，停止 worker 后核对原生停止记录，人工测试入口放弃，保留失败结果。
- 第二轮任务 `5506da24-b189-42f3-81b3-864cbc83da6b`：DSH 建议→面板按钮事件确认→真实 Codex→提交 `6236064359c63406aadafddb7f6c9e4d25826e8e`→固定验收。
- 基线 `76b5c63db3d0beda6eef10f95065f0b9ffd53f31`；变更仅 `src/value.txt`，内容字节 `646f6e650a`，提交与工作区核对一致且干净。
- 执行中关闭任务服务，执行端先存 `finished / delivered=0`；恢复后 `delivered=1`，attemptId 仍为 `ba35a0db-36c3-4707-8e30-c76f32070994`，进程身份记录中 Codex 启动次数为 1。
- DSH 汇总保存后，通过页面按钮事件确认合成任务，最终 accepted，主任务账本回到 idle。运行证据在 `E:/AgentTerm-dispatch/acceptance-20261128/acceptance-evidence.json`。
- 共享浏览器后台标签的普通点击等待稳定超时，实际用按钮 DOM 事件完成；不把此项写成物理点击或完整桌面交互通过。刷新保留原按钮避免焦点丢失，新增对应 DOM 回归。

用户真实项目、长任务、远程认证/服务器部署、开机自启、前后端多 Agent 与三轮返工仍不在本阶段验收范围。
主代理按仓库规则串行自审，未调用独立评审代理，不记录独立 cc PASS。

## 2026-11-28 · PR #103 复审修复

基于 `b5949f099f17b4cb9a72d64eb2404bb3b1bf2174`，在独立分支修复六项问题：

- 历史关联同时核对记录与 CLI 候选的唯一性；存活或跳过绑定的记录也参与歧义检测。
  回归覆盖先启动仍存活、后启动先退出、记录倒序及一个窗口内多个候选。
- ACP 退出等待使用短锁轮询，允许停止操作取得进程句柄；子进程回归检查锁可用。
- 启动前持登记锁，直到 Start 与 live handle 就绪；快速绑定/退出子进程回归强制制造竞争。
- 审批采用有界 FIFO，发送队列拒绝时保留请求，容量溢出与轮次结束明确取消。
  回归核对请求顺序、原始 ID、选项校验和重试。
- 发送回执只清除未变化的草稿及本次附件，保留期间新增内容；回归覆盖成功与失败。
- 路径断言按运行平台验证，Windows 仍检查扩展路径前缀剥离，Unix 检查本机路径。

本地验证：`AcpSessionView.test.tsx` 6 passed（单 worker）、TypeScript、定向 ESLint、
Rust fmt、差异检查及 `verify_project.py` 通过。临时去掉草稿版本保护后，
新增用例 1 failed / 5 skipped；恢复后 6 passed。没有执行本地完整 Rust 编译。
应用提交 `a748ad7e43bd7f9cb334886f387e1f649afec0b9` 的
[GitHub 三端质量门 46043783477](https://github.com/SophiaData/AgentTerm/actions/runs/46043783477)
全部成功，三端均完整执行 `pnpm check` / `run_quality.py` 的 14 项检查。
前端各 23 文件 / 196 passed；Rust 后端 Windows 252、macOS 254、Linux 255 passed，
各 4 ignored；TUI 分别 18、20、20 passed；模板契约各 15 项通过。
新增停止、登记竞态、审批与历史关联回归均在三端通过。
[修复 PR #104](https://github.com/SophiaData/AgentTerm/pull/104) 最终提交 `923fa98` 的
[三端检查 46044460574](https://github.com/SophiaData/AgentTerm/actions/runs/46044460574) 也全部成功。
用户随后明确授权合并；#104 已于 2026-11-28 合入 #103 分支，合并提交 `df5d8fe` 的文件
与 `923fa98` 一致。最终进入 main 的提交与三端检查见 [PR #103](https://github.com/SophiaData/AgentTerm/pull/103)。

主代理串行审查实际差异与对应证据通过；这不是独立评审或独立 cc PASS。新增 ignored 用例仅作为
父测试调用的本地子进程入口。测试使用合成数据，不读取真实 CLI 对话。
历史绑定仍依赖目录与时间候选，有歧义时保留未绑定；不声称能证明进程级来源。
真实 CLI、桌面交互、打包与安装未验；合并授权不扩大为发布或安装授权。

## 2026-11-26 审查遗留项闭环

在可靠性修复之后，继续闭环技术债台账：移除无生产调用方的旧组件与仅测自身的测试；会话历史结束事件首次胜出且保留输出字节，显式停止不再被迟到事件覆盖；绑定写入前复核会话存活；定时面板改为单锁快照命令，文件搜索空查询复用原状态；npm 打包固定 vendor 名并加启动器一致性契约校验，发布装配支持可选 macOS 资产；补工作台迟到轮询竞态回归。TD-3～TD-6 转为已清，TD-1 签名公证与 TD-2 SIGKILL 守护因外部条件保留未清。

`pnpm check`：14/14 通过。前端 Vitest 166 tests；Rust AgentTerm 233 passed / 3 ignored，TUI 18 passed。前端用例数较上一轮减少，原因是移除了两个旧组件各自仅测自身的测试文件；现行界面仍由 DOM 交互测试覆盖。

## 2026-11-26 可靠性审查修复

本轮在审查分支上修复并回归验证以下行为：同一会话 ID 的并发启动预留；每日任务在 DST 回拨时不重复执行；停止定时任务按任务 ID 校验；受控派发轮询成功后清除暂态读取错误；敏感赋值输入不自动写入会话标题；旧会话/目录响应不覆盖新状态；TUI 项目配置保存失败回滚；损坏 TUI 配置明确报错并阻止覆盖。

`pnpm check`：14/14 项通过。前端 Vitest 21 文件、174 tests 全部通过；Rust AgentTerm 232 passed / 3 ignored，TUI 18 passed；TypeScript、ESLint、Prettier、Rust fmt、Clippy、Vite build 和模板契约均通过。验证使用 Windows 和单 worker/单测试线程；未执行本次改动的真实桌面 GUI、其他平台、打包与安装验收。

## rc.14 发布、安装与验收（2026-11-25～26）

固定应用代码 `286cc0a913cbef3a060bed6e07312d497e3eb0b8`，PR #90 / #91 / #92 已合入。
[测试版 Release](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.14)
的 tag 指向该提交，8 个附件的 GitHub SHA-256 与本地文件逐项一致；正式签名边界不变。

- 最终 PR 质量门 `45604820281`、合并质量门 `45605537210`：Windows/Linux/macOS 均通过
  14 项检查，前端 21 文件 / 168 tests；Rust 分别 230 / 234 / 233 passed、各 3 ignored
  （子进程测试入口）；TUI Windows 15、Linux/macOS 17 passed。
- 构建 `45605548338`：Windows x64 NSIS、macOS arm64 DMG、双端 TUI 与 Windows npm 包通过。
  旧候选构建 `45599308430` 取消、`45604056496` 失败，均不作为交付证据。
- Windows 正常退出旧 rc.13 及其 CLI 后，以 `/S /UPDATE /D=E:\AgentTerm\app-3bd6552`
  覆盖安装，安装器退出 0；版本 `0.2.0-rc.14`，桌面和开始菜单快捷方式仍指向同一目录。
  安装器 SHA-256 `2e7770a438e119118ef534e71f368c31faccd1e7793fc8768ddb7b3fb58f527c`。
  安装后 EXE SHA-256 `c5aa880f8abb33e0b1f24606e93bb70ff16c6cf3214e5309b98e0c4b87385ad7`；
  与独立 EXE 逐字节比较，仅 Tauri bundle marker 的 `UNK` → `NSS` 三字节不同，符合 NSIS 包装。
- 新版“检查更新”实际显示“当前已是 0.2.0-rc.14”。定时任务面板正常打开，当前有效记录 0 条；
  安装前后真实文件摘要均为 `692c596fc6093e10dc75e42039d3746ab4136870c0dc2a455100833168a399bb`。
  rc.7/rc.8 记录读取、更新和重载由本次三端回归验证，没有往真实文件注入测试记录或启动旧任务。
- 11 月 25 日首次原生验收因 Windows 锁屏受阻，`OpenClipboard` 返回 Win32 error 5；
  11 月 26 日用户解锁后，在同一个已安装的 rc.14 包补验通过，没有修改应用或重建包。
  真实 ConPTY 本地程序精确匹配中英文、emoji 和 bracketed paste 起止标记：Ctrl+V、
  Ctrl+Shift+V、粘贴按钮各送达一次，共 3 次；选区 Ctrl+C、Ctrl+Shift+C、复制按钮各
  完成系统剪贴板复制后粘贴回终端，共 3 次，均未误中断。清除选区后 Ctrl+C 送达 `0x03`，
  测试程序退出，界面显示“已退出：Success”。结果为 `pasteCount=3`、`copyCount=3`、
  `interruptReceived=true`。测试仅处理合成文本，不调用模型，不读取用户原有剪贴板内容。
  自动键盘事件只在确认 AgentTerm 为前台后发送；抢焦点的尝试没有输入，不计入通过次数。
- 测试程序已退出并归档，应用按普通 PATH 重启，仅保留一个 AgentTerm。重启后再次点击
  更新检查显示当前已是 rc.14；安装 EXE 与旧任务文件摘要和上方发布安装证据一致。
- 主代理串行自检：代码、权限、异步失效与失败路径、变异回归、固定提交 CI、发布摘要和安装
  及原生剪贴板证据已核对，本轮工程交付验收通过；不称独立审核或 cc PASS。
  macOS 真机交互和正式签名仍属原有边界，不计入本轮 Windows 交付通过范围。

证据位于 `E:\AgentTerm\runtime\rc14-acceptance`；安装包与校验清单位于
`E:\AgentTerm\runtime\rc14-package-286cc0a\release`，备份在项目 `backups/rc14-*`。
补验结果文件为 `clipboard-native-result-20261126.json`，截图为 `unlocked-exited.png`、
`unlocked-normal-latest.png`，测试程序与脚本归档在验收目录的 `probes-20261126/`。

## rc.14 输入异常修复过程（2026-11-25）

追加复制粘贴修复：旧版没有自定义 xterm 键盘处理，默认 Ctrl+C/V 发送控制字符；
新增官方文本剪贴板接入和按钮。单元回归覆盖快捷键、中断语义、空选区、重复按键、
异步读取期间切换/结束/封锁/销毁、错误脱敏与重试；组件测试核对按钮和原生插件接线。
本机单 worker 剪贴板、组件和传输测试共 36 项通过；移除读取完成后的输入状态核对后，
对应封锁回归确实失败，还原后重跑。Rust `cargo check --lib` 通过；尚未读取用户剪贴板。
旧构建 `45599308430` 已取消，最终包必须绑定包含本次补修的新提交。
PR #91 和合并提交 `bd50a17` 的质量门 `45602255637` / `45603080248` 三端通过，
但打包 `45604056496` 发现 Rust 插件 2.3 与 JS 插件 2.5 不兼容；旧质量门没有核对此约束。
统一 2.5.0，并在 `check-release-config.mjs` 校验所有 Tauri 插件前后端主/次版本；
打包 Node 同步到项目要求的 22.22.2，不能将本次失败构建标为通过。

针对下方 rc.13 复审确认的三项缺陷修复，保留原始失败证据，不改写历史结论。

- 写入：超时立即封锁通道，待执行请求不再写入，每个 4 KiB 系统写调用前检查期限与封锁。
  快照新增 `inputBlocked`；重连不能解除封锁。已经进入系统调用的字节不可撤销，结果按未确认处理。
- 容量：CAS 原子预留 1 MiB 预算，RAII 释放，队列拒绝、成功、失败、超时后取消均有对应路径。
- 粘贴：记录每次输入批次是否已有分块成功；首次容量拒绝仍为非致命提示，部分送达后拒绝则
  调用后端 `block_session_input`，输出持续可读，后续输入及重连后输入均被拒绝。
- 本机单 worker 定向验证：前端传输 15 项通过；会话后端 42 passed / 1 ignored。
  ignored 是由父测试调用的本地子进程入口，原有 ignored 未更改。
- 新增回归覆盖：超时后的排队请求/剩余分块取消、重连封锁、并发预算不超限、失败释放预算、
  原生系统管道不读 stdin 后的超时与退出回收、部分粘贴失去结束标记后的封锁、销毁后的迟到回调。
- 主代理串行自检：TypeScript、Clippy `-D warnings`、治理契约与差异检查通过。
  临时恢复部分粘贴的错误放行条件，新增用例 1 failed；还原修复后传输 15 passed，
  证明回归能够检出本次缺陷。没有执行全量本地构建，完整质量门交 GitHub。
- 验收边界：原生系统管道测试不调用模型；尚不能替代真实 ConPTY、Unix PTY 和 GUI 粘贴验收。
  完整质量门与打包以本次 GitHub Actions 结果为准，待补入发布和安装证据。

## rc.13 异常输入路径复审（2026-11-25）

主代理顺序自检，结论 **CHANGES_REQUESTED**。审核绑定 `main@15d6765`，
运行代码对应 `3bd6552`；本次仅检查 rc.13 终端写入、分块粘贴、停止与重连的直接路径。
应用代码未修改，未将历史 CI 通过扩大为异常路径通过。

| 级别 | 结论                                                       | 源码证据                                                                             | 复现证据                                                                                                                                 |
| ---- | ---------------------------------------------------------- | ------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------- |
| P1   | 写入超时只结束等待，过期请求稍后仍会写入，通道继续接受输入 | `sessions.rs:188` 超时不关闭通道、不取消请求；`:130` 写线程不检查请求是否已经超时    | 先后两次输入均在 5 s 后报错，释放测试写端前收到 0 条，释放后收到 2 条；`closedAfterTimeout=false`，后续输入仍被接受                      |
| P2   | 1 MiB 积压限制在并发输入下失效                             | `sessions.rs:167` 的 load/判断与 `:176` 的 fetch_add 分离；`:124` 使用无界 mpsc 通道 | 同一轮并发调用中，两条各 768 KiB 输入均被接受，实际排队 1,572,864 bytes，超过 1,048,576 bytes 上限                                       |
| P2   | 粘贴中途遭后端积压拒绝时丢失结束标记，却继续接受键盘输入   | `sessionTransport.ts:181` 直接清队列并仅回报非致命提示，未处理已经发送的前缀         | 对 98,012 bytes 的 bracketed paste 在第 2 块注入拒绝，已有 16,382 bytes 发出；开始标记已发、结束标记丢失，状态仍为 ready，后续回车仍发送 |

验证方式：将未改动的 `SessionWriter` 源码块抽取到仅依赖标准库的 Rust 探针，
用本地门控写端控制阻塞；前端由 TypeScript 编译器加载真实 `sessionTransport.ts`
及 `offsetStitch.ts`，在 IPC 边界注入背压。并发只发生在复现同一竞态的探针内，
没有并行执行其他任务、使用子代理或调用任何 AI 账号。

正常路径对照：同样 98,012 bytes 的中英文/emoji 粘贴在无拒绝时完整送达，
开始/结束标记均保留；原来的 64 KiB 单条拒绝问题已改善。

证据目录：`E:\AgentTerm\runtime\rc13-review-20261125`。
`writer-results.jsonl` 记录超时与并发结果；`frontend-results.json` 记录正常与异常粘贴结果。
源码抽取的 SHA-256：`c90f47b882f16f3ab1e9269f7e71ff14397d2587c6ad52c6bd014b3657f9fb2e`。
探针脚本与程序归档到该目录的 `probes` 子目录，保留复现材料。

待处理：超时后隔离未确认写入并取消尚未执行的请求；原子预留积压预算；
对已部分送达的粘贴提供明确恢复状态，不能直接按普通拒绝继续输入。
本轮未做真实 ConPTY/Unix PTY 和 GUI 粘贴验收，不宣称独立 cc 门禁 PASS。

## v0.2.0-rc.13 终端写入与大段粘贴（2026-11-25）

修复 issue #87、#88，两条均为 P1。

| issue | 根因                                                                                                                                                      | 修复                                                                                                                                            | 回归                                                                                                                                                                                  |
| ----- | --------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| #87   | `SessionManager::write` 在持有全局 `sessions` Mutex 时对 PTY 做无超时 `write_all` + `flush`；CLI 不消费 stdin 时无限阻塞，拖住 snapshot/stop/start 与退出 | writer 移入每会话专用写线程（有界积压 + 5 s 超时 + 失败即标记关闭），全局锁只用于克隆写通道                                                     | `a_blocked_write_never_holds_the_session_table`：写入卡住时 snapshot/list_live/stop 均在 500 ms 内返回                                                                                |
| #88   | 前端把「单条大输入」当成「积压」，`inputBytes + bytes > 64 KiB` 直接 `fail()` 断连并丢弃粘贴内容                                                          | 输入按 UTF-8 码点边界切成 16 KiB 分块；上限改为 1 MiB 真实积压；超限只拒绝该次输入并经 `problem` 提示，连接保持可用；后端积压拒绝也按可恢复处理 | `delivers a large paste in bounded chunks instead of disconnecting`、`refuses only the overflowing input and keeps the connection`、`treats a backend backlog refusal as recoverable` |

本机结果：Rust 225 passed / 2 ignored，前端 145 passed（19 文件），`cargo clippy
--all-targets -- -D warnings`、TypeScript、ESLint 与 Prettier 通过。

边界：真机未构造"CLI 卡死不读 stdin"的现场，阻塞路径由 `GatedWriter` 模拟覆盖；
大段粘贴的行为由传输层单测覆盖，未在 GUI 中真实粘贴验证。

### rc.13 发布与实机复核

- PR #89 CI run `45588093298` 三端 pass；合并 `main@3bd6552`；打包 run `45588853733`
  四项成功。
- 发布 [v0.2.0-rc.13](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.13)
  Pre-release（未签名）。资产：setup 2,834,020 bytes / `87c842f9…`、desktop
  12,774,912 bytes / `e6bd462e…`、tui 481,792 bytes / `473ea887…`、tgz 4,089,049 bytes /
  `c93384db…`；GitHub 回读摘要一致。
- 覆盖安装 `/S /UPDATE /D=E:\AgentTerm\app-3bd6552` 退出 0，注册与文件版本均为
  0.2.0-rc.13，安装后 EXE `18af6d30…`；检查更新显示“当前已是 0.2.0-rc.13”
  （证据 `E:\AgentTerm\runtime\rc13-acceptance`）。
- 两处真机缺口（已在 issue 关闭说明中标注）：未构造卡死不读 stdin 的 CLI，未在 GUI 中
  真实粘贴大段文本；对应行为由 `a_blocked_write_never_holds_the_session_table` 与
  三条传输层回归覆盖。
- #87、#88 已关闭并附修复说明；open issue 归零。

## v0.2.0-rc.12 复查补漏（2026-11-25）

用户追问"自查的问题用不用修"后重新核对，refine 结论：

| 项                                  | 我之前的结论   | 复核后                                                                                                                        | 处理                                                        |
| ----------------------------------- | -------------- | ----------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| `run_now` 未校验 `approval_pending` | 未列入问题     | **真缺陷**：`待确认`只在面板按钮拦截，IPC 可直接执行未确认任务                                                                | 后端加校验，新增 `a_pending_task_cannot_be_run_through_ipc` |
| `type Optional<T> = Option<T>` 别名 | "纯风格，不修" | 无正当理由，属我图省事                                                                                                        | 删除别名，改标准写法                                        |
| 退出时 10 s 取消不掉则阻止退出      | "设计取舍"     | 复核实际路径：取消约 10 ms 生效，进程树停止上限 2 s、读尾共 3 s，正常 < 6 s；仅运行线程自身卡死才会触发，此时阻止退出是安全侧 | 维持                                                        |

本机：Rust 224 passed / 2 ignored，Clippy `-D warnings` 通过。

### rc.12 发布与实机复核

- PR #86 CI run `45576130321` 三端 pass；合并 `main@b2dc6b2`；打包 run `45576835369`
  四项成功。
- 发布 [v0.2.0-rc.12](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.12)
  Pre-release（未签名）。资产：setup 2,825,112 bytes / `636557c7…`、desktop
  12,769,088 bytes / `36c0f6be…`、tui 481,792 bytes / `ad84b8df…`、tgz 4,084,766 bytes /
  `4c0fbdf3…`；GitHub 回读一致。
- 覆盖安装 `/S /UPDATE /D=E:\AgentTerm\app-b2dc6b2` 退出 0，注册与文件版本均为
  0.2.0-rc.12，安装后 EXE `800bc408…`；检查更新显示“当前已是 0.2.0-rc.12”。
- 待确认拦截双端一致：DOM 回归新增断言“待确认任务的『立即运行』按钮为 disabled”
  （`ScheduledTasks.dom.test.tsx`），后端由 `a_pending_task_cannot_be_run_through_ipc`
  覆盖；实机截图 `rc12-acceptance-03-pending.png` 显示“待确认”卡片。
- 真实任务存储已从 `backups/rc12-precheck-store.json` 还原（哈希 `692c596f…`）。

## v0.2.0-rc.11 交付自审复核（2026-11-25）

对 rc.10 做只读自审（主代理串行，不启用子代理）后，发现并修复 3 个真问题：

| 自审发现                                                         | 影响                                                    | 修复                                                                                                             | 回归                                                         |
| ---------------------------------------------------------------- | ------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| 解析成功但校验和不符的尾行也被当作“断电残行”丢弃                 | 可回退到上一版本，复活已删除的定时任务                  | 只有解析失败的尾行才视为残行；完整记录校验失败一律 fail-closed，原文件不动                                       | `a_valid_but_unverifiable_last_record_still_fails_closed`    |
| 认证限流按“令牌指纹”计数，换一个令牌就重新计数                   | 暴力猜测实际不再受限（安全性相对 rc.9 回退）            | 限流只作用于**拒绝**分支；正确令牌永远放行并清零该地址计数                                                       | `throttling_rejects_guesses_without_blocking_a_valid_token`  |
| 安装助手在临时目录写 `.ps1` 并用 PATH 里的 `powershell.exe` 执行 | 世界可写目录 + PATH 查找带来替换/劫持面，脚本也不会清理 | 改为 `-Command` 内联脚本、pid 与路径走环境变量，PowerShell 固定取 `%SystemRoot%\System32\WindowsPowerShell\v1.0` | 无新增自动化用例（需真实安装才能覆盖），在验收记录中标注未验 |

本机结果：Rust 223 passed / 2 ignored，前端 143 passed，`cargo clippy --all-targets
-- -D warnings` 与格式检查通过。

### rc.11 发布与实机复核

- PR #85 CI run `45573219294` 三端 pass；合并 `main@619b469`；打包 run `45573824979`
  四项成功。
- 发布 [v0.2.0-rc.11](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.11)
  Pre-release（未签名）。资产：setup 2,826,699 bytes / `a7aa9261…`、desktop
  12,761,088 bytes / `225e7d99…`、tui 481,792 bytes / `fd7ac2fd…`、tgz 4,077,627 bytes /
  `74c8cf5f…`；GitHub 回读摘要一致。
- 覆盖安装 `/S /UPDATE /D=E:\AgentTerm\app-619b469` 退出 0，注册与文件版本均为
  0.2.0-rc.11，安装后 EXE `2bef2db0…`。
- 实机确认自审修复（证据 `E:\AgentTerm\runtime\rc11-acceptance`）：
  - 篡改夹具（第 2 条记录可解析但校验和伪造）：面板红字“定时任务存储校验失败”，
    存储文件 512 bytes **原样保留**、未产生 archive，未回退到 revision 1。
  - 残行夹具（第 2 条记录写到一半）：任务正常显示，文件重建为单条 374 bytes，
    损坏原件归档 451 bytes——自愈仍然有效。
  - 检查更新显示“当前已是 0.2.0-rc.11”。
- 边界：安装助手的新写法（内联 `-Command` + 固定 PowerShell 路径）需要一次真实升级
  才能端到端验证，本轮无更高版本可升，标注未验。

## v0.2.0-rc.10 缺陷收口（2026-11-25）

上一轮全面审核列出的问题，本轮逐项修复并补回归：

| 问题                           | 修复                                                                                                       | 回归                                                                                              |
| ------------------------------ | ---------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| 更新安装与运行中的应用争抢文件 | `prepare_installer` 只下载校验；启动“等待本进程退出”的助手后再优雅退出                                     | `installer_digest_requires_the_currently_offered_update_url`                                      |
| 立即运行不可取消、面板锁死     | 运行改到后台线程，新增 `scheduled_task_running` / `cancel_scheduled_task`，面板 1.5 s 轮询并提供“停止运行” | `cancelling_reports_and_clears_the_running_task`、`offers a stop action while a run is in flight` |
| 退出时定时任务无收尾           | `Scheduler::shutdown` 取消并等待结果落盘，失败则阻止退出                                                   | `shutdown_returns_immediately_when_idle_and_times_out_while_busy`                                 |
| 创建后回报“计划时间”为现在     | 暂停草稿也计算真实下次时间，界面显示“启用后 …”                                                             | `a_paused_draft_reports_the_slot_it_would_run_at`                                                 |
| 断电残行导致永久校验失败       | 只丢弃尾部残行，归档原件后重建单条记录                                                                     | `a_torn_tail_is_dropped_and_the_store_repairs_itself`                                             |
| 崩溃后 Agy 配置残留            | 启动时清理旧的 `agentterm_scheduler` 条目                                                                  | 复用既有 Agy 合并/移除回归                                                                        |
| 认证限流可锁死其他会话         | 限流按 `ip + 令牌指纹` 计数                                                                                | `a_token_guess_lockout_does_not_block_another_session`                                            |
| 正常退出但留子进程被记失败     | 返回真实退出码并注明已清理子树                                                                             | 既有 `surviving_descendant_blocks_handoff` 仍覆盖中继路径                                         |
| 产物扩展名过窄                 | 扩到 CSV/TSV/日志/YAML/HTML/源码等文本格式                                                                 | `csv_and_source_artifacts_are_accepted`                                                           |

其他：`cargo clippy --all-targets -- -D warnings` 清零（含测试模块位置与冗余字段）；
构建生成的 `windows-schema.json` 加入 `.gitignore`；`docs/tasks.md` 的“通道选择”
改为与实现一致的“按当前版本自动选择”。

本机结果：Rust 222 passed / 2 ignored，前端 143 passed，Clippy 与格式检查通过。
代码签名仍是正式版阻断项，单独记录在 [发布签名](release-signing.md)。

### rc.10 打包与实机验收

- PR #84 CI run `45567875983` 三端 pass；合并 `main@ff96b2a`；打包 run `45568571445`
  四项成功（Windows/macOS 桌面与 TUI）。
- 发布 [v0.2.0-rc.10](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.10)
  Pre-release，标注未签名。资产：setup 2,824,677 bytes / `1377df9d…`、
  desktop 12,764,672 bytes / `f107cc20…`、tui 481,792 bytes / `e72e97b4…`、
  tgz 4,081,468 bytes / `a6fef32c…`；GitHub 回读摘要一致。
- 覆盖安装 `/S /UPDATE /D=E:\AgentTerm\app-ff96b2a` 退出 0，注册版本 0.2.0-rc.10，
  安装后 EXE `69feb072…`；`/UPDATE` 仍不重写快捷方式，已手动指向新目录。
- 实机确认（证据 `E:\AgentTerm\runtime\rc10-acceptance`）：
  - 启动正常，面板任务卡显示“启用后 11/26 15:36”（暂停）与“确认启用后按计划运行”（待确认）。
  - 日志尾部残行：写入 2 条有效记录 + 半条残行后启动，任务正常读出，文件被重建为单条
    记录（674 bytes），损坏原件归档为 `.archive-*`（793 bytes）。
  - 检查更新显示“当前已是 0.2.0-rc.10”。
  - 删除确认按钮可正常展开/取消，未误删任务。
- 边界：本轮未在实机点“立即运行”（会真实启动 CLI），该路径由
  `cancelling_reports_and_clears_the_running_task` 与 DOM 停止按钮回归覆盖。

## v0.2.0-rc.9 旧任务存储兼容与覆盖安装（2026-11-25）

- rc.8 实机打开定时任务面板时发现旧记录“存储校验失败”。原因是新增
  `approvalPending` 字段在反序列化后以默认值参与历史记录哈希，改变旧数据校验输入。
- 第一轮修复为值为 `false` 时跳过该字段序列化，并新增 rc.7 无字段记录回归；代码审查
  发现该写法会让 rc.8 自己写出的记录（始终带 `approvalPending:false`）校验失败，
  哈希比对实测 `e11fa2e3…`（rc.8 写入）与 `ea2fdd1b…`（rc.9 重算）不一致。
- 最终修复在读取时同时接受当前规范哈希与 rc.8 历史哈希，写入仍保持规范格式；PR #83，
  新增 rc.8 记录读取、更新后重新加载的两段回归。本机 `cargo test --lib scheduled_tasks`
  15 passed / 0 failed，`cargo fmt -- --check` 通过。
- 质量门：PR #83 run `45562842621` 三端 pass；合并 `main@11e74b5`。Windows 打包
  run `45563408130` 成功，TUI 沿用 run `45561377466`（该 crate 未改动）。
- 发布 [v0.2.0-rc.9](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.9)
  Pre-release，标签指向 `11e74b5`。资产摘要：
  `AgentTerm-0.2.0-rc.9-windows-x64-setup.exe` 2,826,878 bytes /
  `d92b2365e8cb6f1f603709561416a80280183963464701c20dfa96afd8851370`；
  `agentterm-0.2.0-rc.9-windows-x64.exe` 12,744,192 bytes /
  `e1808f4c3a5f670159b4876a4633bc52df64d653e5fea95b8b10943a3313b278`；
  `…-tui.exe` 481,792 bytes / `23e55a9f…`；`.tgz` 4,076,598 bytes / `5fb687d8…`。
  GitHub 回读 digest 与本地一致。
- 覆盖安装：安装器 `/S /UPDATE /D=E:\AgentTerm\app-11e74b5` 退出 0，注册版本
  `0.2.0-rc.9`，安装后 EXE 12,744,192 bytes / `9547223f…`；与 npm 包内 `vendor`
  副本仅 3 字节差异（偏移 9,638,136 起）。`/UPDATE` 不重写快捷方式，桌面与开始菜单
  已手动指向新目录。
- 实机验证（证据 `E:\AgentTerm\runtime\rc9-acceptance`）：
  - 真实旧存储 `%LOCALAPPDATA%\agentterm-scheduled-tasks.json`（8,877 bytes、4 个修订）
    正常读取，面板无错误，文件哈希 `692c596f…` 保持不变；该存储最终修订已删除任务，
    所以面板为空是真实状态。
  - rc.7 及更早格式夹具（无 `approvalPending`）显示任务卡与“1 小时 · Claude Code”。
  - rc.8 格式夹具（含 `approvalPending:false`）同样显示任务卡与“停用”状态。
  - 单实例：第二个进程退出 0，常驻进程仍为 1 个。
  - 检查更新：顶栏显示“当前已是 0.2.0-rc.9”。
- 边界：未验证到点后的真实 AI 执行；macOS 真机、签名和公证仍未验。测试夹具与原始
  存储备份在 `backups/rc9-legacy-store-2026-11-25`，验收结束后已还原真实存储。

## issues #71–#80 与 v0.2.0-rc.8（2026-11-25）

- 本候选绑定 `codex/issues-71-80`，Windows 本机已直接执行
  `pnpm check`，跨平台 Python 启动器和 `.cmd/.bat` shim 均通过。14 项质量门：
  前端 142 passed，Rust 213 passed / 2 ignored，TUI 15 passed，模板契约
  15 passed，lint、类型、构建、clippy 与格式通过。
- #71：due 任务先持久化推进结果再执行；新增 DST 不存在时刻、执行前持久化和
  待确认不自动运行回归。#72：压实增加 synced marker、候选/归档恢复，以及
  “崩溃后不得重开为空账本”回归。
- #73/#77：MCP URL 不再包含令牌，改用 Bearer 环境变量；令牌为操作系统
  CSPRNG，服务端加入整体 deadline、32 连接上限、失败限流、Host/Origin 校验、
  常量时间比较和写请求防重放。Agent 创建任务默认“待确认”，用户启用后才运行。
- #74：Windows、macOS、Linux 均执行完整项目质量门；GitHub Actions 固定到
  commit SHA，Rust 固定 1.90.0。#75：npm 打包冒烟生成 3,785,390 bytes
  tgz，确认含 `vendor/agentterm.exe`（11,758,592 bytes），该证据绑定当前
  rc.7 桌面 EXE 的打包脚本验证，不冒充 rc.8 最终资产。
- #76/#78：launcher 对账加入 mutation epoch；调度读取改为有界接收；Unix
  停止先杀进程组再移除；受控 relay 在退出时先停止；桌面加入单实例约束；
  Tauri 磁盘 I/O 命令转到 async 调度；受控派发运行时锁在中毒后恢复，并新增
  回归。
- #79/#80：新增 jsdom/Testing Library 交互回归；关闭确认、检查更新、定时任务
  确认/删除/刷新失败、文件搜索范围均有 DOM 覆盖。分隔条改为 pointer capture，
  支持方向键；窄窗侧栏使用 inert/visibility；任务卡不再随 revision 重挂载。
- 本节是合并前候选记录。GitHub CI、macOS/Linux 原生结果、rc.8 安装包和 Release
  摘要仍待后续补入，不能把本地 Windows 通过冒充其他平台。

## 定时任务入口收口与 v0.2.0-rc.7（2026-11-25）

- 顶栏“定时任务”由完整文字按钮改为 30px 时钟图标；保留
  `aria-label`、悬停提示、`aria-controls` 和展开态，面板内容与调度行为不变。
- App 定向回归 7 passed；Prettier、ESLint、TypeScript、治理校验和 Cargo
  lock 一致性通过。完整检查由 GitHub CI 执行。
- [PR #69](https://github.com/SophiaData/AgentTerm/pull/69) 的 CI
  `45528441685` 两端全绿后合入 `main`，合并提交
  `ccda90b4800f2b09410525199d9d9650a733d993`；合并后 main CI
  `45528745930` 在 Linux 与 Windows 两端通过。
- Windows 桌面与 TUI 打包运行
  [45529027876](https://github.com/SophiaData/AgentTerm/actions/runs/45529027876)
  成功。rc.7 安装器覆盖安装退出 0，实际安装
  `E:\AgentTerm\app-ccda90b\agentterm.exe`，EXE SHA-256 为
  `8736b15fd99729dfeefd9a8004f14433228e3f2b660b0d7494ea5a73b1263d7e`。
- 桌面和开始菜单快捷方式均已切换到新 EXE，测试时只保留一个 AgentTerm 进程。
  720×720 实机 UIA 中“定时任务”按钮为 `30×29`，点击后正常展开面板；
  证据为
  `E:\AgentTerm\runtime\acceptance-rc7-ccda90b\agentterm-rc7-compact-schedule.png`
  与同目录的 `agentterm-rc7-schedule-open.png`。
- 已发布
  [v0.2.0-rc.7 Pre-release](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.7)，
  绑定提交 `ccda90b`，GitHub 回读 digest 与本地一致：

| 资产                                         |   bytes | SHA-256                                                            |
| -------------------------------------------- | ------: | ------------------------------------------------------------------ |
| `AgentTerm-0.2.0-rc.7-windows-x64-setup.exe` | 2685357 | `2edcc6f64bfb1e6acad3e393455fd0b9537fbbce937b1599730c249c0278d4ca` |
| `agentterm-0.2.0-rc.7-windows-x64.exe`       |  455680 | `d5148f55182c842521f733e941d5d00877fb0f89b061878f68d2b65a81659081` |
| `agentterm-0.2.0-rc.7.tgz`                   |  237436 | `3299e8a19bdff48154fb82b6ba7391e7bb2f6907816969510b82b9b8f16f2503` |

- rc.7 客户端实际检查更新后显示“当前已是 0.2.0-rc.7”。本轮仍是主 Agent
  串行自验收，不冒充用户验收或独立评审。

## issues #55–#66 与 v0.2.0-rc.6（2026-11-25）

- 本轮按仓库 `project-policy.json` 逐项执行质量门。Windows 环境没有 `python3`
  命令别名，因此 `pnpm check` 包装器在命令解析处退出；随后用 `python`
  执行同一份 13 项检查，未跳过检查项。完整 Git Bash/Linux 原命令由 GitHub CI
  再执行一次。
- 前端：135 passed；Prettier、ESLint、TypeScript、Vite 生产构建通过。
- Rust：203 passed / 2 ignored；`cargo fmt --check` 与
  `cargo clippy -- -D warnings` 通过。新增覆盖包括超过 1 MiB 的输出排空、
  进程树超时、调度 tick、并发运行拒绝、四套存储归档压实、文档锁短竞争重试、
  会话列表对账、更新器 SemVer/资产/digest 分支。
- TUI：15 passed；格式与 clippy 通过，release 构建通过。
- 模板契约：13 passed；治理检查确认 15 个必需文件存在。
- PR [#67](https://github.com/SophiaData/AgentTerm/pull/67) 的 CI
  `45452101582` 全绿后合入 `main`，合并提交为
  `524f23e6196447c17bee5d2cfa9f10bb87b4647e`；合并后的 main CI
  [45452732328](https://github.com/SophiaData/AgentTerm/actions/runs/45452732328)
  在 Linux 与 Windows 两端均通过。GitHub 当前 open issue 为 0。
- Windows 包构建
  [45453294628](https://github.com/SophiaData/AgentTerm/actions/runs/45453294628)
  成功。rc.6 安装器已覆盖安装到 `E:\AgentTerm\app-25ca6dd`，退出码为 0；
  桌面与开始菜单快捷方式均指向该 EXE，测试时只保留一个 AgentTerm 进程。
  UI Automation 确认窗口响应正常，实际安装 EXE 的 SHA-256 为
  `c723e94ff1173bbb390fc086a27784c46f092425cf7bc885b27938224f2feb58`。
- 已在
  [v0.2.0-rc.6 Pre-release](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.6)
  发布 Windows 安装器、Windows TUI、npm tgz 和 `SHA256SUMS.txt`。Release
  绑定合并提交 `524f23e`，GitHub 回读 digest 与本地一致：

| 资产                                         |   bytes | SHA-256                                                            |
| -------------------------------------------- | ------: | ------------------------------------------------------------------ |
| `AgentTerm-0.2.0-rc.6-windows-x64-setup.exe` | 2685345 | `82025ed495b9a0305c0d06ce215e92b0bc8b690693b7f7ed49b43ebb9e742a0a` |
| `agentterm-0.2.0-rc.6-windows-x64.exe`       |  455680 | `91589ac0864364ab9ef08657713d885ed314f66a3149e55eb0563a1df433ceb1` |
| `agentterm-0.2.0-rc.6.tgz`                   |  237388 | `498749422f096685e33a10a5683e92f74c65d7e8c4e0adbfc3602219caf3581a` |

- 720×720 原生窗口完成 UIA 与截图验收：侧栏从窗口外展开时显示完整项目、
  CLI 状态和新建会话入口；收起后文件抽屉占 493px，可展开 `source`、搜索、
  打开 `README.md` 并显示 `2975 字节 · 只读` 的中文纯文本预览。证据在
  `E:\AgentTerm\runtime\acceptance-rc6-524f23e\agentterm-rc6-720-sidebar.png`
  与 `agentterm-rc6-720-files.png`、`agentterm-rc6-720-readme.png`。
- 真实启动 Claude Code `2.1.336` 后，会话显示“运行中”，终端中英文与路径显示
  正常；运行中标签的关闭按钮弹出二次确认。验证“继续使用”后标签保留，再确认
  结束后标签、运行中状态和对应 CLI 进程均消失，没有残留会话。定时任务面板
  实机显示 Agent 创建入口、空状态和管理边界。
- 点击“检查更新”后，rc.6 客户端读取已发布 Release 并显示
  “当前已是 0.2.0-rc.6”。本机验收由主 Agent 串行执行，不冒充用户验收；
  macOS 真机、真实用户工作流和实际等待到点后的 AI 定时执行仍单列观察。

## Agent 原生定时任务与 rc.5（2026-11-24）

- 交互改造由 PR #52 交付并合入 `main`，合并提交 `25ca6dd362e0c14797b471a067584e5a4fc7db30`。CI `45386670629` 的 Linux `quality` 与 Windows `windows-frontend` 均通过；Windows Rust 测试启动时的 `STATUS_ENTRYPOINT_NOT_FOUND` 通过给测试链接目标嵌入 Common Controls v6 manifest 修复，未跳过测试。
- PR #52 使用 Windows 构建 `45387134963` 生成 rc.4；同目录替换后继续发现 Agy 报错 `unknown setting "mcpServers"`。因此没有把“会话能启动”当成 Agy 集成通过，转由 PR #53 修复。
- PR #53 将 Agy 改为使用其标准 `~/.gemini/config/mcp_config.json`，只在会话期间合并 `agentterm_scheduler`，退出时只移除自己的条目。CI `45389835964` 两端通过；Windows 构建 `45390261144` 成功并生成 rc.5。
- 本机完整 Rust 回归：183 passed / 2 ignored，`cargo clippy --lib -- -D warnings` 通过；前端 123 passed，TypeScript、Prettier、模板治理通过。新增 Agy 配置回归验证保留其他 MCP，并验证清理只删除 AgentTerm 条目。
- rc.5 安装器 SHA-256 为 `71c8b289f90c533af1ca3ff635fe6789a8047b2941056d8ce9da09c1be297063`。安装器退出 0，覆盖同一目录 `E:\AgentTerm\app-25ca6dd`；实际 EXE 为 11464704 bytes，SHA-256 `04af13a322425d12bee324c718172c13d545b029ef47cfeb15588f7d03a3c29b`。桌面与开始菜单快捷方式都指向该目录，测试时只存在一个 AgentTerm 进程。
- Windows UI Automation 实际启动 Agy 1.5.15，会话显示“运行中”；其配置指向本机 `agentterm-scheduler`，MCP initialize 返回协议 `2024-11-05`，工具列表为 `schedule_task,list_scheduled_tasks`。确认结束 Agy 后，进程退出且 `mcp_config.json` 中 AgentTerm 条目被移除。
- 定时任务面板实机显示紧凑任务卡，运行结果折叠，底部只显示“创建入口在会话里”的说明，不再有自然语言输入框或手工表单。旧版曾经误建的“每 1 小时”任务仍保留，需用户在新面板中删除后重新通过 Agent 创建。
- 真实交互由主 Agent 串行自检；不宣称独立评审或用户验收。macOS 真机、真实模型发出工具调用和长期定时触发仍需单独验收。

## 项目文件浏览切片（2026-11-23）

- 用户明确要求解决 CLI 查看文件不方便的问题。本切片增加当前项目文件面板：目录展开/收起、刷新、点击只读预览、关闭预览及打开系统资源管理器。面板跟随当前项目，与任务记录互斥，现有终端保持挂载；窄窗以抽屉展示。
- 后端只接受已登记项目 ID 与相对路径；覆盖目录穿越/绝对路径/替代数据流拒绝、普通文件检查、链接目录拒绝、中文/BOM 文本读取、1 MiB 预览限制和 1000 项目录限制。新增 Rust 回归尚待本 PR 的 GitHub CI 执行；不把静态检查写成后端运行通过。
- 本地只运行相关四个前端测试文件，31 passed；包括旧文件迟到回包不覆盖新选择、关闭预览后迟到错误不显示、项目间状态隔离、刷新获得 CLI 更新、读取失败重试，以及文件中的 HTML/script 以纯文本呈现。TypeScript 与改动范围 ESLint、格式检查通过。
- 原地址修复的 CI `45207152043` 在本次需求追加后主动取消，不计通过。文件浏览与地址修复共用正式 [PR #36](https://github.com/SophiaData/AgentTerm/pull/36)，完整检查、合并、安装包和原生核验结果以该 PR 正文与 Checks 为准。下方 `52a9a59` 是此前已安装版本，不含本次两项界面增量。
- 本节是提交前验证记录。文件编辑、删除、重命名、自动目录监听、非文本内嵌预览不在本切片内；大文件/非文本文件使用系统资源管理器入口。Agy 真实对话和完整停止恢复仍单列，#12/M4 不因此完成。

## 首页地址前缀修复（2026-11-23）

- 用户反馈首页地址“乱码”。定向回读首页首个项目，实际存储路径为 `\\?\E:\AgentTerm` 且目录存在；`projects.rs::normalize_project_dir` 使用 Windows `canonicalize`，首页原先直接显示该内部长路径前缀。此处是路径呈现问题，未发现这条地址的字符编码损坏。
- 前端 `displayPath` 仅将明确的 `\\?\盘符:\` 与 `\\?\UNC\服务器\共享` 转为普通地址，在首页地址、项目设置、项目/会话提示与最近会话提示使用。其他路径保持原样；后端、项目 ID、持久化、路径比较与启动参数继续使用原路径，没有迁移或改写项目记录。
- 本地定向回归先在旧实现得到 2 failed（盘符及 UNC 的首页地址），修复后 `pnpm exec vitest run src/App.test.tsx src/projects/displayPath.test.ts --maxWorkers=1 --no-file-parallelism` 为 20 passed；包含中文和空格、网络共享、普通 Windows/macOS 路径、未知设备路径不误改，以及最近会话提示。仅运行必要的前端回归，完整质量检查和打包继续在 GitHub 串行进行。
- 本节记录修复提交前的复现和验证。下方 `52a9a59` 安装证据来自修复前的包，不包含本次地址显示修复；本修复 PR 的最新检查、合并与打包结果以其 Checks / 正文为准。Agy 真实对话、完整停止恢复及 #12/M4 仍独立验收。

## Windows 安装与启动核验（2026-11-23）

- 用户明确要求“安装一下吧”，并要求确认无问题的改动提交合并，不长期留在草稿。按本次授权下载构建 `45169830049` 的 `windows-x64-nsis` 附件，实际归档 SHA-256 与 GitHub 返回的 `14c79752a1c291d90a6ca16718fdad1ad1388df1ca20797c0b21208537998bda` 一致；来源为已通过 CI 的 `main` 提交 `52a9a59585a9746327d83127fe29369d70ddcf2b`。
- 安装器 `AgentTerm_0.2.0-rc.1_x64-setup.exe` 为 2462406 bytes，SHA-256 `35b82d150f21b93005fd75efc6c6ebbf512dd9bd505bf7d477879b1d136c3e1e`。核对 Tauri CLI `2.12.5` 的 NSIS 模板后，以 `/S /UPDATE /D=E:\AgentTerm\app-52a9a59` 安装到新目录；`/UPDATE` 跳过旧版卸载，安装器 PID 31408 退出码为 0。
- 实际安装 `E:\AgentTerm\app-52a9a59\agentterm.exe` 为 10791424 bytes，SHA-256 `262e03f4fadd4e8a16c963cb35f5303400cb41544560da58747879f6292f99cf`；卸载注册信息的安装位置已指向新目录，版本仍为 `0.2.0-rc.1`，辨别本轮构建须同时核对提交和摘要。
- 安装前已在 `backups/install-52a9a59-2026-11-23` 备份旧可执行文件、卸载程序、安装信息和快捷方式。旧目录 `E:\AgentTerm\app-a7c59bf` 的两个程序文件安装前后摘要一致；桌面与开始菜单的 `AgentTerm.lnk` 均已指向新 EXE，工作目录为新安装目录。
- 新版进程 PID 23224，实测可执行路径为新目录，窗口标题 `AgentTerm`、窗口句柄非零、`Responding=True`。该证据仅证明安装和窗口启动，不代表 Agy 会话、中文交互、停止恢复或 #12/M4 完整验收通过；没有创建正式 Release。
- 本轮直接执行授权的附件下载与 NSIS 安装均成功；没有使用此前被拒绝的临时 MSI 解包方案。下方“尚未下载/安装/启动”属于旧轮记录。唯一下一项仍为在模型可用后，对本次固定包验收 Agy 真实交互及执行→停止→重启核实→换绑接续。

## PR #35 合并与 main 安装包（2026-11-23）

- 用户明确授权“测试通过就合并打包”。PR 最终提交 `7cd670a8f73da2f988b76801410829dfecb14daa` 的 [CI 45165330066](https://github.com/SophiaData/AgentTerm/actions/runs/45165330066) Linux/Windows 两端成功后，[PR #35](https://github.com/SophiaData/AgentTerm/pull/35) 已合入 `main`，合并提交 `52a9a59585a9746327d83127fe29369d70ddcf2b`；合并后的文件内容与已验证 PR 相同。
- 合并后的 [CI 45167546361](https://github.com/SophiaData/AgentTerm/actions/runs/45167546361) 两端成功：Linux 13 项质量检查通过，后端 169 passed / 2 ignored、TUI 17 passed；Windows 后端 164 passed / 2 ignored，两项 Agy 默认目录及 PATH 优先级回归均通过。全部在 GitHub 串行完成，本地未重复编译。
- 等 `main` CI 完成后，才启动 [Windows 构建 45169830049](https://github.com/SophiaData/AgentTerm/actions/runs/45169830049)，同一合并提交的 Windows x64 NSIS 安装包构建成功，用时 11 分 41 秒；本次未构建独立 TUI 包。
- 附件 [windows-x64-nsis](https://github.com/SophiaData/AgentTerm/actions/runs/45169830049)，2462588 bytes，GitHub 附件 SHA-256 `14c79752a1c291d90a6ca16718fdad1ad1388df1ca20797c0b21208537998bda`，回读时未过期，保留至 2027-02-21。此摘要属于 GitHub 附件，不代表解包后的安装器或应用 EXE。
- 本轮仅完成合并与构建，没有下载、安装或启动新包，没有创建正式 Release；此前下载/临时 MSI 解包的自动审批阻塞未重试或绕过，模型代理本轮未重新探测。Agy 应用内检测、中文交互及真实停止恢复仍待验收，#12/M4 不因此标记完成。下一项为使用此 `main` 包完成原生验收。
- 以下是各轮历史证据；旧的“草稿/不合并”和旧包链接不代表最新交付状态。本段记录合并及打包时的状态，后续安装结果见上一节；构建状态与下载入口同时记录在 PR #35 正文。

## Agy 默认安装目录检测补修（2026-11-23）

- 用户要求继续适配 Agy；本机 `Get-Command agy` 未找到入口，但定向检查 `%LOCALAPPDATA%\agy\bin\agy.exe` 后，真实 `--version` 返回 `1.5.15`，`--help` 正常退出。该目录不在当前 PATH 中，原 `candidate_search_dirs` 又仅补查 npm/pnpm 等目录，因此漏检；不能据 PATH 缺失断言 Agy 未安装。
- 安装目录依据为 [Antigravity 官方排障说明](https://antigravity.google/docs/cli/troubleshooting/) 与本机实际路径。Windows 搜索现在追加该默认目录，仍优先使用用户已有 PATH；检测和手动终端启动共用此搜索入口。未修改全局 PATH、账号、模型或 Agy 设置。
- 新增 Windows 回归：无 PATH 条目时从默认目录识别版本（含路径空格、目录缺失）；显式 PATH 安装优先于默认安装。测试使用临时 `.cmd` 夹具，不冒充真实 Agy 对话。完整质量检查和打包走 GitHub 串行，本地不重新构建 Tauri。
- 代码 `a7f48874da5103acfb42294412f49516753a0cde` 的 [CI 45159685193](https://github.com/SophiaData/AgentTerm/actions/runs/45159685193) 已全部成功：Linux 13 项质量门通过，后端 169/2 ignored、TUI 17；Windows 后端 164/2 ignored，新增两项 Agy 回归均通过。单个 DeepSeek 串行静态评审 PASS；改动文件格式、字节与 diff 检查通过。
- 同一代码的 [Windows 包 45163296814](https://github.com/SophiaData/AgentTerm/actions/runs/45163296814) 已构建成功。附件 `windows-x64-nsis`，2461314 bytes，GitHub 附件 SHA-256 `0afce80495e73470c9813a85c36de894c073b70a71044cf6f16076ef50e60a39`；摘要不代表安装器或应用 EXE。先完成 CI，再评审、打包；无本地完整编译，未创建正式 Release。
- 尚未验证：新包内 Agy 检测与交互终端、中文输入/回复、快捷键、退出及历史重开。真实 CLI `--version/--help` 仅证明入口可执行，不等于完整终端验收。任务抽屉受控派发仍只开放 Claude，未为 Agy/Codex 新增自动派发或原生 resume。收尾回读 `127.0.0.1:15721` 仍无监听；此前下载/临时 MSI 解包命令被自动审批以 `blocked by policy` 拒绝且未给细因，未重试或绕过，新包未安装运行。
- 非阻塞评审建议：后续加强生产目录拼装入口的回归；当前测试直接调用默认目录辅助函数并手工拼接 PATH 顺序，生产调用关系已静态核对。本轮不为建议项扩大改动。

## #12 串行评审补修（2026-11-23）

- 历史记录（已由当前规则取代）：该轮曾使用单个 DeepSeek 子代理做只读评审。
  当前项目按用户 2026-11-20 的明确要求禁止开发/评审子代理，统一执行
  主 Agent 串行自检；仓库内 `.claude/agents/qa-reviewer.md` 已改为禁用的
  只读遗留说明。当时首轮静态结论 FAIL：非 Linux Unix 错用 `/proc` 缺失判
  退出；停止与后续阶段写入竞争可能把任务留在同一 owner 的 `pausing`。
- 停止竞态回归先在旧实现实测失败：`stop_racing_with_handoff_or_final_report_keeps_task_recoverable`，实际 `Pausing`、预期 `RecoveryRequired`，0 passed / 1 failed；修复后执行转验收和最后报告两个竞争窗口均通过。
- 修复：Unix 只在 `kill(pid, 0)` 明确返回 ESRCH 时证明退出；`/proc` 仅用于 Linux 身份核对。macOS 活进程身份暂归 `Unknown`，继续阻断恢复。后台异常后有界读取当前版本并推进待核实，仅允许本次派发的版本；持久化仍失败时，空闲后台加执行阶段显示只读核实入口，人工接回再次验证全部旧进程已退出，并持有运行锁防止同时新派发。
- Windows 本地 `pnpm check` 13 项全部通过：前端 89、Rust 后端 162 passed / 2 ignored、TUI 15、模板契约 13；单 worker、单 Rust job。新增 5 项回归覆盖停止竞争、迟到失败不覆盖新尝试/owner、后台结束后同 owner 接回、身份未知继续占用、活进程无启动身份不得判退出。另有 Unix 非法 PID 断言，须由 Unix CI 执行。跨平台旧夹具已改用实测退出的子进程 PID，不以 `u32::MAX` 假定退出。
- 本轮全量检查保留既有 `sessions.rs` 测试未使用 Result 和 TUI `serde` 未使用依赖警告；未据此扩大改动。临时 Python/pnpm 原生入口只作用于检查进程 PATH，构建和测试缓存位于 E 盘。
- 第二轮单个 DeepSeek 只读复审 PASS（仅静态）；15 个交付文件字节检查通过。代码提交 `c322c4ab1b3f08d386a07f1a9dabb3257f411247` 已推送 PR #35。[GitHub 质量检查 45149490139](https://github.com/SophiaData/AgentTerm/actions/runs/45149490139) 两 job 均成功，Linux 后端 169/2 ignored、TUI 17，Windows 后端 162/2 ignored。最后跨平台夹具调整后的定向测试亦通过；Windows 结果不替代 macOS 真机。
- [Windows 包 45151496125](https://github.com/SophiaData/AgentTerm/actions/runs/45151496125) 成功，绑定 `c322c4a`。附件 `windows-x64-nsis`，2471787 bytes，GitHub 附件摘要 `sha256:3233abf9f36f40237b11a644aa9f5630b07a205329791c8cc1225f4e97067c67`；不是解包后 EXE 摘要。提前触发的 45149507161 因与延迟出现的 CI 短暂重叠而主动取消，不计通过；最终构建在 CI 全部成功后才触发。11 月 21 日旧包不含本轮增量。
- 11 月 23 日环境回读：PR #35 仍为未合并草稿。`127.0.0.1:15721` 无监听，24-byte 账本 SHA-256 仍为 `70871f764d93687bb184524eea2cd1651610d49eb544a35e22cff2d8f8509be0`。收尾时旧 PID19268 已不在，39860 的路径/创建时间未变；本轮未操作旧应用，退出原因未查。此前自动审批拒绝未解除，未重试下载/解包，新包未安装或启动；原生验收仍为 0 项通过，#12/M4 保持未完成。
- 本轮测试程序、生成 schema、E 盘编译与测试目录已移入回收站，备份保留；回收不计物理空间释放。用户纠正后，后续完整测试/打包优先在 GitHub 串行执行，本地只做必要最小复现，避免重复编译及堆积缓存。
- 首轮建议项留待原生验收：短暂轮询错误成功后仍需手动刷新；会话换绑在持锁前检查状态，存在刚结束会话被绑定的窗口，派发前仍会重新校验。未将建议项扩入本次修复。

## #12 停止与重启接续修复（2026-11-21，本轮）

基线 `30c4204` 的 CI `44893208852` 已通过。本轮在 `codex/recovery-acceptance` 上顺序实施与主 Agent 自检，不调用开发或评审子 Agent。以下记录属于本轮；下方历史切片不代表当前整体验收。

- 复现：新增 `restart_during_running_exposes_recovery_without_rewriting_the_ledger` 在修复前失败，原因是旧 owner 的 `Running` 任务未返回恢复评估（0 passed / 1 failed，exit 101）。修复后通过。
- 本地 Windows：`pnpm check` 的 13 项全部通过；前端 89 passed，Rust 后端 157 passed / 2 ignored，TUI 15 passed，模板契约 13 passed。两个 ignored 是现有由父测试调用的子进程入口。全部串行、单 worker / 单 Rust job。
- 新覆盖：执行/验收/暂停/等待阶段崩溃后接回、读评估不改账本、活协调进程阻止接管、旧票据拒绝、会话历史持久化与换绑冲突、UI 恢复换绑入口、已持久化用户停止原因不被后台替换。
- 本机 `python3` 与 Python 子进程对 `pnpm` 的解析缺失，通过本轮临时原生命令入口调用既有 Python/Node 解决，不更改全局配置。首轮格式错误核实为 Git CRLF 检出转换，恢复与 HEAD 完全相同的 LF 字节后原格式门通过，无全项目格式内容改动。
- 固定代码版本：`3c7824baebe71e0026f1680fc700ff5fafb0e5ab`，草稿 [PR #35](https://github.com/SophiaData/AgentTerm/pull/35)，[质量检查 44897184829](https://github.com/SophiaData/AgentTerm/actions/runs/44897184829)；运行结果以该链接回读为准。本段后续仅更新证据，不更改包内代码。
- [Windows-only 打包 44897226917](https://github.com/SophiaData/AgentTerm/actions/runs/44897226917) 已成功，绑定上述代码提交。附件 `windows-x64-nsis`，ID `14704842120`，2470415 bytes，GitHub 附件摘要 `sha256:1dbaa9ca8d7db155facda414cba6b995fb9b54ded35e828fe433450212afd959`；这是附件摘要，不冒充解包后 EXE 摘要。未创建正式 Release。
- 原生验收 BLOCKED / 0 项通过：下载构建附件并启动临时 MSI 解包工具的整组命令被自动审批拒绝，返回 `blocked by policy`，没有更具体原因；拒绝发生于执行前，目标下载目录与 MSI 文件均不存在。没有换工具或拆命令重试。另对 `127.0.0.1:15721` 做 TCP 探针，当前无监听且连接失败，真实模型回复无法验证。
- 未安装或启动新包；旧应用 PID 19268、39860 的路径和创建时间保持不变。空账本仍为 24 bytes，SHA-256 `70871f764d93687bb184524eea2cd1651610d49eb544a35e22cff2d8f8509be0`，与测试前备份相同。没有创建业务任务、修改全局模型配置或使用全局键盘鼠标注入。真实执行/停止/重启/接续、审批、物理输入均不能以本地或 CI 测试代替。
- 尚未交付：#13 证据失效与完成释放、外部作业撤销、CLI 原生对话 resume、macOS 真机验收。#12 与 M4 暂不关闭。

## 验收现状与下一项（2026-11-20）

当前双终端分屏代码6a0615d4d44ac0e165109324112a176bd7edd44a通过串行CI44747204310：两端前端75、Linux Rust123、Windows Rust114、TUI17，13项质量门通过。新增14项前端回归；最初b14322f8候选CI44746013910因补正跨项目焦点同步而主动取消，不计作失败或通过。分屏覆盖：显示与输入焦点分离、拖动/键盘调比例、窄空间上下布局、双侧独立尺寸同步、单屏/新建页保持挂载。新增回归检查替换当前格、关闭另一格、失败保留、自然退出和只剩一个会话；原生验收使用离线PTY测试程序，UI Automation只定向调用控件；不使用系统键盘/鼠标注入。Windows-only打包44749553746成功，artifact14635751234；已安装并用真实Claude Code 2.1.326补验启动与会话管理，详见下节。测试结果绑定本轮提交，不沿用下方多会话结果冒充。

### 会话历史与再次打开切片（2026-11-21，本地自动测试、CI与原生验收通过）

- 本地验证覆盖 Rust 128 passed / 2 ignored（含 `session_history` 9 项：配置校验、起止跨实例重载、重复/缺失拒绝、50 条窗口裁剪、尾行损坏/无换行截断/摘要篡改失败关闭、锁冲突、非法时间戳拒收，以及 `sessions` 4 项：未配置拒查、单次配置、显式停止记 `已停止`、退出清理记 `应用退出`），前端 Vitest 82 passed（新增 10 项覆盖 `sessionHistory` 辅助函数与首页 `最近会话` 渲染/错误重读/缺失工具禁用），`eslint`、`tsc --noEmit`、`prettier --check`、`vite build`、TUI 15 passed、模板治理 13 项全部通过。
- 本机工具链限制：Windows 未安装 `rustfmt`/`clippy` 组件，这两项静态门禁由 Ubuntu CI 执行并通过；Windows 安装包已完成桌面重启后真实“再次打开”验收，详见下方 Codex 原生桌面验收段。
- 前序真实 Claude Code 2.1.326 补验补充（绑定已安装 6a0615d4 包 / PR #30 `2779327b` CI44757159573 成功）：定向 `WM_CHAR` 输入中文、数字 `1234567890` 与标点均完整回显，切标签未提交内容保留，退格与 `/help` 自动补全有效；合成 Enter/CR 未触发提交且会话 JSONL 无新记录，提交、方向键定位、物理键盘/IME、审批与分隔线拖动仍为 NOT RUN。

### Windows Codex 解析与乱码修复（2026-11-21，本地单测、CI与真机通过）

- 本地验证：`cargo test -- --test-threads=1` 132 passed / 2 ignored（新增 `tools::tests::windows_skips_extensionless_and_ps1_shims_and_prefers_exe_over_cmd`、`sessions::tests::trim_buffer_front_avoids_splitting_ansi_escape_sequences`、`sessions::tests::spawn_pty_strips_verbatim_paths_and_sets_utf8_env`、`sessions::tests::build_pty_command_wraps_windows_cmd_and_strips_verbatim_cwd`）；前端 Vitest 83 passed（新增 `offsetStitch` UTF-8 continuation bytes 对齐测试），`eslint`、`tsc --noEmit`、`vite build`、TUI 15 passed、模板治理 13 项通过。
- 过程教训与限制：在无控制台句柄（`GetConsoleWindow()==0`）测试进程中直接从单元测试启动真实 ConPTY `cmd.exe /D /C` 会挂起或异常退出（`0xFFFFFFFF`/`0xC000013A`），因此将命令构建与路径/UTF-8 规则抽为纯函数单元覆盖；真机桌面窗口下的 Codex 启动、中文无乱码渲染与重启后再次打开已由下方独立验收补足。

### Windows Codex 原生桌面验收（2026-11-21，已通过）

- 新包 `E:\AgentTerm\app-a7c59bf\agentterm.exe` 与旧版 `E:\AgentTerm\app\agentterm.exe` 并行运行；旧版 `PID 19268` 及其中 3 个 Claude 会话未关闭或接管，新版使用独立 `PID 23264`/重启后 `PID 39860`。
- 新版真实识别并启动 Codex `v0.169.0`；定向窗口消息输入 `请只回复：中文测试通过` 后，终端完整显示中文输入与 Codex 回复 `中文测试通过`，截图证据为 `.trash/2026-11-19/agentterm-split-codex-chinese.png` 与 `.trash/2026-11-19/agentterm-split-codex-response.png`。
- 结束新版 Codex 会话并重启新版应用后，首页重新读取持久化历史，显示原项目/工具的最近会话；点击“再次打开”成功新建 Codex 终端并显示运行态。该功能是新开进程，不是 CLI 原生 `resume` 或旧实例接管。
- 分屏补验：两个真实 Codex 会话可进入双终端布局；分隔线竖向状态支持定向 UIA 焦点与 `Right` 微调，`Home`/`End` 设置边界、`Enter` 复位均生效；窗口缩窄至 900px 后自动切换为横向上下布局，分隔控件尺寸由约 `8×625` 变为 `668×8`。本轮未验证真实物理键盘/IME、`Shift+Tab` 审批快捷键与物理鼠标拖动；定向 UIA/WM_CHAR 验证未使用全局键盘鼠标注入。

### #12 启动身份、停止请求与停止证据基础切片（2026-11-21）

- Rust 单线程测试：146 passed、2 ignored、0 failed；新增账本显式接续、活进程阻断、接续后新 dispatch 隔离旧回报测试，覆盖停止请求幂等、启动事件先落盘、进程身份回写、停止请求先写启动事件、终止事件为 `Unknown`、确认停止证据、`RecoveryRequired` 占用保留，以及启动边界未知/身份匹配/身份不匹配/进程已退出分类。`cargo check --manifest-path src-tauri/Cargo.toml` 通过。
- 实现边界：启动事件先写入，子进程加入隔离范围后记录 PID、可执行文件和平台可用的启动 token；停止请求先持久化，再停止进程；停止确认失败不释放占用。重启核实只读，`Exited` 仍需人工确认后才能显式接续；`Alive`/`Reused`/`Unknown` 继续阻断。接续迁移到新 owner 和新 revision，旧回报不能通过新 dispatch 校验。正常退出保存已确认停止证据；超时、异常、残留、结果未知或停止不确定保持占用并待核实。
- 当前仍未实现前端停止/接续命令、前端受管派发、外部作业撤销、真实CLI权限验收和用户验收；因此 #12 与 M4 均未完成。下一项是把接续入口接到受控人工核实界面，并继续覆盖多旧尝试、迟到回报持久记录和跨重启竞态。

### #12 功能侧恢复核实界面（2026-11-21）

- 后端 `workbench_snapshot` 在 `RecoveryRequired` 任务下返回每个未结束尝试的只读进程观察结果；新增 `resume_main_task_after_recovery`，在命令内重新检查 task ID、generation、revision、计划归属及所有旧尝试是否均已 `Exited`，通过后才执行账本 CAS 到 `RecoveredReserved`。命令不启动 CLI，也不释放任务占用。
- 前端任务抽屉展示尝试编号、步骤和观察结果；活跃、PID复用、启动身份缺失或未知状态只显示“重新核对”，全部退出后才显示“核实并接回任务”。前端回归 15 passed；Rust command 定向测试 13 passed；前端 `tsc --noEmit`、Rust `cargo check` 和 `git diff --check` 通过。
- 该阶段当时的全量结果为 Rust 148 passed / 2 ignored、前端 Vitest 84 passed；随后已继续完成会话关联切片，当前结果见下方。Windows 未安装 `rustfmt`，项目固定的 `pnpm check` 仍被 `python3` 命令缺失阻塞；本阶段没有把功能标为完成。

### #12 真实 CLI 会话与任务记录显式关联（2026-11-21）

- 新增任务文档 `sessionLink` 和 `associate_task_session` command。关联前后端核对 session ID 对应的 PTY 仍在运行、任务与会话项目路径一致、task ID/generation/revision 未变化；绑定只允许从无到有，同值重复操作不追加记录，其他会话换绑被拒绝。
- 前端任务抽屉在当前任务存在且当前会话仍运行、项目一致时显示“关联当前会话”；跨项目、已退出或已有其他绑定时不显示。绑定后回读显示工具和 session ID，任务记录与会话关系可追溯。
- 本地验证：前端全量 Vitest 85 passed，Rust 单线程 150 passed / 2 ignored，`pnpm build`、`tsc --noEmit`、本轮文件 Prettier、`cargo check` 和 `git diff --check` 通过。未做真实桌面点击验收、未启动真实 Agent 任务、未接受控派发；本轮仍不把 #12 标为完成。
- 质量检查：`pnpm lint`、`pnpm typecheck`、`pnpm test`（83 passed）和 `pnpm build` 通过；`pnpm check` 及 `python scripts/run_quality.py` 被项目固定的 `python3` 命令阻塞。`pnpm format:check` 仍报告仓库既有 48 个文件格式不符；Windows 未安装 `rustfmt`/`clippy` 组件，本轮未将其失败改写为通过。

### #12 受控派发最小入口（2026-11-21）

- 后端新增 `dispatch_controlled_task`：只接受已有计划、当前账本的 `taskId/generation/revision`、已关联且仍运行的同项目会话；绑定信息、工具类型和计划归属由 Rust 从后端状态重新读取，前端不能自填路径、工具或授权。
- 当前仅允许 Claude Code 适配器。relay 固定使用 `--tools ""`、空 MCP 配置、禁止 MCP 工具和无外部操作提示；执行 Agent 与验收 Agent 顺序运行，当前手动终端保持独立，结果写回任务事件。
- 前端任务抽屉在条件满足时显示“开始受控执行”，Codex/Agy、跨项目、未绑定、会话结束、待核实、非预留阶段和过期 revision 均不显示或被后端拒绝。重复点击由前端单请求锁和后端阶段/revision 校验共同阻止。
- 本轮定向验证：任务页 17 passed；Rust `task_commands` 15 passed；`pnpm typecheck` 和 `cargo check --manifest-path src-tauri/Cargo.toml` 通过。全量测试、构建、格式检查和单线程 Rust 全套尚待收尾执行。
- 未验收：真实桌面点击、真实 Claude 账号/权限边界、真实受控接力输出、停止按钮、完成释放、持续状态推送和外部会话接管；因此不关闭 #12 或 M4。

### #12 受控派发状态联动（2026-11-21）

- 前端只在 `dispatch_controlled_task` 请求持续期间短轮询 `workbench_snapshot`，回读后端已持久化的 `running`、`verifying`、`waitingInput`、`waitingApproval`、`pausing` 和 `recoveryRequired` 阶段；任务卡同时展示当前尝试事件，普通手动 CLI 不受影响。
- 新增回归覆盖 `verifying` 阶段的任务卡、阶段说明和已提交尝试；快照沿用账本 revision/generation 与任务文档 revision 的旧数据保护。前端全量 Vitest 87 passed，`pnpm typecheck`、`pnpm build`、目标文件 Prettier 和 `git diff --check` 通过。
- 这只是状态可观察性切片，不代表真实桌面持续推送、停止/完成释放、验收证据闸门或真实 Claude 账号权限已通过；`pnpm check` 仍受本机缺少 `python3` 影响，Windows `rustfmt`/`clippy` 仍由 CI 补验。

### #12 停止请求入口（2026-11-21）

- `dispatch_controlled_task` 现在后台启动既有顺序 relay，前端命令立即返回并继续读取持久状态；任务卡在 `running/verifying` 显示停止入口。
- 停止顺序由后端固定为“写入停止原因 → 请求进程控制 → 推进 `pausing`”；relay 在停止竞态中重新读取账本 revision，再写入 `RecoveryRequired`，避免旧票据覆盖停止后的新状态。
- 本地验证：Rust 单线程 152 passed / 2 ignored，停止证据定向测试通过，`cargo check`、前端测试 19 passed、lint、typecheck、build、Prettier 通过；尚未做真实桌面点击、真实 Claude 权限、停止后的用户验收和完成释放。`pnpm check` 仍因本机没有 `python3` 退出 1。

前序多会话切片（9eea1dc5）：从单个会话改为多个独立CLI会话；以下保留该切片的历史自动测试结果，原生现状以上方最新分屏段为准。新回归覆盖两个会话独立身份/选择、重复启动保护、后台退出归属、关闭互不影响、停止失败保留、退出竞争、自然退出释放缓存、关闭过程中切换与启动失败重试；App检查切换/新建页仍保留所有终端面板，后端检查运行会话禁止forget、已结束输出按ID释放。代码9eea1dc54dd9a2ba3693baf6d03b7086465447e0通过串行CI44726264171：前端61（两端）、Linux Rust123、Windows Rust114、TUI17；13项质量门通过。两端各2个ignored仍为既有子进程测试入口。新增10项前端和3项后端回归；当时原生未安装/验收，主Agent自检不能冒充独立审查。

### 双终端原生补验（真实Claude Code）

NSIS包绑定6a0615d4，安装器2,369,811 bytes、SHA256 `280d468e18dfabbda63c7989c4f1b63dae525ccc02ee805f2bf2619f1ccee5cc`；安装器PID36124退出0。实际应用10,460,672 bytes、SHA256 `ca4b394b800d8693594e21db0e375eac11dded396158e0c38e9fbeffe9326b7c`。

最初用同名离线程序测试布局，用户指出不是Claude Code；已停止应用36388和回显33464/10980，回收替身及缓存33,634,783 bytes，后续不得把此段当真实CLI验收。当前改用本机`C:/Users/Administrator/.local/bin/claude.exe`（378,067,616 bytes，`--version`为2.1.326，SHA256 `44e85ac6d3e36b924a0d631d3f69c13a6907491115d71e97c8eb6160c82b2aed`），没有读取或修改CLI账号配置，也未向CLI发送任务。

真实应用PID19268，两个原生Claude会话PID10520/21144。依次新建、左右分屏、选标签、切单屏再恢复、任务抽屉开关、850px窗口上下排列均取得UIA与截图；前后两个PID、父PID、可执行路径和创建时间完全相同。第三会话39604新建后原两进程仍在；结束确认默认聚焦取消，取消保留，确认后只有第三进程退出，原两进程继续存在并可重新分屏。原生控件Toggle/Selection/ExpandCollapse按支持模式调用，没有系统键盘或鼠标注入。

首个关闭探针在CLI初始化时未出现确认，未判通过；稳定后重试取得确认/取消/退出回读。拖动分隔线、键盘改比例、实际输入/IME/粘贴、模型回复、审批/CLI快捷键与恢复未做原生验收。分屏数值边界和状态转换由本轮前端回归覆盖，不能替代鼠标/键盘实测。当前仍#4进行中，不称真实CLI完整验收通过。

证据位于既有`E:/dw-modeling-template/.trash/2026-11-19`：`agentterm-split-native-acceptance.json`含哈希与断言；`agentterm-split-real-final.png`是真实双Claude截图，`agentterm-split-real-stacked.png`为窄窗口；进程前后回读文件与UIA均同前缀。真实两个空闲会话留在窗口供用户操作；没有派发模型任务。当前WebView缓存约69.16MiB，仍被该窗口使用，预算512MiB，E盘约93.81GiB可用；不能清理正在使用的数据，也不把回收站等同于物理空间释放。

前序单会话工作区5f08cdf0的CI44719966384、文档65b5281f的CI44721767144成功：前端51、Linux Rust120、Windows Rust111、TUI17。单会话布局打包44723791668已主动取消，没有下载/安装。以上是历史状态；现装应用已更新为上节6a0615d4分屏包。

旧ASCII缺数字结果尚未定位；后续系统键盘注入出现焦点干扰，测试字符进入用户聊天框，已停止此测试方法。不能据此认定产品丢字，也不能认定输入通过。只允许不会干扰用户输入的定向控件操作或隔离测试环境。旧布局复测应用17688/回显33464已停止，约11.29MiB自有临时文件回收；非本轮明确创建的小文件未处理。下文历史证据保留原时间与范围。

Herdr参考仅为实际查看官方仓库TUI截图与Code示例截图，并核对桌面README和示例RECIPE；没有安装运行Herdr，不以截图证明其运行行为，也不将Code固定只读编辑区当完整编辑器。

以下B1历史原生包绑定 `6deebcf73f080953387edae4458acea999e0ba13`，完整CI绑定 `e24ecfdd1b329b380436487cabfad0005deb5eff`，对应未合并草稿 PR #28。两提交之间只有两个Windows测试修正，运行时代码相同；后续文档更新不代表重新打包或运行。下方A1保留旧应用 `1e5f20d9475bca1a8aa2a1a11f98075d2ecc623e` 的历史证据。开发与复核由主 Agent 串行完成，未调用子 Agent，属于主 Agent 自检。

| 验证表面             | 证据                                                       | 当前结论                                               | 不能代替                  |
| -------------------- | ---------------------------------------------------------- | ------------------------------------------------------ | ------------------------- |
| 仓库质量门           | run `44664995322`；13项检查，Linux Rust120/前端32/TUI17    | PASS；2个ignored为被父测试调用的子进程入口             | 真实CLI、原生桌面交互     |
| Windows 后端与前端   | 同run的 `windows-frontend`；Rust111/前端32、类型检查与构建 | PASS；后端另有2个ignored子进程入口                     | WebView与原生文件选择     |
| 浏览器交互历史       | A1应用1e5f20d的CI页面，Playwright Extension、模拟IPC，14项 | PASS；仅属于旧前端                                     | B1恢复命令及真实文件系统  |
| Windows 打包/原生    | run `44657066531`；NSIS artifact `14593348909`             | 包/安装成功；B1保存、重启、预留接管/释放通过，见本节末 | 用户验收、完整暂停与恢复  |
| macOS 打包           | 同run desktop/TUI均成功，DMG artifact `14594266165`        | PASS；此前容量阻塞解除，Mac原生NOT RUN                 | 真机交互与权限验收        |
| 原生接力与运行中恢复 | 两种CLI账号/权限、受管按钮、停止与接续                     | NOT RUN / 尚未实现                                     | 离线测试进程不是真实Agent |

Windows NSIS 包名沿用 `AgentTerm_0.2.0-rc.1_x64-setup.exe`；验收必须同时核对run、提交和SHA-256，不能只看版本名。B1当时的包2,365,118 bytes，SHA-256 `ba35c63d81ee2214d63688ef2aa8de9af6caa92a04950dedce331cee0bfbfb98`。A1历史包为2,337,722 bytes，SHA-256 `f5f3e35105405e2065e04f1c423315240b1a1e1f1b371dbb26082e6f565cbbf8`。均未正式发布。

### A1 Windows 原生桌面结果（2026-11-20）

本段A1专属应用代码为 `1e5f20d`，历史原生控件由Windows UI Automation/Win32操作，调用真实原生IPC与文件系统；没有模拟IPC、启动新浏览器/CDP或调用子Agent。主实例PID38224、竞争实例30532、重启实例33872；收尾均已退出。

此前安装被Low完整性标签阻塞；用户处理后，02:15回读安装包标签为Medium（RID8192），SHA-256与上表一致。安装器PID3188退出0，实际安装 `E:\AgentTerm\app\agentterm.exe`（10,345,984 bytes，SHA-256 `3c57eef2c47dd081b30e4601d1ecbf1ce17560570af76f1bd12985f6073f455a`）与卸载程序。应用窗口实际打开；不再把安装权限列为当前阻塞。安装器退出太快，本轮未采集其进程完整性令牌，不将文件标签值冒充进程测量。

| 顺序 | 原生操作与实际证据                                                                                                                                                  | 结果                                         |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------- |
| 1    | 原生选择器登记已有 `E:\dw-modeling-template`，显式初始化默认账本；初始化前文件不存在，之后出现24字节头记录                                                          | PASS                                         |
| 2    | 首实例保存目标/负责人/范围/既有产物目录；快速第二次Invoke被拒绝；另一已打开实例为 `E:\AgentTerm` 提交被后端拒绝，两窗口显示同一taskId，账本只有一次reserved         | PASS；顺序竞争，非同时压力测试；没有持久排队 |
| 3    | 引用 `agentterm-native-artifact.md`，原生预览内容、字节数、SHA-256逐项与磁盘核对                                                                                    | PASS                                         |
| 4    | 改为版本二后刷新，旧预览报“文件内容已变化”；登记后两摘要独立显示，新预览正确；`../../AGENTS.md`被“只接受产物目录内的相对文件路径”拒绝；测试文件最后按备份原字节恢复 | PASS                                         |
| 5    | 原进程取消尚未派发预留，界面回读无主任务，账本追加idle；再次创建新预留，账本为generation2/revision3                                                                 | PASS                                         |
| 6a   | 受控终止两个已核验测试PID后重启；新进程显示同一taskId“待核实”，没有取消/登记/预留入口；账本重启前后哈希一致                                                         | PASS（异常重启保护）                         |
| 6b   | 重启后项目页显示“还没有项目”                                                                                                                                        | GAP：#6最小项目持久化并入#12恢复集成         |
| 6c   | 尝试操作托盘退出菜单但未取得可操作控件；本轮退出用受控进程终止                                                                                                      | 正常菜单退出NOT RUN，不能由异常重启替代      |

A1为**部分通过**，不宣布 #9～#11、恢复闭环或M4完成。真实CLI、Mac原生、正常退出、历史任务浏览和运行中恢复仍未验；未派发预留恢复见B1新证据。原生冲突提示“须排队”不表示已实现队列。

#### 本机证据与保留占用

证据均位于既有 `E:\dw-modeling-template\.trash\2026-11-19`；`agentterm-native-acceptance-session.json`汇总检查与各证据SHA-256，原生UI快照分别为claim、preview-v1、stale、preview-v2、boundary、cancel、restart-before、restarted、projects-after-restart的 `agentterm-native-*-uia.json`。两次任务文档与最终账本快照为 `agentterm-native-evidence-*.txt`；重启界面截图为 `agentterm-native-recovery.png`。

| 声明           | 出处                                     | 回读原文或结果                                                 |
| -------------- | ---------------------------------------- | -------------------------------------------------------------- |
| 仅一个占用     | claim UI快照与最终账本快照               | “已有主任务占用执行位置，当前任务须排队”；第一次只一条reserved |
| 版本失效拒绝   | stale UI快照                             | “文件内容已变化，当前内容不再属于此版本；请登记新版本”         |
| 越界拒绝       | boundary UI快照                          | “只接受产物目录内的相对文件路径”                               |
| 异常重启保留   | restarted UI快照与session中的账本SHA-256 | “待核实”；前后账本字节一致                                     |
| 项目持久化缺口 | projects-after-restart UI快照            | “还没有项目。点击「添加项目」，选择一个本地文件夹即可开始。”   |

A1当时保留task `task-38224-1795112161279866200-1795112776004138000`，项目 `E:\dw-modeling-template`，generation2/revision3、reserved、旧owner。默认账本为 `%LOCALAPPDATA%\agentterm-main-task-ledger.log`，文档位于同一既有目录。B1已通过新入口接管并取消该预留，再验证另一预留重启后释放；当前最终generation3/revision7、idle，原文档保留。没有删除或改用另一账本，详细新证据见B1。

#### 本轮缓存与收尾

预算：运行/临时缓存512 MiB，E盘低于5 GiB停止。实际WebView用户数据目录设在 `E:\AgentTerm\runtime\webview`，该目录实际产生文件；本轮未在D盘构建或下载运行时。原生界面截图与证据保留在上述已有目录。

收尾核对应用及其已识别WebView进程全部退出后，逐级审查专用目录无链接，再将空temp与runtime（285个文件，72,695,077 bytes，约69.33 MiB）送系统回收站；路径已不存在。最终磁盘整体余量C约58.54/D41.82/E37.96 GiB。回收不等于物理空间释放，不把其他进程的磁盘变化归因本任务；账本、测试文档、安装文件和证据保留。`agentterm-native-cleanup.json`为回读记录。

A1发现的项目持久化与未派发恢复缺口已由下方B1切片补验；下一实现为#12受管尝试的持久启动身份与停止核实。正常退出、运行中合法接续、残留进程和完成释放分别留证。主Agent完成声明-证据与机械检查；按用户禁止子Agent要求不调用独立评审，不称cc独立门禁PASS。

### 后续验收进入条件

- A2：B1打包44657066531已成功取得arm64 DMG/TUI；仍需实际Mac验证原生流程，缺运行环境时保留NOT RUN。
- A3：已完成路径/文件格式静态核查，见下方；Windows `.cmd/.ps1` 包装不符合当前适配器限制。实际启动须有明确测试入口和范围，不把产品测试当成开发委派，也不修改用户全局配置。
- B1/B2：按 [台账](tasks.md) 的 #12/#13 覆盖暂停、启动前后崩溃、残留、重复和迟到事件、证据失效、合法完成释放；离线子进程测试与真实 Agent 验收分开。
- B3/B4：安全停止、恢复、证据和工具权限通过后，才验证受管派发按钮、排队与两种真实 CLI 全流程。M4 仍须满足 #9～#14 原验收条件；当前报告不关闭这些功能。
- M5/M6：每项记录实际授权环境、业务对象与当前数据结果；本地 SQL、静态检查、草稿回读、发布态、实例完成和数据正确分别验收。

### A2 macOS 构建重试记录

首轮 job `135708662000`（desktop）与 `135708662319`（TUI）无 runner、无执行步骤；GitHub check annotations 明确报告多次未取得 hosted runner，并指出 macOS arm64 容量不足。这是调度资源失败，不是该次执行中的代码编译失败。

已执行一次 `gh run rerun 44566248894 --repo SophiaData/AgentTerm --failed`，应用提交仍为`1e5f20d`，Windows成功结果沿用。第2次desktop `135742304005`、TUI `135742303296`同样取消；annotations仍为未取得hosted runner与arm64容量不足，无构建步骤，整体failure。当前不再连续重试，不提高付费runner配置，也不重复触发Windows构建；等待runner资源可用后继续A2。

后续B1候选的44598629148及修正包44657066531均四项打包成功，macOS runner构建阻塞已解除。当前应用包以6deebcf/44657066531为准；未运行Mac桌面，旧包失败记录保留。

### A3 CLI 静态前置结果

| CLI    | 已核对入口                                                                        | 文件证据                                                                                  | 当前结论                                                                                 |
| ------ | --------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| Claude | `%USERPROFILE%\.local\bin\claude.exe`                                             | 普通 EXE，文件版本/产品版本 `2.1.326.0`，378,067,616 bytes                                | 符合原生文件格式前置；未运行 `--version`、未启动 Agent，账号、输出协议、hooks 与权限未验 |
| Cursor | `%LOCALAPPDATA%\cursor-agent\cursor-agent.ps1`，同目录 `.cmd` 存在、`.exe` 不存在 | `Get-Command cursor-agent` 命中 PowerShell 包装；仅检查路径与存在性，未读取包装正文或配置 | 不满足当前 Windows 适配器仅接受 EXE 的限制；不自动改用 shell 或扩大权限                  |

文件存在和 PE 版本不证明适配器协议兼容，也不证明具备只读隔离。两种 CLI 的真实接力仍为 NOT RUN；当前记录没有调用子 Agent。

## Single-main-task ledger (feature 9)

The ledger core uses only the Rust standard library. It can be tested independently without installing the desktop dependencies:

```text
rustc --edition 2024 --test src-tauri/src/task_ledger.rs --crate-name task_ledger -o <existing-directory>/task-ledger-tests
<existing-directory>/task-ledger-tests --test-threads=1
```

On Windows use an `.exe` output name. Set `AGENTTERM_LEDGER_TEST_DIR` to an existing disposable directory when desired; the tests otherwise use the existing OS temporary directory. They create uniquely named test files and do not create directories or delete files. Test artifacts are not credentials and are kept for inspection; use the established recoverable cleanup process.

Coverage includes competing threads and independent processes, duplicate and cross-project claims, retained occupancy after process exit, waiting/review/recovery states, stale generation/revision, cancellation limited to undispatched reservations, unknown schema, damaged/truncated records, invalid paths and capacity limits. The ignored `process_claim_helper` is a subprocess entry point used by the process tests, not a skipped acceptance check.

Windows standalone execution: 18 tests passed, with the helper invoked by process tests. A temporary mutation removing the lock acquisition made the OS-lock test fail (exit 101); the mutation is not committed. Independent review identified a first-initialization race; a deterministic test freezes initialization after file creation and proves other operations cannot observe the empty file. This test failed before the fix (exit 101). A stable companion lock now serializes initialization and all reads/writes before touching the data file; simultaneous first initialization and recovery from an empty companion lock are also covered. The normal source is recompiled and all 18 tests pass after the fix. Full desktop command integration and repository checks are run by PR CI; record their actual results in the PR.

This does not verify a task page, CLI dispatch, Teambition integration, safe stopping of external jobs, or real macOS/Windows desktop interaction. The native command wrapper additionally tests unregistered projects, immutable ledger binding, missing directories and restart ownership. Manual terminal sessions remain outside the ledger until dispatcher integration.

- `python scripts/verify_project.py` validates project instructions, skill metadata and local Markdown links.
- `python scripts/run_quality.py` runs configured commands in `project-policy.json` **without a shell**.
- An empty codebase can pass governance checks; when code appears, empty quality commands become an error.
- Add success, failure and relevant edge/regression cases; do not delete tests to silence failures.
- Treat `NOT RUN`, skipped tests and blocked integration tests honestly; never claim an installed runtime was validated by static checks alone.
- Record command, status, environment and evidence in every PR.

Stack examples (only use when applicable and installed): Python `python -m pytest -q`, Node `pnpm test`, Java `mvn test`, DBT `dbt test`. SQL engine tests require an appropriate isolated environment.

## Sequential CLI relay (feature 10 backend slice)

Run `cargo test --manifest-path src-tauri/Cargo.toml task_relay` and
`cargo test --manifest-path src-tauri/Cargo.toml task_process`, followed by `pnpm check`.
The process layer also supports a standalone Windows test build:

```text
rustc --edition 2024 --test src-tauri/src/task_process.rs --crate-name task_process -o <existing-directory>/task-process-tests.exe
<existing-directory>/task-process-tests.exe --test-threads=1
```

The seven Windows process checks cover actual stdin/output and process termination,
missing/invalid executables, nonzero exit, timeout, bounded output and a surviving
descendant. The ignored `process_fixture` is invoked as a real child by these tests.
Relay tests validate both adapter protocols with a compiled native CLI fixture,
including actual argument/stdin handling, structured result output, process exit
and sequential launch. Further tests cover competing dispatches, stale tickets,
changed ledger revision, wrong project/owner, missing CLIs, all process failure
classes, report identity/role/status/schema, blocked worker, reused review session
and a failed review retaining occupancy. Test files use existing OS temp directories;
no new directory or deletion is needed.

Fixtures do not authenticate or call an AI service. Record full CI and actual test
counts in the PR. Not verified: real Claude/Cursor accounts and installed versions,
macOS desktop interaction, CLI-side permission enforcement, escaped Unix processes,
Windows batch wrappers (deliberately rejected), running-attempt recovery/release or production
tools. Task UI and persisted report artifacts now have the separate feature 11
evidence below. The native API is not exposed to the
renderer until those runtime permissions are accepted; #10 remains pending acceptance.

## Task workbench and artifacts (feature 11)

Run the repository `pnpm check`. Focused checks are
`cargo test --manifest-path src-tauri/Cargo.toml task_document`,
`cargo test --manifest-path src-tauri/Cargo.toml task_commands`,
`cargo test --manifest-path src-tauri/Cargo.toml task_relay` and
`pnpm test -- src/taskWorkbench.test.tsx src/App.test.tsx`.

Backend coverage includes persistent plan reopen, immutable metadata, current
task/owner/version checks, invalid input before occupancy, duplicate/conflicting/
out-of-order events, checksum/truncation/schema failure, locked journals and explicit unlock with duplicated handles, existing
directories only, relative artifact boundaries, symlink rejection, byte/content
limits, version changes and stale preview refusal. Recorded relay tests persist
both stages and prove document failure before spawn or before handoff prevents
the next process. No real AI service, production SQL or project file write is used.

Frontend tests cover distinct main-task/attempt states, goal/owner/scope/version
display, duplicate/out-of-order event reduction, late snapshot/request rejection,
recovery-only viewing, missing-plan state, reservation-only cancellation, and
escaping report/file text. Static React rendering is not desktop interaction.
Record actual complete test counts and CI commit in the PR.

The `frontend` PR job runs the Python/JavaScript contracts, formatting,
linting, type checking, Vitest and Vite build on Ubuntu. The separate
`rust-windows` job runs the Rust workspace gates and also builds the frontend
on Windows so the case-insensitive module-resolution regression remains
covered: `TaskWorkbench.tsx` and the old `taskWorkbench.ts` helper caused
TS1192/TS1261/TS2305/TS1149 in package run `44565167859`, although Linux quality
checks passed. The unchanged helper is now `workbenchState.ts`. A successful
Windows job retains the exact compiled frontend for seven days for browser
interaction acceptance. Browser checks with simulated IPC validate UI behavior
only; they do not validate the native ledger, file picker, CLI, or desktop
WebView.

Manual acceptance using a package from the exact PR head (merge is not required):
open the task workbench, add
an existing project through the projects tab, explicitly initialize the local
ledger, reserve one task with an existing output directory, reference a small
existing SQL/report file and preview it. Change that disposable file externally,
refresh, and confirm the old version is refused before registering the new one.
Try another task while occupied; it must not claim a second slot. Cancel only an
undispatched reservation. No real CLI launch is available yet.

The 2026-11-20 browser pass covers 14 DOM interaction checks with simulated IPC:
initialization, simulated project selection, required fields, invalid-directory
error feedback, duplicate-submit suppression, hiding creation while occupied,
plan readback, plain-text preview, stale-version refusal, version listing,
refresh-failure disabled actions, recovery-only viewing and reservation cancel.
This is frontend evidence only; backend behavior is simulated and cannot be
counted as a native filesystem or permission test.

Unit/CI tests alone do not verify live desktop interaction; Windows component evidence is recorded in A1 above. Still unverified: macOS live WebView and file picker interaction,
real CLI permissions and accounts, historical-task browsing, automatic refresh,
running-attempt recovery/release or tool-side production boundaries. B1 separately verifies undispatched reservation recovery below.

## V2 gate

- `TEMPLATE_VERSION` and `project-policy.json.template_version` must agree.
- Once application source exists, `quality_checks` must include at least one
  test check, with an argv array. `lint`/`build` alone do not replace tests.
- The runner rejects obvious placeholder commands such as `echo` or `true`.
  It cannot determine whether arbitrary test suites are meaningful; code review
  and branch policy must still verify changes and enforcement.
- Template contract tests run in CI before repository-specific checks.
- Repository owners must configure real dependency installation and any secret
  fixtures through appropriately restricted GitHub Actions environments.

## B1 项目持久化与未派发预留恢复（2026-11-20）

本节为新实现的验收记录，不能沿用上方旧包A1结果。主Agent单线程实施与自检，不调用子Agent。

- 本地Windows独立账本：`rustc --edition 2024 --test src-tauri/src/task_ledger.rs --crate-name task_ledger -o <existing-directory>/ledger-tests.exe`；`ledger-tests.exe --test-threads=1` → 24 passed，1 ignored helper。真实子进程退出、旧票据/owner、并发接管、未知/存活/复用PID、运行中拒绝恢复、损坏及截断均覆盖。
- 完整检查须执行 `pnpm check`；项目存储覆盖重开、多实例读取、连续追加与重开、重复项/未知schema/损坏/超限、截断尾部、摘要/版本不匹配、旧pending残留、锁冲突、非法目录与软链接。命令层覆盖文档保留、缺项目拒绝接管、释放保留记录、已有执行事件拒绝恢复；前端覆盖允许的按钮和运行中禁止按钮。首候选de4a28f的CI44596777931与打包44598629148全部通过；本机安装后的项目存储rename失败，见下方原生修正记录，不能据此判新功能通过。
- 新包6deebcf原生通过：项目保存及重启重载；旧预留接管后计划哈希不变且可取消；第二实例接管存活owner被拒、账本字节不变；取消后新建预留、异常重启仍占用、核实释放后回到可创建任务表单且文档不变。缺项目拒绝来自de4a28f原生记录；损坏/截断等由自动测试覆盖，未改真实项目文件做原生破坏试验。真实默认账本只通过产品入口操作。
- 接管写入新阶段recoveredReserved，旧版本遇到该历史记录失败关闭；应用回滚不能直接继续使用已接管账本，需保留原件并核实。未接管的schema1历史正常读取，不静默重写。
- 当前恢复仅限从未派发状态。正在执行/验收/等待/暂停/未知状态均不由该入口释放；没有停止运行进程、撤回外部作业或自动重派的能力。正常托盘退出和最后工具记忆仍NOT RUN/未实现。

### 原生发现与修正：项目存储重命名失败

2026-11-20首候选de4a28f安装并打开后，旧任务读取及“缺项目拒绝接管”通过，账本不变；添加项目生成137字节pending，但目标项目文件未生成。独立原生Rust探针在同一实际目录验证create/write/sync成功、rename返回 `CrossesDevices / os error 17`。未确定底层文件系统为何报告跨设备，不归因于特定软件。失败pending已按内容/哈希备份，任务计划和账本未修改。

修正为同一路径受锁追加schema2完整快照，连续revision与SHA-256校验；不依赖rename。半条追加、未知版本、错摘要/重复revision一律停止且保留原文件，不静默回滚旧快照。保留1 MiB总日志/200项目上限。旧schema1单文件兼容读取并保留原字节；旧pending仍需先核实、备份，不能自动导入或清空。#6原验收标准不修改，当前替换策略与完整记忆功能的验收限制明确记录。

该修正的CI与Windows原生结果如下，de4a28f失败不被覆盖为PASS。

### B1 修正包与原生结果

应用6deebcf的打包run44657066531全部成功。Windows archive artifact14593348909共2,365,300 bytes，SHA-256 `3b10e71dd5d507e1263c51c7c740dca413459ea44ed4f99044366b3b73d413bc`；单一NSIS文件2,365,118 bytes，摘要见本页首段。静默安装退出0，`E:\AgentTerm\app\agentterm.exe`为10,458,624 bytes，SHA-256 `191a5c846226bd43f696c4cf9d7e03917e73ad20b98e5fc53e8486c8de52cf63`。安装前应用、默认账本及旧任务文档已备份。

CI44664995322绑定e24ecfdd：13项检查通过，Linux后端120/Windows后端111/前端32/TUI17；两端各2个ignored为父测试实际调用的子进程入口。6deebcf→e24ecfdd仅补测试FakeChild的Windows句柄方法与规范根路径期望，不改运行时代码。首次新增Windows后端检查发现的编译/断言失败保留为失败记录，未跳过测试。

| 原生步骤           | 实际结果                                                                                                                                  | 证据文件（统一前缀 `agentterm-recovery-journal-`）   |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| 原生选择已有项目   | schema2/revision1快照落盘，无pending；页面显示项目                                                                                        | `project-saved-uia.json`                             |
| 接管A1旧预留       | taskId/generation2不变，revision3→4、recoveredReserved；计划SHA-256仍为`376bfcd884d8d6483101a0981dad1b5710f3f32a1ad614591292b4c51afcfffb` | `takeover-uia.json`、`acceptance.json`               |
| 存活进程阻止抢占   | PID21188仍在时，PID35028请求接管被后端拒绝；账本SHA-256仍为`e2186f6848c597811beefd2e864b099438da3ba90b57276c033446d02e3fd3fa`             | `live-owner-blocked-uia.json`、`second-session.json` |
| 取消后新建预留     | revision5为idle，随后generation3/revision6为reserved                                                                                      | `cancel-uia.json`、`release-plan-uia.json`           |
| 受控异常终止后重开 | PID38764显示同一taskId待核实；项目列表重载成功                                                                                            | `restarted-uia.json`、`restarted-projects-uia.json`  |
| 明确核实释放       | generation3/revision7为idle；任务文档和项目文件哈希不变，创建表单重新可用                                                                 | `released-uia.json`、`restart-evidence.json`         |

第二实例接管被拒后，错误态按现有规则禁用任务操作，需刷新再重试；后续“释放”点击因按钮禁用未实际提交，不记为另一项原生拒绝测试。选择项目时先确认应用窗口在前台，再核对实际选中值；只给控件焦点而未激活窗口的键盘操作未算通过。未启动真实CLI，未写生产或Teambition。

证据目录仍为既有 `E:\dw-modeling-template\.trash\2026-11-19`。当前账本idle、文档保留；受控终止测试应用后，其7个已识别应用/WebView进程均退出。将72,777,786 bytes（约69.41 MiB）专用WebView缓存和空temp送回收站；11:10磁盘回读C57.46/D41.82/E35.46 GiB。回收不算物理空间释放。汇总为 `agentterm-recovery-journal-acceptance.json`、`agentterm-recovery-journal-cleanup.json`，CI为 `agentterm-recovery-ci-evidence.json`。

此切片不关闭#6/#12或M4。正常托盘退出、Mac原生、真实CLI权限、运行中停止/接续与外部作业撤销仍NOT RUN/未实现。下一项先实现启动意图、实际启动身份和停止确认，并测试崩溃窗口、残留、重复请求和迟到回报；未知状态继续占用。

## v2.0 PR 2 自动化回归（2026-12-19）

### 已执行命令

- `cargo test --workspace`：通过；Tauri 324 passed / 4 ignored，`agentterm-core` 34 passed，TUI 18 passed，`agenttermd` 25 passed。
- `pnpm run typecheck`：通过。
- `pnpm run lint`：通过。
- `pnpm exec vitest run --maxWorkers=1`：35 files / 326 tests passed。
- `pnpm run build`：通过。

### 新增自动化覆盖

- SQLite v1 数据库原位增量升级与旧任务数据保留。
- 重复 `Todo`/`workflow.dispatch` 在同 issue 活跃期幂等；`lease_epoch` 过期写入被拒；心跳续租保持 epoch。
- daemon 崩溃恢复扫描孤儿租约，终止模拟进程，将 Attempt 标为 `INTERRUPTED`，记录不自动重拉的系统 Bot Comms 事件。
- 真实子进程模拟 Coder/Reviewer，`REQUEST_CHANGES` 自动循环 `1 -> 2 -> 3` 后由 `max_loops` 暂停；连续相同 `diff_sha` 触发 `NOOP_DIFF`；禁用通信政策记录 `BLOCKED_POLICY`；ANSI/VT100 控制字符不进入 payload。
- 前端真实 `bot_comms_list`、`workflow_set_comm_policy`、`workflow_dispatch` 调用与 `bot_comms:appended` 增量更新。

### 未执行或限制

本轮仅在本地执行自动化测试与构建，未执行 GitHub Actions、真实桌面端手动验收或生产操作；真实 Agent CLI 参数由运行环境配置，默认使用现有 `codex` 二进制。未新增 Tokio/Axum，未改变应用发布状态。

## 任务页交互优化（2026-11-20）

本轮只改前端现有流程，后端协议及授权边界不变。检查命令仍为`pnpm check`；新增回归覆盖唯一项目选择、已移除选择不自动替换、空白计划拒绝、读失败禁用与操作失败可纠正、预览摘要匹配、错误执行状态文案与取消确认初始不可直接提交。

应用提交 `cc9250dd2017744ba1aa5001a4d72cfe8e09e743` 的CI44684766030两个job成功：13项检查、Linux后端120/Windows后端111/前端37/TUI17；两端后端各2个ignored为子进程测试入口。这个run早于新增“测试单worker”的明确要求，不追记为串行。提交ce3dd400设置Vitest单worker/禁止文件并行、Rust测试与构建各1线程/任务、Windows job依赖Linux；串行run44687258466两个job均通过，数量同上；Linux于06:27:49Z结束，Windows于06:27:50Z开始，实际顺序已核对，日志确认单worker与Rust单线程设置。它仅改测试配置，不改变应用包运行时代码。

使用CI前端artifact14606191496（168,914 bytes，SHA-256 `b3cc6fc364feecd3b82a8627216cc86f223989cbdda741593327e2d9d16d1808`），在已连接Playwright Extension的本地专用标签执行18项交互验证，全部PASS。后端为明确模拟IPC，没有访问真实项目、执行CLI或生产调用。

| 交互组     | 已核对的结果                                                                                      |
| ---------- | ------------------------------------------------------------------------------------------------- |
| 首次使用   | 启用任务记录；在工作台添加项目并自动选中                                                          |
| 计划输入   | 切页往返保留目标/范围；错误目录保存失败后输入保留且可修正；双击只提交一次；保存后显示真实能力限制 |
| 文件与错误 | 错路径可纠正；预览按纯文本显示；旧版拒绝后其他任务操作仍可用；读取失败禁用，重新读取成功后恢复    |
| 取消与恢复 | 取消需确认并聚焦；返回不取消；窗口focus核对归属；拒绝接管后可重试；释放需确认，确认后回到空表单   |
| 布局       | 390px任务页和计划表单无横向溢出；1100px截图已视觉检查                                             |

一次长evaluate工具调用超时，未按超时结果宣告通过；连接恢复后读取实际已完成条目，并逐步补齐剩余检查。证据在既有 `E:\dw-modeling-template\.trash\2026-11-19`：`agentterm-ux-browser-results.txt`、`agentterm-ux-task-desktop.png`、`agentterm-ux-plan-desktop.png`，前端包绑定见 `agentterm-ux-frontend-evidence.json`。

Windows/macOS桌面与TUI打包run44684947681四项成功。Windows archive artifact14605584167为2,370,499 bytes，SHA-256 `56f9f70510993f958f35373cb577d1cd54266520182aeef0a04bb658c021bb13`；单一NSIS为2,370,317 bytes，SHA-256 `7e1de9721e15bdf9cbc9cfa73bbd6d1408985c7e04501cc0bb1f58d99def156c`。安装在既有 `E:\AgentTerm\app`，新EXE为10,462,720 bytes，SHA-256 `588da88257c9cf33260cbc42b14277d5ffb68bd3bd3de41685b41abfb06fd2da`。安装器超出首次20秒等待后退出，退出码未捕获；安装成功依据为实际字节变更及新版UI运行，不伪造exit0。

**本机状态变化与原生限制：** UX安装前默认 `agentterm-main-task-ledger.log`、`agentterm-projects.json`及对应锁文件均不存在，原因未查明；B1旧应用EXE哈希仍正确。未搜索其他私人目录、重建数据或用旧备份替换当前状态。原生PID19632打开后显示首次启用引导，工作台→独立终端→工作台切换通过，4个数据路径依然不存在。完整保存/文件/恢复操作未在新包重新原生验收，不能将18项模拟IPC作为替代。证据 `agentterm-ux-native-package.json`、`agentterm-ux-native-acceptance.json`及3份原生UI快照。

本轮应用和专用WebView退出后，9,377,443 bytes（约8.94 MiB）缓存与空temp移回收站；14:27磁盘D41.82/E35.00 GiB。预览服务18429与本轮标签已关闭。回收不算物理空间释放，未清默认任务数据。正常托盘退出、Mac原生、真实CLI、完整运行中恢复仍未验；用户验收、合并和正式发布未进行。

## CLI交互修复验收（2026-11-20，自动检查通过、交互待验）

代码提交 `3b40d8e109b72164c2b5dffb4e3c4b9dcbc9a38f`，草稿PR30，基于PR29。主Agent串行实施与自检，无子Agent。

| 表面             | 结果与证据                                                                                                                    | 限制                                                 |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| Linux质量门      | CI44701366234，pnpm check全部13项通过，前端50、Rust120、TUI17                                                                 | 2个ignored为既有子进程测试入口                       |
| Windows          | 同run，前端50通过、类型检查与构建通过、Rust111通过                                                                            | 2个ignored为既有子进程入口；不是桌面验收             |
| 新增回归         | 11项通信测试：快照重叠、提前退出、迟到订阅/快照、订阅失败、快照失败、顺序输入、失败不重发、输入/输出上限、超时；2项路径测试   | 合计前端由37增至50；未新增DOM依赖                    |
| 前端产物         | artifact14614110431，170466 bytes，SHA256 6fc6711f3a2f88bb6c191f1e936107090e471c89a3de3cacb190e4140fdc9c8d                    | 原始CI产物，不是桌面安装包                           |
| 实际页面         | BLOCKED，0项通过；后台预览服务Start-Process被自动审批拒绝，未返回具体原因；file协议与本地文件选择也被Playwright Extension拒绝 | 没有绕过限制；自有空白验收标签已关闭                 |
| 真实CLI/原生桌面 | NOT RUN；未构建新包、未改本机已安装应用或CLI账号配置                                                                          | 输入/输出/关闭的真实PTY行为、Mac桌面和用户验收均未验 |

前4次候选检查分别暴露格式、lint、格式和测试mock泛型问题，均已修正；最终候选两端通过，不改写历史失败记录。改动只有13个文件，2个新增文件均位于既有src/terminal，无新依赖、后端修改或新目录。

尚需实际页面检查切页后同一终端保持、导航状态、中文输入、输入失败重连不重发、停止确认/失败保留/自然退出竞争、重复点击及窄屏布局；没有证据不宣布CLI体验验收完成。受管派发、进程树恢复和工具权限沿原计划继续。

## 原生补验与用户截图纠正（2026-11-20）

PR30最终文档CI44704655402成功；ace5f3ba仅更改串行/可选平台打包，CI44712895553成功，Windows-only打包44714802656成功，artifact14620180026。安装器2371061 bytes、SHA256 1af6d275016d81d4932ff49f46bdb9bc3f9de7de590c3ef17fe6174a905934ce，退出0；实际应用10464256 bytes。本轮旧包原生测试PID29752、回显PID24476，输入仅为固定测试文本，无模型调用。项目通过原生选择器登记E:/AgentTerm，任务账本未初始化。

回显首屏、中文输入、切回任务页再返回后PID和输出保留、结束确认及停止后PID消失有原生UIA/截图证据。两次ASCII输入分别预期CLI_TEST_123、ASCII_1234567890，但截图分别显示CLI_TEST_23、ASCII_234567890：存在缺字符，原因尚未定位，不能将全部输入验收标PASS；也没有真实AI CLI审批/快捷键/恢复证据。用户纠正产品方向后停止测试应用和回显进程。

新的项目/CLI会话工作区修改默认入口，任务记录改辅助抽屉；本轮默认入口与外部会话边界回归已通过，合计前端51项；CI44719966384两端成功，实际包和真实CLI仍待验收。旧布局截图和回显不冒充新工作区验收。全程主Agent顺序实施与自检，无子Agent；已知ASCII问题和已有会话接管仍明确未解决。
