# AgentTerm 控制面演进 RFC（Phase 0 提案）

状态：Phase 0 已确认，Phase 1 单机研发闭环已完成。日期：2026-12-16。本文描述已确认边界和接口草案，不授权自动发布、合并或生产写入。

## 1. 现状基线

本 RFC 基于 `0.2.0-rc.20` 源码工作区的现场读取，核对范围为 `AGENTS.md`、`PROJECT_INDEX.md`、`docs/architecture.md`、`docs/PRD.md`、`docs/tasks.md`、`src-tauri/src/`、`src/` 和 `agentterm-tui/`。

当前后端是一个 Tauri crate。`src-tauri/src/lib.rs` 注册并持有 `ProjectStore`、`SessionManager`、`TaskLedgerState`、`Scheduler`、`ScheduleMcp` 和 `UpdateManager`；会话、ACP、项目文件、调度、任务账本和接力均直接通过 Tauri command 暴露。`agentterm-tui` 是独立的 ratatui 二进制，只负责启动工具，不共享桌面端的会话或任务状态。

已有能力可以作为控制面的迁移基础：

- `sessions.rs` 已提供 portable-pty、Windows Job/Unix 进程组、输入积压上限、输出回放上限、字节偏移拼接和退出事件。
- `acp.rs` 已提供 ACP 消息、工具调用、配置、权限请求、取消和会话恢复 ID；权限响应仍由原 CLI 协议处理。
- `schedule_mcp.rs` 已提供 `127.0.0.1` 随机端口、会话 Bearer token、连接上限、请求截止时间和重放窗口。
- `task_ledger.rs` 使用固定锁文件、revision/generation、队列和单活动任务状态；`task_document.rs` 保存计划、尝试事件、进程身份、停止证据、产物和 session link。
- `task_relay.rs` 已有受控的 worker/reviewer 顺序接力和恢复核验骨架，但仍是 native-only，不能视为已完成的多 Worktree 编排或独立验收闭环。
- `projects.rs`、`project_files.rs` 已有项目登记、路径规范化、链接/reparse point 拒绝、目录和文本大小上限。

现有项目规则还明确：JSON/追加快照是当前数据边界；桌面工作区的真实 CLI 输入、审批和完整任务主流程仍有未验收项；移动端、跨主机 handoff 和 Agent Bus 当前属于暂缓方向。因此下文的 daemon、移动端和远程能力都是新提案。

## 2. 总体拆分

### 2.1 目标 Cargo workspace

在仓库根增加 Cargo workspace，保留现有包名和入口，目标结构如下：

```text
Cargo.toml                         # workspace 仅负责成员与共享版本
crates/
  agentterm-core/                  # 无 Tauri/UI/网络监听的领域核心与共享 SQLite repository
    src/
      model.rs                     # Session/Task/Attempt/Worktree/Diff/Approval
      ledger.rs                    # 状态机、revision/generation、幂等规则
      protocol.rs                  # JSON-RPC envelope、错误码、事件与能力
      limits.rs                    # 所有消息、日志、Diff、队列上限
      traits.rs                    # Process/Store/Clock/Transport 抽象
  agenttermd/                      # 常驻本地控制面守护进程
    src/
      main.rs
      rpc.rs                       # WS 与有限 HTTP RPC
      sessions.rs                  # portable-pty、ACP 子进程、进程身份
      storage.rs                   # 迁移后 SQLite repository
      worktree.rs                  # Git worktree 与单写者租约
      scheduler.rs                 # 定时任务与既有 MCP adapter
      relay.rs                     # worker/reviewer/approval 调度
src-tauri/                         # 瘦桌面客户端与窗口、托盘、系统插件
agentterm-tui/                     # 瘦终端客户端
src/                               # React 客户端，订阅控制面状态
```

`src-tauri` 和 `agentterm-tui` 加入 workspace，但仍保持各自可构建入口。`agentterm-core` 不依赖 `tauri`、`portable-pty`、网络库或操作系统 UI；Phase 3 起它持有共享的同步 SQLite repository、事务与模型，避免 Tauri 和 daemon 各写一套看板逻辑。进程、网络监听和运行期 Git/文件操作仍以 `agenttermd` 为最终归属。

