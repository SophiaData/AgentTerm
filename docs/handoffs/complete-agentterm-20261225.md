# AgentTerm 完整闭环收口

- 负责人：Codex 主会话
- 任务分支：`codex/complete-agentterm-20261225`
- 基准：`f25d5fb`（`main`）
- 目标：把 AgentTerm 做到完整的本地 Agent 编排与交付闭环，在任务接入、受控派发、真实 CLI 会话、Worktree/SHA 绑定、角色接力、脚本验收、独立复核、人工交付和异常恢复全部具备可复核证据前不宣称完成。
- 允许修改范围：AgentTerm 源码、对应测试、直接相关文档和本交接记录。不得写入凭据、用户日常配置或其他项目。
- 验证边界：本地只做源码阅读、编辑、diff 复查和文档核对。自动化测试、构建和完整质量检查走 GitHub Actions。真实桌面验收在应用具备可运行候选后单独记录。

## 里程碑

1. 真实 CLI 会话入口和用户可见状态，覆盖输入、审批、切换、结束和恢复边界。
2. 受控任务接入、单主任务占用、派发身份、项目/Worktree/SHA/session 绑定。
3. 任务内角色接力、脚本化验收、证据归档、独立复核和人工交付门禁。
4. 退出、超时、崩溃、重启、未知结果和迟到回写的恢复与防重放。
5. Teambition 只读导入、只读数据排障和建模本地草稿交付。
6. Windows/macOS 真实桌面验收、资源基线、签名/公证和发布前收口。

## 当前状态

- 完整候选草稿 [#177](https://github.com/SophiaData/AgentTerm/pull/177) 已冻结为历史依据。任务 1 PR #178 已合并到 `main`，合并提交 `d527660`。当前任务 2 为 PR #179，分支 `codex/task-admission-20261228`。
- 实施中：第一批外部任务只读接入。Teambition 官方 CLI 按用户输入项目 ID 获取项目与未完成任务，支持分页和预览，来源身份使用组织/项目/任务 ID；SQLite 迁移至版本 3，重复导入返回已存在任务，拒绝跨本地项目重复绑定。
- 实施中：人工确认后在工作流中派发，无 Worktree 时走现有自动创建入口；Coder 和 Reviewer 获取来源描述。
- 真实接口探测：2026-12-25，Windows，官方原生 CLI 查询已确认项目，返回 HTTP 200、5 条任务、项目归属一致；仅记录结构与数量。
- 验证：任务导入范围为 `5ac25ad` 和 `f448b31`，共 33 个文件。当前 Actions run `52261466756` 的 `changes`、`frontend` 和 `rust-windows` 已通过，`quality (macos-latest)` 仍排队。该结果只覆盖任务导入 PR，不代表完整目标完成。
- 任务 2 的 run `52268366520` 中 `changes`、frontend、rust-windows 已通过，macOS quality 仍排队。
- 未完成：任务 2 macOS quality、后续独立任务、真实双 CLI 并行端到端验收、签名/公证和设备验收。
- 唯一下一步：等待任务 2 的 macOS quality，全部通过后合并 PR #179。所有自动化验证继续只走 GitHub Actions。
