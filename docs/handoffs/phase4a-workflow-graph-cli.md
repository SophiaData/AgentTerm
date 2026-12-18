# Phase 4a 工作流图控制面与受控 CLI 交接

- 基线：PR #137 合入后的 `origin/main`
- 分支：`codex/phase4a-workflow-graph-cli`
- 范围：按 [控制面演进 RFC](../decisions/agentterm-control-plane-evolution-rfc.md) 实现工作流图控制面与受控 `agentterm` CLI。
- 明确不含：Phase 4b 前端工作流画布、Phase 2b PTY/ACP 子进程托管迁移、公网 Relay 与移动端真机联调。

## 实现

- `agentterm-core` 定义工作流图、节点、边、方向权限、人工放行条件、事件和有界限额。节点为 `session` / `bot`，边类型限定为 `handoff`、`parallel`、`merge`、`review_loop`。同一图中重复的 session/worktree 节点绑定、超过图数量上限或会导致快照超过 RPC 上限的写入在提交前拒绝。
- 现有 SQLite WAL repository 增加图定义、节点、边和事件表。图变更在单事务中校验任务所属项目、同一任务的活跃 Worktree、节点绑定与边权限，并使用持久化 revision 执行 CAS。已有推进事件的图不能再次 upsert；图状态与事件可经 snapshot 完整回放。
- `agenttermd` 增加 `workflow/snapshot`、`workflow/upsert`、`workflow/advance`，复用 Bearer `/rpc`、有界请求和统一变更锁。变更事务在广播前提交，响应快照在释放 daemon 变更锁前读取。成功变更递增持久化 revision，广播 `workflow/changed { revision }`，并以同一 revision 触发 `board/changed` 让看板订阅者重同步；错误映射为 `STALE_REVISION`、`HUMAN_APPROVAL_REQUIRED`、`INVALID_PARAMS`、`CONFLICT`、`LIMIT_EXCEEDED` 等稳定代码。
- 推进只允许从当前绑定的 Worktree/session 节点沿已授权出边执行。Reviewer/Planner 不获得写方向权限；带人工条件的边要求任务已人工放行，未放行时拒绝并保持当前节点不变。
- `agentterm` binary 支持 `status`、`capabilities`、`board snapshot`、`workflow snapshot`、`workflow upsert` 与 `workflow advance`。它只读取当前用户受保护的 daemon endpoint/token，发送凭据前通过 `/identity` 核对由 token 派生的 daemon 标识，调用前核对 `/capabilities`，强制校验 project、task、worktree、session 与预期 revision，并按 `Content-Length` 完整读取有界响应。CLI 不执行 shell，不在输出或错误中打印 token。
- 无新增 Rust crate、npm 依赖或 Cargo 功能；继续使用 workspace 既有同步网络与 `rusqlite` 栈。

## 验证

- `agentterm-core` 单测覆盖图推进与事件回放、人工 merge 门禁、未授权边、跨项目绑定、重复节点绑定以及推进后禁止改写。
- `agenttermd` 单测覆盖 Workflow RPC 的 CAS、稳定错误、Workflow/Board 事件广播和人工门禁；CLI 单测覆盖错误 token 的鉴权失败、未声明 capability 时拒绝调用，以及 endpoint 身份不匹配时拒绝发送 token。
- 按项目纪律，不在本地运行测试、构建或完整质量检查。`cargo fmt` 与 Prettier 只用于格式；自动化验证以本分支 PR 的 GitHub Actions `frontend` 与 `rust-windows` 结果为准。

## 安全边界

- Workflow IPC/RPC 只在边界校验标识、绑定、图结构、权限和 revision；内部类型与事务结果直接使用。
- CLI 不扩大到远端任意 endpoint，不读取 CLI 账号凭据，不提供任意 shell 或路径操作；配对 token 仅用于发往本机 daemon 的 Bearer 请求头。
- 本切片不改变现有 Worktree 路径校验、写者租约、Commit/Push/Draft PR 的人工触发要求和 Phase 3 看板的人工终审规则。