### 2.2 现有模块迁移映射

| 当前模块                                 | 目标归属                                   | 拆分规则                                                                           |
| ---------------------------------------- | ------------------------------------------ | ---------------------------------------------------------------------------------- |
| `sessions.rs`                            | core model/limits + `agenttermd::sessions` | Session DTO、状态和有界缓冲进入 core；PTY、Job/进程组、读写线程只在 daemon。       |
| `acp.rs`                                 | core ACP model + `agenttermd::sessions`    | ACP JSON 解析、权限/配置状态进入 core；CLI 子进程和 stdin/stdout 进入 daemon。     |
| `task_ledger.rs`                         | core ledger + `agenttermd::storage`        | 状态转换、CAS、幂等和恢复规则保持；文件锁实现换为 repository 事务。                |
| `task_document.rs`                       | core document + storage adapter            | 计划、事件、进程身份、证据和 session link 保持语义；SQLite 行映射由 adapter 完成。 |
| `task_relay.rs`                          | core relay state machine + daemon runner   | 角色、报告和恢复判断保持；实际 worker/reviewer 启动只能由 daemon 完成。            |
| `schedule_mcp.rs` / `scheduled_tasks.rs` | daemon scheduler                           | MCP 继续 loopback；Tauri 只转发查询和用户操作。                                    |
| `projects.rs` / `project_files.rs`       | core path policy + daemon filesystem       | 路径校验规则共享，文件系统访问和 Explorer 调用只在 daemon。                        |
| `src-tauri/src/lib.rs`                   | Tauri client bootstrap                     | 仅启动/连接 daemon、注册窗口和插件、转发 RPC，不再持有业务状态。                   |
| `agentterm-tui/src/launch.rs`            | TUI client adapter                         | 保留工具启动入口；会话/任务视图通过控制面协议读取。                                |

拆分期间先保留一个 `InProcessControlPlane` 实现，使 Tauri 可以复用 core 类型而不立即引入常驻进程。Phase 2 再把该实现替换为 loopback daemon client；React、TUI 和任务模型不应因此改变。

## 3. 依赖白名单草案

以下是候选白名单，不代表已经加入 `Cargo.toml` 或 `docs/architecture.md` 的已确认依赖表。真正引入前要锁定版本、核对许可证、更新依赖表和 ADR，并在对应 Phase 的质量门中验证。

| 依赖                           | 阶段    | 最小用途                                       | 选择边界                                                                                           |
| ------------------------------ | ------- | ---------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| 现有 `serde` / `serde_json`    | Phase 1 | core 数据模型、JSON-RPC 编解码                 | 继续复用，不新增同类序列化库。                                                                     |
| 现有 `getrandom` / `sha2`      | Phase 2 | 配对 token、请求幂等摘要、重放防护             | 不保存 CLI 凭据；token 只存在进程内或受保护的本地会话记录。                                        |
| `tungstenite`（sync）          | Phase 2 | loopback WebSocket 帧和握手                    | 使用同步线程模型；不引入 Tokio 运行时。必须限制帧大小、连接数和单连接发送队列。                    |
| `tiny_http` 或同等轻量 HTTP 库 | Phase 2 | `/healthz`、`/capabilities` 和有限 `POST /rpc` | 只开放 loopback；若标准库实现可满足边界，则不引入此依赖。HTTP 不提供任意文件或 shell 接口。        |
| `rusqlite` 0.32.1 + `bundled`  | Phase 3 | WAL、事务、索引和多 Worktree 并发状态          | 已选并登记到 `docs/architecture.md`；放在共享 `agentterm-core` repository，不引入 `tokio`/`axum`。 |

明确排除：`tokio`、`axum`、完整 Web 框架、云 SDK、内置浏览器、插件市场和任意 shell 执行库。当前同步线程、loopback MCP 和有界 channel 已能覆盖首个 daemon；如果实测证明单线程模型不足，必须单独提交 ADR，而不是顺手引入重型运行时。

## 4. SQLite Schema 草案与迁移

### 4.1 Schema v1

