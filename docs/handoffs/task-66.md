# 普通手动会话之间的草稿交接（任务 66）

- 状态：实现、定向回归、同步 `main` 与文档完成；[PR #249](https://github.com/SophiaData/AgentTerm/pull/249) 已合入 `main`（`73c39eb8ce7e796d332d04c868502f849670cffd`），最终文档 head 与主线 `Project quality` 均通过。
- 负责人：任务 66 执行者实现与自检；主代理负责范围确认、审查和合并决策。
- 分支与基线：`feat/task66-manual-session-handoff-20261230`，基线 `origin/main` `42055d8`；独立工作树 `E:/AgentTerm-task66-manual-session-handoff-20261230-codex`。
- 修改前备份：`backups/task66-manual-session-handoff-20261230/`，不提交。
- 修改范围：新增 `src/handoff/manualHandoff.ts`、`ManualHandoffDialog.tsx` 及其测试；扩展 ACP Chat/Raw 草稿接收、`SessionPanel`/`SessionWorkspace` 交接入口、`useLauncher` 连接阶段、`App` 状态机与对应回归；同步 README、CHANGELOG、架构、测试记录、任务台账和 12 月日志。未改后端 RPC、权限、CLI 启动、文件或 Worktree 写者租约逻辑。
- 共享资源：不操作其他工作树、全局配置、真实账号、终端输出、Cookie、Token、外部系统或 macOS；不在本机运行测试、构建、lint、格式、检查、安装或打包。

## 实现

1. 会话栏「交接」面向已就绪来源。对话框只列同项目或同工作树的其他已打开会话；跨项目/工作树目标不出现，同会话被排除，目标如果退出、状态未知、尚未就绪、正在结束或不是 ACP，会显示原因并禁用。
2. 用户必须显式选择一个就绪 ACP 目标并填写说明。预览最终追加文本，明确“只放入目标草稿”、不自动发送，并按 UTF-8 限制为 32 KiB；内容只含来源/目标名称、工具名、用户说明和人工核对提示，不包含本地绝对路径、终端输出、凭据或原生上下文，也不表示来源任务完成。
3. 用户确认时重新核对当前会话集合、工作区、运行/就绪/关闭状态与当前空间，再切换目标焦点并创建带 `validate` 与 `complete` 的一次性请求。目标 ACP 组件等待会话可见、聚焦、运行且 ACP 就绪，随后用空行分隔追加到已有草稿末尾并回执成功；不调用 `onSendPrompt`、`acp_send_prompt` 或 `worktree_handoff`，不覆盖已有输入。
4. ACP 对话视图与原始协议视图都支持接收草稿。Raw 在 ACP 轮次忙时仍允许编辑草稿，发送按钮仍保持禁用；目标未就绪、未聚焦、退出、状态变化、关闭确认或离开会话空间时请求失败关闭并提示未放入。
5. `ActiveSession.connectionPhase` 在启动、连接事件、退出与对账时维护 connecting/ready/error/exited，用于来源和目标门禁；该字段保持可选，兼容旧测试夹具和旧记录形状。

## 边界

- 该交接由用户主动编写文字，只帮助用户把说明带入另一个已打开会话的输入区。它不读取来源屏幕或 CLI 原生上下文，不提供原生会话续接，不继承权限，不启动或停止进程，也不改变任务账本、看板或 Worktree 所有权。
- 目标只开放当前 `isAcpTool` 返回 true 的会话（当前为 `dsh`），因为只有该路径提供受控草稿状态；普通终端、Codex、Claude 与 Agy 仍可作来源，但不能接收。

## 回归与验证

- `manualHandoff.test.ts`：Windows/POSIX 工作区规范化、同会话与关闭/退出/未知/未就绪/跨工作区/非 ACP 拒绝、来源错误、32 KiB 上限、预览无本地路径、已有草稿追加。
- `ManualHandoffDialog.test.tsx`：显式选择、仅同工作区候选、禁用原因、预览与确认、空白说明、目标退出后失效、空状态和 Escape。
- `AcpComposer.test.tsx` / `AcpRawSessionView.test.tsx`：已有草稿追加、连接中就绪等待、校验或目标不匹配失败、忙时 Raw 可编辑但不可发送，不调用发送命令。
- `SessionPanel.test.tsx` / `useLauncher.test.ts` / `App.dom.test.tsx`：交接入口与禁用态、连接阶段、显式目标预览确认、只切换并传递 pending 请求、完成后提示、离开空间取消和目标退出禁用。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；不请求真实账号或生产环境。验证由独立 PR 的 GitHub Actions 完成，结果见下；macOS 按当前安排暂停。沉淀：无。

## 验证结果

- PR 源码提交 `c9803fa0369e7cd09e06eead766558c268531a73` 的 [Project quality `52746977525`](https://github.com/SophiaData/AgentTerm/actions/runs/52746977525) 通过：`changes`、`frontend`、`rust-windows` 成功，macOS 按策略跳过。
- 同步任务 65 合入后的 `main` 的合并提交 `db717e6819edce912fab65cd6b418861ac2b5b01` 的 [Project quality `52759413811`](https://github.com/SophiaData/AgentTerm/actions/runs/52759413811) 通过：`changes`、`frontend`、`rust-windows` 成功，macOS 按策略跳过。
- 前端完成 Prettier、ESLint、TypeScript、Vitest 与构建验收：70 个测试文件、791 项测试通过；Rust workspace 回归通过（`agentterm_lib` 520 passed / 7 ignored，其余 workspace 套件均无失败），既有真实 CLI、HTTPS、远程工作流和前端验收步骤通过。
- 最终文档 head `907017b092892db26f0462d8b42640bcb50be61c` 的 [Project quality `52760874693`](https://github.com/SophiaData/AgentTerm/actions/runs/52760874693) 通过；PR #249 已合入 `main`（`73c39eb8ce7e796d332d04c868502f849670cffd`），主线 [Project quality `52762415400`](https://github.com/SophiaData/AgentTerm/actions/runs/52762415400) 通过，macOS 保持暂停。
