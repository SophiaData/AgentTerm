# Task 82：恢复 macOS arm64 GitHub Actions 产品验收

- 负责人：高廷凯 / 任务 82 执行代理
- 工作树：任务 82 独立 worktree（文档不记录本机绝对路径）
- 分支：`fix/task82-macos-quality-20270101`
- 基线：`origin/main` `ca1d7ee4105cf770eab43583eb58fbd69ea0e391`
- 状态：[PR #266](https://github.com/SophiaData/AgentTerm/pull/266) 已合入 `main`（merge `8f02e5d8ce43e3990723a857000063d6827d7a1d`，最终 head `8be844c7bf11bac4921bb1bbc2ced33fe33bb520`），未发布。代码验证证据仍绑定精确代码 head `56939529bfa92cd0ce7f8719e62baf105848558b`，文档回填提交不改变该 CI 证据。
- 修改范围：`src-tauri/src/sessions/mod.rs`、`src-tauri/src/sessions/daemon_adapter.rs`、`src-tauri/src/sessions/daemon_checkpoint.rs`、`src-tauri/src/worktree.rs`、`crates/agenttermd/src/background_pty.rs`、`scripts/check-mobile-https.py`、任务 82 交接与任务/测试/更新日志/README 索引。
- 边界：不降低 Clippy、Rust 测试、路径安全、进程树停止确认或 TLS 校验强度。不合并、不发布、不生成正式 Release，也不在代码提交中修改 GitHub 仓库变量。
- 验证状态：本机不执行测试、构建、lint、格式、类型检查、安装、打包或 `git diff --check`。完整验证使用独立 PR 精确代码 head 的 GitHub Actions。仓库变量 `PAUSE_MACOS_QUALITY=false` 由主审另行恢复，不属于本 PR 的代码提交。
- 证据权威：本文件是任务 82 根因、修改边界、精确 head、CI 证据与发布边界的唯一仓库权威；`docs/tasks.md`、`docs/testing.md` 与任务日志只保留摘要并链接本文件。

## 问题

恢复 macOS arm64 GitHub Actions 产品验收后，精确代码 head 依次暴露出以下确定性阻塞：

1. macOS Clippy 将 `session_recovery_gate` 的平台分支末尾 `return` 判为 `needless_return`。
2. macOS 的 `/var` 是 `/private/var` 的系统别名，测试临时目录交给生产“祖先不得为符号链接”的失败关闭校验时被拒绝。直接对 `std::env::temp_dir()` 做 `canonicalize()` 又会在 Windows 产生 `\\?\` verbatim 前缀，随后传给 `git worktree` 时被误判成前缀错误。
3. `daemon_adapter` 的测试夹具使用 Windows 风格绝对路径，macOS 在 `validate_sessions` 中拒绝非宿主机绝对路径。
4. 真实后台 PTY E2E 停止进程树时，macOS 对只剩未回收僵尸进程的进程组执行 `kill(-pgid, 0)` 返回 `EPERM`。原实现将其当作状态未知，令 `STOP_UNCONFIRMED` 直接失败。
5. macOS 系统 `openssl` 为 LibreSSL，`openssl req -addext` 不可靠写入 CA 扩展，导致临时 CA 缺少 CA 约束、签发用途和主体键标识。Python 严格 TLS 栈因此对本地测试服务报 `unable to get local issuer certificate`。

## 最小修复

1. `0e91aaa` 移除 `session_recovery_gate` 的 `#[cfg(not(windows))]` 分支末尾多余 `return`，返回值与“当前平台无法证明旧进程已退出”的失败关闭语义保持不变。
2. `8fbd603` 与 `9ccaca1` 在 Unix 测试夹具中先规范化系统临时目录，解析 macOS `/var` 别名；Windows 保留普通绝对路径，避免 `\\?\` 前缀进入 `git worktree`。生产路径符号链接/重解析点校验和既有负向测试均未放宽。
3. `6b3c099` 将 `start_request` 测试夹具改为宿主机平台相关的绝对路径。非 Windows 使用 `/tmp/AgentTerm`，Windows 使用原有盘符路径。生产 `validate_sessions` 约束未改。
4. `c92d97a` 在 `background_pty.rs` 的 Unix 进程组探测中把 `EPERM` 解释为“进程组仍存在”，继续轮询直到 `ESRCH` 或 10 秒确认超时。初次 `SIGKILL` 失败、未知错误、根进程状态读取失败和超时仍失败关闭，`STOP_UNCONFIRMED` 的会话保留、禁止重复停止/输入/缩放语义未变。
5. `5693952` 将临时 CA 扩展从 `openssl req -addext` 改为显式 OpenSSL 配置文件的 `[v3_ca]` 段，写入 `basicConstraints=critical,CA:TRUE`、`keyUsage=critical,keyCertSign,cRLSign` 和 `subjectKeyIdentifier=hash`。服务器证书继续包含 `DNS:localhost` SAN 与 CA 主体键标识。Python 继续使用 `ssl.create_default_context(cafile=...)` 严格校验证书链和主机名，没有 `CERT_NONE`、关闭主机名校验或跳过 HTTPS。

## 保持不变

- 生产路径不得包含符号链接或 Windows 重解析点的失败关闭校验。
- Windows 与 Unix 进程组停止确认、超时和 `STOP_UNCONFIRMED` 保留语义。
- 真实 CLI 隔离回环、HTTPS 一次性配对、远程执行授权、移动审批、撤销和回执校验强度。
- 不执行删除、合并、发布、npm 发布或正式 Release 创建。

## 验证证据

以下证据全部绑定精确代码 head `56939529bfa92cd0ce7f8719e62baf105848558b`：

- [Project quality run `53166986196`](https://github.com/SophiaData/AgentTerm/actions/runs/53166986196) 全绿：`changes`（job `164640156060`）、`frontend`（job `164640155652`）、`rust-windows`（job `164640155952`）与 `quality (macos-latest)`（job `164640194541`）全部成功，macOS job 实际执行。
- macOS job 的 `Run Rust workspace checks` 通过，`agentterm` lib 为 `634 passed; 0 failed; 8 ignored`，`daemon_process_e2e` 为 `17 passed; 0 failed`，其中 `background_pty_owns_tree_replay_input_stop_confirmation_and_restart_liveness` 明确通过。
- macOS job 的真实 Claude CLI steering/session resume、移动 HTTPS 控制面验收全部通过。日志输出 `HTTPS: two isolated daemons, one admitted worker, reconnect verified, replay denied` 与 `Mobile HTTPS: verified TLS, bundled page, scoped approval, receipt and revocation`。
- 同 head 的仅 macOS [Build packages run `53168771521`](https://github.com/SophiaData/AgentTerm/actions/runs/53168771521) 通过并上传 `darwin-aarch64-dmg`（7,673,976 字节）与 `agentterm-macos-arm64`（294,064 字节）产物。
- 打包 run 中 `desktop (macos-latest)`（job `164645817167`）成功完成 arm64 daemon、桌面包、内置 daemon、真实 macOS CLI PTY 清理与文件预览验收。日志明确记录 `HTTPS: two isolated daemons...`、`Mobile HTTPS: verified TLS...`、`WKWebView: rendered both bundled PDF pages and released the worker`、`Desktop started its bundled daemon` 与 `No surviving bundled daemon after native desktop exit`。
- 同 run 的 `tui (macos-latest)`（job `164645817613`）成功。Windows、`windows-codex-reference`、`windows-data-workbench`、`publish-npm` 与 `publish-prerelease` 均按参数跳过，没有发布或生成正式 Release。

## 发布边界

- 已验证范围是 GitHub Actions 隔离 macOS arm64 runner 上的未签名预览包构建与产品验收。
- 真实 Apple Silicon 用户设备、Developer ID 签名、公证、正式安装/升级和真实移动设备仍未验收。
- PR #266 已合入 `main`（merge `8f02e5d8ce43e3990723a857000063d6827d7a1d`，最终 head `8be844c7bf11bac4921bb1bbc2ced33fe33bb520`），未发布；正式发布和仓库变量仍不在任务 82 的自动化写入范围。