数据库启用 `PRAGMA journal_mode=WAL`、`foreign_keys=ON`、固定 `busy_timeout` 和明确的事务边界。Phase 3b 起由 `agenttermd` 在取得 per-user 单实例锁后独占打开固定用户数据目录下的数据库，Tauri 的看板 IPC 改为 loopback RPC 客户端，不再直接写库；变更成功后 daemon 在响应和 `board/changed` 事件中暴露持久化递增的 revision，客户端仍以 `board/snapshot` 为状态权威。

```sql
meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
projects(project_id TEXT PRIMARY KEY, path TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
         revision INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
sessions(session_id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(project_id),
         tool_id TEXT NOT NULL, tool_name TEXT NOT NULL, title TEXT, cli_session_id TEXT,
         state TEXT NOT NULL, created_at INTEGER NOT NULL, ended_at INTEGER);
tasks(task_id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(project_id),
      generation INTEGER NOT NULL, revision INTEGER NOT NULL, phase TEXT NOT NULL,
      owner_id TEXT, summary TEXT NOT NULL, request_id TEXT, source_session_id TEXT,
      created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
task_queue(request_id TEXT PRIMARY KEY, task_id TEXT NOT NULL UNIQUE REFERENCES tasks(task_id),
           project_id TEXT NOT NULL REFERENCES projects(project_id), summary TEXT NOT NULL,
           source_session_id TEXT, position INTEGER NOT NULL, created_at INTEGER NOT NULL);
attempts(attempt_id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(task_id),
         generation INTEGER NOT NULL, step_id TEXT NOT NULL, role TEXT NOT NULL,
         state TEXT NOT NULL, dispatch_id TEXT NOT NULL, process_identity_json TEXT,
         stop_evidence_json TEXT, started_at INTEGER, ended_at INTEGER);
task_events(event_id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(task_id),
            attempt_id TEXT, sequence INTEGER NOT NULL, kind TEXT NOT NULL,
            payload_json TEXT NOT NULL, created_at INTEGER NOT NULL,
            UNIQUE(task_id, sequence));
artifacts(artifact_id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(task_id),
          relative_path TEXT NOT NULL, sha256 TEXT, size_bytes INTEGER NOT NULL,
          created_at INTEGER NOT NULL, UNIQUE(task_id, relative_path));
session_links(link_id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(task_id),
              session_id TEXT NOT NULL REFERENCES sessions(session_id),
              linked_at INTEGER NOT NULL, unlinked_at INTEGER);
scheduled_tasks(task_id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(project_id),
               source_session_id TEXT, tool_id TEXT NOT NULL, model TEXT, prompt TEXT NOT NULL,
               schedule_json TEXT NOT NULL, enabled INTEGER NOT NULL, approval_pending INTEGER NOT NULL,
               next_run_at INTEGER, updated_at INTEGER NOT NULL);
worktrees(worktree_id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(task_id),
          project_id TEXT NOT NULL REFERENCES projects(project_id), path TEXT NOT NULL UNIQUE,
          branch TEXT NOT NULL UNIQUE, base_sha TEXT NOT NULL, writer_lease_id TEXT,
          status TEXT NOT NULL, created_at INTEGER NOT NULL, removed_at INTEGER);
approvals(request_id TEXT PRIMARY KEY, session_id TEXT NOT NULL REFERENCES sessions(session_id),
          payload_json TEXT NOT NULL, state TEXT NOT NULL, created_at INTEGER NOT NULL,
          resolved_at INTEGER);
```

`tasks.generation` 和 `tasks.revision` 继续承担现有账本的代次/CAS 语义；`task_events.sequence` 对应任务文档的有序事件；`attempts.process_identity_json` 和 `stop_evidence_json` 保留旧实现的保守恢复判断。Worktree 以独立任务为并发单位，`writer_lease_id` 保证同一 Worktree 同时只有一个编码写者；Planner/Reviewer 没有写者租约。

### 4.2 旧数据迁移策略

