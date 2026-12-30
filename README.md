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
| MaxCompute 只读数据任务、建模草稿、任务回执和移动审批流程  | 真实业务系统写入和实际移动设备验收    |
| Windows 安装态资源采样和 data workbench 验收               | 长时资源预算和 macOS 同等验收         |

![AgentTerm 三栏工作区](docs/images/agentterm-workspace.png)

终端内可用 Ctrl/Cmd+F 搜索输出；截屏或复制文件后在终端粘贴、或把文件拖入终端时，会把转义后的临时文件路径送进 CLI（Codex CLI 可据此读取附件）。

Windows 安装版会在手动 CLI 异常退出后保留「结果待核实」记录；Windows PTY 会在 CLI
真正开始前把挂起的根进程加入禁止逃逸的 Kill-on-Close Job 并向恢复记录写入隔离证明。
只有旧进程已退出或 PID 已复用、具备该隔离证明且没有同会话运行时，才能由用户显式点击「确认接续」。
异常记录的「确认接续」会绑定源历史记录 ID，后端在同一次预留内核对最新匹配记录，拒绝旧记录、
旧快照或空 ID 绕过；正常历史接续和更新自动恢复不传该 ID。更新恢复快照只保留正常结束且未被
同一对话较新异常覆盖的项。新 PTY 启动只表示用户已确认发起，原结果仍待核实；启动失败保留
待核实记录，不会自动续接或自动重发原请求。

工作台「外部 Codex 会话」可为已加载真实 app-server 的活跃轮次追加指令，或在原生确认后请求中断当前精确轮次。中断前后由 Rust 核对已登记项目、非临时会话、已加载状态和指定轮次；发送后断线或异常只保留原轮次待核实，不自动重试。成功回执也只代表中断请求被接受，仍需只读核对原轮次是否停止。

待核对目标按项目最多持久化 20 条最小元数据，只包含动作、会话 ID 和轮次 ID；提交前会先持久化在途锁，容量不足时在调用 Codex 前直接阻止。重启或重新进入项目后，标记「发送结果待核实」的目标不会自动调用 Codex，只有后端明确返回可核实状态且会话、轮次匹配，或用户明确移除后才能再次提交；`unverified` 或未知、缺失状态继续显示待核实并保留锁。旧格式中的记录与在途锁共享 20 条持久化预算，并优先保留在途锁。当前窗口最多保留 40 条，超过持久化预算的部分会明确标为未持久化并在重新载入后不恢复。用户可逐项手动只读核对或从列表移除记录，移除操作不会向 Codex 发送指令。查询不会重发指令、启动新会话或任务，也不读取原文或日志，不能确认追加指令已执行或任务已交付。没有安全连接时会给出可操作说明。

工作台 ACP 权限栏的 `Alt+Y` / `Alt+N` 只发送由 Rust 后端再次校验的一次性动作：批准只接受唯一且显式标注 `allow_once` 的选项，条件不满足时不发送批准并保留待批请求，由用户人工核对；拒绝只接受唯一 `reject_once`，缺失、未知、重复或存在歧义时发送取消，不会悄悄永久拒绝。每个待批请求在 AgentTerm 内使用独立且稳定的不透明请求 ID，原始 JSON-RPC ID 只在 Rust 写回 CLI，因此复用同一原始 ID 的过期手机或桌面回执无法命中新请求。按钮会按结构化 `kind` 补全「单次允许/单次拒绝/持续允许/持续拒绝」动作语义，避免 CLI 文案误导。`allow_always` / `reject_always` 等长期选项会明确标注「范围由 CLI 管理」，人工点击后仍须在 Rust 原生确认框中核对项目、会话、当前操作、`tool_call_id` 与真实选项类型；取消不会发送结果，确认时会再次核对同一待批请求代次。

当一个会话正在等待审批时，可以切到其他会话继续输入，原待批请求仍只属于它自己的会话。

