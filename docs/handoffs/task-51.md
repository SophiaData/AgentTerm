# 主任务历史列表与只读回看（任务 51）

- 状态：已合入。最终源码提交 `86d8de6d2f041d6d93df28f2336ad7cbb3439f47` 的 [Project quality 52660956513](https://github.com/SophiaData/AgentTerm/actions/runs/52660956513) 通过，[PR #234](https://github.com/SophiaData/AgentTerm/pull/234) 已合入 `main`（`ab028e5a794ae0deb4f0f19664688d87039a8c38`）；主线 [Project quality 52662078258](https://github.com/SophiaData/AgentTerm/actions/runs/52662078258) 通过（Rust 411 passed / 7 ignored），macOS 保持暂停。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、只读审查、GitHub Actions 跟踪与后续集成。
- 分支与基线：`feat/task51-history-20261230`，基线 `main` `83c5247f136eacadcc06c30bb075e909fe0fd439`。
- 修改范围：`src-tauri/src/task_document/mod.rs`、`src-tauri/src/task_commands/model.rs`、`src-tauri/src/task_commands/state.rs`、`src-tauri/src/task_commands/commands.rs`、`src-tauri/src/task_commands/tests.rs`、`src-tauri/src/lib.rs`、`src/workbenchState.ts`、`src/TaskWorkbench.tsx`、`src/TaskHistory.tsx`、`src/TaskHistory.test.tsx`、`src/styles.css`，以及项目文档。
- 修改前备份：工作树 `backups/task51-baseline-83c5247f/`，`backups/` 不提交。
- 共享资源：未操作其他 worktree、全局配置、真实账号、会话、凭据、线上模型、数据工具或生产环境。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包；完整验证交由独立 PR 的 GitHub Actions，macOS 保持暂停。

## 交付范围

1. 历史从固定任务账本目录的任务文档日志派生，当前主任务占用仍以账本为准。renderer 不能提交历史目录或文件路径。
2. 历史扫描只收集规范 `agentterm-task-<64位小写哈希>-<generation>.log` 名称和文件修改时间；锁、归档、压缩标记和非规范名称过滤。列表按修改时间倒序、规范文件名升序稳定排序，游标携带修改时间与规范文件名，每页按需验证日志。
3. 同 `taskId` 不同 `generation` 独立展示；历史项包含更新时间、工作范围、负责人、修订、事件与产物数量、末次可核验状态和证据状态。前端用当前工作台快照的 `taskId`、`generation`、`projectId` 三项精确匹配标记账本当前项。
4. 详情展示计划、事件、产物和证据状态。证据复用既有 `evidence-gate-v1` 检查器；产物逐项核验当前文件与登记摘要。只读预览复用已校验日志，不提供查询刷新，`canRefreshQuery=false`。
5. 历史读取只使用只读文件打开和日志校验，不创建或占用 `.lock`，不写账本、不启动 CLI、不调用数据工具。符号链接、损坏日志、摘要不符或文件名身份不符项逐项拒读并计入 `unreadableCount`，其他有效项继续展示，损坏原件保持原字节。
6. 前端延迟加载历史，列表、详情和预览分别使用请求序号隔离迟到响应；界面仅展示可核验计划、事件、产物与证据状态，不推断完成或取消。旧文档省略可选字段时继续兼容读取与展示。

## 回归范围

- 后端：规范名称与元数据扫描、稳定游标分页、同 ID 不同代、账本字节不变、混合坏文件与身份不符项、符号链接、锁/归档过滤、旧可选字段、证据检查器、产物变化与只读预览。
- 前端：延迟加载、分页追加、不可读数量、当前账本三项精确匹配、计划/事件/产物/证据展示、只读预览、旧详情迟到响应丢弃和旧可选字段。
- 本机未运行任何验证命令；最终源码提交 `86d8de6d2f041d6d93df28f2336ad7cbb3439f47` 的 PR run `52660956513` 通过，PR #234 合入 `main` `ab028e5a794ae0deb4f0f19664688d87039a8c38`；主线 run `52662078258` 通过（Rust 411 passed / 7 ignored），macOS 按配置跳过。
