# v2.5 第四批核心 Part1 交接（PR #157）

## 基线与 PR

- Base main: `62fda5091d1f81e02623c35c6db433b8275ddb22`
- Branch: `feat/v2.5-batch4-acp-split`
- Draft PR: #157（`refactor(v2.5): split ACP runtime into modules`）
- 代码与修复提交 head: `c95f35f00b7238d5765da14ccdf1d14b739294f6`；该 head 的线上 CI run `50749158090` 四项 SUCCESS（changes / frontend / rust-windows / quality (macos-latest)）。
- 此后 lead 追加了 `queueActions.onPromote` 改用 `ledgerRevision`、两条 `<TaskWorkbench />` 挂载回归测试与本交接文档；最终 head 与对应 CI run 以 PR #157 body 为准。

## 已完成

- `608158f` 收口 PR #156 小债：`task_relay/mod.rs` 去掉 `#[allow(unused_imports)]`，只 `pub(crate) use recovery::assess_recovery`；`recovery.rs` 去掉 `assess_recovery` 多余的 `#[allow(dead_code)]`。`task_commands.rs` 仍有三处生产调用，因此 `assess_recovery` 保持 `pub(crate)`；全仓无外部调用的 `resume_recorded_after_recovery` 不再 re-export。
- `TaskWorkbench.tsx`：`draftRef` 改为 `useLayoutEffect` 同步；提取 `ledgerRevision = view?.ledger.revision`，`queueActions` 的 onCancel/onPromote 都使用 `ledgerRevision`，useMemo 依赖收窄为 `[ledgerRevision, act]`；onPromote 读 `draftRef.current`。
- `159b0fd` 将 `src-tauri/src/acp.rs` 拆为 `src-tauri/src/acp/`：`mod.rs`（声明与 re-export）、`model.rs`、`writer.rs`、`state.rs`、`session.rs`、`commands.rs`、`process.rs`、`protocol.rs`、`search.rs`、`tests.rs`。
- lead 在子代理退出后接手，按 GitHub Actions 日志继续修复：`ac0eb71` 的 rustfmt 模块顺序/长签名、`8ba517c` 的 AcpState 字段与跨模块 helper 可见性/导入、`4f8e4da` 的 import 排序与签名折行、`c95f35f` 的 AcpWriter/AcpSessionHandle 构造字段可见性并把 `tests.rs` 内层 `mod tests` 展平到 `acp::tests`（保留原测试全名，fixture 的 `--exact acp::tests::acp_process_fixture` 不变）。
- lead 新增 `src/taskWorkbench.memo.test.tsx` 两条挂载回归测试：PlanForm 输入更新 draft 时 `TaskCard`/`QueueList` 不重渲染；`ledger.revision` 不变、仅改 draft 后点击预留，IPC 携带最新 draft。

## 程序化核验摘要

- 原始 `src-tauri/src/acp.rs`：2638 行。拆分后 `acp/*.rs` 10 个文件合计 2670 行（增加的是 `mod` 声明、re-export、跨模块显式导入与可见性修饰）。
- 模块行数：mod 52 / model 138 / writer 47 / state 342 / session 209 / commands 98 / process 327 / protocol 581 / search 96 / tests 780。
- 函数名集合 66 → 66、`#[test]` 测试名 11 → 11，逐名核对无缺失。测试内容与顺序保持；仅因展平内层 mod 与改为显式导入有缩进/路径调整。
- 可见性仅在 `acp` 子树内放宽为 `pub(super)`：`AcpState` 字段、`AcpWriter` 的 tx/closed、`AcpSessionHandle` 的 pgid/job/child/writer/state/closed，以及 `trim_chars`/`trim_chars_tail`/`permission_cancelled`/`wait_for_child_exit`；`mod.rs` 不再 crate 级 re-export `permission_cancelled`（改由 `protocol.rs`/`tests.rs` 显式引用）。对外 `pub`/`pub(crate)` 命令与类型门面未改。
- 完整函数体语义等价由独立复审再次核验；本交接不把 CI 绿等同于已证明逐行等价。

## 验证边界

- 本地只做源码阅读/编辑、`rustfmt --edition 2024` 与 prettier 格式化、`git`/`gh` 和只读统计；未运行 pnpm/npm 安装、本地构建、本地测试、cargo check/clippy。
- 验证全部交给 GitHub Actions：`c95f35f` 的 run `50749158090` 四项 SUCCESS；追加提交的 CI 结果以 PR #157 body 为准。
- 未产生 target、node_modules、dist 等本地缓存。

## 明确未完成项（留待下一批）

- `src-tauri/src/task_commands.rs`（1967 行）未拆分。
- `src/App.tsx`（1856 行）、`src/acp/AcpComposer.tsx`（797 行）未拆分。
- Rust `let _ =` 全仓审计、`workflow_runtime` 其余子模块、真实 React Profiler 基准未做。
- 本批不宣称整个 v2.5 或整个项目完成。

## 追溯

- PR #156: base `3859f71`, head `3ca479d`, CI run `50716285324` 四项 SUCCESS；merge `62fda5091d1f81e02623c35c6db433b8275ddb22`。
