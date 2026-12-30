# 移动审批真实浏览器交互验收（任务 64）

- 状态：脚本、测试入口与文档实现完成；待独立 PR 的 GitHub Actions 验证与主代理精确 head 审查；本任务不自行合并。
- 负责人：DeepSeek Flash 为执行者；主会话负责规划、审查与合并决策。
- 分支与基线：`feat/task64-mobile-browser-20261230`，创建基线 `d9b8b11`，已同步 #245 合入后的 `origin/main`（`18035f2`）；独立工作树 `E:/AgentTerm-task64-mobile-browser-20261230-codex`。
- 修改范围：`scripts/check-mobile-https.py`、新增 `scripts/check-mobile-browser.mjs`、`.github/workflows/quality.yml` 的 Windows HTTPS 步骤，以及 README、CHANGELOG、`docs/testing.md`、`docs/tasks.md`、本交接和任务日志。未改动产品运行时代码、后端协议或打包流程。
- 修改前备份：`backups/task64-mobile-browser-20261230/`，不提交。
- 共享资源：不操作其他工作树、全局配置、真实账号、Cookie、Token、生产系统或 macOS；不启动本机依赖安装、测试、构建、格式、lint 或打包。

## 实现

1. `scripts/check-mobile-https.py` 保持默认和 `--bundled` 路径不变，新增可选 `--browser <playwright-probe-dir>`。原有真实 TLS、双 daemon、一次性配对、审批回执、撤销与随包移动页检查全部保留并在浏览器验收前执行。
2. 新增 `scripts/check-mobile-browser.mjs`，从 `RUNNER_TEMP` 的独立 Playwright 目录加载 `playwright@1.66.1`，以 `390×844`、`isMobile`、`hasTouch` 的无头 Chromium 打开真实 `/?mobile=1#endpoint=...&token=...` 页面；不依赖应用 Tauri IPC 或 mock fetch。
3. 列表呈现后，等待完成一次新的 `acp/permissionList` 刷新且无在途 RPC 后才触发一次动作：允许使用同步双击验证单次提交，拒绝使用单次点击。随后等待请求到达，超时即失败；不在未观察到请求时补点。允许和拒绝分别核对请求中的原始 `sessionId`、`requestId`、`optionId` 与 `expectedRevision`，以及真实后端 `acp/drainPermissionResponses` 回执、待处理列表和状态修订。
4. 桌面 `mobile/pairingRevoke` 后旧审批选项与状态消失，2.5 秒内自动请求计数不变；手动“核对连接”只发一次 `mobile/status` 并收到 401，后端原审批不被提交。响应中断用例经 `route.fetch()` 让真实后端处理一次 `acp/permissionRespond` 后再中断浏览器收到的响应，断言页面显示“审批结果待核实…请勿重复提交”、后端恰好一条原始修订回执、自动轮询不重发，手动核对只刷新状态与列表。
5. 管理员令牌与配对链接只保存在临时进程内存中：管理员令牌经 stdin 传入 Node，页面文本与 DOM 断言不含令牌、配对链接或 `Bearer `；Node 与 Python 对子进程错误输出再次脱敏完整配对链接、`token=`、`Bearer` 和临时管理员令牌。全部证书、会话、审批和回执均为临时 daemon 内的合成夹具。
6. `.github/workflows/quality.yml` 的 `rust-windows` 在现有 HTTPS 步骤中于 `RUNNER_TEMP` 安装 `playwright@1.66.1` 与 Chromium，并在 Windows Git Bash 用 `cygpath -w` 规范化探测目录后传入 `--browser`。默认 HTTPS 检查、`packages.yml` 的随包检查与其他无 `--browser` 调用保持不变。

## 验证范围

- 待 GitHub Actions：`Project quality` 的 `frontend`（类型、lint、格式、Vitest、构建、PDF 浏览器检查）与 `rust-windows`（Rust 检查、真实 CLI、HTTPS、新增移动浏览器验收、前端 artifact）。macOS 保持暂停。
- 本机未运行测试、构建、lint、格式、检查、安装或打包；独立 PR 与最终 CI 结果待补记。沉淀：无。
