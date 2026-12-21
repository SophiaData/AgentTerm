# v2.5 第四批 Part 2 交接

负责人 `agentterm-dev`，分支 `feat/v2.5-batch4-task-commands`，基线 `2ac48077a2235ef9c10926b4a6393c3a63a6cee7`。本批只涉及 ACP 内部可见性、工作台队列测试和 Tauri 任务命令模块。

[Draft PR #158](https://github.com/SophiaData/AgentTerm/pull/158) 的源码 head 为 `db17c4f23b42e42262459d4161105ca3d5e0de23`。交接文档单独提交，包含本文的最终 head 与对应检查见 [PR 检查页](https://github.com/SophiaData/AgentTerm/pull/158/checks) 和 PR 正文。

## PR #157 后续收口

1. 全仓引用只出现在 ACP 状态模块的 `next_message_seq`、`record_timeline`、`remove_timeline`、`evict_oldest_message_if_full` 改为私有。
2. `AcpWriter` 的 `tx` 和 `closed` 改为私有。仅测试编译 `from_channel`，保留原同步通道容量和初始未关闭状态。
3. 三处测试用 `AcpWriter::from_channel(tx)`，通过父模块取得 `json!`，取消重复导入。
4. 用 `vi.importActual` 读取真实的 TaskCard 和 QueueList，检查两者自身的 React memo 标记，避免计数包装掩盖回归。
5. 使用 `fireEvent.click` 并核对预留的第一条 IPC。补测确认取消时携带任务及请求 ID 和版本 11，同一次挂载刷新账本版本 7 → 8 后按版本 8 预留。

新增工作台用例如下。

- `checks the actual TaskCard and QueueList exports for memoization`
- `cancels the confirmed queue item with its identifiers and ledger revision`
- `promotes with the refreshed revision without remounting the workbench`

## 命令模块与等价性

`mod` 统一导出原类型和命令宏，`model` 定义 IPC 数据结构，`state` 保管账本、文档快照及恢复逻辑，`queue` 负责排队和预留。`commands` 保留 Tauri 入口，`tests` 以 `#[cfg(test)] mod tests;` 直接挂载，维持 `task_commands::tests` 全名。

基线单文件 1,967 行，拆分后六个文件共 1,993 行。以下行数含空行，0 表示该路径在对应版本不存在。

| 文件                                      | 基线 | 本批 |
| ----------------------------------------- | ---: | ---: |
| `src-tauri/src/task_commands.rs`          | 1967 |    0 |
| `src-tauri/src/acp/state.rs`              |  342 |  342 |
| `src-tauri/src/acp/tests.rs`              |  780 |  769 |
| `src-tauri/src/acp/writer.rs`             |   47 |   55 |
| `src/taskWorkbench.memo.test.tsx`         |  138 |  195 |
| `src-tauri/src/task_commands/mod.rs`      |    0 |   13 |
| `src-tauri/src/task_commands/model.rs`    |    0 |   68 |
| `src-tauri/src/task_commands/state.rs`    |    0 |  531 |
| `src-tauri/src/task_commands/queue.rs`    |    0 |  161 |
| `src-tauri/src/task_commands/commands.rs` |    0 |  426 |
| `src-tauri/src/task_commands/tests.rs`    |    0 |  794 |
| `docs/handoffs/task-28.md`                |    0 |   56 |

按函数名和结构体名排序比对源码，纳入属性、签名和完整主体。排除模块导入、外层 `impl` 与测试模块包装，去掉新增 `pub(super)` 并统一缩进。仅 `backend_cannot_be_rebound_by_another_window` 中一行因 rustfmt 合并换行。

逐项比对两个版本的 72 个函数（含 25 个测试）、8 个结构体、0 个枚举和 1 个局部常量。忽略新增的 `pub(super)`、测试模块缩进和一处换行后，函数与结构体差异为 0。22 个 Tauri 命令连同属性、参数和返回类型逐字一致，64 个属性及 3 处 `assess_recovery` 调用均保留。

实际注册列表与命令名双向差集为空。两个 `#[cfg(test)]` 分别保留在测试辅助方法 `enqueue` 和测试模块上。`CHECKER_VERSION` 的值保持原样。未调整账本锁、恢复条件、执行顺序、序列化或 IPC 参数。

## 验证和边界

[GitHub Actions 50754325748](https://github.com/SophiaData/AgentTerm/actions/runs/50754325748) 覆盖上述源码 head。`changes`、`frontend`、`rust-windows`、`quality (macos-latest)` 均为 SUCCESS。

前端 49 个测试文件、459 个用例通过，其中工作台 memo 文件 5 个用例通过。Windows 和 macOS 各通过 25 个 `task_commands::tests` 用例及 10 个 `acp::tests` 用例，另各有 1 个 ACP 子进程夹具标为 ignored。

本地只读源码与 Git 差异，编辑并使用已有工具排版，进行文本和符号统计。未在本地安装依赖、运行构建、测试或 clippy，未创建构建或依赖缓存。实施者已自审，独立复审待安排。未做真实桌面 CLI 手工验收。

后续保留 `src/acp/AcpComposer.tsx`（797 行）、`src/App.tsx`（1,856 行）、Rust `let _ =` 审计、`workflow_runtime` 其余模块与 React Profiler 基准。本批不合并、不发布。