1. 目标的全量迁移会在 daemon 首次启动时只读检查 `agentterm-projects.json`、`agentterm-main-task-ledger.log`、任务文档和会话/定时任务 JSON，原文件不删除、不覆盖、不重命名。Phase 3 当前实现只支持看板域显式快照 `agentterm-board-snapshot.json`，其契约是 `tasks`、`worktrees`、`attempts`、`taskEvents`、`reviewComments` 五类记录；它不冒充主线旧账本、项目列表或定时任务格式的完整迁移。
2. 在同一应用数据目录创建新数据库和迁移锁，先写 `meta.migration_state='staging'`，用只读解析器完整校验旧 schema、校验和、连续 revision、路径边界和事件身份。
3. 在一个事务内导入 projects、sessions、tasks、queue、attempts、events、artifacts、session links、scheduled tasks；来源文件名、旧 schema 和原 revision 写入 `meta`/事件字段，便于审计。
4. 任一旧文件损坏、未知版本、身份不匹配或路径越界时，事务回滚，保留原文件和数据库 staging 状态，界面显示“迁移待人工核实”；禁止自动修复、自动重试派发或释放占用。
5. 全部导入并回读摘要、数量、revision/generation 后，将 `migration_state` 改为 `cutover_ready`，之后新版本只写 SQLite。旧 JSON 保留为只读归档，不能与 SQLite 双写形成两个权威源。
6. 不承诺旧二进制直接回滚后继续写同一运行数据。若需要回退，使用显式导出生成旧格式快照，并要求用户先停止 daemon、核对任务和尝试状态；导出不覆盖原文件。
7. 迁移完成后仍保留旧账本“未知状态阻断、人工确认后接续”的纪律；SQLite WAL 只改变持久化实现，不改变恢复或生产授权语义。

## 5. WS / HTTP JSON-RPC 草案

### 5.1 传输与鉴权

- daemon 默认只绑定 `127.0.0.1`；WS 为 `/ws`，HTTP 为 `/healthz`、`/capabilities` 和 `POST /rpc`。
- 首次桌面启动由 daemon 生成一次性配对码和随机 session token。token 通过 `Authorization: Bearer` 头传递，绝不放在 URL、日志、事件或项目文件中。
- WS `hello` 必须先于业务请求；服务端回传 `protocolVersion`、`daemonId`、能力集合、消息/日志/Diff 上限和当前 schema 版本。配对失败、协议不兼容和客户端版本过旧均关闭连接。
- HTTP 只承载有限的单请求/单响应 JSON-RPC；实时输出、ACP 权限和任务状态只通过 WS notification 推送。连接数、帧大小、待发送队列和请求截止时间均有上限。

### 5.2 Envelope

```json
{
  "jsonrpc": "2.0",
  "id": "req-123",
  "method": "session/input",
  "params": {
    "sessionId": "session-1",
    "data": "...",
    "expectedRevision": 7,
    "idempotencyKey": "input-uuid"
  }
}
```

成功响应：

```json
{ "jsonrpc": "2.0", "id": "req-123", "result": { "revision": 8 } }
```

失败响应使用稳定错误码和可读消息：

```json
{
  "jsonrpc": "2.0",
  "id": "req-123",
  "error": {
    "code": "STALE_REVISION",
    "message": "状态已变化，请重新读取",
    "retryable": false
  }
}
```

服务器通知：

```json
{
  "jsonrpc": "2.0",
  "method": "event",
  "params": {
    "type": "session/output",
    "sessionId": "session-1",
    "offset": 4096,
    "data": "..."
  }
}
```

通知必须包含对象 ID、单调 offset 或 revision；客户端发现缺口时重新调用 snapshot，不能自行拼出缺失状态。所有变更方法要求 `expectedRevision` 或幂等 key；服务端不把“进程启动回执”当作任务成功。

### 5.3 首批方法和事件

