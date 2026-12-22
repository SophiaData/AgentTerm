# PR-1 底线止血：异步命令、流式合帧、终端插件与附件粘贴（任务 40）

负责人 `lead`（本轮未启用子代理）。分支 `feat/p0-async-io-and-60fps-terminal`，基线 `main` `a5529d1`（PR #171 merge）。Draft PR [#172](https://github.com/SophiaData/AgentTerm/pull/172)。按总指令本轮只推进 PR-1，PR-2/PR-3 与真机 React Profiler 采样未开始。独立三路复审（5 高 / 8 中 / 6 低）后已在本分支补齐「复审修复（第二轮）」。

## 本批改动

- 后端异步化：`src-tauri/src/worktree.rs` 的 10 个 `worktree_*` 命令与 `src-tauri/src/daemon_client.rs` 的 `daemon_status` / `daemon_start` / `daemon_stop` / `daemon_rpc` 改为 `async fn`，阻塞子进程 / TCP 工作进入 `tauri::async_runtime::spawn_blocking`。
- 超时：git 30 秒，`git push` 与 `gh pr create` 120 秒（超时 kill，读出线程以非阻塞方式收尾，中文错误）；daemon TCP connect 2 秒、读和写各 3 秒，超时返回中文错误。`run_command` 新增可传超时的内部版本，原签名不变。
- PTY：`pump_reader` 更新缓冲区后先释放 `buffer.lock()` 再调用 sink；读线程新增 16 ms 合帧发射线程（每窗口最多 1 条、携带最新 `end_offset`），读线程结束后先 join 发射线程再置 `read_done`。`find_escape_end` 改为感知 OSC 终止符（BEL / ESC `\`），避免裁剪时把 OSC 载荷当普通文本截断；`WinJob::attach` 失败（PTY 与 ACP）改为 `eprintln!` 告警。
- ACP：快照经 `AcpSnapshotEmitter` / `coalesce_acp_snapshots`（60 ms 窗口内只送最新帧，`phase` / `busy` / `pending_permission` 变化立即发送，队列关闭时冲刷最新帧）；`AcpState` 用 `active_stream_chars` 计数替代每 chunk 全量 `chars().count()`（清空 `active_stream` 时归零）；`AcpWriter` 写线程在 `closed` 置位后继续排空已入队帧（含 `session/close`）；`terminate()` 杀进程前 `block_and_flush(250 ms)` 等待已入队帧真正 flush；`on_exit` 先 `finish()`（关闭 sender 并 join 发射线程）再 emit `session-exit-*`；`acp_snapshot` 单条过期 / 冲突权限回包记录日志、不再用 `?` 中断；新增 daemon `session/unregister` RPC，退出注销移到后台线程；`register_live_session` 的 `projectId` 从误传的 `worktree_id` 改为 `project_path`。
- 终端：`terminal.write` 按 `requestAnimationFrame` 合帧一次写；删除 `.xterm-viewport` / `.xterm-scrollable-element` 的 `scrollTop` 强制赋值与多余 `terminal.refresh`，只用 xterm 原生 `scrollToBottom()`。加载 `@xterm/addon-webgl`（`onContextLoss` 时 dispose 回退 DOM）、`@xterm/addon-unicode11`（`activeVersion = "11"`）、`@xterm/addon-web-links`、`@xterm/addon-search`（Ctrl/Cmd+F 搜索栏，Enter / Shift+Enter 与按钮走 `findNext` / `findPrevious`，Esc 关闭并 `clearDecorations`）。四个 addon 的精确版本与 integrity 已在 `package.json` / `pnpm-lock.yaml` 锁定。
- Issue #126：新增 `src-tauri/src/terminal_clipboard.rs`（`png` 0.18.1 为锁内依赖；Windows `CF_HDROP` 读剪贴板文件列表、macOS `osascript`、剪贴板 RGBA → 临时 PNG、拖入文件落盘）与 `src/terminal/terminalPaths.ts`（Windows / UNC 双引号、POSIX 单引号转义）。`terminalClipboard.ts` 在剪贴板无文本时走附件：文件列表 → 路径、剪贴板图片 → 临时 PNG 路径，粘贴并给出提示；`TerminalView` 的 `onDrop` 把 HTML5 拖入文件落盘后粘贴路径。保持 `dragDropEnabled: false`，不影响 ACP 输入框既有 HTML5 拖图链路。
- 文档：`docs/tasks.md`（过期横幅改为 `main` `a5529d1` 基线、PR-1 状态行与唯一下一项）、`CHANGELOG.md`、`README.md` 与本文。

## 复审修复（第二轮）

- ACP 退出屏障：`AcpWriter::block_and_flush(timeout)`（在途帧计数 + flush 通知）在 `terminate()` 杀子进程前等待已入队的 `session/close` 写入 stdin（250 ms 预算，超时 `eprintln!` 告警）；`AcpSnapshotEmitter::finish()` 关闭快照队列并 join 发射线程，`on_exit` 在 emit `session-exit-*` 之前调用它，保证终态快照严格先于退出事件。
- 退出顺序：ACP 与 PTY 都先 emit `session-exit-*`、`revoke_session`（撤销 MCP token），再把 `unregister_live_session` 放到后台线程，退出不再被 daemon RPC 阻塞。
- 子进程超时：`worktree.rs` 的 `output_with_timeout` 在 Unix 把子进程放入独立进程组并在超时时 `kill(-pgid)`；Windows 把子进程加入 `WinJob`，超时 `TerminateJobObject` 整棵树，避免 git 助手等孙子进程泄漏。
- 安全外链：新增 `src-tauri/src/external_links.rs` 的 `open_external_link` 命令，只接受 host 非空、无空白 / 控制字符 / 引号的 `http://` / `https://` URL，按平台调用 `rundll32 url.dll,FileProtocolHandler` / `/usr/bin/open` / `xdg-open`；`WebLinksAddon((event, uri) => { event.preventDefault(); invoke("open_external_link", { url: uri }) })` 不再让 addon 自己打开窗口。该命令是应用自有 `invoke` 命令，不新增 capability / plugin。
- 终端拖拽与提示：`handleDrop` 在 `file.arrayBuffer()` 之前拦截空文件（0 字节）与超过 64 MB 的文件，逐文件计数并在提示里给出失败数量；每个 `await` 后校验视图代际（切换会话 / 连接或卸载后丢弃结果）。成功提示独立为 `clipboardNotice`（`role="status"`），错误仍为 `clipboardProblem`（`role="alert"`），各自 6 秒自动消失。
- 搜索与输出：Ctrl/Cmd+F 与搜索框 Enter / Esc 都检查 `isComposing`；`SearchAddon` 加载失败时 Ctrl/Cmd+F 不打开搜索栏；`pendingOutput` 上限 2 M 字符（保留最新），`document.visibilityState === "hidden"` 时立即 flush 而不等 rAF。
- Windows 引号（`src/terminal/terminalPaths.ts`）：去掉尾部 `\`（驱动器根 `C:\` 保留为 `C:\\`），引号前反斜杠按 argv 规则加倍，含 `$` / 反引号 / `%` 的路径（且不含单引号）改用单引号，匹配 Codex 对 Windows 路径的字面解析。
- 其它：`find_escape_end` 与裁剪用的 OSC 扫描上限由 256 字节放宽到 8 KiB；`terminal_clipboard.rs` 在启动与每次写入前清理 `agentterm-paste-*` 中修改时间超过 24 小时的临时文件，Unix 目录权限 0o700，macOS `osascript` 3 秒超时；daemon connect 超时同时匹配 `WouldBlock`，`daemon_pairing_link` 改为 `async` + `spawn_blocking`；`acp/state.rs` 两处清空 `active_stream` 时同步 `active_stream_chars = 0`。
- 复审新增单测：`acp/tests.rs`（`block_and_flush` 等到 close 帧写入 sink；`terminate()` 先把 `session/close` 刷到 sink 再杀子进程）；`sessions/mod.rs`（控制态穿越窗口立即发、`AcpSnapshotEmitter.finish()` 的终态快照先于 `session-exit` 记录、断连时冲刷最新快照）；`external_links.rs`（只放行 http/https，拒绝 javascript/file/ftp/空白/引号/畸形）；`terminal_clipboard.rs`（24 小时旧文件被清理）；`terminalPaths.test.ts`（尾部 `\`、驱动器根、UNC、内嵌引号与反斜杠、`$` / 反引号 / `%`）；`TerminalView.test.tsx`（WebLinks handler 走命令并 `preventDefault`、SearchAddon 不可用时不开搜索栏、Ctrl+F 与搜索框 Enter/Esc 的 IME 守卫、拖拽空 / 超大 / 混合失败计数与 `role=status`、WebGL `onContextLoss` 置回调 dispose、`document.hidden` 立即 flush）。

## 验证

- GitHub Actions run [50964956472](https://github.com/SophiaData/AgentTerm/actions/runs/50964956472)（提交 `2b4ed0e`）四项全绿：`changes`、`frontend`、`rust-windows`、`quality (macos-latest)` 全部 SUCCESS。
  - `frontend`：`pnpm check:frontend` 通过（contract tests、prettier `format:check`、release config、eslint、typecheck、`vitest run` 58 个测试文件 558 个测试通过、`pnpm build`）。
  - `rust-windows`：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 通过；563 passed、6 ignored、0 failed。
  - `quality (macos-latest)`：同一 Rust 质量门通过；569 passed、6 ignored、0 failed。
- 新增 / 改写的单测：`terminalPaths.test.ts`（Windows / UNC 双引号、POSIX 单引号、多路径拼接）；`terminalClipboard.test.ts`（剪贴板图片路径、多文件路径、无附件失败）；`TerminalView.test.tsx`（四个 addon 加载、rAF 写入合帧、Ctrl+F 搜索 findNext / findPrevious / Esc、只用原生 scrollToBottom 不碰 DOM 与 refresh）；`worktree.rs`（超时 kill 中文错误、正常命令输出）；`daemon_client.rs`（超时错误文案）；`sessions/mod.rs`（输出 16 ms 合帧、ACP 60 ms 最新快照、OSC BEL / ST 裁剪）；`acp/tests.rs`（closed 后仍 flush 队列中的 close 帧）；`terminal_clipboard.rs`（扩展名清洗、拖入文件落盘、PNG 头与像素校验）。
- 复审修复后 run [50989374383](https://github.com/SophiaData/AgentTerm/actions/runs/50989374383)（提交 `185bb67`）四项全绿：`changes`、`frontend`、`rust-windows`、`quality (macos-latest)` 全部 SUCCESS。
  - `frontend`：58 个测试文件 / 570 个测试通过（上一轮 558，新增 12 个），prettier、eslint、typecheck、build 均通过。
  - `rust-windows`：fmt、clippy `-D warnings`、`cargo test --workspace` 通过；571 passed / 6 ignored / 0 failed（上一轮 563 passed）。
  - `quality (macos-latest)`：同一 Rust 质量门通过；577 passed / 6 ignored / 0 failed（上一轮 569 passed）。

## 未验证 / 边界

- 按零本地缓存约束，所有编译、测试、lint、fmt 均只在 GitHub Actions 完成；本机未运行 cargo / pnpm / tsc / vitest。
- 未做真实桌面验收：WebGL 上下文丢失降级、Ctrl/Cmd+F 搜索、Windows / macOS 剪贴板文件列表与截图、HTML5 拖入、Codex CLI 是否识别粘贴的引号路径临时文件。单测只证明组件接线、路径转义与字节落盘逻辑；macOS 的 `osascript` 剪贴板读取未在真机自测。
- 剪贴板图片与拖入文件会复制为 `%TEMP%/agentterm-paste` 下的临时副本；启动与每次写入前清理修改时间超过 24 小时的旧文件（24 小时内的副本仍在）；粘贴路径与该副本对应，而非原始文件位置。
- 未真机点击验证系统浏览器打开外链（`rundll32` / `open` / `xdg-open`）、`document.hidden` 下的 flush 行为或 WebView 对 64 MB 上限附近拖入文件的真实内存表现。
