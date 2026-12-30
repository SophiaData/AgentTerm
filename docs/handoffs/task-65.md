# 手动新建会话的本次模型选择（任务 65）

- 状态：PR #248 已合入 `main`（`cb1ee5d2bfeb340b0e2f440695c49f4440aad904`），主线 Project quality `52758745392` 通过；实现 head `a936f14848e742858a98b82c4d39cca3162d068e` 与文档回填 head `85495b770e0b8ff95a709c400c6883e9c15589d6` 的 Project quality 均已通过。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、代码审核与合并决策。
- 分支与基线：`feat/task65-session-model-20261230`，基线 `origin/main` `18035f2`，独立工作树 `E:/AgentTerm-task65-session-model-20261230-codex`。
- 修改范围：`src/WorkspaceStartView.tsx`、`src/WorkspaceStartView.test.tsx`、`src/terminal/sessionModel.ts`、`src/terminal/sessionModel.test.ts`、`src/terminal/useLauncher.ts`、`src/terminal/useLauncher.test.ts`、`src/App.tsx`、`src/styles.css`、`src-tauri/src/sessions/mod.rs`、`src-tauri/src/sessions/native_claude_tests.rs`，以及 README、CHANGELOG、PRD、架构、测试、任务台账、任务日志和本交接。
- 修改前备份：`backups/task65-session-model-20261230/`，不提交。
- 共享资源：不操作其他工作树、全局配置、真实账号、Cookie、Token、生产数据或 macOS；不请求网络模型列表。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；完整验证只走 GitHub Actions，macOS 保持暂停。

## 已实现行为

1. `WorkspaceStartView` 在存在已安装的 Claude Code 或 Codex 时显示紧凑的「本次会话模型（可选）」输入和「使用 CLI 默认」按钮，提示精简为「可填模型 ID 或别名，仅本次生效」，不重复展示模型值；留空或空白输入与原来一键启动完全一致，点击任一支持工具仍可直接启动。单次模型只保存在启动页组件内，切换项目或重新进入新建页即清空，不写入本地存储、全局 CLI 配置、会话历史或 `SessionInfo`。
2. 允许输入该 CLI 支持的别名、完整模型 ID 和自有代理模型 ID；前端即时校验并显示说明或错误，非法输入禁用对应的 Claude Code / Codex 启动按钮，Agy/DSH 仍按原路径启动且不接收模型。后端仍独立验证，不信任前端结果。
3. `start_session` 新增可选 `modelOverride`，仅由启动页本次新建会话传入；`useLauncher.start` 只在非空时把它放入该次 `invoke` 参数，默认启动、历史接续、更新自动恢复和 Handoff 均不携带。历史接续、更新恢复、Agy/DSH 及其他工具保持原有参数与路径。
4. 后端在 `with_registered_project` 项目登记校验通过后、`reserve_start` 和 `schedule_mcp.issue_session` 之前调用 `normalize_model_override`：仅允许 `claude`/`codex` 新建会话，历史接续、Agy/DSH 及其他工具直接拒绝非空覆盖；最多 128 字符，拒绝以 `-`/`/` 开头的选项样式、空白/控制字符和 Windows cmd 元字符（含引号、重定向、管道、转义、变量展开、分隔符与通配符等）。空字符串按未指定处理；空白字符串会被拒绝。
5. `--model` 作为独立 argv 参数插入现有参数组，随后再附加 MCP bridge 参数，不进行命令拼接，也不增加其他开关。已核对官方 CLI 参数：Claude Code 支持 `--model <alias or full name>`；Codex 支持 `-m, --model <MODEL>`，并在 `resume` 子命令中可用。实现沿用现有参数顺序，Claude 新建为 `--session-id <uuid> --permission-mode manual --model <value> --mcp-config ...`，Codex 新建为 `--sandbox workspace-write --ask-for-approval on-request --model <value> -c ...`；历史接续保持原参数并拒绝覆盖。
6. 会话权限颁发前验证失败不会占用会话名或发放 MCP 权限；启动失败沿用 `useLauncher` 的 `startError` 与启动页错误提示。界面输入错误和启动错误都有明确中文反馈。

## 回归范围

- `src/terminal/sessionModel.test.ts`：留空/空白归一为 CLI 默认、别名/完整 ID/代理 ID 接受、选项样式与空白/控制字符/Windows cmd 元字符拒绝、128 字符边界、仅 Claude Code / Codex 支持。
- `src/WorkspaceStartView.test.tsx`：启动页正常入口、模型提示与全局配置提示、Claude/Codex 传入模型、Agy/DSH 与空白值维持原路径、非法输入反馈与禁用、点击「使用 CLI 默认」清空、切换项目自动清理、历史接续/再次打开不转发模型；同步把既有 Codex 追加指令测试的文本框查询改为按标签定位，避免与新输入框冲突。
- `src/terminal/useLauncher.test.ts`：`modelOverride` 只随单次新建 `start_session` 传递，默认启动、历史接续和空值不携带该字段。
- `src-tauri/src/sessions/mod.rs`：`normalize_model_override` 与 `build_tool_launch_args` 覆盖参数顺序、默认/空值不变、历史接续与不支持工具拒绝、接受值与拒绝字符集合、长度边界；现有参数与恢复测试继续覆盖旧路径。

## 验证结果

- PR #248 的 [Project quality 52745064342](https://github.com/SophiaData/AgentTerm/actions/runs/52745064342) 在实现 head `a936f14848e742858a98b82c4d39cca3162d068e` 上通过，[Project quality 52746470157](https://github.com/SophiaData/AgentTerm/actions/runs/52746470157) 在文档回填 head `85495b770e0b8ff95a709c400c6883e9c15589d6` 上通过：两轮均 `changes`、`frontend` 与 `rust-windows` 成功，`quality (macos-latest)` 按暂停策略跳过；前端格式门、TypeScript、lint、测试、构建与 Rust fmt/clippy/test 均由这些 GitHub Actions 作业验证。
- 合入后主线 [Project quality 52758745392](https://github.com/SophiaData/AgentTerm/actions/runs/52758745392) 通过；PR #248 已合入 `main`（`cb1ee5d2bfeb340b0e2f440695c49f4440aad904`）。
