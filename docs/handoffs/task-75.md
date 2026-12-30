# 默认后台 PTY 与安全退出（任务 75）

- 状态：独立 [PR #258](https://github.com/SophiaData/AgentTerm/pull/258) 已创建；最终精确 head 的 Project quality 与仅 Windows `Build packages` 结果待回填。本任务不自行合并。
- 负责人：执行代理负责当前工作树开发与文档；主会话负责规划、审核和合并决策。
- 分支与基线：`feat/task75-default-background-exit-20261231`，基于 `origin/main` `779fe76b3d98ba7d7e8109a99b5cf0b10c464865`。
- 修改前备份：`backups/task75-default-background-exit-20261231/`，不提交。
- 共享资源：不操作其他工作树、全局配置、真实账号、Cookie、Token、生产数据或 macOS；不读取或落盘真实凭据。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。精确 head 还需运行仅 Windows `Build packages`（`platform=windows`、`include_tui=false`、`publish_prerelease=false`、`publish_npm=false`）。

## 已实现行为

1. `agenttermd` 的 `AGENTTERM_BACKGROUND_PTY` 与桌面 `AGENTTERM_DESKTOP_DAEMON_PTY` 改为默认启用。未设置、空值、`1`、`true` 时启用；显式 `0`/`false` 时分别关闭后台 PTY 或回退本地 PTY；其他值失败关闭。`daemon_adapter` 仍只对 `claude`、`codex`、`agy` 非 ACP 直接手动会话路由，DSH ACP 与未知工具保持原路径。
2. 桌面启动默认配置 daemon checkpoint 与事件通道，并执行一次互斥重附着。显式 `AGENTTERM_DESKTOP_DAEMON_PTY=0`/`false` 时不触碰原 checkpoint、不配置 daemon 通道，也不联系 daemon。
3. 关闭窗口继续只隐藏界面，后台 daemon 会话、ACP 会话与 Scheduler 继续运行。托盘菜单改为“显示 AgentTerm”“关闭窗口（会话继续运行）”“结束全部会话并退出”，并保留旧 `hide-window` ID 到关闭窗口命令的解析兼容。
4. `DaemonPtySessions::tracked_ids` 暴露适配层当前跟踪的全部会话（含失败与 Unknown 记录）。`SessionManager::stop_all` 同时处理本地 PTY、ACP 与 daemon 会话；只有全部停止确认后才返回成功。
5. daemon 会话在退出停止前核对当前 `/healthz` daemonId 与 checkpoint 一致。只有本地状态已确认 `Exited` 的会话可作为幂等 no-op；`Running`、`StopFailed` 或 `Unknown` 遇到 `NOT_FOUND`、`SESSION_EXITED`、daemonId 变化、能力不可用、`STOP_UNCONFIRMED`、订阅线程失败或等待超时都进入 failures。不得以当前 daemon 找不到或容量淘汰推断原受管进程树已退出。
6. `stop_desktop_work` 只有在 `SessionManager::stop_all` 成功后才停止受控派发、关闭 Scheduler 并停止 ticker。主退出流程随后才清理 MCP/订阅并调用 `daemon_client::stop`。
7. `ExitRequested` 任一步失败时调用 `prevent_exit`、显示主窗口并报告错误；最终 `Exit` 无法阻止时也不标记 `shutdown_complete`、不停止 daemon sidecar，保留后台会话供人工核实。只有全部桌面工作确认成功后才会标记完成并停止 sidecar。
8. daemon 会话仍不签发或注入 `schedule_task` MCP 参数、令牌或 Agy 配置；前端“定时任务不可用”和“后台状态待核实”提示保持不变。Scheduler 数据模型、ACP 审批语义、远程/移动白名单、旧本地 PTY/ACP 会话不迁移边界保持不变。

## 安全与范围边界

- 不以 RPC `NOT_FOUND`、daemon 重启、daemon 淘汰或远端错误文案推断进程死亡；daemonId 变化和非 `Exited` 状态一律阻止安全退出。
- `stop_for_exit` 不能把 `StopFailed` 或 `Unknown` 转为退出成功；若同一 daemon 实例实际返回已确认的最终 Exited 快照，仍按既有尾部校验收敛。
- 关闭窗口不停止任何会话；只有显式“结束全部会话并退出”进入会话停止与 sidecar 清理路径。
- 不读取或落盘真实凭据；测试只使用临时目录、合成 helper、回环端口和合成数据。

## 回归范围

- `crates/agenttermd/src/background_pty.rs`：解析未设置、空值、`1/true`、`0/false`、大小写空白和非法值。
- `crates/agenttermd/tests/daemon_process_e2e.rs`：默认启动发布 `pty/direct` 与完整 `pty/*` 能力；`AGENTTERM_BACKGROUND_PTY=0` 保持旧能力并返回 `METHOD_NOT_FOUND`；管理员令牌、移动权限和 HTTP WebSocket 边界保持。
- `src-tauri/src/sessions/daemon_adapter.rs`：桌面开关默认开启与显式关闭；`SessionManager::stop_all` 等待 daemon 最终事件确认成功；仅本地 `Exited` 幂等；`Running` 遇到 `NOT_FOUND`/`SESSION_EXITED`、daemonId 变化、`StopFailed` 与 `Unknown` 全部失败关闭。
- `src-tauri/src/sessions/mod.rs`：默认门禁执行互斥重附着；显式 `0/false` 保留 checkpoint、不联系 daemon；非法值失败；历史原因白名单保持。
- `src-tauri/src/lib.rs`：退出决策覆盖成功清理、`ExitRequested` 失败取消退出、最终 `Exit` 失败保留 daemon sidecar。
- `src-tauri/src/tray.rs`：菜单 ID 映射（含旧 `hide-window` 兼容）与三个菜单文案断言。
- 前端 `SessionPanel` 的 daemon 会话提示与 `SessionPanel.test.tsx` 既有覆盖保持；本轮不修改 Scheduler 注入或 ACP 审批切片。

## 设计与文档关联

- 行为边界见[架构](../architecture.md)的“默认后台 PTY 与安全退出”和 [PRD](../PRD.md)。
- 测试范围见[测试记录](../testing.md)，用户可见摘要见 [README](../../README.md) 与[更新日志](../../CHANGELOG.md)。
- 任务记录见[任务台账](../tasks.md)和[2026-12 任务日志](../task-log/2026-12.md)。
- 验证由独立 PR 的精确 head GitHub Actions 完成；本机未运行测试、构建、lint、格式、检查、安装或打包，也未合并、发布或操作生产环境。