工作台「主任务历史」只读固定账本目录中的任务文档日志，主任务占用仍以当前账本为准。列表按文件更新时间倒序、规范文件名升序稳定分页，同一 `taskId` 的不同 `generation` 分别展示；工作台用当前快照中的 `taskId`、`generation` 和 `projectId` 三项精确匹配标记账本当前项。详情展示计划、事件、产物和证据状态，产物预览复用已校验日志并保持只读。锁、归档及非规范名称不进入历史；规范候选中的链接、损坏日志或文件名身份不符项会被拒读并计入不可读数量，原件保持不变。历史读取不写账本、不启动 CLI、不调用数据工具，也不推断任务完成或取消。

主任务工作台在账本、任务文档或受控/团队派发状态成功变化后接收空负载 `workbench:changed` 通知，并继续通过 `workbench_snapshot` 权威回读；通知会合并，加载、预览、轮询或显式操作在途时不会并发覆盖较新快照。实时订阅不可用时仍可手动刷新或返回窗口核对，并保留受控派发期间的有界轮询兜底；切换任务或产物版本会隐藏失效预览。通知只触发只读刷新，不执行任务操作。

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

1. 添加本地项目后，在工作区打开 Claude Code、Codex 或 Agy 会话。会话、项目和文件预览在同一窗口管理，应用沿用各 CLI 已有的本机登录或自有服务配置。
2. 通过任务面板导入或创建任务，先查看来源身份、项目绑定、计划和当前运行证据。需要继续暂停或中断的运行时，只有在 Worktree 版本、分支和租约核对通过后才显示恢复入口。计划完整且已关联同项目运行中的 Claude Code 或 Codex 会话时，任务卡可按当前 CLI 自动拆解、逐步执行并最终审查；每个角色使用全新会话，等待补充时由人工回复，界面会显示所选 CLI，回报不代表审批通过或任务完成。
3. 只读数据任务会保留原作业号、查询摘要和文件产物。待核实结果可以按原作业号续查，建模任务生成设计、字段清单、调度和 DDL/DML 草稿，生产写入仍需人工在目标系统中完成。
4. 看板中的分配、依赖、审批、移动回执、Git 变更和知识候选都按任务版本保存。受管代码交付要求复核结果完整，超限、读取中断或结构化事件损坏会进入返工。高风险操作需要人工确认，任务完成后才释放占用。

当前桌面受控只读查询使用 MaxCompute。Hologres 通道待本地 `data-mcp`
增加并验证数据库级只读约束后再开放；现有 SQL 文本检查不足以代替数据库权限边界。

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

Windows 安装态验收在隔离的 GitHub Windows 运行器上运行真实 Claude Code 与 Codex，
为它们创建独立临时配置并连接运行器内的回环模型，不需要用户登录或提供凭据；具体记录见
[测试记录](docs/testing.md)。真实业务数据、实际移动设备、签名、公证和 macOS 真机仍待验收。

长时请求恢复检查让真实 Codex CLI 在本地回环请求保持模型连接活跃至少 60 秒；保持期间
持续核对 `recovery-disconnected` 与 `recovery-long-timeout` 均未出现，不只检查 CLI 进程
仍存活。随后只强制终止安装版桌面及其旧 CLI 后重启，核对结果保持「结果待核实」、确认前
没有自动启动或自动重发，并在用户显式点击「确认接续」后使用原 `cliSessionId` 续接和继续
输入；新输入必须发生在实际提交后，且第二次仅含旧请求内容会被判定为自动重发。该检查使用
隔离配置与本地回环，不需要真实登录、真实账号或凭据，也不代表真实在线模型或账号验收。
Windows 安装态 Claude 会话隔离检查在最后一轮提交后等待隔离 transcript 元数据实际增长并稳定
约 750 ms 再关窗，只读取长度与时间元数据，不读取或输出正文与路径。

## 文档入口

- 接手项目先确认适用的 [工程规则](AGENTS.md)；已有有效规则不重复读取。
- 需要定位状态、结构、操作、决策或风险时使用 [项目索引](PROJECT_INDEX.md)，再读相关章节。索引是条件路由，不是必读清单。
- 只有需要追溯时进入 [历史索引](docs/context/history/README.md)，按对象或日期搜索；不默认加载全部日志和测试记录。

## 许可证

AgentTerm 使用 [MIT License](LICENSE)。