| 类别     | 方法/事件                                                                                                                | 语义                                                      |
| -------- | ------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------- |
| 连接     | `hello`、`capabilities`、`ping`                                                                                          | 协议协商和健康检查。                                      |
| 项目     | `project/list`、`project/add`、`project/remove`                                                                          | 复用现有登记和路径校验；remove 只改 AgentTerm 记录。      |
| 会话     | `session/start`、`session/list`、`session/attach`、`session/snapshot`、`session/input`、`session/resize`、`session/stop` | 一个会话一个 PTY；attach 必须核对 session owner 和项目。  |
| ACP      | `acp/snapshot`、`acp/prompt`、`acp/cancel`、`acp/permissionRespond`、`acp/configSet`                                     | 保留原 ACP 权限选项和取消语义；审批写入审计事件。         |
| 任务     | `task/snapshot`、`task/claim`、`task/enqueue`、`task/dispatch`、`task/stop`、`task/recover`、`task/release`              | 复用 ledger/document 的 revision、generation 和恢复阻断。 |
| Worktree | `worktree/create`、`worktree/status`、`worktree/diff`、`worktree/annotate`、`worktree/commit`、`worktree/remove`         | 所有路径在 daemon 校验；remove 需状态核验和显式确认。     |
| 调度     | `schedule/list`、`schedule/enable`、`schedule/runNow`、`schedule/cancel`                                                 | 继续使用已有 scheduler；Agent 创建仍需用户面板启用。      |
| 事件     | `session/output`、`session/state`、`acp/snapshot`、`task/state`、`task/approval`、`worktree/changed`                     | 有界、有序、可按 snapshot 补偿。                          |

Phase 2 的移动端只使用同一协议和审批事件；远程主机必须先注册成明确的 host，再把 project/session/worktree 请求绑定到 host ID。未经授权的 Bot 方向、任意 shell、任意绝对路径和跨 host 隐式转发都返回拒绝。

## 6. 四阶段接口契约摘要

### Phase 1：单机研发闭环

先定义 `ControlPlane`、`WorktreeService`、`DiffService`、`SessionService` 和 `HandoffService` trait，并提供 Tauri 进程内实现。实现 Worktree 创建/状态/安全归档、Diff 行号解析与批注、显式 Commit/Push/PR 操作，以及把 ACP Chat 和原始协议快照视图统一到 `Session`/`SessionView` 模型。切换视图不能杀会话进程；Small Handoff 只传结构化摘要、项目、Worktree、commit SHA、未完成项和审批状态，不复制凭据或完整无限日志。

DoD：路径逃逸、Worktree 状态、行号批注、切换不杀会话进程、Commit/Push/PR 授权边界均有测试；完整 `pnpm check` 通过；真实桌面 Checklist 覆盖输入、审批和会话切换。此阶段不提供移动端或远程访问。

### Phase 2：`agenttermd` 与移动/远程接力

目标架构是把 Phase 1 的 `ControlPlane` 实现逐步替换为 `agenttermd` loopback client，让 daemon 最终承接 PTY、ACP、调度、任务恢复和 RPC；Tauri 与 TUI 保留 UI/输入适配。关闭桌面窗口只断开客户端，daemon 中的 Agent 继续运行；重开时用 session/task snapshot 重连。PWA 订阅同一 WS，扫码只建立一次性配对，不复制 CLI 凭据；手机审批调用同一 `acp/permissionRespond`。

当前 PR #131 切片先由 `agenttermd` 承担控制面元数据、审批中继、Bearer/RPC、受限 CORS 和已登记远程 Host 接入；现有 Tauri `SessionManager` 继续托管 PTY/ACP 子进程，手机审批通过有界轮询送回 ACP。PTY/ACP 进程托管迁移、完整会话/Worktree RPC 与桌面进程关闭后的真实无损接管放在后续 **Phase 2b**，避免把快照登记误称为进程接管。关闭桌面窗口仍只隐藏窗口；重开时读取 daemon snapshot。

2026-12-30 的任务 70 只交付 Phase 2b 的第一阶段候选：`agenttermd` 新增显式开关 `AGENTTERM_BACKGROUND_PTY=1`/`true` 下的本机内存后台 PTY 与 `pty/*` 管理接口，覆盖有界回放、受控输入、整棵树停止确认和重启不复活旧会话；默认关闭，只接受本机回环管理员令牌，不改变桌面默认 PTY 路径、ACP 权限语义、移动/远程白名单或外部终端接入。它不宣称完成完整 PTY/ACP 进程托管迁移或跨端无损接管，后续仍须按本 RFC 的 Phase 2b 单独决策、接线和真机验收。

