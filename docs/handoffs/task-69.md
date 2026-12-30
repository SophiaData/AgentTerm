# Playbook 版本选择测试时序修复（任务 69）

- 状态：[PR #252](https://github.com/SophiaData/AgentTerm/pull/252) 已合入 `main`（`fb7a58b53c60edaa1dce48a039360828dada736e`）；最终 head `d72f971c58f713fccac5d46d5c08d9cf45e77d32` 的 Project quality `52803093440` 已通过。
- 负责人：执行代理负责本工作树开发与文档；主会话负责合并顺序和审核决策。
- 分支与基线：`feat/task69-playbook-version-race-20261230`，初始基线 `716e0641cf55f9afefcffff2cb84ffb10193db56`，已同步最新 `origin/main` `4e05ab7cbfcf5cff54850605b5bcef8e357c2131`（含已合入的 PR #246），独立工作树 `E:/AgentTerm-task69-playbook-version-race-20261230-codex`。
- 修改范围：`src/playbooks/PlaybookWorkspace.dom.test.tsx`、`docs/testing.md`、`docs/tasks.md`、`docs/task-log/2026-12.md`、本交接。
- 修改前备份：`backups/task69-playbook-version-race-20261230/`（含同步主线前备份 `merge-4e05ab7/`），不提交。
- 共享资源：不改任务 62 或其他工作树、全局配置、真实凭据、生产数据；macOS 保持暂停。
- 验证方式：本机不运行测试、构建、lint、格式、检查、安装或打包（包括 `git diff --check`）；本轮仅本地提交，后续完整验证只走独立 PR 的 GitHub Actions。

## 问题与修复

1. 任务 67 的旧版本编辑用例中，异步加载把 Playbook 写入状态后，`版本` 下拉框先挂载，而下拉选项依赖下一次 state effect 选中首个 Playbook 才会出现。测试用 `findByLabelText("版本")` 读到空 select 后立即 `selectOptions("1")`，会间歇失败 `Value 1 not found`。
2. 该缺陷是测试交互时序问题，选项挂载后可正常完成用户操作；本次不修改 `PlaybookWorkspace` 产品状态。回归用例现在在 `版本` select 内等待 `/v1 · r1 · 旧版/` option，确认 select 与 option 均未禁用后，通过 option 元素调用 `selectOptions`，随后才点击“编辑并保存为新版本”。不使用 sleep。
3. 用例保留原断言：编辑旧版本得到参数说明，提交 `playbook_update` 时携带当前 aggregate revision 和正确的旧版本内容，并展示新追加的 v3/r3。

## 回归与结果

- `src/playbooks/PlaybookWorkspace.dom.test.tsx`：等待 v1 option 可交互后再选择旧版本，完成编辑并校验 `playbook_update` 请求与新版本展示。
- 主线同步：`origin/main` `4e05ab7cbfcf5cff54850605b5bcef8e357c2131` 已合入 PR #246，任务 69 分支已合并该主线，保留任务 69 测试改动与主线任务 62 文档；合并没有冲突。
- 验证边界：本机未运行测试、构建、lint、格式、检查、安装或打包（含 `git diff --check`）；完整验证由 PR #252 的 GitHub Actions 完成，macOS 按既有策略保持暂停。
- 最终结果：Project quality `52803093440` 的 `changes`、`frontend`、`rust-windows` 通过，`quality (macos-latest)` 按暂停策略跳过；[PR #252](https://github.com/SophiaData/AgentTerm/pull/252) 已合入 `main`（`fb7a58b53c60edaa1dce48a039360828dada736e`），macOS 保持暂停。
