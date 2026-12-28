# AgentTerm 单主任务全局准入

- 负责人：Codex 主会话
- 分支：`codex/task-admission-20261228`
- 基线：任务 1 分支 `codex/task-intake-20261228`，head `64273d6`（对应 #178 的任务导入提交后台账更新）
- 实现提交：`1178695`，来源功能提交 `7fba730`
- 目标：让桌面 claim、daemon 派发和队列提升共用同一全局主任务占用约束，等待审批或保留租约期间继续占用。
- 范围：`agentterm-core` 任务账本和 workflow store、`agenttermd` RPC/daemon、Tauri task state/queue、对应 golden 与回归测试。
- 不包含：角色接力、持久队列、真实 CLI、桌面打包、签名/公证和发布。
- 验证边界：本地未运行测试、构建、打包或桌面验收。完整质量门只走 GitHub Actions。

## 已完成

- 将占用判断放进受控派发事务，幂等重试要求同一任务和 Worktree。
- 桌面任务 claim 通过配置的 workflow database 检查全局占用。
- daemon RPC、队列提升和旧入口共用占用约束，并保留恢复及未知结果边界。
- 增加跨入口竞争、同来源身份和占用上限回归。

## 待验收

- 创建独立草稿 PR，等待 frontend、Windows Rust、macOS quality 四项作业。
- CI 失败时只修复本任务范围，并以新提交重新核对。
- 任务 1 的 #178 macOS 质量门仍单独跟踪，不把其结果转移给本 PR。
