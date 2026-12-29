# 外部 Codex 会话只读核对（任务 43）

- 负责人：DeepSeek Flash 为本轮唯一执行者；主会话负责规划、只读审查与合并，不授权自动合并或发布。
- 分支与基线：`feat/external-turn-20261230`，基线 `main` `29795e1aa711a50c0ff34cb2f576218f7b79b72b`。
- 已按 D1 将修改前文件备份到本工作树 `backups/task-43-external-turn-before-29795e1/`；`backups/` 不提交。
- 修改范围：`src-tauri/src/codex_sessions.rs`、`src-tauri/src/lib.rs`、`src/CodexSessions.tsx`、`src/WorkspaceStartView.test.tsx`、`README.md`、`CHANGELOG.md`、`docs/tasks.md`、`docs/testing.md`、`docs/handoffs/task-43.md`、`docs/handoffs/task-desktop-codex-real-approval.md`、`docs/handoffs/task-desktop-codex-resume-20261229.md`、`docs/task-log/2026-12.md`。
- 共享资源：无；不启动本地服务或代理，不操作其它 worktree，不执行生产写入。
- 验证方式：本机只读源码、编辑、diff 与 Git；所有测试、格式、lint、构建和打包仅在 GitHub Actions 执行；macOS 测试保持暂停。

## 验收边界

1. 在向已加载真实 app-server 活跃轮次追加指令后，工作台保留原项目、会话、轮次的只读核对入口；支持运行中、已完成、失败、中断和结果待核实。
2. 后端复用 `Client`/`Proxy`、`registered_project_dir`、`thread/read(includeTurns=false)`、`thread/turns/list(itemsView=notLoaded)`，严格校验 UUID、已登记绝对项目、非临时线程和指定轮次，限制查询范围且不暴露正文。
3. 查询不重发、不自动重放、不读取原文或日志、不审批、不抢占、不启动新会话或任务；后端仅创建必要的一次性 app-server 代理连接；无安全连接时给出可操作说明。
4. 明确取消不按成功处理；原轮次完成不表述为追加指令已执行或任务已交付；项目切换和过期响应不污染当前项目。
5. Rust 单测与前端回归覆盖上述状态；`native_turn_steering_and_persisted_resume` 通过真实 Codex CLI 探针检查只读核对路径。
6. 同步指定文档，修正任务 42 手动登录强制卡点，维护任务 40 PR #221 已合入现状；不把本地回环 fixture 写成真实在线通过。

## 当前状态

- 实现、回归、真实 CLI 探针与指定文档修改已完成，主审初轮意见已纳入：重复目标轮次状态按待核实处理；只有发送成功或确属结果未知时保留核对入口；文档明确不启动新会话或任务并修正任务 40/42 口径。
- 本机未运行测试、格式、构建或打包；唯一下一步：按精确文件暂存并提交，推送分支后创建 PR，由 GitHub Actions 验证并跟进修复 CI。
