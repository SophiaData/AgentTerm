# 自动团队审查证据与显式释放闸门（任务 53）

- 状态：已完成并合入。独立复审 `PASS`，PR 与主线质量门均已完成。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、只读审查、GitHub Actions 跟踪与后续集成。
- 分支与基线：`feat/task53-team-release-20261230`，基线 `main` `74254b12986cd8254b85939148f987743f38e70e`。
- 修改范围：`src-tauri/src/task_document/mod.rs`、`src-tauri/src/task_document/validation.rs`、`src-tauri/src/task_team.rs`、`src-tauri/src/task_relay/team.rs`、`src-tauri/src/task_relay/tests.rs`、`src-tauri/src/task_commands/model.rs`、`src-tauri/src/task_commands/state.rs`、`src-tauri/src/task_commands/commands.rs`、`src-tauri/src/task_commands/tests.rs`、`src-tauri/src/lib.rs`、`src/workbenchState.ts`、`src/taskCardModel.ts`、`src/taskCardModel.test.ts`、`src/TaskCard.tsx`、`src/TaskWorkbench.tsx`、`src/taskWorkbench.test.tsx`，以及 README、CHANGELOG、PRD、架构、任务台账、测试记录和任务日志。
- 修改前备份：工作树 `backups/task53-baseline/`，`backups/` 不提交。
- 共享资源：未操作其他 worktree、全局配置、真实账号、会话、凭据、线上模型、数据工具或生产环境。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包；完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。

## 交付范围

1. 自动团队证据采用 `team-evidence-v1`：严格验证固定 `planner → agent-1..4 → team-reviewer` 前缀、1–4 项分工、每步 start/result 配对、唯一会话哈希、已确认退出和最多 4 轮回复；失败/未知只能位于末尾，已请求停止的启动不能成为有效成功或阻塞轮次。旧双角色文档继续使用 `evidence-gate-v1`。
2. 最终审查启动事件绑定计划、完整前序事件前缀、已登记产物清单与可选回复的 `input_sha256`；审查角色只收到产物的相对路径、标签、版本、字节数和 SHA-256，不接收正文、绝对路径或原始会话。审查报告与证据在同一文档锁内原子写入，输入、产物清单或最新登记文件哈希变化时写入 `Unknown` 待核实事件且不生成证据；重复相同结果幂等，同 ID 冲突失败关闭。
3. 工件当前文件按规范化相对路径只验证最新登记版本，保留同路径历史上游引用；`team-evidence-v1` 仍绑定完整有序产物清单。未登记的后续文件变化和其它已登记路径变化都会阻止证据成立。
4. 工作台快照派生 `evidenceValid` 与 `allProcessesExited`。`release_completed_task` 仅在 `waitingInput`、有效证据、全部进程确认退出、无未决外部回执且账本与文档 revision 匹配时释放；`manual_end_task` 覆盖 `waitingInput`、`recoveryRequired`、`recoveredReserved`，仅释放占用但仍要求进程退出且无未决回执。两者均在账本 CAS 内重读文档，失败保持 active 与文档不变。
5. 前端把“确认完成并释放”和“人工结束并释放”分为独立确认动作；确认绑定账本 revision、文档 revision 与当前门禁，同一 revision 下证据或进程状态变化会使旧确认失效，并保留后端拒绝原因和重新核对入口。

## 回归范围

- Rust：完整团队链证据、阻塞后补答、复用会话、链顺序/配对/唯一会话/确认退出/停止请求/迟到事件、摘要对计划/事件/产物/回复敏感、审查期间真实文件修改与追加产物、同路径 v1→v2 可审查并可确认、未登记 v3 与其它路径变化拒绝、重复与冲突结果、旧双角色证据兼容；工作台真实入口覆盖确认完成、人工结束、陈旧版本、产物变化、进程存活/身份不明、未决回执及失败不变性。
- 前端：完成与人工结束动作和 IPC 参数分离、未决回执阻断、`launchUncertain` 不能人工结束、同一 revision 下证据或进程状态变化取消旧确认、人工结束失败原因保留，以及旧双角色恢复后继续与人工结束入口并存。
- `WorkbenchView` 新增字段在旧快照缺省时按 fail-closed 处理；旧文档缺省 `inputSha256` 保持序列化兼容。验证使用隔离文档、假 CLI 和本地进程身份，不读取真实会话、日志、Cookie 或 Token。

## 验证状态

- 本机未运行测试、构建、lint、格式、检查、安装或打包；独立复审 `PASS`，head `1492317d24cd6ba88e7ce22b1728c1974bdc16b3` 的 [Project quality 52676865908](https://github.com/SophiaData/AgentTerm/actions/runs/52676865908) 通过（67 前端文件、`taskWorkbench` 63 项、`taskCardModel` 7 项，桌面 Rust 442 passed / 7 ignored，官方 CLI 与 HTTPS 通过），[PR #236](https://github.com/SophiaData/AgentTerm/pull/236) 已合入 `main`（`df556074be58fbe6606f2d883f749e7c9a15e56f`），主线 [Project quality 52678013127](https://github.com/SophiaData/AgentTerm/actions/runs/52678013127) 通过。
- 真实业务数据、实际移动设备、真实在线模型/账号证据、签名、公证与 macOS 真机仍不在本任务验收范围；官方 Claude/Codex CLI 的隔离回环验收不构成真实账号证据，macOS 保持暂停。