DoD：关闭/重开无损重连、断线重连、token 失效、审批同步、连接上限和消息截断均有实测；远程 Host 初期只支持用户明确注册的 loopback/Tailscale 地址，Relay 留待决策确认。本 PR 交付同步 daemon、协议核心、桌面自动拉起/显式停止、移动审批视图和 Host 登记测试；完整会话/Worktree RPC 迁移与真实桌面/手机联调按 Phase 2b 后续完成。

### Phase 3：多 Worktree 看板与评审闭环

引入 SQLite WAL repository 和迁移 adapter；看板以 `tasks`、`worktrees`、`attempts`、`task_events` 为来源。一个 task 可有多个 Worktree；`worktrees.writer_lease_id` 是单 Worktree 写者租约的权威源，Planner/Reviewer 只能读取 diff 和提交结构化意见。Relay 按 `Coder → Reviewer → 修复` 推进，`maxReviewRounds` 到达后转 `Blocked`，人工终审才能 `Done`。轨迹事件、Steer 和 schedule Autopilot 都必须受同一任务/权限/限额约束。

DoD：迁移回读、并行 Worktree、单写者拒绝、异构 Reviewer 打回一轮、人工释放、无僵尸进程和有界内存均由 mock CLI 端到端脚本判定。

### Phase 3b：Daemon 看板控制面收口

将 SQLite 看板持有权和 Board RPC 迁入 `agenttermd`：daemon 在单实例锁内打开数据库、执行显式看板快照迁移，并通过 Bearer 保护的现有 `/rpc` 与 `/ws` 暴露完整看板方法。每次成功变更返回稳定错误码并推送带持久化 revision 的 `board/changed`；桌面端只保留本机项目登记和路径安全校验后转 RPC。`SOUL.md` / `MEMORY.md` 在 `task_relay` 角色 Prompt 构造入口只读注入，文件越界或不合规时拒绝本次接力。本阶段仍不包含 PTY/ACP 子进程托管迁移、公网 Relay 或移动端真机联调。

### Phase 4：工作流画布与受控 `agentterm` CLI

在已有 RPC 上增加 workflow graph：节点为 session/bot，边类型限于 `handoff`、`parallel`、`merge`、`review_loop`；每条边绑定方向权限和人工放行条件。`agentterm` CLI 只连接已配对 daemon，命令必须绑定 project、task、worktree 和 session；只能调用 capability 中列出的操作，不能执行任意前端 shell 或绕过审批。

DoD：未授权边拦截、图状态回放、CLI token 绑定、过期 revision 和跨项目拒绝均有脚本测试；同步 README、PROJECT_INDEX 和决策索引。

## 7. 已确认的 3 个架构决策（2026-12-16）

1. **Daemon 生命周期：已确认采用 per-user daemon。** 桌面端自动拉起，关窗后继续运行；托盘、设置或 CLI 提供显式停止。daemon 使用严格单实例锁，防止重复拉起；同时保留 `agenttermd` 无头独立启动能力，供 Phase 2 远端主机使用。
2. **移动/远程传输范围：已确认分阶段开放。** Phase 2 先支持本机 loopback、可选开关的同局域网（LAN）直连和用户已配置的 Tailscale 直连；自建 Relay 延后到后续里程碑。传输层先抽象 `Transport`/`Host`，让后续 Relay 只替换传输实现，不改变控制面协议和权限模型。
3. **SQLite 切换策略：已确认一次性迁移。** 在事务内迁移，旧 JSON 原样只读归档保留；迁移后禁止旧版程序直接回写。确需回退时只允许显式导出命令，人工核对后再决定如何恢复，不做 JSON/SQLite 双写。

## 8. 本 Phase 0 的范围与 Phase 1 证据

本 RFC 的架构决策属于 Phase 0 交付物，本轮已按用户确认定稿 3 项决策。Phase 1 已在本机现有 Tauri 进程内交付 Git Worktree 隔离、行级 Diff/批注、单写者租约、受控 Commit/Push/Draft PR、统一 Session 视图和 Small Handoff；`pnpm check` 完整通过。真实桌面手动验收仍需在用户环境执行，Phase 2 才引入 daemon 和传输实现；没有读取或记录任何 CLI 凭据。
