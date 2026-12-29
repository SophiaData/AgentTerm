# ACP 受监督审批修复（任务 44）

- 负责人：DeepSeek Flash 为本轮唯一执行者；主会话负责规划、只读审查与合并，不授权自动合并或发布。
- 分支与基线：`fix/acp-supervised-approval-20261230`，基线 `main` `c810b6bd99aac798eaf8350e3098cb4e5486a6cb`（PR #224 已合入，PR 质量门 `52573367040` 与主线 Project quality `52575153008` 通过）。
- 已按 D1 将修改前文件备份到本工作树 `backups/task-44-acp-supervised-before-c810b6b/`，本轮 CI 修复前文件另备份到 `backups/task-44-ci-fix-20261230/`；`backups/` 不提交。
- 修改范围（`c810b6b..工作树`）：`src-tauri/src/acp/{mod,model,protocol,state,session,commands,process,tests}.rs`、`src-tauri/src/sessions/mod.rs`、`src-tauri/src/daemon_client.rs`、`src-tauri/src/lib.rs`、`crates/agenttermd/src/rpc/{mod,control,tests}.rs`、`src/acp/{types.ts,AcpSessionView.tsx,AcpSessionView.test.tsx,AcpSessionView.stop.test.tsx}`、`README.md`、`CHANGELOG.md`、`docs/tasks.md`、`docs/testing.md`、`docs/handoffs/task-44.md`、`docs/task-log/2026-12.md`。
- 共享资源：无；不启动本地服务或代理，不操作其它 worktree，不执行生产写入。
- 验证方式：本机只读源码、编辑、diff 与 Git；所有测试、格式、lint、构建和打包仅在 GitHub Actions 执行；macOS 测试保持暂停。

## 验收边界

1. ACP 审批快捷键批准只接受唯一、无歧义、ID 有效且显式 `kind=allow_once` 的选项，不回退到非 reject、`allow_always` 或未知选项；条件不满足时保留待批请求，不发送批准。
2. 快捷键拒绝只接受唯一 `reject_once`；缺失、未知、空 ID、重复 ID 或多候选时发送取消，不静默永久拒绝。
3. Rust 后端对快捷键动作再次校验当前会话、当前待批请求与真实选项类型，而非只按 ID 存在放行。
4. 人工点击明确标准一次性选项、正常移动端单次回执、取消、排队和写入失败重试保持兼容。
5. 按钮按结构化 `kind` 显示单次/持续动作语义；长期授权标明「持续允许/持续拒绝（范围由 CLI 管理）」，人工点击后由 Rust 原生确认框核对项目、会话、当前操作、`tool_call_id`、待批请求代次与选项类型再确认；热键、未知/缺失类型、重复 ID、同名误导和跨会话请求均不能扩大权限。
6. ACP 权限报文显式 `sessionId` 与已绑定 `cliSessionId` 不符时拒绝，不进入当前或排队审批；未携带字段的旧协议报文保持兼容。
7. 每个待批请求使用 AgentTerm 独立稳定的不透明 ID，原始 JSON-RPC ID 保留类型仅由 Rust 写回及检查重复；旧手机/桌面回执在相同原始 ID 复用时不能误批新请求，daemon 按会话与快照版本替换旧 pending，忽略低版本旧同步/清理且不跨会话绑定请求 ID，轮询遇到过期回执继续运行。
8. 覆盖乱序（`always` 在前）、单/多候选、缺失/未知 `kind`、重复选项、原始 ID 复用与类型保留、旧响应竞态、跨会话、取消、后端校验、移动端一次性选项过滤及正常一次性操作。

## 当前状态

- 已提交并推送 `c8358220239af84f7f9e8f25d56273712f14b95d`，PR #225 独立审查已 PASS；旧提交的 Actions run `52580261840` 中 `changes` 与 `rust-windows` 成功、macOS 保持暂停，`frontend` 以 1/659 失败（658 通过），失败点为 `AcpSessionView.test.tsx > Alt+Y never expands approval for missing kind`。
- 失败根因是权限条渲染后由被动 `useEffect` 注册窗口级快捷键监听，DOM 已可见但监听尚未提交时 `Alt+Y` 会丢失；本轮已将监听改为 `useLayoutEffect`，使待批请求渲染或切换时监听随提交同步注册，审批校验、提示文案与测试断言保持不变。
- 本机未运行测试、格式、lint、构建或打包；下一步：提交并推送本轮修复到 PR #225 同一分支，以新提交的 GitHub Actions 结果为准，不合并、不发布。
