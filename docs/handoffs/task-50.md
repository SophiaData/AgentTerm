# 自动团队流程支持 Codex 会话（任务 50）

- 状态：已合入。独立 [PR #233](https://github.com/SophiaData/AgentTerm/pull/233) 已合入 `main`（`83c5247f136eacadcc06c30bb075e909fe0fd439`）；最终源码提交 `d8920a81d4abb6233d8ab16a027b14cb404daee3` 通过 [Project quality 52650855394](https://github.com/SophiaData/AgentTerm/actions/runs/52650855394)，主线 [Project quality 52651843734](https://github.com/SophiaData/AgentTerm/actions/runs/52651843734) 通过，macOS 按配置跳过。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、只读审查、CI 跟踪与合并。
- 分支与基线：`feat/task50-codex-team-relay-20261230`，基线 `main` `1825b431aa266ab1476b91c3fb4343f2591eebcc`。
- 修改范围：`src-tauri/src/task_commands/commands.rs`、`src-tauri/src/task_commands/tests.rs`、`src-tauri/src/task_relay/team.rs`、`src-tauri/src/task_relay/tests.rs`、`src-tauri/src/task_team.rs`、`src/workbenchState.ts`、`src/TaskCard.tsx`、`src/TeamReplyForm.tsx`、`src/taskCardModel.test.ts`、`src/taskWorkbench.test.tsx`，以及项目文档。
- 修改前备份：工作树 `backups/task-50-before-1825b43/`，`backups/` 不提交。
- 共享资源：无；不操作其他 worktree、全局配置、真实账号、会话、凭据或生产环境。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包；完整验证交由本 PR 的 GitHub Actions，macOS 保持暂停。

## 验收边界

1. 自动拆解、补充回复、恢复后继续和团队接力接受已关联、同项目且仍运行的 Claude Code 或 Codex 会话；`codex` 与旧别名 `codex-cli` 均解析为 Codex。Agy、会话不匹配、跨项目、旧 revision、旧式派发冲突和其他既有受控边界继续拒绝。
2. 团队接力使用已校验的 CLI 选择，不再固定 Claude Code；Codex 回报复用 JSONL 完整轮次校验，半行事件、非法 JSON、线程启动/轮次开始/完成事件缺失或顺序异常均进入未核实。
3. 团队每个角色使用全新只读会话，参数保持只读沙箱、关闭 Web 搜索、禁用子代理、JSON 输出并从标准输入读取提示。原始会话标识只以 SHA-256 哈希留档，不写入任务记录。
4. 前端按所选 CLI 显示费用与任务说明；等待补充、恢复后继续和自动拆解使用同一会话绑定门禁。最终审查只进入等待人工处理，不把回报或审查当成审批通过或任务完成。
5. 回归只使用隔离假 CLI，不调用真实 CLI、真实账号、Cookie、Token、线上模型或远程服务。

## 当前状态与下一步

- 已完成：源码、回归与 README、CHANGELOG、任务台账、测试记录和本交接。
- 验证：最终源码提交 `d8920a81d4abb6233d8ab16a027b14cb404daee3` 的 [Project quality 52650855394](https://github.com/SophiaData/AgentTerm/actions/runs/52650855394) 与主线 [Project quality 52651843734](https://github.com/SophiaData/AgentTerm/actions/runs/52651843734) 全部启用项成功，macOS 按配置跳过；本机未运行测试、构建、lint、格式、检查、安装或打包。
- 下一步：无。任务 50 已随 PR #233 合入，macOS 继续按项目安排暂停。
- 复审补齐：同步权威架构与 PRD 的 Claude Code/Codex 团队流程边界，并在 `task_team.rs` 增加半行与非法 JSON 事件回归；相关提交均随 PR #233 合入 `main`（`83c5247f136eacadcc06c30bb075e909fe0fd439`），最终源码与主线 [Project quality 52650855394](https://github.com/SophiaData/AgentTerm/actions/runs/52650855394)、[Project quality 52651843734](https://github.com/SophiaData/AgentTerm/actions/runs/52651843734) 已通过，macOS 跳过。
