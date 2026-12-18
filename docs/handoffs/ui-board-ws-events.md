# U2 看板 WS 事件驱动交接

- 分支：`codex/ui-board-ws-events`
- 范围：按 [看板与工作区前端对齐决策](../decisions/workspace-board-design-alignment.md) 将看板刷新从轮询升级为 daemon WS 事件驱动。
- 前置：U1 已由 PR #135 合入 `main`。

## 实现

- `agenttermd` 继续在 SQLite 成功变更事务内递增持久化 `board_revision`，并在事务成功后通过既有有界订阅队列广播 `board/changed { revision }`；没有重复实现写路径。
- Tauri 后台线程由 Rust 持有 endpoint 与 Bearer token，带鉴权连接 loopback `/ws`；每次连接或重连先发 `hello`，再向 WebView 发送 `{ resync: true }`，后续只发送 `{ revision }` 的 `board:changed` 事件。
- 断线重连使用 250ms 起、5s 上限的可控指数退避；100ms socket poll 使停止信号能及时中断。窗口关闭沿用托盘隐藏语义，应用真实退出时停止并 join 线程。
- `BoardPanel` 移除 1 秒 `setInterval` 和 30 分钟降级；展开时监听 `board:changed`，卸载时执行 `unlisten`。
- 前端分别记录已应用 revision、正在拉取的 revision 和待补拉 revision：旧/重复通知忽略；拉取、手动刷新或 mutation 期间收到更高 revision 时，在当前请求结束后合并补拉一次；重同步不携带 revision 也触发权威快照拉取。
- 前端不根据事件内容 patch 状态，只调用既有 `board_snapshot`；`snapshotSignature` 与静默加载语义保持。

## 测试与边界

- daemon 测试验证连续成功变更广播 revision 1、2；Tauri 测试用假连接验证断线重连、每次连接的 resync 和 revision 转发；前端测试覆盖事件刷新、旧/重复 revision、进行中补拉、旧静默响应不覆盖较新的手动刷新、重同步和卸载清理。
- 未新增 Rust crate 或 npm 依赖；`tungstenite 0.27` 复用于 Tauri 订阅桥并已更新架构依赖登记。
- 自动化测试、构建和完整质量检查只在 GitHub Actions 执行；不包含 U3 工作流图或 Diff 联动，也不改变项目登记、Worktree 路径校验和写者租约边界。

## 验证

- PR：[PR #136](https://github.com/SophiaData/AgentTerm/pull/136)，已合入 `main`，merge commit `07ce63c`。
- 最终实现提交 `236d502` 的 GitHub Actions run `50308402905` 全绿：`changes` 3 秒、`frontend` 45 秒、`rust-windows` 2 分 08 秒、`quality (macos-latest)` 2 分 42 秒。
- 人工复查通过后由用户授权合并。
