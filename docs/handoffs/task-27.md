# v2.5 第四批核心 Part1 交接

## 基线与交付

- Base main: `62fda5091d1f81e02623c35c6db433b8275ddb22`
- Branch: `feat/v2.5-batch4-acp-split`
- Draft PR: #157
- Current head: `eb3736a`
- CI: waiting for the first PR #157 run

## 已完成

- Commit `608158f` 收口 task_relay 导出与 TaskWorkbench draftRef/ledgerRevision 小债。
- `assess_recovery` 保留 `pub(crate)`，因为 `task_commands.rs` 仍有三处生产调用。`resume_recorded_after_recovery` 全仓没有外部调用，因此移除 re-export。
- Commit `159b0fd` 将 `src-tauri/src/acp.rs` 拆为 `src-tauri/src/acp/` 目录模块。
- Commit `eb3736a` 修正拆分文件尾部空行。
- 原 ACP 文件 2638 行。当前目录模块合计 2670 行，其中增加门面和 `use super::*` 模块边界行，原测试块 785 行完整移动到 `acp/tests.rs`。
- 模块边界为 `model.rs`、`writer.rs`、`state.rs`、`session.rs`、`commands.rs`、`process.rs`、`protocol.rs`、`search.rs` 与 `tests.rs`，`mod.rs` 负责声明和 re-export。

## 程序化等价核验摘要

- 以原文件固定职责边界逐段搬运，未重写函数体。
- 原测试块按 785 行核对并完整写入 `acp/tests.rs`。
- 通过 git diff 检查了新增/移动文件的文本差异和无缓存状态。完整编译、测试、跨平台 ABI 与公开符号验证均交给 GitHub Actions，本地没有运行依赖安装、编译或测试。

## 明确未完成项

- `task_commands.rs`、`App.tsx`、`AcpComposer.tsx` 尚未拆分。
- 未完成 Rust `let _ =` 审计与 React Profiler 60fps 基准。
- 两条挂载 `<TaskWorkbench />` 的回归测试尚未新增。
- 本批不宣称整个 v2.5 或项目完成。

## 追溯

- PR #156: base `3859f71`, head `3ca479d`, CI run `50716285324`, 四项 SUCCESS。

