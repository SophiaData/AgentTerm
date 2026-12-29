# AgentTerm

AgentTerm 是一个本地优先的桌面 Agent 会话工作台。它把 Claude Code、Codex
和 Agy 放进统一的项目、标签页和文件工作区，并让 Agent 在对话中创建可管理、
可定时执行的本地任务。

当前版本是**公开测试版**。Windows x64 已有可安装包；macOS Apple Silicon
仍是构建预览，当前发布页未提供经过同等强度真机验收的 macOS 安装包。安装包未签名或公证，
Windows 首次运行时可能出现 SmartScreen 提示。
截至 2026-12-29，Windows NSIS 安装态的桌面启动、daemon、移动资源、数据工作台、
真实 CLI 回环、会话恢复和运行中资源采样已由 GitHub Actions 验证。macOS 验证按当前项目安排暂停。

[下载最新测试版](https://github.com/SophiaData/AgentTerm/releases) ·
[查看当前开发状态](docs/tasks.md) ·
[参与贡献](CONTRIBUTING.md) ·
[安全说明](SECURITY.md)

![AgentTerm 项目与会话工作区](docs/images/agentterm-agents.png)

## 现在能做什么

| 已支持                                                     | 尚未支持                              |
| ---------------------------------------------------------- | ------------------------------------- |
| Windows x64 安装与更新检查、NSIS 安装态验收                | 外部 Windows Terminal 会话接管        |
| 同一窗口保留多个 Claude Code / Codex / Agy 会话            | 把任意 CLI 原生对话断点恢复为同一进程 |
| 项目文件树、只读文本预览和资源管理器入口                   | 文件编辑、删除、重命名                |
| WebView 重载或窗口恢复后对账存活 PTY                       | macOS 原生实机验收、签名和公证        |
| Agent 通过会话工具创建定时任务，工作台管理、暂停和立即运行 | 任意 `.cmd` / `.bat` 静默调度         |
| 单主任务账本、恢复核实和完成后显式释放                     | 通用持久任务队列和外部生产作业撤销    |
| 只读数据任务、建模草稿、任务回执和移动审批流程             | 真实业务系统写入和实际移动设备验收    |
| Windows 安装态资源采样和 data workbench 验收               | 长时资源预算和 macOS 同等验收         |

![AgentTerm 三栏工作区](docs/images/agentterm-workspace.png)

终端内可用 Ctrl/Cmd+F 搜索输出；截屏或复制文件后在终端粘贴、或把文件拖入终端时，会把转义后的临时文件路径送进 CLI（Codex CLI 可据此读取附件）。

工作台「外部 Codex 会话」可在向已加载真实 app-server 的活跃轮次追加指令后，按原项目、会话和轮次只读核对原轮次状态；查询不会重发指令、启动新会话或任务，也不读取原文或日志，不能确认追加指令已执行或任务已交付。没有安全连接时会给出可操作说明。

工作台 ACP 权限栏的 `Alt+Y` / `Alt+N` 只发送由 Rust 后端再次校验的一次性动作：批准只接受唯一且显式标注 `allow_once` 的选项，条件不满足时不发送批准并保留待批请求，由用户人工核对；拒绝只接受唯一 `reject_once`，缺失、未知、重复或存在歧义时发送取消，不会悄悄永久拒绝。每个待批请求在 AgentTerm 内使用独立且稳定的不透明请求 ID，原始 JSON-RPC ID 只在 Rust 写回 CLI，因此复用同一原始 ID 的过期手机或桌面回执无法命中新请求。按钮会按结构化 `kind` 补全「单次允许/单次拒绝/持续允许/持续拒绝」动作语义，避免 CLI 文案误导。`allow_always` / `reject_always` 等长期选项会明确标注「范围由 CLI 管理」，人工点击后仍须在 Rust 原生确认框中核对项目、会话、当前操作、`tool_call_id` 与真实选项类型；取消不会发送结果，确认时会再次核对同一待批请求代次。

上述 ACP 受监督审批已由 [PR #225](https://github.com/SophiaData/AgentTerm/pull/225) 合入主线（`9ecc0a6`）。Windows 安装态新增的 Claude 待批期间跨会话输入隔离检查待 [PR #226](https://github.com/SophiaData/AgentTerm/pull/226) 的 GitHub Actions 验证，结果以对应 PR 为准。

## 安装

系统要求：

- Windows 10/11 x64，已安装 WebView2；
- 需要使用的 CLI 已安装、按原生方式配置可用，沿用已有登录或服务配置：Claude Code、Codex 或 Agy；
- 从 Release 的 **Assets** 下载文件名以 `windows-x64-setup.exe` 结尾的安装包。

Windows x64（Node.js 22+）也可以通过 npm 安装桌面版：

```bash
npm install -g agentterm@next
agentterm
```

npm 包内置桌面程序、daemon 和移动页面资源。当前发布版本可在 [npm](https://www.npmjs.com/package/agentterm) 查看。

macOS 预览包要求 Apple Silicon；当前测试版不提供 Intel Mac 包。
当前发布页的可下载安装资产为 Windows x64。macOS 测试按项目安排暂停。

![AgentTerm 项目文件浏览](docs/images/agentterm-files.png)

AgentTerm 不读取或复制 CLI 账号凭据。Claude Code、Codex、Agy
继续使用本机各自的原生配置、登录状态和权限策略，定时任务也不会替 Agent
自动批准权限。

## 受控 CLI

`agentterm` 通过当前用户受保护的 daemon endpoint 和 Bearer token 连接本机
`agenttermd`。它只提供 capability 声明的看板和工作流操作；工作流变更必须绑定
`project`、`task`、`worktree`、`session` 与预期 `revision`。CLI 不执行任意 shell，
也不会在输出或错误中打印 token。

```bash
agentterm status
agentterm capabilities
agentterm board snapshot
agentterm workflow snapshot \
  --project <project-id> --task <task-id> \
  --worktree <worktree-id> --session <session-id>
```

`workflow upsert` 接收受校验的 JSON 图定义；`workflow advance` 只允许沿已保存、
已授权且满足人工放行条件的边推进。过期 revision、跨项目绑定和未声明 capability
都会以非零状态退出，并返回可读错误。

## 常用工作路径

1. 添加本地项目后，在工作区打开 Claude Code、Codex 或 Agy 会话。会话、项目和文件预览在同一窗口管理，应用只使用各 CLI 已有的本机登录状态。
2. 通过任务面板导入或创建任务，先查看来源身份、项目绑定、计划和当前运行证据。需要继续暂停或中断的运行时，只有在 Worktree 版本、分支和租约核对通过后才显示恢复入口。
3. 只读数据任务会保留原作业号、查询摘要和文件产物。待核实结果可以按原作业号续查，建模任务生成设计、字段清单、调度和 DDL/DML 草稿，生产写入仍需人工在目标系统中完成。
4. 看板中的分配、依赖、审批、移动回执、Git 变更和知识候选都按任务版本保存。受管代码交付要求复核结果完整，超限、读取中断或结构化事件损坏会进入返工。高风险操作需要人工确认，任务完成后才释放占用。

## 本地开发

需要 Node.js 22.22.2+、pnpm、Rust 1.90+、Python 3，以及对应平台的 Tauri
系统依赖。

```bash
pnpm install
pnpm dev:app
```

应用交付候选需通过质量门（阶段性保存规则见开发手册）：

```bash
pnpm check
```

完整测试和打包优先由 GitHub Actions 执行；当前 Windows 质量门、桌面打包和安装态
验收使用独立 job，macOS 工作流按项目安排暂停。项目结构、存储边界和原生验收
记录按问题从 [项目索引](PROJECT_INDEX.md) 定位。上述命令是使用说明，
不构成执行授权，也不表示本轮已运行。

Windows 安装态验收在隔离的 GitHub runner 上启动真实 Claude Code 与 Codex，连接本地
回环模型。Claude 在同一会话中按 Enter 批准第一项写入；第二次 Write 待批期间真实新建
第二会话并提交独立文件引用，核对只有第二会话收到自己的 Enter、上下文与工具回执，
未批准或拒绝第一会话的待批请求，再切回第一会话核对选中与焦点后按 Esc 拒绝原工具 ID、
保留批准与拒绝回执并继续输入，随后验证既有切换、关闭第二会话和桌面重启续接。Codex 从临时项目连续引用两份文件，核对 Enter 前未提交、Enter 后送达
正确路径，以及原会话保留首轮输入和首轮回复后接收第二轮。退出并重启桌面后，验收会
核对恢复快照中的明确 `cliSessionId`、原生 `resume <id>` 命令行且未使用 `--last`，再
发送第三条文件引用验证完整上下文保留。另以真实 Codex 原生 `exec_command` 审批提示覆盖
一次批准、一次 Esc 取消（Abort）及同会话继续输入，核对独立工具 ID、用户与取消回执和项目文件状态。验收同时核对独立工具 ID、用户拒绝回执、项目文件、会话切换和重启恢复。其他检查覆盖安装文件、
进程树、资源采样、数据工作台和移动 HTTPS 资源。真实登录账号、业务数据、实际移动设备、
签名、公证和 macOS 真机仍待验收。
Windows 安装态 Codex 探针会在隔离的用户目录下创建标准 `AppData/Local/Temp`，避免真实
Codex CLI 因注册表临时目录指向不存在路径而在启动阶段退出。

## 文档入口

- 接手项目先确认适用的 [工程规则](AGENTS.md)；已有有效规则不重复读取。
- 需要定位状态、结构、操作、决策或风险时使用 [项目索引](PROJECT_INDEX.md)，再读相关章节。索引是条件路由，不是必读清单。
- 只有需要追溯时进入 [历史索引](docs/context/history/README.md)，按对象或日期搜索；不默认加载全部日志和测试记录。

## 许可证

AgentTerm 使用 [MIT License](LICENSE)。
