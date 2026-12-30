# 主任务工作台持续状态推送（任务 52）

- 状态：已完成并合入。独立静态复审 `PASS`，PR 与主线质量门均已完成。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、只读审查、GitHub Actions 跟踪与后续集成。
- 分支与基线：`feat/task52-status-20261230`，基线 `main` `ab028e5a794ae0deb4f0f19664688d87039a8c38`。
- 修改范围：`crates/agentterm-core/src/task_ledger/mod.rs`、`src-tauri/src/task_document/mod.rs`、`src-tauri/src/task_dispatch.rs`、`src-tauri/src/task_commands/state.rs`、`src-tauri/src/task_commands/tests.rs`、`src-tauri/src/lib.rs`、`src/TaskWorkbench.tsx`、`src/taskWorkbench.test.tsx`、`src/taskWorkbench.memo.test.tsx`，以及 README、CHANGELOG、PRD、架构、任务台账、测试记录和任务日志。
- 修改前备份：工作树 `backups/task52-baseline/`，`backups/` 不提交。
- 共享资源：未操作其他 worktree、全局配置、真实账号、会话、凭据、线上模型、数据工具或生产环境。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包；完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。

## 交付范围

1. `TaskLedgerState` 持有容量 1 的 `SyncSender<()>`，账本、`DocumentStore` 与派发租约只保存发送端克隆；真实写入成功后锁外 `try_send(())`，读、幂等写入和失败写入不通知，通知失败不阻断持久化。队列补计划中的 `DocumentStore.create` 与恢复换绑中的 `reassociate_session` 使用延迟通知接口返回 `changed` 标志，待外层账本锁释放后再统一转发，避免 `workbench_snapshot` 锁竞争。
2. 账本显式初始化与成功追加、文档成功 create/update、受控与团队派发 active 获取和 lease Drop 清理均触发信号；`lib.rs` 工作线程消费信号并 emit 空负载 `workbench:changed`，退出时唤醒并 join，避免持有 `AppHandle` 的线程泄漏。
3. 前端复用 `useDebouncedEventRefresh` 先订阅后首次加载，只通过 `workbench_snapshot` 和既有 revision/generation 保护读取权威状态；事件风暴合并，加载、变更、预览、轮询在途时保留尾随补拉，显式操作可取消旧静默读取，读与幂等状态不形成刷新循环。
4. 普通空闲不依赖高频轮询，受控派发继续保留 1900 秒有界短轮询兜底；到期后有效订阅仍能刷新但不会重启 350ms 轮询。订阅失败只显示一处降级提示，仍可读取、手动刷新和返回窗口刷新。取消、核实释放与完成释放的二次确认绑定账本 revision 和文档 revision，推送改变任一版本时旧确认同步失效，同时保持任务卡实例与其他草稿。
5. 预览绑定任务代次与产物版本，任务切换或版本变化后不展示失效内容；通知不触发执行操作，只用于只读刷新。

## 回归范围

- Rust：账本初始化/追加/终态释放、文档 create/update 的真实通知；队列补计划与恢复换绑在账本临界区内不发送工作台通知、锁释放后只对真实变更转发；快照读取、幂等重复、失败写入、错误租约和接收端断开不误通知且不失败；派发 active 获取与 lease Drop 清理通知。
- 前端：空负载事件合并刷新、延迟读取期间再次通知、静默读取期间显式操作不丢失、预览在途补拉与任务/产物版本失效、1900 秒后事件更新不复启轮询、推送改变账本或文档 revision 后旧确认消失且草稿保留，以及订阅失败单一提示和手动/激活刷新。
- 最终结果：head `e40e963e3b634e02f796502018ad2e869eb5d289` 的 [Project quality 52668933005](https://github.com/SophiaData/AgentTerm/actions/runs/52668933005) 通过，前端 67 文件、`taskWorkbench` 56 项与 memo 5 项，桌面 Rust 421 passed / 7 ignored；[PR #235](https://github.com/SophiaData/AgentTerm/pull/235) 已合入 `main`（`74254b12986cd8254b85939148f987743f38e70e`），主线 [Project quality 52670002304](https://github.com/SophiaData/AgentTerm/actions/runs/52670002304) 的 `changes`、`frontend`、`rust-windows` 成功，macOS 按配置暂停。本机未运行测试、构建、lint、格式、检查、安装或打包。
