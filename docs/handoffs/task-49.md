# Hologres 真实业务只读查询与证据回执（任务 49）

- 状态：BLOCKED。实现前只读硬门未通过，AgentTerm 保持 Hologres 拒绝逻辑；本轮没有功能代码改动。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、只读审查、CI 跟踪与合并。
- 分支与基线：`feat/hologres-readonly-evidence-20261230`，基线 `main` `4313cf0842da637d09651b4d4fe64954ae928559`。
- 修改范围：仅更新 `README.md`、`CHANGELOG.md`、`docs/tasks.md`、`docs/testing.md`、`docs/task-log/2026-12.md`、`docs/handoffs/task-48.md` 与本交接。
- 修改前备份：工作树 `backups/task-49-before-4313cf0/`，`backups/` 不提交。
- 共享资源：无；不修改 `data-mcp` 工作区，不操作真实账号、凭据、生产数据库或其他 worktree。
- 验证方式：仅做源码、公开接口定义和文档核对；本机不运行测试、构建、lint、格式、安装或打包。macOS 保持暂停。

## 拟交付行为

若后端硬门满足，任务卡才可选择 `maxcompute` 或 `hologres` 并提交所选引擎；Hologres 才能返回作业号、状态、行数、字符数和结果 SHA-256，证据 JSON 与 Markdown 才会接受 `engine: "hologres"`，运行中或超时刷新沿用同一作业且不重复提交。鉴权失败、后端拒绝、证据不完整和空结果应有明确语义。本任务不包含真实线上业务查询、真实登录或生产写入。

## 硬门证据

- `docs/architecture.md` 的权限条款要求只读模板由实际工具能力限制生产写；只有 SQL 文本白名单而没有可验证限制时，不能标记为受控只读。
- 只读核对本地 `data-mcp` `master` `d4ce98f3c01f20fd194f3bf9365cfbdae260599b`：`data_mcp/services/holo_query_service.py` 的 `HoloQueryService._execute_sync` 通过 `psycopg.connect(..., autocommit=True)` 建立连接并直接执行 `cursor.stream(sql)`，没有配置数据库级只读事务。
- 同一基线的 `data_mcp/clients/holo_client.py` 连接参数只包含地址、端口、用户、密码、数据库和连接超时，没有数据库级只读选项或可验证只读身份约束。
- 同一基线的 `data_mcp/transport/query_read_policy.py` 明确注明 SQL 策略是保守词法检查，不能作为数据库授权边界，引擎仍需严格只读凭据。仓库现有接口定义也没有环境或角色证明可代替这一边界。
- AgentTerm `src-tauri/src/data_mcp.rs` 仍明确拒绝 Hologres，现有 Rust 单测也断言拒绝；`src/TaskCard.tsx` 仍固定提交 MaxCompute。本轮未放宽这些门禁。

## 当前状态与下一步

- 已完成：建立独立工作树与分支，核对 AgentTerm、架构硬门及本地 `data-mcp` `master` 的 Hologres 查询实现，确认当前不满足受控只读条件；同步文档状态并补正任务 48 合入证据。
- 未完成：AgentTerm 引擎选择、Hologres 证据解析与续查、隔离假网关和安装态探针均未启用，不能宣称任务 49 功能完成。
- 唯一下一步：由另行授权的 `data-mcp` 任务实现数据库级只读约束，并以隔离负例证明写操作会被后端拒绝；能力与公开接口可验证后，再从最新 `main` 恢复任务 49 实现。
- 提交与 PR：本轮文档改动提交推送并创建独立 PR，实际链接以 GitHub 页面为准；不自动合并。
