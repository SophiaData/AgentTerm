# PR-1 底线止血：异步命令、流式合帧、终端插件与附件粘贴（任务 40）

负责人 `lead`（本轮未启用子代理）。分支 `feat/p0-async-io-and-60fps-terminal`，基线 `main` `a5529d1`（PR #171 merge）。Draft PR [#172](https://github.com/SophiaData/AgentTerm/pull/172)。按总指令本轮只推进 PR-1，PR-2/PR-3 与真机 React Profiler 采样未开始。

## 本批改动

- 后端异步化：`src-tauri/src/worktree.rs` 的 10 个 `worktree_*` 命令与 `src-tauri/src/daemon_client.rs` 的 `daemon_status` / `daemon_start` / `daemon_stop` / `daemon_rpc` 改为 `async fn`，阻塞子进程 / TCP 工作进入 `tauri::async_runtime::spawn_blocking`。
- 超时：git 30 秒，`git push` 与 `gh pr create` 120 秒（超时 kill，读出线程以非阻塞方式收尾，中文错误）；daemon TCP connect 2 秒、读和写各 3 秒，超时返回中文错误。`run_command` 新增可传超时的内部版本，原签名不变。
- PTY：`pump_reader` 更新缓冲区后先释放 `buffer.lock()` 再调用 sink；读线程新增 16 ms 合帧发射线程（每窗口最多 1 条、携带最新 `end_offset`），读线程结束后先 join 发射线程再置 `read_done`。`find_escape_end` 改为感知 OSC 终止符（BEL / ESC `\`），避免裁剪时把 OSC 载荷当普通文本截断；`WinJob::attach` 失败（PTY 与 ACP）改为 `eprintln!` 告警。
- ACP：快照经 60 ms `coalesce_latest` 发射线程只送最新；`AcpState` 维护 `active_stream_chars` 计数替代每个 chunk 的 `chars().count()` 全量扫描；`AcpWriter` 的写线程在 `closed` 置位后继续排空已排队的帧（含 `session/close`），`write_queued_lines` 抽出为可测函数；`acp_snapshot` 里单条过期 / 冲突权限回包记录日志、不再用 `?` 中断；新增 daemon `session/unregister` RPC，PTY watcher 与 ACP `on_exit` 退出时注销；`register_live_session` 的 `projectId` 从误传的 `worktree_id` 改为 `project_path`。
- 终端：`terminal.write` 按 `requestAnimationFrame` 合帧一次写；删除 `.xterm-viewport` / `.xterm-scrollable-element` 的 `scrollTop` 强制赋值与多余 `terminal.refresh`，只用 xterm 原生 `scrollToBottom()`。加载 `@xterm/addon-webgl`（`onContextLoss` 时 dispose 回退 DOM）、`@xterm/addon-unicode11`（`activeVersion = "11"`）、`@xterm/addon-web-links`、`@xterm/addon-search`（Ctrl/Cmd+F 搜索栏，Enter / Shift+Enter 与按钮走 `findNext` / `findPrevious`，Esc 关闭并 `clearDecorations`）。四个 addon 的精确版本与 integrity 已在 `package.json` / `pnpm-lock.yaml` 锁定。
- Issue #126：新增 `src-tauri/src/terminal_clipboard.rs`（`png` 0.18.1 为锁内依赖；Windows `CF_HDROP` 读剪贴板文件列表、macOS `osascript`、剪贴板 RGBA → 临时 PNG、拖入文件落盘）与 `src/terminal/terminalPaths.ts`（Windows / UNC 双引号、POSIX 单引号转义）。`terminalClipboard.ts` 在剪贴板无文本时走附件：文件列表 → 路径、剪贴板图片 → 临时 PNG 路径，粘贴并给出提示；`TerminalView` 的 `onDrop` 把 HTML5 拖入文件落盘后粘贴路径。保持 `dragDropEnabled: false`，不影响 ACP 输入框既有 HTML5 拖图链路。
- 文档：`docs/tasks.md`（过期横幅改为 `main` `a5529d1` 基线、PR-1 状态行与唯一下一项）、`CHANGELOG.md`、`README.md` 与本文。

## 验证

- GitHub Actions run [50964956472](https://github.com/SophiaData/AgentTerm/actions/runs/50964956472)（提交 `2b4ed0e`）四项全绿：`changes`、`frontend`、`rust-windows`、`quality (macos-latest)` 全部 SUCCESS。
  - `frontend`：`pnpm check:frontend` 通过（contract tests、prettier `format:check`、release config、eslint、typecheck、`vitest run` 58 个测试文件 558 个测试通过、`pnpm build`）。
  - `rust-windows`：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 通过；563 passed、6 ignored、0 failed。
  - `quality (macos-latest)`：同一 Rust 质量门通过；569 passed、6 ignored、0 failed。
- 新增 / 改写的单测：`terminalPaths.test.ts`（Windows / UNC 双引号、POSIX 单引号、多路径拼接）；`terminalClipboard.test.ts`（剪贴板图片路径、多文件路径、无附件失败）；`TerminalView.test.tsx`（四个 addon 加载、rAF 写入合帧、Ctrl+F 搜索 findNext / findPrevious / Esc、只用原生 scrollToBottom 不碰 DOM 与 refresh）；`worktree.rs`（超时 kill 中文错误、正常命令输出）；`daemon_client.rs`（超时错误文案）；`sessions/mod.rs`（输出 16 ms 合帧、ACP 60 ms 最新快照、OSC BEL / ST 裁剪）；`acp/tests.rs`（closed 后仍 flush 队列中的 close 帧）；`terminal_clipboard.rs`（扩展名清洗、拖入文件落盘、PNG 头与像素校验）。

## 未验证 / 边界

- 按零本地缓存约束，所有编译、测试、lint、fmt 均只在 GitHub Actions 完成；本机未运行 cargo / pnpm / tsc / vitest。
- 未做真实桌面验收：WebGL 上下文丢失降级、Ctrl/Cmd+F 搜索、Windows / macOS 剪贴板文件列表与截图、HTML5 拖入、Codex CLI 是否识别粘贴的引号路径临时文件。单测只证明组件接线、路径转义与字节落盘逻辑；macOS 的 `osascript` 剪贴板读取未在真机自测。
- 剪贴板图片与拖入文件会复制为 `%TEMP%/agentterm-paste` 下的临时副本（不自动清理）；粘贴路径与该副本对应，而非原始文件位置。
